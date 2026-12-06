use crate::config::Config;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard};

/// One SQLite connection behind a mutex. Queries are short, so everyone just waits their turn.
pub struct Db(Mutex<Connection>);

impl Db {
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub fn open(cfg: &Config) -> rusqlite::Result<Db> {
    // The app used to be called Vide: carry an existing vide.db (and its WAL files) over to tuno.db once.
    let db_path = cfg.data_dir.join("tuno.db");
    let legacy = cfg.data_dir.join("vide.db");
    if !db_path.exists() && legacy.exists() {
        for suffix in ["", "-wal", "-shm"] {
            let from = cfg.data_dir.join(format!("vide.db{suffix}"));
            if from.exists() {
                let _ = std::fs::rename(&from, cfg.data_dir.join(format!("tuno.db{suffix}")));
            }
        }
    }
    let conn = Connection::open(&db_path)?;
    // Same settings as the Node server, so the same database file works with either.
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "cache_size", -16000)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    migrate(&conn)?;
    Ok(Db(Mutex::new(conn)))
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS users (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  name          TEXT NOT NULL,
  password_hash TEXT NOT NULL,
  quota_bytes   INTEGER NOT NULL,
  is_admin      INTEGER NOT NULL DEFAULT 0,
  created_at    INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
  token_hash TEXT PRIMARY KEY,
  user_id    INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL,
  last_seen  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS user_settings (
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  key     TEXT NOT NULL,
  value   TEXT NOT NULL,
  PRIMARY KEY (user_id, key)
);
CREATE TABLE IF NOT EXISTS tracks (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id       INTEGER REFERENCES users(id) ON DELETE CASCADE,
  source        TEXT NOT NULL,
  source_id     TEXT NOT NULL,
  source_url    TEXT NOT NULL,
  title         TEXT NOT NULL,
  artist        TEXT NOT NULL DEFAULT 'Unknown artist',
  album         TEXT,
  duration      REAL,
  file_path     TEXT NOT NULL,
  cover_path    TEXT,
  size          INTEGER NOT NULL DEFAULT 0,
  liked         INTEGER NOT NULL DEFAULT 0,
  play_count    INTEGER NOT NULL DEFAULT 0,
  last_played_at INTEGER,
  added_at      INTEGER NOT NULL,
  UNIQUE(user_id, source, source_id)
);
CREATE TABLE IF NOT EXISTS playlists (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id     INTEGER REFERENCES users(id) ON DELETE CASCADE,
  name        TEXT NOT NULL,
  description TEXT,
  cover_url   TEXT,
  source_url  TEXT,
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS playlist_tracks (
  playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
  track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  position    REAL NOT NULL,
  PRIMARY KEY (playlist_id, track_id)
);
CREATE TABLE IF NOT EXISTS jobs (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id     INTEGER REFERENCES users(id) ON DELETE CASCADE,
  status      TEXT NOT NULL DEFAULT 'queued',
  url         TEXT,
  query       TEXT,
  source      TEXT,
  source_id   TEXT,
  title       TEXT,
  artist      TEXT,
  album       TEXT,
  thumbnail   TEXT,
  duration_hint REAL,
  playlist_id INTEGER REFERENCES playlists(id) ON DELETE SET NULL,
  position    REAL,
  track_id    INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
  progress    REAL NOT NULL DEFAULT 0,
  error       TEXT,
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
"#;

const INDEXES: &str = r#"
CREATE INDEX IF NOT EXISTS tracks_user ON tracks(user_id, added_at);
CREATE INDEX IF NOT EXISTS tracks_artist ON tracks(artist);
CREATE INDEX IF NOT EXISTS tracks_album ON tracks(album);
CREATE INDEX IF NOT EXISTS tracks_liked ON tracks(liked) WHERE liked = 1;
CREATE INDEX IF NOT EXISTS playlists_user ON playlists(user_id);
CREATE INDEX IF NOT EXISTS jobs_user ON jobs(user_id, status);
CREATE INDEX IF NOT EXISTS jobs_status ON jobs(status);
CREATE INDEX IF NOT EXISTS jobs_playlist ON jobs(playlist_id, status);
CREATE INDEX IF NOT EXISTS playlist_tracks_track ON playlist_tracks(track_id);
CREATE INDEX IF NOT EXISTS playlist_tracks_order ON playlist_tracks(playlist_id, position);
CREATE INDEX IF NOT EXISTS sessions_user ON sessions(user_id);
"#;

fn columns(conn: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names = stmt.query_map([], |r| r.get::<_, String>(1))?.collect::<Result<Vec<_>, _>>()?;
    Ok(names)
}

fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)?;

    // Databases from before accounts existed: songs become per-account, so the UNIQUE rule changes.
    // SQLite can't alter a UNIQUE constraint, so rebuild the table (same ids, so playlists stay intact).
    if !columns(conn, "tracks")?.iter().any(|c| c == "user_id") {
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        conn.execute_batch(
            r#"BEGIN;
            CREATE TABLE tracks_new (
              id INTEGER PRIMARY KEY AUTOINCREMENT,
              user_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
              source TEXT NOT NULL, source_id TEXT NOT NULL, source_url TEXT NOT NULL,
              title TEXT NOT NULL, artist TEXT NOT NULL DEFAULT 'Unknown artist', album TEXT, duration REAL,
              file_path TEXT NOT NULL, cover_path TEXT, size INTEGER NOT NULL DEFAULT 0,
              liked INTEGER NOT NULL DEFAULT 0, play_count INTEGER NOT NULL DEFAULT 0, last_played_at INTEGER,
              added_at INTEGER NOT NULL,
              UNIQUE(user_id, source, source_id)
            );
            INSERT INTO tracks_new (id, source, source_id, source_url, title, artist, album, duration, file_path, cover_path,
                                    liked, play_count, last_played_at, added_at)
              SELECT id, source, source_id, source_url, title, artist, album, duration, file_path, cover_path,
                     liked, play_count, last_played_at, added_at FROM tracks;
            DROP TABLE tracks;
            ALTER TABLE tracks_new RENAME TO tracks;
            COMMIT;"#,
        )?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
    }
    for table in ["playlists", "jobs"] {
        if !columns(conn, table)?.iter().any(|c| c == "user_id") {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN user_id INTEGER REFERENCES users(id) ON DELETE CASCADE"))?;
        }
    }
    conn.execute_batch(INDEXES)?;
    // Jobs that were mid-download when the server stopped go back in the queue.
    conn.execute("UPDATE jobs SET status = 'queued', progress = 0 WHERE status = 'running'", [])?;
    Ok(())
}

// ---- Rows ----

#[derive(Clone, Debug)]
pub struct UserRow {
    pub id: i64,
    pub name: String,
    pub password_hash: String,
    pub quota_bytes: i64,
    pub is_admin: bool,
    pub created_at: i64,
}

impl UserRow {
    pub fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(UserRow {
            id: r.get("id")?,
            name: r.get("name")?,
            password_hash: r.get("password_hash")?,
            quota_bytes: r.get("quota_bytes")?,
            is_admin: r.get::<_, i64>("is_admin")? != 0,
            created_at: r.get("created_at")?,
        })
    }
}

#[derive(Clone, Debug)]
pub struct TrackRow {
    pub id: i64,
    pub user_id: Option<i64>,
    pub size: i64,
    pub source: String,
    pub source_id: String,
    pub source_url: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration: Option<f64>,
    pub file_path: String,
    pub cover_path: Option<String>,
    pub liked: bool,
    pub play_count: i64,
    pub last_played_at: Option<i64>,
    pub added_at: i64,
}

impl TrackRow {
    pub fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(TrackRow {
            id: r.get("id")?,
            user_id: r.get("user_id")?,
            size: r.get("size")?,
            source: r.get("source")?,
            source_id: r.get("source_id")?,
            source_url: r.get("source_url")?,
            title: r.get("title")?,
            artist: r.get("artist")?,
            album: r.get("album")?,
            duration: r.get("duration")?,
            file_path: r.get("file_path")?,
            cover_path: r.get("cover_path")?,
            liked: r.get::<_, i64>("liked")? != 0,
            play_count: r.get("play_count")?,
            last_played_at: r.get("last_played_at")?,
            added_at: r.get("added_at")?,
        })
    }

    /// Public shape of a track sent to the apps.
    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "source": self.source,
            "sourceId": self.source_id,
            "sourceUrl": self.source_url,
            "title": self.title,
            "artist": self.artist,
            "album": self.album,
            "duration": self.duration,
            "cover": self.cover_path.as_ref().map(|_| format!("/api/cover/{}?v={}", self.id, self.added_at)),
            "liked": self.liked,
            "playCount": self.play_count,
            "lastPlayedAt": self.last_played_at,
            "addedAt": self.added_at,
        })
    }
}

#[derive(Clone, Debug)]
pub struct PlaylistRow {
    pub id: i64,
    pub user_id: Option<i64>,
    pub name: String,
    pub description: Option<String>,
    pub cover_url: Option<String>,
    pub source_url: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl PlaylistRow {
    pub fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(PlaylistRow {
            id: r.get("id")?,
            user_id: r.get("user_id")?,
            name: r.get("name")?,
            description: r.get("description")?,
            cover_url: r.get("cover_url")?,
            source_url: r.get("source_url")?,
            created_at: r.get("created_at")?,
            updated_at: r.get("updated_at")?,
        })
    }
}

#[derive(Clone, Debug)]
pub struct JobRow {
    pub id: i64,
    pub user_id: Option<i64>,
    pub status: String,
    pub url: Option<String>,
    pub query: Option<String>,
    pub source: Option<String>,
    pub source_id: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub thumbnail: Option<String>,
    pub duration_hint: Option<f64>,
    pub playlist_id: Option<i64>,
    pub position: Option<f64>,
    pub track_id: Option<i64>,
    pub progress: f64,
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl JobRow {
    pub fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(JobRow {
            id: r.get("id")?,
            user_id: r.get("user_id")?,
            status: r.get("status")?,
            url: r.get("url")?,
            query: r.get("query")?,
            source: r.get("source")?,
            source_id: r.get("source_id")?,
            title: r.get("title")?,
            artist: r.get("artist")?,
            album: r.get("album")?,
            thumbnail: r.get("thumbnail")?,
            duration_hint: r.get("duration_hint")?,
            playlist_id: r.get("playlist_id")?,
            position: r.get("position")?,
            track_id: r.get("track_id")?,
            progress: r.get("progress")?,
            error: r.get("error")?,
            created_at: r.get("created_at")?,
            updated_at: r.get("updated_at")?,
        })
    }

    /// Jobs show the song's own artwork: the saved track's cover once it exists, otherwise the thumbnail found for that song.
    pub fn json(&self, conn: &Connection) -> Value {
        let mut thumbnail = self.thumbnail.clone();
        if let Some(track_id) = self.track_id {
            let cover: Option<(Option<String>, i64)> = conn
                .query_row("SELECT cover_path, added_at FROM tracks WHERE id = ?", [track_id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
                .ok()
                .flatten();
            if let Some((Some(_), added)) = cover {
                thumbnail = Some(format!("/api/cover/{track_id}?v={added}"));
            }
        }
        json!({
            "id": self.id,
            "status": self.status,
            "url": self.url,
            "query": self.query,
            "source": self.source,
            "title": self.title,
            "artist": self.artist,
            "thumbnail": thumbnail,
            "playlistId": self.playlist_id,
            "trackId": self.track_id,
            "progress": self.progress,
            "error": self.error,
            "createdAt": self.created_at,
            "updatedAt": self.updated_at,
        })
    }
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ---- Settings (JSON values, like the Node server stored them) ----

pub fn get_setting(conn: &Connection, key: &str) -> Option<Value> {
    let raw: Option<String> = conn.query_row("SELECT value FROM settings WHERE key = ?", [key], |r| r.get(0)).optional().ok().flatten();
    raw.and_then(|s| serde_json::from_str(&s).ok())
}

pub fn set_setting(conn: &Connection, key: &str, value: &Value) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value.to_string()],
    )?;
    Ok(())
}

pub fn get_user_setting(conn: &Connection, user_id: i64, key: &str) -> Option<Value> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM user_settings WHERE user_id = ? AND key = ?", params![user_id, key], |r| r.get(0))
        .optional()
        .ok()
        .flatten();
    raw.and_then(|s| serde_json::from_str(&s).ok())
}

pub fn set_user_setting(conn: &Connection, user_id: i64, key: &str, value: &Value) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO user_settings (user_id, key, value) VALUES (?, ?, ?) ON CONFLICT(user_id, key) DO UPDATE SET value = excluded.value",
        params![user_id, key, value.to_string()],
    )?;
    Ok(())
}

/// Gives everything created before accounts existed (songs, playlists, downloads, the theme) to one user.
pub fn claim_unowned_data(conn: &Connection, user_id: i64) -> rusqlite::Result<()> {
    for table in ["tracks", "playlists", "jobs"] {
        conn.execute(&format!("UPDATE {table} SET user_id = ? WHERE user_id IS NULL"), [user_id])?;
    }
    let theme: Option<String> = conn.query_row("SELECT value FROM settings WHERE key = 'theme'", [], |r| r.get(0)).optional()?;
    if let Some(theme) = theme {
        conn.execute("INSERT OR IGNORE INTO user_settings (user_id, key, value) VALUES (?, 'theme', ?)", params![user_id, theme])?;
    }
    Ok(())
}
