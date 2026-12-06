use crate::{
    db::{now_ms, JobRow, TrackRow},
    error::Res,
    services::metadata::{clean_meta, RawMeta},
    state::AppState,
};
use regex::Regex;
use rusqlite::{params, OptionalExtension};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
    time::{Duration, SystemTime},
};

/// Folder (inside the library) that holds every account's own downloads.
pub const ACCOUNTS_DIR: &str = "_accounts";

static PARTIAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\.(part|ytdl|temp)$|\.part-Frag\d+$").unwrap());

pub fn source_key(extractor: Option<&str>) -> String {
    let key = extractor.unwrap_or("web").to_lowercase();
    if key.starts_with("youtube") {
        "youtube".into()
    } else if key.starts_with("soundcloud") {
        "soundcloud".into()
    } else if key.starts_with("bandcamp") {
        "bandcamp".into()
    } else {
        key
    }
}

/// Each account downloads into its own folder (library/_accounts/<id>/…), so two accounts never share or delete each
/// other's files. Songs downloaded before accounts existed stay where they are, at the library root.
pub fn user_library_dir(st: &AppState, user_id: i64) -> PathBuf {
    let dir = st.cfg.library_dir.join(ACCOUNTS_DIR).join(user_id.to_string());
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn find_track(st: &AppState, user_id: i64, source: &str, source_id: &str) -> Option<TrackRow> {
    st.db
        .lock()
        .query_row(
            "SELECT * FROM tracks WHERE user_id = ? AND source = ? AND source_id = ?",
            params![user_id, source, source_id],
            TrackRow::from_row,
        )
        .optional()
        .ok()
        .flatten()
}

pub fn get_track(st: &AppState, id: i64) -> Option<TrackRow> {
    st.db.lock().query_row("SELECT * FROM tracks WHERE id = ?", [id], TrackRow::from_row).optional().ok().flatten()
}

/// A track only if it belongs to this account.
pub fn get_own_track(st: &AppState, user_id: i64, id: i64) -> Option<TrackRow> {
    st.db
        .lock()
        .query_row("SELECT * FROM tracks WHERE id = ? AND user_id = ?", params![id, user_id], TrackRow::from_row)
        .optional()
        .ok()
        .flatten()
}

/// What yt-dlp reported about a finished download.
#[derive(Clone, Debug, Default)]
pub struct DownloadedInfo {
    pub id: String,
    pub extractor_key: Option<String>,
    pub webpage_url: Option<String>,
    pub duration: Option<f64>,
    pub album: Option<String>,
    pub filepath: Option<String>,
    pub meta: RawMeta,
}

pub fn file_size(p: &Path) -> i64 {
    fs::metadata(p).map(|m| m.len() as i64).unwrap_or(0)
}

fn with_jpg_ext(p: &Path) -> PathBuf {
    p.with_extension("jpg")
}

fn rel_to_library(st: &AppState, p: &Path) -> String {
    p.strip_prefix(&st.cfg.library_dir).unwrap_or(p).to_string_lossy().into_owned()
}

/// Records a freshly downloaded file in the job owner's library. Metadata from the job (e.g. Spotify) wins over the upload's.
pub fn add_downloaded_track(st: &AppState, info: &DownloadedInfo, job: &JobRow) -> Result<TrackRow, String> {
    let user_id = job.user_id.ok_or("This download has no owner")?;
    let source = source_key(info.extractor_key.as_deref());
    if let Some(existing) = find_track(st, user_id, &source, &info.id) {
        return Ok(existing);
    }
    let file_path = info.filepath.as_deref().map(PathBuf::from).filter(|p| p.exists()).ok_or("Downloaded file is missing")?;
    let file_path = fs::canonicalize(&file_path).unwrap_or(file_path);
    let rel = rel_to_library(st, &file_path);
    let cover_abs = with_jpg_ext(&file_path);
    let cover_rel = cover_abs.exists().then(|| rel_to_library(st, &cover_abs));
    let size = file_size(&file_path) + if cover_rel.is_some() { file_size(&cover_abs) } else { 0 };

    let (clean_title, clean_artist) = clean_meta(&info.meta);
    // Spotify and other metadata-first imports carry their own title and artist.
    let from_job = job.query.is_some() && job.title.is_some();
    let title = if from_job { job.title.clone().unwrap() } else { clean_title };
    let artist = if from_job { job.artist.clone().filter(|a| !a.is_empty()).unwrap_or(clean_artist) } else { clean_artist };
    let album = (if from_job { job.album.clone() } else { None }).or_else(|| info.album.clone());

    let id = {
        let conn = st.db.lock();
        conn.execute(
            "INSERT INTO tracks (user_id, source, source_id, source_url, title, artist, album, duration, file_path, cover_path, size, added_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                user_id,
                source,
                info.id,
                info.webpage_url.clone().or_else(|| job.url.clone()).unwrap_or_default(),
                title,
                artist,
                album,
                info.duration,
                rel,
                cover_rel,
                size,
                now_ms()
            ],
        )
        .map_err(|e| e.to_string())?;
        conn.last_insert_rowid()
    };
    st.emit(Some(user_id), json!({ "type": "library" }));
    get_track(st, id).ok_or_else(|| "Track vanished".to_string())
}

/// If another account already downloaded this exact song, gives this account its own entry that shares the same file on
/// disk (a hard link): no download, no extra disk space, no CPU. Deleting one account's copy never touches the other's,
/// and the song still counts against each account's own storage limit.
pub fn reuse_from_other_account(st: &AppState, job: &JobRow, source: &str, source_id: &str) -> Option<TrackRow> {
    let user_id = job.user_id?;
    let donor: TrackRow = st
        .db
        .lock()
        .query_row(
            "SELECT * FROM tracks WHERE source = ? AND source_id = ? AND user_id != ? ORDER BY id LIMIT 1",
            params![source, source_id, user_id],
            TrackRow::from_row,
        )
        .optional()
        .ok()
        .flatten()?;
    let from = st.cfg.library_dir.join(&donor.file_path);
    if !from.exists() {
        return None;
    }
    // Same artist folder and file name, inside this account's own folder.
    let rel = from.strip_prefix(&st.cfg.library_dir).unwrap_or(&from).to_path_buf();
    let mut parts: Vec<_> = rel.components().collect();
    if parts.first().map(|c| c.as_os_str() == ACCOUNTS_DIR).unwrap_or(false) && parts.len() > 2 {
        parts.drain(0..2);
    }
    let mut to = user_library_dir(st, user_id);
    for c in parts {
        to.push(c.as_os_str());
    }
    let from_cover = with_jpg_ext(&from);
    let to_cover = with_jpg_ext(&to);
    let linked = (|| -> std::io::Result<()> {
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir)?;
        }
        if !to.exists() {
            fs::hard_link(&from, &to)?;
        }
        if from_cover.exists() && !to_cover.exists() {
            fs::hard_link(&from_cover, &to_cover)?;
        }
        Ok(())
    })();
    if linked.is_err() {
        return None; // e.g. different disks: just download it normally
    }

    let from_job = job.query.is_some() && job.title.is_some();
    let cover_rel = to_cover.exists().then(|| rel_to_library(st, &to_cover));
    let size = file_size(&to) + if cover_rel.is_some() { file_size(&to_cover) } else { 0 };
    let id = {
        let conn = st.db.lock();
        conn.execute(
            "INSERT INTO tracks (user_id, source, source_id, source_url, title, artist, album, duration, file_path, cover_path, size, added_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                user_id,
                source,
                source_id,
                donor.source_url,
                if from_job { job.title.clone().unwrap() } else { donor.title.clone() },
                if from_job { job.artist.clone().filter(|a| !a.is_empty()).unwrap_or(donor.artist.clone()) } else { donor.artist.clone() },
                (if from_job { job.album.clone() } else { None }).or(donor.album.clone()),
                donor.duration,
                rel_to_library(st, &to),
                cover_rel,
                size,
                now_ms()
            ],
        )
        .ok()?;
        conn.last_insert_rowid()
    };
    st.emit(Some(user_id), json!({ "type": "library" }));
    get_track(st, id)
}

fn playlist_owner(st: &AppState, playlist_id: i64) -> Option<i64> {
    st.db.lock().query_row("SELECT user_id FROM playlists WHERE id = ?", [playlist_id], |r| r.get(0)).optional().ok().flatten().flatten()
}

pub fn add_to_playlist(st: &AppState, playlist_id: i64, track_id: i64, position: Option<f64>) {
    {
        let conn = st.db.lock();
        let pos = position.unwrap_or_else(|| {
            conn.query_row("SELECT MAX(position) FROM playlist_tracks WHERE playlist_id = ?", [playlist_id], |r| r.get::<_, Option<f64>>(0))
                .ok()
                .flatten()
                .unwrap_or(0.0)
                + 1.0
        });
        let _ = conn.execute(
            "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position) VALUES (?, ?, ?)",
            params![playlist_id, track_id, pos],
        );
        let _ = conn.execute("UPDATE playlists SET updated_at = ? WHERE id = ?", params![now_ms(), playlist_id]);
    }
    st.emit(playlist_owner(st, playlist_id), json!({ "type": "playlists" }));
}

/// Absolute paths of a track's files that are safe to delete (inside the library or data folder).
fn track_files(st: &AppState, t: &TrackRow) -> Vec<PathBuf> {
    [Some(&t.file_path), t.cover_path.as_ref()]
        .into_iter()
        .flatten()
        .map(|rel| normalize(&st.cfg.library_dir.join(rel))) // custom covers are stored relative to the library too
        .filter(|p| p.starts_with(&st.cfg.library_dir) || p.starts_with(&st.cfg.data_dir))
        .collect()
}

/// Collapses `..` and `.` without touching the disk (like Node's path.resolve), so a stored path can't climb out of the library.
pub fn normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Bytes a track takes on disk (audio + cover).
pub fn track_size(st: &AppState, t: &TrackRow) -> i64 {
    track_files(st, t).iter().map(|p| file_size(p)).sum()
}

/// Fills in sizes for songs recorded before sizes were stored (needed for storage limits).
pub fn backfill_sizes(st: &AppState) {
    let rows: Vec<TrackRow> = {
        let conn = st.db.lock();
        let Ok(mut stmt) = conn.prepare("SELECT * FROM tracks WHERE size = 0") else { return };
        let rows = stmt.query_map([], TrackRow::from_row).map(|r| r.filter_map(Result::ok).collect()).unwrap_or_default();
        rows
    };
    for t in rows {
        let size = track_size(st, &t);
        let _ = st.db.lock().execute("UPDATE tracks SET size = ? WHERE id = ?", params![size, t.id]);
    }
}

/// Deletes tracks (files + database rows) and returns how many were removed and how much space was freed.
/// With a user id, only that account's tracks are touched.
pub fn delete_tracks(st: &AppState, ids: &[i64], user_id: Option<i64>) -> (i64, i64) {
    let (mut deleted, mut freed) = (0i64, 0i64);
    let mut dirs: HashSet<PathBuf> = HashSet::new();
    let mut owners: HashSet<Option<i64>> = HashSet::new();
    for &id in ids {
        let t = match user_id {
            None => get_track(st, id),
            Some(u) => get_own_track(st, u, id),
        };
        let Some(t) = t else { continue };
        for p in track_files(st, &t) {
            freed += file_size(&p);
            let _ = fs::remove_file(&p);
        }
        if let Some(parent) = normalize(&st.cfg.library_dir.join(&t.file_path)).parent() {
            dirs.insert(parent.to_path_buf());
        }
        owners.insert(t.user_id);
        let _ = st.db.lock().execute("DELETE FROM tracks WHERE id = ?", [id]);
        deleted += 1;
    }
    // Remove artist folders that are now empty.
    for dir in dirs {
        if dir != st.cfg.library_dir && fs::read_dir(&dir).map(|mut d| d.next().is_none()).unwrap_or(false) {
            let _ = fs::remove_dir(&dir);
        }
    }
    for owner in owners {
        st.emit(owner, json!({ "type": "library" }));
        st.emit(owner, json!({ "type": "playlists" }));
    }
    (deleted, freed)
}

fn walk_partials(dir: &Path, root_accounts_skip: Option<&Path>, only_older_than: Option<SystemTime>, freed: &mut i64) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            // Other accounts' folders are off limits when cleaning one account's leftovers.
            if root_accounts_skip.map(|root| dir == root && e.file_name() == ACCOUNTS_DIR).unwrap_or(false) {
                continue;
            }
            walk_partials(&p, root_accounts_skip, only_older_than, freed);
            if only_older_than.is_none() && fs::read_dir(&p).map(|mut d| d.next().is_none()).unwrap_or(false) {
                let _ = fs::remove_dir(&p);
            }
        } else if PARTIAL.is_match(&e.file_name().to_string_lossy()) {
            if let Some(cutoff) = only_older_than {
                if fs::metadata(&p).and_then(|m| m.modified()).map(|m| m >= cutoff).unwrap_or(true) {
                    continue;
                }
            }
            *freed += file_size(&p);
            let _ = fs::remove_file(&p);
        }
    }
}

/// Removes leftovers of interrupted downloads (partial files) and empty folders from an account's files.
pub fn clean_library_leftovers(st: &AppState, user_id: i64) -> i64 {
    let mut freed = 0;
    // Accounts created after the switch to accounts only own their folder; the original owner also owns the root.
    let owns_root = st
        .db
        .lock()
        .query_row("SELECT 1 FROM tracks WHERE user_id = ? AND file_path NOT LIKE ? LIMIT 1", params![user_id, format!("{ACCOUNTS_DIR}%")], |_| Ok(()))
        .optional()
        .ok()
        .flatten()
        .is_some();
    let root = st.cfg.library_dir.clone();
    if owns_root {
        walk_partials(&root, Some(&root), None, &mut freed);
    }
    walk_partials(&user_library_dir(st, user_id), None, None, &mut freed);
    freed
}

/// Deletes partial downloads left behind by crashes or cancels, once they're clearly abandoned (over an hour old).
pub fn sweep_partials(st: &AppState) -> i64 {
    let mut freed = 0;
    let cutoff = SystemTime::now() - Duration::from_secs(3600);
    walk_partials(&st.cfg.library_dir, None, Some(cutoff), &mut freed);
    freed
}

pub struct NewPlaylist<'a> {
    pub description: Option<&'a str>,
    pub cover_url: Option<&'a str>,
    pub source_url: Option<&'a str>,
}

pub fn create_playlist(st: &AppState, user_id: i64, name: &str, opts: NewPlaylist) -> Res<i64> {
    let now = now_ms();
    let id = {
        let conn = st.db.lock();
        conn.execute(
            "INSERT INTO playlists (user_id, name, description, cover_url, source_url, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![user_id, name, opts.description, opts.cover_url, opts.source_url, now, now],
        )?;
        conn.last_insert_rowid()
    };
    st.emit(Some(user_id), json!({ "type": "playlists" }));
    Ok(id)
}
