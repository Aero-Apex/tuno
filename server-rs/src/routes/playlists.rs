use crate::{
    auth::CurrentUser,
    db::{now_ms, PlaylistRow, TrackRow},
    error::{id_list, AppError, Res},
    routes::{body_or_empty, library::save_data_url},
    services::library::{add_to_playlist, create_playlist, delete_tracks, NewPlaylist},
    state::AppState,
};
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::HashMap;

fn playlist_json(p: &PlaylistRow, count: i64, duration: f64, pending: i64, covers: Vec<String>) -> Value {
    json!({
        "id": p.id, "name": p.name, "description": p.description, "cover": p.cover_url, "covers": covers,
        "sourceUrl": p.source_url, "createdAt": p.created_at, "updatedAt": p.updated_at,
        "count": count, "duration": duration, "pending": pending,
    })
}

fn summary(conn: &Connection, p: &PlaylistRow) -> Res<Value> {
    let (count, duration): (i64, f64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(t.duration),0) FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id WHERE pt.playlist_id = ?",
        [p.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let mut stmt = conn.prepare(
        "SELECT t.id, t.added_at FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id
         WHERE pt.playlist_id = ? AND t.cover_path IS NOT NULL ORDER BY pt.position LIMIT 4",
    )?;
    let covers = stmt
        .query_map([p.id], |r| Ok(format!("/api/cover/{}?v={}", r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let pending: i64 = conn.query_row("SELECT COUNT(*) FROM jobs WHERE playlist_id = ? AND status IN ('queued','running')", [p.id], |r| r.get(0))?;
    Ok(playlist_json(p, count, duration, pending, covers))
}

/// A playlist, only if it belongs to this account.
fn get_playlist(conn: &Connection, user_id: i64, id: i64) -> Option<PlaylistRow> {
    conn.query_row("SELECT * FROM playlists WHERE id = ? AND user_id = ?", params![id, user_id], PlaylistRow::from_row).optional().ok().flatten()
}

fn own(st: &AppState, user_id: i64, id: i64) -> Res<PlaylistRow> {
    get_playlist(&st.db.lock(), user_id, id).ok_or_else(|| AppError::not_found("Playlist not found"))
}

/// All playlists in two queries total (instead of three per playlist).
pub async fn list(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Res<Json<Value>> {
    let conn = st.db.lock();
    let mut stmt = conn.prepare(
        "SELECT p.*, COUNT(t.id) AS count, COALESCE(SUM(t.duration), 0) AS duration,
           (SELECT COUNT(*) FROM jobs j WHERE j.playlist_id = p.id AND j.status IN ('queued','running')) AS pending
         FROM playlists p
         LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
         LEFT JOIN tracks t ON t.id = pt.track_id
         WHERE p.user_id = ?
         GROUP BY p.id ORDER BY p.updated_at DESC",
    )?;
    let rows = stmt
        .query_map([user.id], |r| Ok((PlaylistRow::from_row(r)?, r.get::<_, i64>("count")?, r.get::<_, f64>("duration")?, r.get::<_, i64>("pending")?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut covers: HashMap<i64, Vec<String>> = HashMap::new();
    let mut cstmt = conn.prepare(
        "SELECT playlist_id, id, added_at FROM (
           SELECT pt.playlist_id, t.id, t.added_at, ROW_NUMBER() OVER (PARTITION BY pt.playlist_id ORDER BY pt.position) AS rn
           FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id WHERE t.cover_path IS NOT NULL AND t.user_id = ?
         ) WHERE rn <= 4",
    )?;
    for c in cstmt.query_map([user.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))? {
        let (pid, id, added) = c?;
        covers.entry(pid).or_default().push(format!("/api/cover/{id}?v={added}"));
    }
    Ok(Json(Value::Array(
        rows.iter().map(|(p, count, duration, pending)| playlist_json(p, *count, *duration, *pending, covers.remove(&p.id).unwrap_or_default())).collect(),
    )))
}

fn add_owned_tracks(st: &AppState, user_id: i64, playlist_id: i64, ids: &[i64]) {
    for &tid in ids {
        let owned = st.db.lock().query_row("SELECT 1 FROM tracks WHERE id = ? AND user_id = ?", params![tid, user_id], |_| Ok(())).optional().ok().flatten();
        if owned.is_some() {
            add_to_playlist(st, playlist_id, tid, None);
        }
    }
}

pub async fn create(State(st): State<AppState>, CurrentUser(user): CurrentUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let b = body_or_empty(body);
    let track_ids = match b.get("trackIds") {
        None | Some(Value::Null) => vec![],
        some => id_list(some)?,
    };
    let name: String = b.get("name").and_then(Value::as_str).unwrap_or("").trim().chars().take(200).collect();
    let name = if name.is_empty() { "New playlist".to_string() } else { name };
    let description = b.get("description").and_then(Value::as_str);
    let id = create_playlist(&st, user.id, &name, NewPlaylist { description, cover_url: None, source_url: None })?;
    add_owned_tracks(&st, user.id, id, &track_ids);
    let conn = st.db.lock();
    let p = get_playlist(&conn, user.id, id).ok_or_else(|| AppError::not_found("Playlist not found"))?;
    Ok(Json(summary(&conn, &p)?))
}

pub async fn get(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>) -> Res<Json<Value>> {
    let p = own(&st, user.id, id)?;
    let conn = st.db.lock();
    let mut stmt = conn.prepare(
        "SELECT t.* FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id WHERE pt.playlist_id = ? ORDER BY pt.position, pt.rowid",
    )?;
    let tracks = stmt.query_map([p.id], TrackRow::from_row)?.collect::<Result<Vec<_>, _>>()?;
    let mut v = summary(&conn, &p)?;
    v["tracks"] = Value::Array(tracks.iter().map(TrackRow::json).collect());
    Ok(Json(v))
}

pub async fn patch(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let id = own(&st, user.id, id)?.id;
    let b = body_or_empty(body);
    let now = now_ms();
    let cover_url = match b.get("cover") {
        Some(Value::Null) => Some(None),
        Some(Value::String(c)) if !c.is_empty() => {
            let file = save_data_url(&st, c, &format!("playlist-{id}"))?;
            Some(Some(format!("/api/files/covers/{file}?v={now}")))
        }
        _ => None,
    };
    {
        let conn = st.db.lock();
        conn.execute("UPDATE playlists SET updated_at = ? WHERE id = ?", params![now, id])?;
        if let Some(name) = b.get("name").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty()) {
            conn.execute("UPDATE playlists SET name = ? WHERE id = ?", params![name, id])?;
        }
        if let Some(d) = b.get("description") {
            let d = d.as_str().map(str::trim).filter(|s| !s.is_empty());
            conn.execute("UPDATE playlists SET description = ? WHERE id = ?", params![d, id])?;
        }
        if let Some(c) = cover_url {
            conn.execute("UPDATE playlists SET cover_url = ? WHERE id = ?", params![c, id])?;
        }
    }
    st.emit(Some(user.id), json!({ "type": "playlists" }));
    let conn = st.db.lock();
    let p = get_playlist(&conn, user.id, id).ok_or_else(|| AppError::not_found("Playlist not found"))?;
    Ok(Json(summary(&conn, &p)?))
}

pub async fn delete(
    State(st): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Res<Json<Value>> {
    let id = own(&st, user.id, id)?.id;
    if q.get("deleteTracks").map(String::as_str) == Some("1") {
        // Only delete tracks that no other playlist uses.
        let ids: Vec<i64> = {
            let conn = st.db.lock();
            let mut stmt = conn.prepare(
                "SELECT track_id FROM playlist_tracks WHERE playlist_id = ? AND track_id NOT IN
                 (SELECT track_id FROM playlist_tracks WHERE playlist_id != ?)",
            )?;
            let ids = stmt.query_map(params![id, id], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
            ids
        };
        delete_tracks(&st, &ids, Some(user.id));
    }
    st.queue.cancel_playlist_jobs(&st, id);
    st.db.lock().execute("DELETE FROM playlists WHERE id = ?", [id])?;
    st.emit(Some(user.id), json!({ "type": "playlists" }));
    Ok(Json(json!({ "ok": true })))
}

/// Deletes every song in this account's library that isn't in the playlist, including songs that sit in other playlists.
pub async fn delete_others(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>) -> Res<Json<Value>> {
    let id = own(&st, user.id, id)?.id;
    let n: i64 = st.db.lock().query_row("SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?", [id], |r| r.get(0))?;
    // An empty playlist would mean "delete the whole library", so refuse.
    if n == 0 {
        return Err(AppError::bad_request("This playlist is empty. Add some songs first, so there is something to keep."));
    }
    let ids: Vec<i64> = {
        let conn = st.db.lock();
        let mut stmt = conn.prepare("SELECT id FROM tracks WHERE user_id = ? AND id NOT IN (SELECT track_id FROM playlist_tracks WHERE playlist_id = ?)")?;
        let ids = stmt.query_map(params![user.id, id], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
        ids
    };
    let (deleted, freed) = delete_tracks(&st, &ids, Some(user.id));
    Ok(Json(json!({ "deleted": deleted, "freed": freed, "trackIds": ids })))
}

pub async fn add_tracks(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let id = own(&st, user.id, id)?.id;
    let ids = id_list(body_or_empty(body).get("trackIds"))?;
    add_owned_tracks(&st, user.id, id, &ids);
    Ok(Json(json!({ "ok": true })))
}

pub async fn remove_track(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path((id, track_id)): Path<(i64, i64)>) -> Res<Json<Value>> {
    let id = own(&st, user.id, id)?.id;
    {
        let conn = st.db.lock();
        conn.execute("DELETE FROM playlist_tracks WHERE playlist_id = ? AND track_id = ?", params![id, track_id])?;
        // Like adding a song, removing one counts as a change for the "Recents" order.
        conn.execute("UPDATE playlists SET updated_at = ? WHERE id = ?", params![now_ms(), id])?;
    }
    st.emit(Some(user.id), json!({ "type": "playlists" }));
    Ok(Json(json!({ "ok": true })))
}

pub async fn reorder(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let id = own(&st, user.id, id)?.id;
    let ids = id_list(body_or_empty(body).get("trackIds"))?;
    {
        let mut conn = st.db.lock();
        let tx = conn.transaction()?;
        for (i, tid) in ids.iter().enumerate() {
            tx.execute("UPDATE playlist_tracks SET position = ? WHERE playlist_id = ? AND track_id = ?", params![(i + 1) as f64, id, tid])?;
        }
        tx.commit()?;
    }
    st.emit(Some(user.id), json!({ "type": "playlists" }));
    Ok(Json(json!({ "ok": true })))
}

pub async fn sync(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>) -> Res<Response> {
    let p = own(&st, user.id, id)?;
    let Some(url) = p.source_url.clone() else {
        return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": "This playlist was not imported from a link" }))).into_response());
    };
    match crate::services::queue::import_url(&st, user.id, &url, Some(p.id)).await {
        Ok(r) => Ok(Json(r).into_response()),
        Err(err) => Ok((err.status, Json(json!({ "error": err.message }))).into_response()),
    }
}
