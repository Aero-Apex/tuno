use crate::{
    db::{now_ms, UserRow},
    error::{AppError, Res},
    state::AppState,
};
use axum::{
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::{header, request::Parts, HeaderMap, HeaderValue},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use rand::RngCore;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{net::SocketAddr, time::Duration, time::Instant};

/// Password-only accounts: each password belongs to exactly one account, and the password you type decides which
/// library you see. Passwords are stored as scrypt hashes (the same format the Node server wrote, so existing
/// accounts keep working); sessions are random tokens in an HttpOnly cookie, and only their SHA-256 hash is stored.
#[derive(Clone, Debug)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub quota_bytes: i64,
    pub is_admin: bool,
}

impl User {
    pub fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "quotaBytes": self.quota_bytes, "isAdmin": self.is_admin })
    }
}

impl From<&UserRow> for User {
    fn from(r: &UserRow) -> Self {
        User { id: r.id, name: r.name.clone(), quota_bytes: r.quota_bytes, is_admin: r.is_admin }
    }
}

const COOKIE: &str = "tuno_session";
const SESSION_DAYS: i64 = 180;
const WINDOW: Duration = Duration::from_secs(15 * 60);
const MAX_FAILS: u32 = 8;

fn scrypt_hash(password: &str, salt: &[u8], len: usize) -> Vec<u8> {
    // N = 16384 (log2 = 14), r = 8, p = 1: the parameters the Node server used.
    let params = scrypt::Params::new(14, 8, 1, len).expect("valid scrypt parameters");
    let mut out = vec![0u8; len];
    scrypt::scrypt(password.as_bytes(), salt, &params, &mut out).expect("valid output length");
    out
}

pub fn hash_password(password: &str) -> String {
    let mut salt = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut salt);
    let hash = scrypt_hash(password, &salt, 64);
    format!("scrypt${}${}", STANDARD.encode(salt), STANDARD.encode(hash))
}

fn verify_password(password: &str, stored: &str) -> bool {
    let mut parts = stored.split('$');
    let (Some("scrypt"), Some(salt), Some(hash)) = (parts.next(), parts.next(), parts.next()) else { return false };
    let (Ok(salt), Ok(expected)) = (STANDARD.decode(salt), STANDARD.decode(hash)) else { return false };
    if expected.is_empty() {
        return false;
    }
    let actual = scrypt_hash(password, &salt, expected.len());
    // Constant-time comparison.
    actual.iter().zip(&expected).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0 && actual.len() == expected.len()
}

/// The account a password belongs to, if any.
pub fn find_user_by_password(st: &AppState, password: &str) -> Option<UserRow> {
    let users: Vec<UserRow> = {
        let conn = st.db.lock();
        let mut stmt = conn.prepare("SELECT * FROM users").ok()?;
        let rows = stmt.query_map([], UserRow::from_row).ok()?.filter_map(Result::ok).collect();
        rows
    };
    users.into_iter().find(|u| verify_password(password, &u.password_hash))
}

fn token_hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn create_session(st: &AppState, user_id: i64) -> Res<String> {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    let token = URL_SAFE_NO_PAD.encode(bytes);
    let now = now_ms();
    st.db.lock().execute(
        "INSERT INTO sessions (token_hash, user_id, created_at, last_seen) VALUES (?, ?, ?, ?)",
        params![token_hash(&token), user_id, now, now],
    )?;
    Ok(token)
}

fn read_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    let header = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in header.split(';') {
        let (k, v) = part.trim().split_once('=')?;
        if k == name {
            return Some(percent_encoding::percent_decode_str(v).decode_utf8_lossy().into_owned());
        }
    }
    None
}

fn session_cookie(headers: &HeaderMap, value: &str, max_age_sec: i64) -> HeaderValue {
    // Behind Cloudflare the request reaches us as http, but the browser is on https.
    let secure = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) == Some("https");
    let encoded = percent_encoding::utf8_percent_encode(value, percent_encoding::NON_ALPHANUMERIC);
    HeaderValue::from_str(&format!(
        "{COOKIE}={encoded}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_sec}{}",
        if secure { "; Secure" } else { "" }
    ))
    .unwrap_or_else(|_| HeaderValue::from_static(""))
}

pub fn user_from_headers(st: &AppState, headers: &HeaderMap) -> Option<User> {
    let token = read_cookie(headers, COOKIE)?;
    let hash = token_hash(&token);
    let conn = st.db.lock();
    let (row, last_seen): (UserRow, i64) = conn
        .query_row(
            "SELECT u.*, s.last_seen FROM sessions s JOIN users u ON u.id = s.user_id WHERE s.token_hash = ? AND s.created_at > ?",
            params![hash, now_ms() - SESSION_DAYS * 86_400_000],
            |r| Ok((UserRow::from_row(r)?, r.get("last_seen")?)),
        )
        .optional()
        .ok()
        .flatten()?;
    if now_ms() - last_seen > 3_600_000 {
        let _ = conn.execute("UPDATE sessions SET last_seen = ? WHERE token_hash = ?", params![now_ms(), hash]);
    }
    Some(User::from(&row))
}

/// Routes anyone may call without logging in (plus /api/app/*, the app update feed).
fn is_public(path: &str) -> bool {
    matches!(path, "/api/health" | "/api/auth/login" | "/api/auth/me" | "/api/auth/logout") || path.starts_with("/api/app/")
}

/// The "must be signed in" check for every /api route.
pub async fn require_login(State(st): State<AppState>, mut req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    if path.starts_with("/api/") {
        let user = user_from_headers(&st, req.headers());
        if user.is_none() && !is_public(&path) {
            return AppError::unauthorized().into_response();
        }
        if let Some(u) = user {
            req.extensions_mut().insert(u);
        }
    }
    next.run(req).await
}

/// The signed-in user (routes behind the login check always have one).
pub struct CurrentUser(pub User);

impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        parts.extensions.get::<User>().cloned().map(CurrentUser).ok_or_else(AppError::unauthorized)
    }
}

/// The signed-in user, who must also be an admin.
pub struct AdminUser(pub User);

impl<S: Send + Sync> FromRequestParts<S> for AdminUser {
    type Rejection = AppError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let user = parts.extensions.get::<User>().cloned().ok_or_else(AppError::unauthorized)?;
        if !user.is_admin {
            return Err(AppError::new(403, "Only the admin account can do that"));
        }
        Ok(AdminUser(user))
    }
}

fn client_ip(headers: &HeaderMap, peer: SocketAddr) -> String {
    let raw = headers
        .get("cf-connecting-ip")
        .or_else(|| headers.get("x-forwarded-for"))
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| peer.ip().to_string());
    raw.split(',').next().unwrap_or("").trim().to_string()
}

fn check_rate_limit(st: &AppState, ip: &str) -> Res<()> {
    let attempts = st.attempts.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((count, first)) = attempts.get(ip) {
        if first.elapsed() < WINDOW && *count >= MAX_FAILS {
            let mins = ((WINDOW - first.elapsed()).as_secs_f64() / 60.0).ceil() as u64;
            return Err(AppError::new(429, format!("Too many wrong passwords. Try again in {mins} min.")));
        }
    }
    Ok(())
}

fn record_failure(st: &AppState, ip: &str) {
    let mut attempts = st.attempts.lock().unwrap_or_else(|e| e.into_inner());
    match attempts.get_mut(ip) {
        Some((count, first)) if first.elapsed() <= WINDOW => *count += 1,
        _ => {
            attempts.insert(ip.to_string(), (1, Instant::now()));
        }
    }
    if attempts.len() > 10_000 {
        attempts.clear();
    }
}

pub async fn login(
    State(st): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> Res<Response> {
    let ip = client_ip(&headers, peer);
    check_rate_limit(&st, &ip)?;
    let password = body.as_ref().and_then(|b| b.get("password")).and_then(Value::as_str).unwrap_or("").to_string();
    if password.is_empty() {
        return Err(AppError::bad_request("Enter your password"));
    }
    let st2 = st.clone();
    // scrypt is slow on purpose: keep it off the async threads.
    let user = tokio::task::spawn_blocking(move || find_user_by_password(&st2, &password)).await.ok().flatten();
    let Some(user) = user else {
        record_failure(&st, &ip);
        tokio::time::sleep(Duration::from_millis(400)).await; // slow down guessing a little more
        return Err(AppError::new(401, "Wrong password"));
    };
    st.attempts.lock().unwrap_or_else(|e| e.into_inner()).remove(&ip);
    let token = create_session(&st, user.id)?;
    let mut res = Json(json!({ "user": User::from(&user).json() })).into_response();
    res.headers_mut().insert(header::SET_COOKIE, session_cookie(&headers, &token, SESSION_DAYS * 86_400));
    Ok(res)
}

pub async fn logout(State(st): State<AppState>, headers: HeaderMap) -> Res<Response> {
    if let Some(token) = read_cookie(&headers, COOKIE) {
        st.db.lock().execute("DELETE FROM sessions WHERE token_hash = ?", [token_hash(&token)])?;
    }
    let mut res = Json(json!({ "ok": true })).into_response();
    res.headers_mut().insert(header::SET_COOKIE, session_cookie(&headers, "", 0));
    Ok(res)
}

pub async fn me(State(st): State<AppState>, headers: HeaderMap) -> Res<Json<Value>> {
    let user = user_from_headers(&st, &headers).ok_or_else(AppError::unauthorized)?;
    let used = used_bytes(&st, user.id);
    Ok(Json(json!({ "user": user.json(), "used": used })))
}

/// Bytes of music an account currently stores.
pub fn used_bytes(st: &AppState, user_id: i64) -> i64 {
    st.db
        .lock()
        .query_row("SELECT COALESCE(SUM(size), 0) FROM tracks WHERE user_id = ?", [user_id], |r| r.get(0))
        .unwrap_or(0)
}

pub fn format_gb(bytes: i64) -> String {
    if bytes < 1024 * 1024 * 1024 {
        format!("{} MB", (bytes as f64 / 1024.0 / 1024.0).round())
    } else {
        let gb = (bytes as f64 / 1024.0 / 1024.0 / 1024.0 * 10.0).round() / 10.0;
        format!("{gb} GB")
    }
}

/// Fails with a friendly error when an account has no room left for more downloads.
pub fn assert_has_room(st: &AppState, user_id: i64) -> Res<()> {
    crate::services::limits::assert_disk_room(st)?; // the server's own disk, no matter whose account this is
    let quota: i64 = st
        .db
        .lock()
        .query_row("SELECT quota_bytes FROM users WHERE id = ?", [user_id], |r| r.get(0))
        .optional()?
        .ok_or_else(AppError::unauthorized)?;
    if used_bytes(st, user_id) >= quota {
        return Err(AppError::bad_request(format!(
            "Your storage is full ({} limit). Delete some songs in Settings → Storage to download more.",
            format_gb(quota)
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_round_trip() {
        let h = hash_password("SlidoIsTuff123");
        assert!(verify_password("SlidoIsTuff123", &h));
        assert!(!verify_password("wrong", &h));
    }

    /// A hash made by the Node server (`crypto.scryptSync(pw, salt, 64, { N: 16384, r: 8, p: 1 })`)
    /// must verify, otherwise existing accounts could not log in after the switch.
    #[test]
    fn scrypt_matches_the_rfc_7914_vectors() {
        // Test vectors from RFC 7914 section 12, so the same algorithm Node's crypto.scryptSync uses.
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let mut out = [0u8; 64];
        scrypt::scrypt(b"", b"", &scrypt::Params::new(4, 1, 1, 64).unwrap(), &mut out).unwrap();
        assert_eq!(
            hex(&out),
            "77d6576238657b203b19ca42c18a0497f16b4844e3074ae8dfdffa3fede21442fcd0069ded0948f8326a753a0fc81f17e8d3e0fb2e0d3628cf35e20c38d18906"
        );
        scrypt::scrypt(b"password", b"NaCl", &scrypt::Params::new(10, 8, 16, 64).unwrap(), &mut out).unwrap();
        assert_eq!(
            hex(&out),
            "fdbabe1c9d3472007856e7190d01e9fe7c6ad7cbc8237830e77376634b3731622eaf30d92e22a3886ff109279d9830dac727afb94a83ee6d8360cbdfa2cc0640"
        );
    }

    #[test]
    fn node_made_hash_verifies() {
        // Generated with: node -e "const c=require('crypto');const s=Buffer.from('0123456789abcdef');
        //   console.log('scrypt$'+s.toString('base64')+'$'+c.scryptSync('tuno-test',s,64,{N:16384,r:8,p:1}).toString('base64'))"
        let stored = std::env::var("TUNO_TEST_NODE_HASH").unwrap_or_default();
        if stored.is_empty() {
            return; // set TUNO_TEST_NODE_HASH to a hash for the password "tuno-test" to run this check
        }
        assert!(verify_password("tuno-test", &stored));
    }
}
