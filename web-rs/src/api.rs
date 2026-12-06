//! Types and calls for the Tuno server's JSON API (the same one the React app used).

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: i64,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub source_id: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub liked: bool,
    #[serde(default)]
    pub play_count: i64,
    #[serde(default)]
    pub last_played_at: Option<f64>,
    #[serde(default)]
    pub added_at: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistSummary {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub covers: Vec<String>,
    #[serde(default)]
    pub source_url: Option<String>,
    #[serde(default)]
    pub created_at: f64,
    #[serde(default)]
    pub updated_at: f64,
    #[serde(default)]
    pub count: i64,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub pending: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    #[serde(flatten)]
    pub summary: PlaylistSummary,
    #[serde(default)]
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub id: i64,
    #[serde(default)]
    pub status: String, // queued | running | done | error | canceled
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub playlist_id: Option<i64>,
    #[serde(default)]
    pub track_id: Option<i64>,
    #[serde(default)]
    pub progress: f64,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub created_at: f64,
    #[serde(default)]
    pub updated_at: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct JobStat {
    pub status: String,
    pub n: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct JobsReply {
    pub jobs: Vec<Job>,
    #[serde(default)]
    pub stats: Vec<JobStat>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub key: String,
    pub source: String, // ytmusic | youtube | soundcloud | spotify | library
    pub kind: String,   // track | album | playlist
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub thumbnail: Option<String>,
    #[serde(default)]
    pub track_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResult {
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub playlist_id: Option<i64>,
    #[serde(default)]
    pub queued: i64,
    #[serde(default)]
    pub existing: i64,
    #[serde(default)]
    pub track_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Album {
    pub album: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub count: i64,
    #[serde(default)]
    pub cover: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Artist {
    pub artist: String,
    #[serde(default)]
    pub count: i64,
    #[serde(default)]
    pub cover: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
pub struct HomeStats {
    #[serde(default)]
    pub tracks: i64,
    #[serde(default)]
    pub seconds: f64,
    #[serde(default)]
    pub artists: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Home {
    #[serde(default)]
    pub recently_added: Vec<Track>,
    #[serde(default)]
    pub recently_played: Vec<Track>,
    #[serde(default)]
    pub most_played: Vec<Track>,
    #[serde(default)]
    pub stats: HomeStats,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyInfo {
    #[serde(default)]
    pub client_id: String,
    #[serde(default)]
    pub has_secret: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub theme: Value,
    #[serde(default)]
    pub spotify_downloads: bool,
    #[serde(default)]
    pub spotify: Option<SpotifyInfo>,
    #[serde(default)]
    pub has_cookies: bool,
    #[serde(default)]
    pub assistant_bypass: bool,
}

/// A published app build, as the server's update feed describes it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: String,
    #[serde(default)]
    pub version_code: Option<i64>,
    #[serde(default)]
    pub size: f64,
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct PendingChange {
    pub id: String,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct DoneChange {
    pub description: String,
    #[serde(default)]
    pub result: Value,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct AssistantReply {
    #[serde(default)]
    pub reply: String,
    #[serde(default)]
    pub pending: Vec<PendingChange>,
    #[serde(default)]
    pub done: Vec<DoneChange>,
    #[serde(default)]
    pub bypass: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadSettings {
    pub quality: String, // saver | balanced | best
    pub max_minutes: f64,
    pub min_free_gb: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Disk {
    pub free: f64,
    pub total: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    #[serde(default)]
    pub ytdlp: String,
    #[serde(default)]
    pub library_size: f64,
    #[serde(default)]
    pub disk: Option<Disk>,
    pub downloads: DownloadSettings,
    #[serde(default)]
    pub tracks: i64,
    #[serde(default)]
    pub seconds: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub quota_bytes: f64,
    #[serde(default)]
    pub is_admin: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminUser {
    #[serde(flatten)]
    pub user: User,
    #[serde(default)]
    pub used_bytes: f64,
    #[serde(default)]
    pub songs: i64,
    #[serde(default)]
    pub created_at: f64,
    #[serde(default)]
    pub last_seen: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct MeReply {
    pub user: User,
    #[serde(default)]
    pub used: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
pub struct DeleteResult {
    #[serde(default)]
    pub deleted: i64,
    #[serde(default)]
    pub freed: f64,
    #[serde(default, rename = "trackIds")]
    pub track_ids: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct SizedTrack {
    #[serde(flatten)]
    pub track: Track,
    #[serde(default)]
    pub size: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageInfo {
    #[serde(default)]
    pub tracks: Vec<SizedTrack>,
    #[serde(default)]
    pub total_size: f64,
    #[serde(default)]
    pub quota: f64,
    #[serde(default)]
    pub disk: Option<Disk>,
    #[serde(default)]
    pub playlists: i64,
}

thread_local! {
    /// Called when the server answers 401 (the session ended), so the app can show the login screen.
    static AUTH_LOST: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

pub fn on_auth_lost(f: impl Fn() + 'static) {
    AUTH_LOST.with(|a| *a.borrow_mut() = Some(Box::new(f)));
}

async fn request<T: DeserializeOwned>(method: &str, url: &str, body: Option<Value>) -> Result<T, String> {
    let window = web_sys::window().ok_or("No window")?;
    let init = web_sys::RequestInit::new();
    init.set_method(method);
    if let Some(b) = &body {
        let headers = web_sys::Headers::new().map_err(|_| "Could not set headers")?;
        let _ = headers.set("content-type", "application/json");
        init.set_headers(&headers);
        init.set_body(&JsValue::from_str(&b.to_string()));
    }
    let req = web_sys::Request::new_with_str_and_init(url, &init).map_err(|_| "Could not make the request")?;
    let resp: web_sys::Response = JsFuture::from(window.fetch_with_request(&req))
        .await
        .map_err(|_| "Could not reach the server".to_string())?
        .dyn_into()
        .map_err(|_| "Unexpected reply from the server".to_string())?;
    let status = resp.status();
    let text = match resp.text() {
        Ok(p) => JsFuture::from(p).await.ok().and_then(|v| v.as_string()).unwrap_or_default(),
        Err(_) => String::new(),
    };
    if status == 401 && !url.starts_with("/api/auth/") {
        AUTH_LOST.with(|a| {
            if let Some(f) = a.borrow().as_ref() {
                f();
            }
        });
    }
    let ok = (200..300).contains(&status);
    let data: Value = if text.is_empty() {
        Value::Null
    } else {
        match serde_json::from_str(&text) {
            Ok(v) => v,
            // A proxy in front of the server can answer with an HTML error page; say that instead of a parse error.
            Err(_) => {
                return Err(if ok { "Unexpected reply from the server".into() } else { format!("Server error ({status}), try again") });
            }
        }
    };
    if !ok {
        return Err(data.get("error").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| format!("Request failed ({status})")));
    }
    serde_json::from_value(data).map_err(|e| format!("Unexpected reply from the server ({e})"))
}

async fn get<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    request("GET", url, None).await
}

fn encode(s: &str) -> String {
    String::from(js_sys::encode_uri_component(s))
}

/// `a=1&b=2` from the pairs whose value isn't empty.
pub fn qs(pairs: &[(&str, Option<String>)]) -> String {
    pairs
        .iter()
        .filter_map(|(k, v)| v.as_ref().filter(|v| !v.is_empty()).map(|v| format!("{k}={}", encode(v))))
        .collect::<Vec<_>>()
        .join("&")
}

#[derive(Clone, Default)]
pub struct TrackFilter {
    pub sort: Option<String>,
    pub liked: bool,
    pub q: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}

#[derive(Default, Serialize)]
pub struct TrackPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub liked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
}

pub mod api {
    use super::*;

    pub async fn me() -> Result<MeReply, String> {
        get("/api/auth/me").await
    }
    pub async fn login(password: &str) -> Result<Value, String> {
        request("POST", "/api/auth/login", Some(json!({ "password": password }))).await
    }
    pub async fn logout() -> Result<Value, String> {
        request("POST", "/api/auth/logout", Some(json!({}))).await
    }

    pub async fn users() -> Result<Vec<AdminUser>, String> {
        get("/api/admin/users").await
    }
    pub async fn create_user(name: &str, password: &str, quota_gb: f64, is_admin: bool) -> Result<Value, String> {
        request("POST", "/api/admin/users", Some(json!({ "name": name, "password": password, "quotaGb": quota_gb, "isAdmin": is_admin }))).await
    }
    pub async fn update_user(id: i64, patch: Value) -> Result<Value, String> {
        request("PATCH", &format!("/api/admin/users/{id}"), Some(patch)).await
    }
    pub async fn delete_user(id: i64) -> Result<Value, String> {
        request("DELETE", &format!("/api/admin/users/{id}"), None).await
    }

    pub async fn home() -> Result<Home, String> {
        get("/api/home").await
    }
    pub async fn tracks(f: &TrackFilter) -> Result<Vec<Track>, String> {
        let q = qs(&[
            ("sort", f.sort.clone()),
            ("liked", f.liked.then(|| "1".to_string())),
            ("q", f.q.clone()),
            ("artist", f.artist.clone()),
            ("album", f.album.clone()),
        ]);
        get(&format!("/api/tracks?{q}")).await
    }
    pub async fn track(id: i64) -> Result<Track, String> {
        get(&format!("/api/tracks/{id}")).await
    }
    pub async fn albums() -> Result<Vec<Album>, String> {
        get("/api/albums").await
    }
    pub async fn artists() -> Result<Vec<Artist>, String> {
        get("/api/artists").await
    }
    pub async fn update_track(id: i64, patch: &TrackPatch) -> Result<Track, String> {
        request("PATCH", &format!("/api/tracks/{id}"), Some(serde_json::to_value(patch).unwrap_or(Value::Null))).await
    }
    pub async fn delete_track(id: i64) -> Result<DeleteResult, String> {
        request("DELETE", &format!("/api/tracks/{id}"), None).await
    }
    pub async fn delete_tracks(ids: &[i64]) -> Result<DeleteResult, String> {
        request("POST", "/api/tracks/delete", Some(json!({ "trackIds": ids }))).await
    }
    pub async fn clear_library(delete_playlists: bool, clear_history: bool) -> Result<DeleteResult, String> {
        request("POST", "/api/library/clear", Some(json!({ "confirm": "DELETE", "deletePlaylists": delete_playlists, "clearHistory": clear_history }))).await
    }
    pub async fn storage() -> Result<StorageInfo, String> {
        get("/api/storage").await
    }
    pub async fn mark_played(id: i64) -> Result<Value, String> {
        request("POST", &format!("/api/tracks/{id}/play"), Some(json!({}))).await
    }

    pub async fn playlists() -> Result<Vec<PlaylistSummary>, String> {
        get("/api/playlists").await
    }
    pub async fn playlist(id: i64) -> Result<Playlist, String> {
        get(&format!("/api/playlists/{id}")).await
    }
    pub async fn create_playlist(name: &str, track_ids: &[i64]) -> Result<PlaylistSummary, String> {
        request("POST", "/api/playlists", Some(json!({ "name": name, "trackIds": track_ids }))).await
    }
    pub async fn update_playlist(id: i64, patch: Value) -> Result<PlaylistSummary, String> {
        request("PATCH", &format!("/api/playlists/{id}"), Some(patch)).await
    }
    pub async fn delete_playlist(id: i64, delete_tracks: bool) -> Result<Value, String> {
        request("DELETE", &format!("/api/playlists/{id}?deleteTracks={}", if delete_tracks { 1 } else { 0 }), None).await
    }
    pub async fn delete_other_songs(id: i64) -> Result<DeleteResult, String> {
        request("POST", &format!("/api/playlists/{id}/delete-others"), Some(json!({}))).await
    }
    pub async fn add_to_playlist(id: i64, track_ids: &[i64]) -> Result<Value, String> {
        request("POST", &format!("/api/playlists/{id}/tracks"), Some(json!({ "trackIds": track_ids }))).await
    }
    pub async fn remove_from_playlist(id: i64, track_id: i64) -> Result<Value, String> {
        request("DELETE", &format!("/api/playlists/{id}/tracks/{track_id}"), None).await
    }
    pub async fn reorder_playlist(id: i64, track_ids: &[i64]) -> Result<Value, String> {
        request("PUT", &format!("/api/playlists/{id}/order"), Some(json!({ "trackIds": track_ids }))).await
    }
    pub async fn sync_playlist(id: i64) -> Result<ImportResult, String> {
        request("POST", &format!("/api/playlists/{id}/sync"), Some(json!({}))).await
    }

    pub async fn import_url(url: &str, playlist_id: Option<i64>) -> Result<ImportResult, String> {
        let mut body = json!({ "url": url });
        if let Some(p) = playlist_id {
            body["playlistId"] = json!(p);
        }
        request("POST", "/api/import", Some(body)).await
    }
    pub async fn jobs() -> Result<JobsReply, String> {
        get("/api/jobs").await
    }
    pub async fn cancel_job(id: i64) -> Result<Value, String> {
        request("POST", &format!("/api/jobs/{id}/cancel"), Some(json!({}))).await
    }
    pub async fn retry_job(id: i64) -> Result<Value, String> {
        request("POST", &format!("/api/jobs/{id}/retry"), Some(json!({}))).await
    }
    pub async fn retry_failed() -> Result<Value, String> {
        request("POST", "/api/jobs/retry-failed", Some(json!({}))).await
    }
    pub async fn cancel_all() -> Result<Value, String> {
        request("POST", "/api/jobs/cancel-all", Some(json!({}))).await
    }
    pub async fn clear_finished() -> Result<Value, String> {
        request("DELETE", "/api/jobs/finished", None).await
    }

    pub async fn warm_preview(url: &str) {
        let _ = request::<Value>("POST", "/api/preview/warm", Some(json!({ "url": url }))).await;
    }
    pub async fn search(q: &str, source: &str) -> Result<Vec<SearchResult>, String> {
        get(&format!("/api/search?{}", qs(&[("q", Some(q.to_string())), ("source", Some(source.to_string()))]))).await
    }

    pub async fn settings() -> Result<Settings, String> {
        get("/api/settings").await
    }
    pub async fn save_theme(theme: &Value) -> Result<Value, String> {
        request("PUT", "/api/settings/theme", Some(theme.clone())).await
    }
    pub async fn save_spotify(client_id: &str, client_secret: &str) -> Result<Value, String> {
        request("PUT", "/api/settings/spotify", Some(json!({ "clientId": client_id, "clientSecret": client_secret }))).await
    }
    /// The newest published build for an app (the same feed the installed apps update from).
    pub async fn app_latest(platform: &str) -> Option<AppInfo> {
        request("GET", &format!("/api/app/latest?platform={platform}"), None).await.ok()
    }
    pub async fn set_spotify_downloads(enabled: bool) -> Result<Value, String> {
        request("PUT", "/api/settings/spotify-downloads", Some(json!({ "enabled": enabled }))).await
    }
    pub async fn set_assistant_bypass(bypass: bool) -> Result<Value, String> {
        request("PUT", "/api/settings/assistant", Some(json!({ "bypass": bypass }))).await
    }

    pub async fn assistant_chat(messages: &[(String, String)]) -> Result<AssistantReply, String> {
        let msgs: Vec<Value> = messages.iter().map(|(r, c)| json!({ "role": r, "content": c })).collect();
        request("POST", "/api/assistant/chat", Some(json!({ "messages": msgs }))).await
    }
    pub async fn approve_change(id: &str) -> Result<DoneChange, String> {
        request("POST", &format!("/api/assistant/actions/{id}/approve"), Some(json!({}))).await
    }
    pub async fn reject_change(id: &str) -> Result<Value, String> {
        request("POST", &format!("/api/assistant/actions/{id}/reject"), Some(json!({}))).await
    }
    pub async fn save_cookies(text: &str) -> Result<Value, String> {
        request("PUT", "/api/settings/cookies", Some(json!({ "text": text }))).await
    }
    pub async fn delete_cookies() -> Result<Value, String> {
        request("DELETE", "/api/settings/cookies", None).await
    }
    pub async fn system() -> Result<SystemInfo, String> {
        get("/api/system").await
    }
    pub async fn save_download_settings(patch: Value) -> Result<DownloadSettings, String> {
        request("PUT", "/api/settings/downloads", Some(patch)).await
    }
    pub async fn update_ytdlp() -> Result<Value, String> {
        request("POST", "/api/system/update-ytdlp", Some(json!({}))).await
    }
}

pub fn stream_url(t: &Track) -> String {
    format!("/api/stream/{}", t.id)
}
pub fn preview_url(url: &str) -> String {
    format!("/api/preview?{}", qs(&[("url", Some(url.to_string()))]))
}
