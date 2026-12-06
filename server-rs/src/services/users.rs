use crate::{
    auth::{find_user_by_password, hash_password, used_bytes, User},
    db::{claim_unowned_data, now_ms, UserRow},
    error::{AppError, Res},
    services::library::{delete_tracks, user_library_dir},
    state::AppState,
};
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

pub fn validate_password(st: &AppState, password: &str, except_user_id: Option<i64>) -> Res<()> {
    if password.chars().count() < 6 {
        return Err(AppError::bad_request("Passwords need at least 6 characters"));
    }
    // Logging in is by password alone, so two accounts can't share one.
    if let Some(owner) = find_user_by_password(st, password) {
        if Some(owner.id) != except_user_id {
            return Err(AppError::bad_request("Another account already uses that password"));
        }
    }
    Ok(())
}

pub fn quota_from_gb(gb: Option<&Value>) -> Res<i64> {
    let n = gb
        .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())))
        .filter(|n| n.is_finite() && *n > 0.0 && *n <= 100_000.0)
        .ok_or_else(|| AppError::bad_request("Storage limit must be a number of GB above 0"))?;
    Ok((n * GB).round() as i64)
}

pub fn get_user(st: &AppState, id: i64) -> Option<UserRow> {
    st.db.lock().query_row("SELECT * FROM users WHERE id = ?", [id], UserRow::from_row).optional().ok().flatten()
}

/// Creates an account. The very first admin also inherits everything made before accounts existed.
pub fn create_user(st: &AppState, name: &str, password: &str, quota_bytes: i64, is_admin: bool) -> Res<User> {
    let name: String = name.trim().chars().take(60).collect();
    let name = if name.is_empty() { "Account".to_string() } else { name };
    validate_password(st, password, None)?;
    let hash = hash_password(password);
    let conn = st.db.lock();
    let had_admin: bool = conn.query_row("SELECT 1 FROM users WHERE is_admin = 1", [], |_| Ok(())).optional()?.is_some();
    conn.execute(
        "INSERT INTO users (name, password_hash, quota_bytes, is_admin, created_at) VALUES (?, ?, ?, ?, ?)",
        params![name, hash, quota_bytes, is_admin as i64, now_ms()],
    )?;
    let id = conn.last_insert_rowid();
    if is_admin && !had_admin {
        claim_unowned_data(&conn, id)?;
    }
    let row = conn.query_row("SELECT * FROM users WHERE id = ?", [id], UserRow::from_row)?;
    Ok(User::from(&row))
}

#[derive(Default)]
pub struct UserPatch {
    pub name: Option<String>,
    pub password: Option<String>,
    pub quota_bytes: Option<i64>,
    pub is_admin: Option<bool>,
}

pub fn update_user(st: &AppState, id: i64, patch: UserPatch) -> Res<User> {
    let user = get_user(st, id).ok_or_else(|| AppError::not_found("Account not found"))?;
    if patch.is_admin == Some(false) && user.is_admin {
        let admins: i64 = st.db.lock().query_row("SELECT COUNT(*) FROM users WHERE is_admin = 1", [], |r| r.get(0))?;
        if admins <= 1 {
            return Err(AppError::bad_request("There must be at least one admin account"));
        }
    }
    let new_hash = match &patch.password {
        Some(p) => {
            validate_password(st, p, Some(id))?;
            Some(hash_password(p))
        }
        None => None,
    };
    let conn = st.db.lock();
    if let Some(name) = patch.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        let name: String = name.chars().take(60).collect();
        conn.execute("UPDATE users SET name = ? WHERE id = ?", params![name, id])?;
    }
    if let Some(q) = patch.quota_bytes {
        conn.execute("UPDATE users SET quota_bytes = ? WHERE id = ?", params![q, id])?;
    }
    if let Some(a) = patch.is_admin {
        conn.execute("UPDATE users SET is_admin = ? WHERE id = ?", params![a as i64, id])?;
    }
    if let Some(h) = new_hash {
        conn.execute("UPDATE users SET password_hash = ? WHERE id = ?", params![h, id])?;
        // A new password signs the account out everywhere.
        conn.execute("DELETE FROM sessions WHERE user_id = ?", [id])?;
    }
    let row = conn.query_row("SELECT * FROM users WHERE id = ?", [id], UserRow::from_row)?;
    Ok(User::from(&row))
}

/// Deletes an account with all its songs (files too), playlists and downloads.
pub fn delete_user(st: &AppState, id: i64) -> Res<Value> {
    if get_user(st, id).is_none() {
        return Err(AppError::not_found("Account not found"));
    }
    st.queue.cancel_all(st, id);
    let ids: Vec<i64> = {
        let conn = st.db.lock();
        let mut stmt = conn.prepare("SELECT id FROM tracks WHERE user_id = ?")?;
        let ids = stmt.query_map([id], |r| r.get(0))?.collect::<Result<Vec<_>, _>>()?;
        ids
    };
    let (_, freed) = delete_tracks(st, &ids, None);
    st.db.lock().execute("DELETE FROM users WHERE id = ?", [id])?; // cascades to sessions, playlists, jobs, settings
    let _ = std::fs::remove_dir_all(user_library_dir(st, id));
    st.emit(Some(id), json!({ "type": "library" }));
    Ok(json!({ "freed": freed }))
}

pub fn list_users(st: &AppState) -> Res<Value> {
    let rows: Vec<(UserRow, i64, Option<i64>)> = {
        let conn = st.db.lock();
        let mut stmt = conn.prepare(
            "SELECT u.*, (SELECT COUNT(*) FROM tracks t WHERE t.user_id = u.id) AS songs,
                    (SELECT MAX(last_seen) FROM sessions s WHERE s.user_id = u.id) AS last_seen
             FROM users u ORDER BY u.is_admin DESC, u.created_at",
        )?;
        let rows = stmt
            .query_map([], |r| Ok((UserRow::from_row(r)?, r.get("songs")?, r.get("last_seen")?)))?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    Ok(Value::Array(
        rows.iter()
            .map(|(u, songs, last_seen)| {
                let mut v = User::from(u).json();
                v["usedBytes"] = json!(used_bytes(st, u.id));
                v["songs"] = json!(songs);
                v["createdAt"] = json!(u.created_at);
                v["lastSeen"] = json!(last_seen);
                v
            })
            .collect(),
    ))
}
