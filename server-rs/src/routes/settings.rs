use crate::{
    auth::{AdminUser, CurrentUser},
    db::{get_user_setting, set_setting, set_user_setting},
    error::{AppError, Res},
    routes::body_or_empty,
    services::{
        limits::{disk_info, get_download_settings, save_download_settings},
        spotify::{creds, downloads_on, has_keys},
        ytdlp::{cookies_file, update as update_ytdlp, version as ytdlp_version},
    },
    state::AppState,
};
use axum::{extract::State, Json};
use serde_json::{json, Value};

pub async fn get(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Res<Json<Value>> {
    let spotify = creds(&st);
    let (theme, bypass) = {
        let conn = st.db.lock();
        (
            get_user_setting(&conn, user.id, "theme").unwrap_or(Value::Null),
            get_user_setting(&conn, user.id, "assistantBypass").and_then(|v| v.as_bool()).unwrap_or(false),
        )
    };
    Ok(Json(json!({
        "theme": theme,
        // Everyone can see whether Spotify downloads are on; the keys themselves are only shown to the admin.
        "spotifyDownloads": downloads_on(&st),
        "spotify": if user.is_admin { json!({ "clientId": spotify.client_id.clone().unwrap_or_default(), "hasSecret": spotify.client_secret.is_some() }) } else { Value::Null },
        "hasCookies": user.is_admin && cookies_file(&st).exists(),
        "assistantBypass": bypass,
    })))
}

/// Whether the assistant may make library changes without asking. Each account decides for itself.
pub async fn put_assistant(State(st): State<AppState>, CurrentUser(user): CurrentUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let bypass = truthy(body_or_empty(body).get("bypass"));
    set_user_setting(&st.db.lock(), user.id, "assistantBypass", &json!(bypass))?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn put_spotify_downloads(State(st): State<AppState>, AdminUser(_): AdminUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let enabled = truthy(body_or_empty(body).get("enabled"));
    if enabled && !has_keys(&st) {
        return Err(AppError::bad_request("Save your Spotify Client ID and Secret first, then turn on downloads."));
    }
    set_setting(&st.db.lock(), "spotifyDownloads", &json!(enabled))?;
    Ok(Json(json!({ "ok": true, "spotifyDownloads": enabled })))
}

/// Each account has its own theme.
pub async fn put_theme(State(st): State<AppState>, CurrentUser(user): CurrentUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let theme = body.map(|Json(v)| v).unwrap_or(Value::Null);
    set_user_setting(&st.db.lock(), user.id, "theme", &theme)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn put_spotify(State(st): State<AppState>, AdminUser(_): AdminUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let b = body_or_empty(body);
    let trimmed = |k: &str| b.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let client_id = trimmed("clientId");
    let current = creds(&st);
    // An empty secret field means "keep the saved one" unless the Client ID was cleared too.
    let client_secret = if client_id.is_some() { trimmed("clientSecret").or(current.client_secret) } else { None };
    let mut saved = serde_json::Map::new();
    if let Some(id) = &client_id {
        saved.insert("clientId".into(), json!(id));
    }
    if let Some(secret) = client_secret {
        saved.insert("clientSecret".into(), json!(secret));
    }
    let conn = st.db.lock();
    set_setting(&conn, "spotify", &Value::Object(saved))?;
    // Without keys there is nothing for Spotify downloads to use, so they switch off with them.
    if client_id.is_none() {
        set_setting(&conn, "spotifyDownloads", &json!(false))?;
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn put_cookies(State(st): State<AppState>, AdminUser(_): AdminUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let b = body_or_empty(body);
    let text = b.get("text").and_then(Value::as_str).unwrap_or("");
    if !text.contains('\t') {
        return Err(AppError::bad_request("That does not look like a Netscape cookies.txt file"));
    }
    let content = if text.starts_with("# Netscape") { text.to_string() } else { format!("# Netscape HTTP Cookie File\n{text}") };
    std::fs::write(cookies_file(&st), content)?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_cookies(State(st): State<AppState>, AdminUser(_): AdminUser) -> Res<Json<Value>> {
    let _ = std::fs::remove_file(cookies_file(&st));
    Ok(Json(json!({ "ok": true })))
}

pub async fn system(State(st): State<AppState>, AdminUser(_): AdminUser) -> Res<Json<Value>> {
    // Sizes come from the database: walking every file of a big library on each request is slow.
    let (tracks, seconds, library_size): (i64, f64, i64) = st.db.lock().query_row(
        "SELECT COUNT(*), COALESCE(SUM(duration),0), COALESCE(SUM(size),0) FROM tracks",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let ytdlp = ytdlp_version(&st).await.unwrap_or_else(|_| "not installed".into());
    Ok(Json(json!({
        "ytdlp": ytdlp,
        "disk": disk_info(&st).map(|d| d.json()).unwrap_or(Value::Null),
        "downloads": get_download_settings(&st).json(),
        "tracks": tracks,
        "seconds": seconds,
        "librarySize": library_size,
    })))
}

pub async fn put_downloads(State(st): State<AppState>, AdminUser(_): AdminUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let saved = save_download_settings(&st, &body_or_empty(body))?;
    Ok(Json(saved.json()))
}

pub async fn update_ytdlp_route(State(st): State<AppState>, AdminUser(_): AdminUser) -> Res<Json<Value>> {
    update_ytdlp(&st).await.map_err(|e| AppError::new(500, e))?;
    let version = ytdlp_version(&st).await.map_err(|e| AppError::new(500, e))?;
    Ok(Json(json!({ "ok": true, "version": version })))
}

/// JavaScript's `!!value` for the JSON values a client can send.
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|f| f != 0.0).unwrap_or(true),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}
