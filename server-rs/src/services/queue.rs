//! The download queue. Links become jobs; a pump starts them up to the concurrency limit, taking turns between accounts
//! so one big import can't block everyone else. Jobs are rows in the database, so they survive restarts.

use crate::{
    auth::assert_has_room,
    db::{now_ms, JobRow},
    error::AppError,
    services::{
        genius::{genius_song_words, is_genius_url, title_case},
        library::{add_downloaded_track, add_to_playlist, create_playlist, find_track, reuse_from_other_account, source_key, user_library_dir, NewPlaylist},
        metadata::{clean_meta, RawMeta},
        search::{match_song, match_words},
        soundcloud,
        spotify::{self, is_spotify_url},
        ytdlp::{best_thumb, download_audio, probe},
    },
    state::AppState,
};
use regex::Regex;
use rusqlite::{params, params_from_iter, types::Value as Sql, OptionalExtension};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
    time::Duration,
};
use tokio::sync::watch;

const MAX_ATTEMPTS: u32 = 3;
static TRANSIENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)HTTP Error (403|429|5\d\d)|timed out|Connection reset|IncompleteRead|Unable to download (video data|webpage)|Remote end closed").unwrap()
});

/// Most downloads one account may have waiting at once, so a giant import can't flood the queue and the database.
const MAX_PENDING: i64 = 1500;

type Shared = watch::Receiver<Option<Result<i64, String>>>;

#[derive(Default)]
pub struct Queue {
    /// Running jobs: id → (owner account, cancel switch).
    running: Mutex<HashMap<i64, (i64, watch::Sender<bool>)>>,
    /// Downloads currently running, keyed "user:source:id", so duplicate jobs of one account share one download.
    in_flight: Mutex<HashMap<String, Shared>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default, Clone)]
struct NewJob {
    url: Option<String>,
    query: Option<String>,
    source: Option<String>,
    source_id: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    thumbnail: Option<String>,
    duration_hint: Option<f64>,
    playlist_id: Option<i64>,
    position: Option<f64>,
}

fn get_job(st: &AppState, id: i64) -> Option<JobRow> {
    st.db.lock().query_row("SELECT * FROM jobs WHERE id = ?", [id], JobRow::from_row).optional().ok().flatten()
}

fn emit_job(st: &AppState, id: i64) {
    let event = {
        let conn = st.db.lock();
        let job = conn.query_row("SELECT * FROM jobs WHERE id = ?", [id], JobRow::from_row).optional().ok().flatten();
        job.map(|j| (j.user_id, json!({ "type": "job", "job": j.json(&conn) })))
    };
    if let Some((user_id, event)) = event {
        st.emit(user_id, event);
    }
}

fn text(v: Option<&str>) -> Sql {
    v.map(|s| Sql::Text(s.to_string())).unwrap_or(Sql::Null)
}

/// Changes some columns of a job and tells the account's open apps.
fn update_job(st: &AppState, id: i64, patch: Vec<(&str, Sql)>) {
    if patch.is_empty() {
        return;
    }
    let sets: Vec<String> = patch.iter().map(|(k, _)| format!("{k} = ?")).collect();
    let mut args: Vec<Sql> = patch.into_iter().map(|(_, v)| v).collect();
    args.push(Sql::Integer(now_ms()));
    args.push(Sql::Integer(id));
    let _ = st.db.lock().execute(&format!("UPDATE jobs SET {}, updated_at = ? WHERE id = ?", sets.join(", ")), params_from_iter(args));
    emit_job(st, id);
}

fn assert_queue_room(st: &AppState, user_id: i64, adding: usize) -> Result<(), AppError> {
    let pending: i64 =
        st.db.lock().query_row("SELECT COUNT(*) FROM jobs WHERE user_id = ? AND status IN ('queued','running')", [user_id], |r| r.get(0))?;
    if pending + adding as i64 > MAX_PENDING {
        return Err(AppError::bad_request(format!(
            "Too many downloads waiting (the limit is {MAX_PENDING}). Let some finish, or cancel the rest on the Downloads page."
        )));
    }
    Ok(())
}

fn enqueue(st: &AppState, user_id: i64, jobs: Vec<NewJob>) -> Result<usize, AppError> {
    assert_queue_room(st, user_id, jobs.len())?;
    let now = now_ms();
    let ids: Vec<i64> = {
        let conn = st.db.lock();
        let tx = conn.unchecked_transaction()?;
        let mut ids = vec![];
        for j in &jobs {
            tx.execute(
                "INSERT INTO jobs (user_id, url, query, source, source_id, title, artist, album, thumbnail, duration_hint, playlist_id, position, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    user_id,
                    j.url,
                    j.query,
                    j.source,
                    j.source_id,
                    j.title,
                    j.artist,
                    j.album,
                    j.thumbnail,
                    j.duration_hint,
                    j.playlist_id,
                    j.position,
                    now,
                    now
                ],
            )?;
            ids.push(tx.last_insert_rowid());
        }
        tx.commit()?;
        ids
    };
    for id in ids {
        emit_job(st, id);
    }
    pump(st);
    Ok(jobs.len())
}

/// youtube.com/watch?v=…, music.youtube.com/watch?v=…, youtu.be/… — a single video even if a list= is attached.
pub fn is_single_video_url(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    let host = u.host_str().unwrap_or("").trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.").to_string();
    if host == "youtu.be" {
        return u.path().len() > 1;
    }
    host == "youtube.com" && (u.path() == "/watch" || u.path().starts_with("/shorts/")) && (u.query_pairs().any(|(k, v)| k == "v" && !v.is_empty()) || u.path().starts_with("/shorts/"))
}

/// Where a link's songs go in a playlist. The playlist made from that link (or re-synced from it) keeps the source's
/// order; any other playlist gets them after the songs it already has, instead of mixed in among them.
fn position_base(st: &AppState, playlist_id: Option<i64>, url: &str) -> f64 {
    let Some(pid) = playlist_id else { return 0.0 };
    let conn = st.db.lock();
    let source: Option<Option<String>> = conn.query_row("SELECT source_url FROM playlists WHERE id = ?", [pid], |r| r.get(0)).optional().ok().flatten();
    match source {
        None => 0.0,
        Some(s) if s.as_deref() == Some(url) => 0.0,
        Some(_) => conn
            .query_row("SELECT MAX(position) FROM playlist_tracks WHERE playlist_id = ?", [pid], |r| r.get::<_, Option<f64>>(0))
            .ok()
            .flatten()
            .unwrap_or(0.0),
    }
}

static ALBUM_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)browse/MPREb|list=OLAK5uy|/album/").unwrap());
static ALBUM_TITLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^Album - ").unwrap());
static UNAVAILABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^\[(private|deleted) video\]$").unwrap());
static HTTP_OR_SPOTIFY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^https?://|^spotify:").unwrap());

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).filter(|x| !x.is_empty()).map(str::to_string)
}

fn raw_meta(v: &Value) -> RawMeta {
    RawMeta {
        title: s(v, "title"),
        track: s(v, "track"),
        artist: s(v, "artist"),
        artists: v["artists"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()),
        creator: s(v, "creator"),
        uploader: s(v, "uploader").or_else(|| s(v, "channel")),
        channel: s(v, "channel"),
    }
}

/// Turns any supported link into download jobs (and a playlist when the link is a collection).
pub async fn import_url(st: &AppState, user_id: i64, url: &str, playlist_id: Option<i64>) -> Result<Value, AppError> {
    let url = url.trim().to_string();
    if !HTTP_OR_SPOTIFY.is_match(&url) {
        return Err(AppError::bad_request("Paste a full link starting with https://"));
    }
    if is_spotify_url(&url) && !spotify::downloads_on(st) {
        return Err(AppError::bad_request("Spotify downloads are turned off. An admin can turn them on in Settings once the Spotify keys are saved."));
    }
    assert_has_room(st, user_id)?;

    if is_spotify_url(&url) {
        let col = spotify::resolve(st, &url).await.map_err(AppError::bad_request)?;
        if col.tracks.is_empty() {
            return Err(AppError::bad_request("No tracks found at that Spotify link"));
        }
        assert_queue_room(st, user_id, col.tracks.len())?; // before creating a playlist that would stay empty
        let mut playlist_id = playlist_id;
        if col.kind != "track" && playlist_id.is_none() {
            playlist_id = Some(create_playlist(st, user_id, &col.name, NewPlaylist { description: None, cover_url: col.cover.as_deref(), source_url: Some(&url) })?);
        }
        // Skip songs this playlist already has (Spotify-matched tracks keep Spotify's title/artist) or is still downloading.
        // Checking the playlist itself matters: job history can be cleared, but the songs stay.
        let mut existing_queries: HashSet<String> = HashSet::new();
        if let Some(pid) = playlist_id {
            let conn = st.db.lock();
            let mut stmt = conn.prepare("SELECT query FROM jobs WHERE playlist_id = ? AND status IN ('queued','running','done')")?;
            for q in stmt.query_map([pid], |r| r.get::<_, Option<String>>(0))?.flatten().flatten() {
                existing_queries.insert(q.to_lowercase());
            }
            let mut stmt = conn.prepare("SELECT t.artist, t.title FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id WHERE pt.playlist_id = ?")?;
            for (a, t) in stmt.query_map([pid], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.flatten() {
                existing_queries.insert(format!("{a} - {t}").to_lowercase());
            }
        }
        let base = position_base(st, playlist_id, &url);
        let total = col.tracks.len();
        let jobs: Vec<NewJob> = col
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| NewJob {
                query: Some(format!("{} - {}", t.artist, t.title)),
                title: Some(t.title.clone()),
                artist: Some(t.artist.clone()),
                album: t.album.clone().or_else(|| (col.kind == "album").then(|| col.name.clone())),
                // Each song gets its own artwork; a playlist's cover would make every row look the same. Albums share their cover.
                thumbnail: t.cover.clone().or_else(|| if col.kind == "album" || col.kind == "track" { col.cover.clone() } else { None }),
                duration_hint: t.duration_sec,
                playlist_id,
                position: Some(base + i as f64 + 1.0),
                source: Some("spotify".into()),
                ..Default::default()
            })
            .filter(|j| !existing_queries.contains(&j.query.clone().unwrap_or_default().to_lowercase()))
            .collect();
        let queued = enqueue(st, user_id, jobs)?;
        return Ok(json!({
            "kind": if col.kind == "track" { "track" } else { "playlist" },
            "name": col.name, "playlistId": playlist_id, "queued": queued, "existing": total - queued,
        }));
    }

    // Genius blocks every non-browser request (403), so find the song from the words in its link instead.
    if is_genius_url(&url) {
        let Some(words) = genius_song_words(&url) else {
            return Err(AppError::bad_request("Genius pages can't be downloaded. Paste the song's YouTube, SoundCloud or Spotify link, or search for it."));
        };
        let name = title_case(&words);
        enqueue(st, user_id, vec![NewJob { query: Some(words.join(" ")), title: Some(name.clone()), source: Some("genius".into()), playlist_id, ..Default::default() }])?;
        return Ok(json!({ "kind": "track", "name": name, "playlistId": playlist_id, "queued": 1, "existing": 0 }));
    }

    // A song link copied from inside a playlist or Mix (watch?v=X&list=Y) means just that song;
    // without this, a Mix link would queue hundreds of songs.
    let info = probe(st, &url, is_single_video_url(&url)).await.map_err(AppError::bad_request)?;

    if info["_type"] == "playlist" && info["entries"].is_array() {
        let entries: Vec<&Value> = info["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|e| {
                e.is_object()
                    && (e["url"].as_str().map(|u| !u.is_empty()).unwrap_or(false) || e["webpage_url"].as_str().map(|u| !u.is_empty()).unwrap_or(false))
                    && !UNAVAILABLE.is_match(e["title"].as_str().unwrap_or(""))
            })
            .collect();
        if entries.is_empty() {
            return Err(AppError::bad_request("That playlist is empty or private"));
        }
        assert_queue_room(st, user_id, entries.len())?;
        let info_title = info["title"].as_str().unwrap_or("");
        let is_album = ALBUM_URL.is_match(&url) || ALBUM_TITLE.is_match(info_title);
        let name = ALBUM_TITLE.replace(if info_title.is_empty() { "Imported playlist" } else { info_title }, "").into_owned();
        let playlist_id = match playlist_id {
            Some(p) => p,
            None => {
                let cover = best_thumb(info.get("thumbnails"), info["thumbnail"].as_str());
                create_playlist(st, user_id, &name, NewPlaylist { description: None, cover_url: cover.as_deref(), source_url: Some(&url) })?
            }
        };
        let (in_playlist, pending_urls): (HashSet<i64>, HashSet<String>) = {
            let conn = st.db.lock();
            let mut a = conn.prepare("SELECT track_id FROM playlist_tracks WHERE playlist_id = ?")?;
            let in_playlist = a.query_map([playlist_id], |r| r.get::<_, i64>(0))?.flatten().collect();
            let mut b = conn.prepare("SELECT url FROM jobs WHERE playlist_id = ? AND status IN ('queued','running')")?;
            let pending = b.query_map([playlist_id], |r| r.get::<_, Option<String>>(0))?.flatten().flatten().collect();
            (in_playlist, pending)
        };
        let mut existing = 0;
        let mut jobs: Vec<NewJob> = vec![];
        let base = position_base(st, Some(playlist_id), &url);
        for (i, e) in entries.iter().enumerate() {
            let source = source_key(e["ie_key"].as_str());
            let owned = s(e, "id").and_then(|id| find_track(st, user_id, &source, &id));
            let position = base + i as f64 + 1.0;
            if let Some(owned) = owned {
                existing += 1;
                if !in_playlist.contains(&owned.id) {
                    add_to_playlist(st, playlist_id, owned.id, Some(position));
                }
                continue;
            }
            let Some(entry_url) = s(e, "webpage_url").or_else(|| s(e, "url")) else { continue };
            if pending_urls.contains(&entry_url) {
                continue;
            }
            let meta = s(e, "title").map(|_| clean_meta(&raw_meta(e)));
            jobs.push(NewJob {
                url: Some(entry_url),
                source: Some(source),
                source_id: s(e, "id"),
                title: meta.as_ref().map(|m| m.0.clone()),
                artist: meta.as_ref().map(|m| m.1.clone()),
                album: is_album.then(|| name.clone()),
                thumbnail: best_thumb(e.get("thumbnails"), None),
                playlist_id: Some(playlist_id),
                position: Some(position),
                ..Default::default()
            });
        }
        let queued = enqueue(st, user_id, jobs)?;
        return Ok(json!({ "kind": "playlist", "name": name, "playlistId": playlist_id, "queued": queued, "existing": existing }));
    }

    let source = source_key(info["extractor_key"].as_str());
    let owned = s(&info, "id").and_then(|id| find_track(st, user_id, &source, &id));
    if let Some(owned) = owned {
        if let Some(pid) = playlist_id {
            add_to_playlist(st, pid, owned.id, None);
        }
        return Ok(json!({ "kind": "track", "name": owned.title, "playlistId": playlist_id, "queued": 0, "existing": 1, "trackId": owned.id }));
    }
    let (title, artist) = clean_meta(&raw_meta(&info));
    enqueue(
        st,
        user_id,
        vec![NewJob {
            url: Some(s(&info, "webpage_url").unwrap_or(url)),
            source: Some(source),
            source_id: s(&info, "id"),
            title: Some(title.clone()),
            artist: Some(artist),
            thumbnail: best_thumb(info.get("thumbnails"), info["thumbnail"].as_str()),
            duration_hint: info["duration"].as_f64(),
            playlist_id,
            ..Default::default()
        }],
    )?;
    Ok(json!({ "kind": "track", "name": title, "playlistId": playlist_id, "queued": 1, "existing": 0 }))
}

fn canceled(rx: &watch::Receiver<bool>) -> bool {
    *rx.borrow()
}

/// Waits, but wakes up immediately if the job is canceled.
async fn sleep_unless_canceled(ms: u64, rx: &mut watch::Receiver<bool>) -> Result<(), String> {
    tokio::select! {
        _ = tokio::time::sleep(Duration::from_millis(ms)) => Ok(()),
        _ = async { loop { if *rx.borrow() { break; } if rx.changed().await.is_err() { std::future::pending::<()>().await; } } } => Err("Canceled".into()),
    }
}

async fn download_with_retry(st: &AppState, job_id: i64, url: &str, cancel: &mut watch::Receiver<bool>) -> Result<i64, String> {
    let mut attempt = 1;
    loop {
        if canceled(cancel) {
            return Err("Canceled".into());
        }
        let job = get_job(st, job_id).ok_or("Job vanished")?;
        let user_id = job.user_id.ok_or("This download has no owner")?;
        let out_dir = user_library_dir(st, user_id);
        let mut last_write = std::time::Instant::now() - Duration::from_secs(10);
        let st2 = st.clone();
        let on_progress = move |pct: f64| {
            if last_write.elapsed() < Duration::from_millis(700) && pct < 100.0 {
                return;
            }
            last_write = std::time::Instant::now();
            update_job(&st2, job_id, vec![("progress", Sql::Real(pct.min(99.0)))]);
        };
        match download_audio(st, url, on_progress, Some(cancel.clone()), &out_dir).await {
            Ok(info) => {
                let job = get_job(st, job_id).ok_or("Job vanished")?;
                return add_downloaded_track(st, &info, &job).map(|t| t.id);
            }
            Err(err) => {
                // YouTube sometimes rejects a media URL (403) or rate-limits; a fresh attempt gets new URLs.
                if canceled(cancel) || attempt >= MAX_ATTEMPTS || !TRANSIENT.is_match(&err) {
                    return Err(err);
                }
                sleep_unless_canceled(3000 * attempt as u64, cancel).await?;
                attempt += 1;
            }
        }
    }
}

/// Finds a DRM-protected song on YT Music / YouTube by its title, artist and length, and downloads that.
async fn download_same_song_elsewhere(
    st: &AppState,
    job_id: i64,
    source: Option<&str>,
    source_id: Option<&str>,
    cancel: &mut watch::Receiver<bool>,
    original: String,
) -> Result<i64, String> {
    let job = get_job(st, job_id).ok_or("Job vanished")?;
    let (mut title, mut artist, mut duration) = (job.title.clone(), job.artist.clone(), job.duration_hint);
    // Playlist entries from SoundCloud often lack titles; ask SoundCloud for this track's details.
    if let (Some(src), Some(id)) = (source, source_id) {
        if source_key(Some(src)) == "soundcloud" {
            if let Some(sc) = soundcloud::get_track(st, id).await {
                let a = (sc.artist != sc.uploader).then(|| sc.artist.clone());
                let (t, ar) = clean_meta(&RawMeta { title: Some(sc.title.clone()), artist: a, uploader: Some(sc.uploader.clone()), ..Default::default() });
                title = Some(t.clone());
                artist = Some(ar.clone());
                duration = if sc.duration > 0.0 { Some(sc.duration) } else { duration };
                update_job(
                    st,
                    job_id,
                    vec![("title", Sql::Text(t)), ("artist", Sql::Text(ar)), ("thumbnail", text(job.thumbnail.as_deref().or(sc.artwork.as_deref())))],
                );
            }
        }
    }
    let Some(title) = title else { return Err(original) };
    if canceled(cancel) {
        return Err("Canceled".into());
    }
    let artist = artist.unwrap_or_default();
    let Some(m) = match_song(st, &title, &artist, duration, true).await else {
        return Err("This upload is DRM-protected and no copy was found on YouTube Music or YouTube".into());
    };
    // Keep the original's title/artist for the library entry (query marks it as metadata-first).
    let mut patch = vec![
        ("url", Sql::Text(m.url.clone())),
        ("source", Sql::Text(m.source.clone())),
        ("source_id", Sql::Text(m.id.clone())),
        ("query", Sql::Text(format!("{artist} - {title}"))),
    ];
    if job.thumbnail.is_none() {
        if let Some(t) = &m.thumbnail {
            patch.push(("thumbnail", Sql::Text(t.clone())));
        }
    }
    update_job(st, job_id, patch);
    if let Some(owned) = job.user_id.and_then(|u| find_track(st, u, &m.source, &m.id)) {
        return Ok(owned.id);
    }
    download_with_retry(st, job_id, &m.url, cancel).await
}

/// What `run_job` ended with, so the caller can record it.
async fn run_job_inner(st: &AppState, job: &JobRow, cancel: &mut watch::Receiver<bool>) -> Result<i64, String> {
    let mut url = job.url.clone();
    let mut source = job.source.clone();
    let mut source_id = job.source_id.clone();

    if url.is_none() {
        if let Some(query) = &job.query {
            let m = if job.source.as_deref() == Some("genius") {
                let words: Vec<String> = query.split_whitespace().map(str::to_string).collect();
                match_words(st, &words).await
            } else {
                match_song(st, job.title.as_deref().unwrap_or(query), job.artist.as_deref().unwrap_or(""), job.duration_hint, false).await
            };
            let m = m.ok_or("No close match on YouTube Music, YouTube or SoundCloud")?;
            url = Some(m.url.clone());
            source = Some(m.source.clone());
            source_id = Some(m.id.clone());
            let mut patch = vec![("url", Sql::Text(m.url.clone())), ("source", Sql::Text(m.source.clone())), ("source_id", Sql::Text(m.id.clone()))];
            if job.thumbnail.is_none() {
                if let Some(t) = &m.thumbnail {
                    patch.push(("thumbnail", Sql::Text(t.clone())));
                }
            }
            update_job(st, job.id, patch);
        }
    }
    let url = url.ok_or("Nothing to download")?;
    if canceled(cancel) {
        return Err("Canceled".into());
    }

    let user_id = job.user_id.ok_or("This download has no owner")?;
    let src_key = source.as_deref().zip(source_id.as_deref()).map(|(s, id)| (source_key(Some(s)), id.to_string()));
    let key = src_key.as_ref().map(|(s, id)| format!("{user_id}:{s}:{id}"));
    let owned = src_key.as_ref().and_then(|(s, id)| find_track(st, user_id, s, id));
    let in_flight = key.as_ref().and_then(|k| lock(&st.queue.in_flight).get(k).cloned());

    let track_id = if let Some(owned) = owned {
        owned.id
    } else if let Some(shared) = src_key.as_ref().filter(|_| in_flight.is_none()).and_then(|(s, id)| {
        // Another account already has this exact song: share its file instead of downloading it again.
        assert_has_room(st, user_id).ok()?;
        let fresh = get_job(st, job.id)?;
        reuse_from_other_account(st, &fresh, s, id)
    }) {
        shared.id
    } else if let Some(mut rx) = in_flight {
        // Same song is already downloading for another job (e.g. it's in two playlists): wait for that one.
        let done = rx.wait_for(|v| v.is_some()).await.map_err(|_| "Canceled".to_string())?;
        done.clone().unwrap_or(Err("Canceled".into()))?
    } else {
        // Stop when the account is full (songs already in the library above still get linked).
        assert_has_room(st, user_id).map_err(|e| e.message)?;
        let (tx, rx) = watch::channel(None);
        if let Some(k) = &key {
            lock(&st.queue.in_flight).insert(k.clone(), rx);
        }
        let result = match download_with_retry(st, job.id, &url, cancel).await {
            Ok(id) => Ok(id),
            // Some SoundCloud (and other) uploads are DRM-only. Don't touch the encryption — get the same song elsewhere.
            Err(err) if err.to_lowercase().contains("drm protected") => {
                download_same_song_elsewhere(st, job.id, source.as_deref(), source_id.as_deref(), cancel, err).await
            }
            Err(err) => Err(err),
        };
        if let Some(k) = &key {
            lock(&st.queue.in_flight).remove(k);
        }
        let _ = tx.send(Some(result.clone()));
        result?
    };
    if canceled(cancel) {
        return Err("Canceled".into());
    }
    // Re-read: the playlist may have been deleted while this song was downloading.
    if let Some(pid) = get_job(st, job.id).and_then(|j| j.playlist_id) {
        let exists = st.db.lock().query_row("SELECT 1 FROM playlists WHERE id = ?", [pid], |_| Ok(())).optional().ok().flatten().is_some();
        if exists {
            add_to_playlist(st, pid, track_id, job.position);
        }
    }
    Ok(track_id)
}

async fn run_job(st: AppState, job: JobRow) {
    let (tx, mut rx) = watch::channel(false);
    lock(&st.queue.running).insert(job.id, (job.user_id.unwrap_or(0), tx));
    update_job(&st, job.id, vec![("status", Sql::Text("running".into())), ("progress", Sql::Real(0.0)), ("error", Sql::Null)]);
    match run_job_inner(&st, &job, &mut rx).await {
        Ok(track_id) => update_job(
            &st,
            job.id,
            vec![("status", Sql::Text("done".into())), ("progress", Sql::Real(100.0)), ("track_id", Sql::Integer(track_id))],
        ),
        Err(err) => {
            let was_canceled = canceled(&rx);
            update_job(
                &st,
                job.id,
                vec![("status", Sql::Text(if was_canceled { "canceled" } else { "error" }.into())), ("error", if was_canceled { Sql::Null } else { Sql::Text(err) })],
            );
        }
    }
    lock(&st.queue.running).remove(&job.id);
    pump(&st);
}

/// Starts queued downloads up to the concurrency limit. Accounts take turns: the next job comes from the account with
/// the fewest downloads running, so one big import can't block everyone else.
pub fn pump(st: &AppState) {
    loop {
        // Decide and claim under one lock, so two pumps can't start the same job.
        let next = {
            let mut running = lock(&st.queue.running);
            if running.len() >= st.cfg.concurrency {
                return;
            }
            let conn = st.db.lock();
            let Ok(mut stmt) = conn.prepare("SELECT user_id, MIN(id) FROM jobs WHERE status = 'queued' AND user_id IS NOT NULL GROUP BY user_id") else { return };
            let mut candidates: Vec<(i64, i64)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default();
            if candidates.is_empty() {
                return;
            }
            let busy = |uid: i64| running.values().filter(|(owner, _)| *owner == uid).count();
            candidates.sort_by_key(|&(uid, id)| (busy(uid), id));
            let id = candidates[0].1;
            let job = conn.query_row("SELECT * FROM jobs WHERE id = ?", [id], JobRow::from_row).optional().ok().flatten();
            let Some(job) = job else { return };
            // Mark it so the next loop iteration picks a different job; run_job registers it as running right after.
            let _ = conn.execute("UPDATE jobs SET status = 'running' WHERE id = ?", [id]);
            // Reserve the slot now (run_job replaces this entry with its real cancel switch), so the limit holds before the task starts.
            running.insert(job.id, (job.user_id.unwrap_or(0), watch::channel(false).0));
            job
        };
        tokio::spawn(run_job(st.clone(), next));
    }
}

impl Queue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(&self, st: &AppState) {
        // Older jobs were given their playlist's cover; drop it so each song shows its own artwork.
        let _ = st.db.lock().execute(
            "UPDATE jobs SET thumbnail = NULL WHERE query IS NOT NULL AND playlist_id IS NOT NULL
             AND thumbnail IS NOT NULL AND thumbnail = (SELECT cover_url FROM playlists WHERE id = jobs.playlist_id)",
            [],
        );
        pump(st);
    }

    /// Cancels a job (only the account's own jobs when `user_id` is given).
    pub fn cancel_job(&self, st: &AppState, id: i64, user_id: Option<i64>) {
        let Some(job) = get_job(st, id) else { return };
        if user_id.is_some() && job.user_id != user_id {
            return;
        }
        if let Some((_, tx)) = lock(&self.running).get(&id) {
            let _ = tx.send(true);
        } else if job.status == "queued" {
            update_job(st, id, vec![("status", Sql::Text("canceled".into()))]);
        }
    }

    pub fn retry_job(&self, st: &AppState, id: i64, user_id: i64) {
        let Some(job) = get_job(st, id) else { return };
        if job.user_id != Some(user_id) || job.status == "running" || job.status == "queued" {
            return;
        }
        update_job(st, id, vec![("status", Sql::Text("queued".into())), ("progress", Sql::Real(0.0)), ("error", Sql::Null)]);
        pump(st);
    }

    pub fn retry_failed(&self, st: &AppState, user_id: i64) {
        let _ = st.db.lock().execute("UPDATE jobs SET status = 'queued', progress = 0, error = NULL WHERE user_id = ? AND status IN ('error','canceled')", [user_id]);
        st.emit(Some(user_id), json!({ "type": "jobs-cleared" }));
        pump(st);
    }

    /// Stops everything queued or running for a playlist (used when the playlist is deleted).
    pub fn cancel_playlist_jobs(&self, st: &AppState, playlist_id: i64) {
        let ids: Vec<i64> = {
            let conn = st.db.lock();
            let Ok(mut stmt) = conn.prepare("SELECT id FROM jobs WHERE playlist_id = ? AND status IN ('queued','running')") else { return };
            let ids = stmt.query_map([playlist_id], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default();
            ids
        };
        for id in ids {
            self.cancel_job(st, id, None);
        }
    }

    /// Cancels all of an account's queued and running downloads.
    pub fn cancel_all(&self, st: &AppState, user_id: i64) {
        let _ = st.db.lock().execute("UPDATE jobs SET status = 'canceled' WHERE user_id = ? AND status = 'queued'", [user_id]);
        for (owner, tx) in lock(&self.running).values() {
            if *owner == user_id {
                let _ = tx.send(true);
            }
        }
        st.emit(Some(user_id), json!({ "type": "jobs-cleared" }));
    }

    pub fn clear_finished(&self, st: &AppState, user_id: i64) {
        let _ = st.db.lock().execute("DELETE FROM jobs WHERE user_id = ? AND status IN ('done','canceled','error')", [user_id]);
        st.emit(Some(user_id), json!({ "type": "jobs-cleared" }));
    }
}

pub fn list_jobs(st: &AppState, user_id: i64, limit: i64) -> Vec<Value> {
    // A finished download whose song was deleted keeps its row (so a playlist sync doesn't fetch the song again) but isn't listed.
    let conn = st.db.lock();
    let Ok(mut stmt) = conn.prepare(
        "SELECT * FROM jobs WHERE user_id = ? AND NOT (status = 'done' AND track_id IS NULL)
         ORDER BY CASE status WHEN 'running' THEN 0 WHEN 'queued' THEN 1 WHEN 'error' THEN 2 ELSE 3 END, id DESC LIMIT ?",
    ) else {
        return vec![];
    };
    let rows: Vec<JobRow> = stmt.query_map(params![user_id, limit], JobRow::from_row).map(|r| r.flatten().collect()).unwrap_or_default();
    rows.iter().map(|j| j.json(&conn)).collect()
}

pub fn job_stats(st: &AppState, user_id: i64) -> Vec<Value> {
    let conn = st.db.lock();
    let Ok(mut stmt) = conn.prepare("SELECT status, COUNT(*) FROM jobs WHERE user_id = ? GROUP BY status") else { return vec![] };
    stmt.query_map([user_id], |r| Ok(json!({ "status": r.get::<_, String>(0)?, "n": r.get::<_, i64>(1)? })))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_video_links() {
        assert!(is_single_video_url("https://www.youtube.com/watch?v=abc&list=RDabc"));
        assert!(is_single_video_url("https://music.youtube.com/watch?v=abc"));
        assert!(is_single_video_url("https://youtu.be/abc"));
        assert!(is_single_video_url("https://youtube.com/shorts/abc"));
        assert!(!is_single_video_url("https://www.youtube.com/playlist?list=PL1"));
        assert!(!is_single_video_url("https://soundcloud.com/a/b"));
    }

    #[test]
    fn transient_errors_are_retried() {
        assert!(TRANSIENT.is_match("HTTP Error 403: Forbidden"));
        assert!(TRANSIENT.is_match("The read operation timed out"));
        assert!(!TRANSIENT.is_match("Video unavailable"));
    }
}
