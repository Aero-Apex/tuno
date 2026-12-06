use crate::{
    auth::CurrentUser,
    db::TrackRow,
    error::{id_list, AppError, Res},
    routes::{body_or_empty, serve_file},
    services::{
        library::{clean_library_leftovers, delete_tracks, get_own_track, normalize},
        limits::disk_info,
        thumbs::{thumb_width, thumbnail},
    },
    state::AppState,
};
use axum::{
    extract::{Path, Query, Request, State},
    Json,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use regex::Regex;
use rusqlite::{params, params_from_iter, types::Value as Sql, OptionalExtension};
use serde_json::{json, Value};
use std::{collections::HashMap, sync::LazyLock};

fn sort_clause(sort: Option<&str>) -> &'static str {
    match sort.unwrap_or("added") {
        "title" => "title COLLATE NOCASE ASC",
        "artist" => "artist COLLATE NOCASE ASC, album COLLATE NOCASE ASC, title COLLATE NOCASE ASC",
        "album" => "album COLLATE NOCASE ASC, title COLLATE NOCASE ASC",
        "played" => "last_played_at DESC NULLS LAST",
        "plays" => "play_count DESC, last_played_at DESC",
        "duration" => "duration DESC",
        _ => "added_at DESC",
    }
}

static DATA_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^data:image/(png|jpe?g|webp|gif);base64,(.+)$").unwrap());

/// Saves a data: URL image into the data folder and returns its file name.
pub fn save_data_url(st: &AppState, data_url: &str, name: &str) -> Res<String> {
    let m = DATA_URL.captures(data_url).ok_or_else(|| AppError::bad_request("Cover must be a PNG, JPG, WebP or GIF image"))?;
    let bytes = STANDARD.decode(m[2].trim()).map_err(|_| AppError::bad_request("Cover must be a PNG, JPG, WebP or GIF image"))?;
    let dir = st.cfg.data_dir.join("covers");
    std::fs::create_dir_all(&dir)?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(&format!("{name}.")) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let ext = if &m[1] == "jpeg" { "jpg" } else { &m[1] };
    let file = format!("{name}.{ext}");
    std::fs::write(dir.join(&file), bytes)?;
    Ok(file)
}

pub async fn tracks(State(st): State<AppState>, CurrentUser(user): CurrentUser, Query(q): Query<HashMap<String, String>>) -> Res<Json<Value>> {
    let mut wheres = vec!["user_id = ?".to_string()];
    let mut args: Vec<Sql> = vec![Sql::Integer(user.id)];
    if q.get("liked").map(String::as_str) == Some("1") {
        wheres.push("liked = 1".into());
    }
    // Same matching as /api/artists and /api/albums, which group names regardless of case.
    if let Some(a) = q.get("artist").filter(|s| !s.is_empty()) {
        wheres.push("artist = ? COLLATE NOCASE".into());
        args.push(Sql::Text(a.clone()));
    }
    if let Some(a) = q.get("album").filter(|s| !s.is_empty()) {
        wheres.push("album = ? COLLATE NOCASE".into());
        args.push(Sql::Text(a.clone()));
    }
    if let Some(s) = q.get("q").filter(|s| !s.is_empty()) {
        wheres.push("(title LIKE ? OR artist LIKE ? OR album LIKE ?)".into());
        let like = format!("%{s}%");
        args.extend([Sql::Text(like.clone()), Sql::Text(like.clone()), Sql::Text(like)]);
    }
    let sql = format!("SELECT * FROM tracks WHERE {} ORDER BY {}", wheres.join(" AND "), sort_clause(q.get("sort").map(String::as_str)));
    let conn = st.db.lock();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(args), TrackRow::from_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(Json(Value::Array(rows.iter().map(TrackRow::json).collect())))
}

fn list_tracks(conn: &rusqlite::Connection, sql: &str, user_id: i64) -> Res<Vec<Value>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([user_id], TrackRow::from_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(rows.iter().map(TrackRow::json).collect())
}

pub async fn home(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Res<Json<Value>> {
    let conn = st.db.lock();
    let recent = list_tracks(&conn, "SELECT * FROM tracks WHERE user_id = ? ORDER BY added_at DESC LIMIT 24", user.id)?;
    let played = list_tracks(&conn, "SELECT * FROM tracks WHERE user_id = ? AND last_played_at IS NOT NULL ORDER BY last_played_at DESC LIMIT 24", user.id)?;
    let top = list_tracks(&conn, "SELECT * FROM tracks WHERE user_id = ? AND play_count > 0 ORDER BY play_count DESC LIMIT 24", user.id)?;
    let stats = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(duration),0), COUNT(DISTINCT artist) FROM tracks WHERE user_id = ?",
        [user.id],
        |r| Ok(json!({ "tracks": r.get::<_, i64>(0)?, "seconds": r.get::<_, f64>(1)?, "artists": r.get::<_, i64>(2)? })),
    )?;
    Ok(Json(json!({ "recentlyAdded": recent, "recentlyPlayed": played, "mostPlayed": top, "stats": stats })))
}

pub async fn albums(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Res<Json<Value>> {
    let conn = st.db.lock();
    let mut stmt = conn.prepare(
        "SELECT album, artist, COUNT(*) AS count, COALESCE(MIN(CASE WHEN cover_path IS NOT NULL THEN id END), MIN(id)) AS coverTrack,
                MAX(added_at) AS addedAt
         FROM tracks WHERE user_id = ? AND album IS NOT NULL AND album != ''
         GROUP BY album COLLATE NOCASE ORDER BY addedAt DESC",
    )?;
    let rows = stmt
        .query_map([user.id], |r| {
            let cover_track: i64 = r.get("coverTrack")?;
            Ok(json!({
                "album": r.get::<_, String>("album")?, "artist": r.get::<_, String>("artist")?, "count": r.get::<_, i64>("count")?,
                "coverTrack": cover_track, "addedAt": r.get::<_, i64>("addedAt")?, "cover": format!("/api/cover/{cover_track}"),
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(Value::Array(rows)))
}

pub async fn artists(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Res<Json<Value>> {
    let conn = st.db.lock();
    let mut stmt = conn.prepare(
        "SELECT artist, COUNT(*) AS count, COALESCE(MAX(CASE WHEN cover_path IS NOT NULL THEN id END), MAX(id)) AS coverTrack
         FROM tracks WHERE user_id = ?
         GROUP BY artist COLLATE NOCASE ORDER BY artist COLLATE NOCASE",
    )?;
    let rows = stmt
        .query_map([user.id], |r| {
            let cover_track: i64 = r.get("coverTrack")?;
            Ok(json!({
                "artist": r.get::<_, String>("artist")?, "count": r.get::<_, i64>("count")?,
                "coverTrack": cover_track, "cover": format!("/api/cover/{cover_track}"),
            }))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(Value::Array(rows)))
}

pub async fn track(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>) -> Res<Json<Value>> {
    let t = get_own_track(&st, user.id, id).ok_or_else(|| AppError::not_found("Track not found"))?;
    Ok(Json(t.json()))
}

pub async fn patch_track(
    State(st): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i64>,
    body: Option<Json<Value>>,
) -> Res<Json<Value>> {
    let t = get_own_track(&st, user.id, id).ok_or_else(|| AppError::not_found("Track not found"))?;
    let b = body_or_empty(body);
    {
        let conn = st.db.lock();
        let text = |k: &str| b.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        if let Some(title) = text("title") {
            conn.execute("UPDATE tracks SET title = ? WHERE id = ?", params![title, id])?;
        }
        if let Some(artist) = text("artist") {
            conn.execute("UPDATE tracks SET artist = ? WHERE id = ?", params![artist, id])?;
        }
        if let Some(album) = b.get("album") {
            let album = album.as_str().map(str::trim).filter(|s| !s.is_empty());
            conn.execute("UPDATE tracks SET album = ? WHERE id = ?", params![album, id])?;
        }
        if let Some(liked) = b.get("liked").and_then(Value::as_bool) {
            conn.execute("UPDATE tracks SET liked = ? WHERE id = ?", params![liked as i64, id])?;
        }
    }
    if let Some(cover) = b.get("cover").and_then(Value::as_str).filter(|c| !c.is_empty()) {
        let file = save_data_url(&st, cover, &format!("track-{id}"))?;
        let abs = st.cfg.data_dir.join("covers").join(&file);
        // Stored relative to the library, like the Node server did (so it can point at ../data/covers/...).
        let rel = relative_path(&st.cfg.library_dir, &abs).unwrap_or_else(|| abs.clone());
        st.db.lock().execute(
            "UPDATE tracks SET cover_path = ?, added_at = ? WHERE id = ?",
            params![rel.to_string_lossy(), t.added_at + 1, id], // bust the browser cache for /api/cover
        )?;
    }
    st.emit(Some(user.id), json!({ "type": "library" }));
    let updated = get_own_track(&st, user.id, id).ok_or_else(|| AppError::not_found("Track not found"))?;
    Ok(Json(updated.json()))
}

/// Like Node's `path.relative(from, to)` for absolute paths.
pub fn relative_path(from: &std::path::Path, to: &std::path::Path) -> Option<std::path::PathBuf> {
    let from_norm = normalize(from);
    let from: Vec<_> = from_norm.components().collect();
    let to_n = normalize(to);
    let to: Vec<_> = to_n.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = std::path::PathBuf::new();
    for _ in common..from.len() {
        out.push("..");
    }
    for c in &to[common..] {
        out.push(c.as_os_str());
    }
    Some(out)
}

pub async fn play(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>) -> Res<Json<Value>> {
    st.db.lock().execute(
        "UPDATE tracks SET play_count = play_count + 1, last_played_at = ? WHERE id = ? AND user_id = ?",
        params![crate::db::now_ms(), id, user.id],
    )?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_track(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>) -> Json<Value> {
    let (deleted, freed) = delete_tracks(&st, &[id], Some(user.id));
    Json(json!({ "deleted": deleted, "freed": freed }))
}

/// This account's songs with their size on disk and its storage limit, for Settings → Storage.
pub async fn storage(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Res<Json<Value>> {
    let (tracks, playlists): (Vec<Value>, i64) = {
        let conn = st.db.lock();
        let mut stmt = conn.prepare("SELECT * FROM tracks WHERE user_id = ? ORDER BY added_at DESC")?;
        let rows = stmt.query_map([user.id], TrackRow::from_row)?.collect::<Result<Vec<_>, _>>()?;
        let tracks = rows
            .iter()
            .map(|t| {
                let mut v = t.json();
                v["size"] = json!(t.size);
                v
            })
            .collect();
        let playlists = conn.query_row("SELECT COUNT(*) FROM playlists WHERE user_id = ?", [user.id], |r| r.get(0))?;
        (tracks, playlists)
    };
    let total: i64 = tracks.iter().filter_map(|t| t["size"].as_i64()).sum();
    let disk = if user.is_admin { disk_info(&st).map(|d| d.json()) } else { None };
    Ok(Json(json!({ "tracks": tracks, "totalSize": total, "quota": user.quota_bytes, "disk": disk, "playlists": playlists })))
}

pub async fn delete_many(State(st): State<AppState>, CurrentUser(user): CurrentUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let b = body_or_empty(body);
    let ids = id_list(b.get("trackIds"))?;
    let (deleted, freed) = delete_tracks(&st, &ids, Some(user.id));
    Ok(Json(json!({ "deleted": deleted, "freed": freed })))
}

/// Deletes every song in this account. Requires { confirm: "DELETE" } so it can't happen by accident. Also stops this
/// account's downloads in progress (otherwise songs would keep appearing) and cleans partial files.
pub async fn clear_library(State(st): State<AppState>, CurrentUser(user): CurrentUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let b = body_or_empty(body);
    if b.get("confirm").and_then(Value::as_str) != Some("DELETE") {
        return Err(AppError::bad_request("Confirmation missing"));
    }
    st.queue.cancel_all(&st, user.id);
    let ids: Vec<i64> = {
        let conn = st.db.lock();
        let mut stmt = conn.prepare("SELECT id FROM tracks WHERE user_id = ?")?;
        let ids = stmt.query_map([user.id], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
        ids
    };
    let (deleted, freed) = delete_tracks(&st, &ids, Some(user.id));
    let freed = freed + clean_library_leftovers(&st, user.id);
    if b.get("deletePlaylists").and_then(Value::as_bool) == Some(true) {
        st.db.lock().execute("DELETE FROM playlists WHERE user_id = ?", [user.id])?;
        st.emit(Some(user.id), json!({ "type": "playlists" }));
    }
    if b.get("clearHistory").and_then(Value::as_bool) == Some(true) {
        st.db.lock().execute("DELETE FROM jobs WHERE user_id = ? AND status NOT IN ('queued','running')", [user.id])?;
        st.emit(Some(user.id), json!({ "type": "jobs-cleared" }));
    }
    Ok(Json(json!({ "deleted": deleted, "freed": freed })))
}

pub async fn stream(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>, req: Request) -> Res<axum::response::Response> {
    let t = get_own_track(&st, user.id, id).ok_or_else(|| AppError::not_found("Track not found"))?;
    let abs = normalize(&st.cfg.library_dir.join(&t.file_path));
    serve_file(&abs, "private, max-age=86400", req).await
}

pub async fn cover(
    State(st): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(id): Path<i64>,
    Query(q): Query<HashMap<String, String>>,
    req: Request,
) -> Res<axum::response::Response> {
    let t = get_own_track(&st, user.id, id).ok_or_else(|| AppError::not_found("No cover"))?;
    let rel = t.cover_path.ok_or_else(|| AppError::not_found("No cover"))?;
    // Custom covers live in the data folder, downloaded ones next to the audio file.
    let abs = normalize(&st.cfg.library_dir.join(rel));
    // private: covers belong to one account, so shared caches (Cloudflare) must not keep them.
    // ?w=128|256|512 sends a small copy instead of the full-size cover.
    let small = match thumb_width(q.get("w").map(String::as_str)) {
        Some(w) => thumbnail(&st, &abs, w).await,
        None => None,
    };
    serve_file(small.as_deref().unwrap_or(&abs), "private, max-age=604800", req).await
}

static COVER_FILE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(track|playlist)-(\d+)\.").unwrap());

/// Custom covers (track-<id>.jpg, playlist-<id>.jpg), only for their owner.
pub async fn custom_cover(
    State(st): State<AppState>,
    CurrentUser(user): CurrentUser,
    Path(file): Path<String>,
    Query(q): Query<HashMap<String, String>>,
    req: Request,
) -> Res<axum::response::Response> {
    let file = std::path::Path::new(&file).file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let not_found = || AppError::not_found("Not found");
    let m = COVER_FILE.captures(&file).ok_or_else(not_found)?;
    let table = if &m[1] == "track" { "tracks" } else { "playlists" };
    let id: i64 = m[2].parse().map_err(|_| not_found())?;
    let owned = st
        .db
        .lock()
        .query_row(&format!("SELECT 1 FROM {table} WHERE id = ? AND user_id = ?"), params![id, user.id], |_| Ok(()))
        .optional()?
        .is_some();
    if !owned {
        return Err(not_found());
    }
    let abs = st.cfg.data_dir.join("covers").join(&file);
    let small = match thumb_width(q.get("w").map(String::as_str)) {
        Some(w) => thumbnail(&st, &abs, w).await,
        None => None,
    };
    serve_file(small.as_deref().unwrap_or(&abs), "private, max-age=604800", req).await
}
