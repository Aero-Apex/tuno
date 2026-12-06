pub mod admin;
pub mod assistant;
pub mod jobs;
pub mod library;
pub mod playlists;
pub mod search;
pub mod settings;
pub mod updates;

use crate::error::{AppError, Res};
use axum::{
    body::Body,
    extract::Request,
    http::{header, HeaderValue},
    response::Response,
    Json,
};
use serde_json::Value;
use std::path::Path;
use tower::ServiceExt;
use tower_http::services::ServeFile;

/// A JSON body, or `{}` when the request had none (or it wasn't JSON), like Fastify's `req.body ?? {}`.
pub fn body_or_empty(body: Option<Json<Value>>) -> Value {
    match body {
        Some(Json(v)) if v.is_object() => v,
        _ => Value::Object(Default::default()),
    }
}

/// The type the Node server's static file handler gave audio files (WebKit is picky: `.m4a` must be audio/mp4).
fn audio_type(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "m4a" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "opus" | "ogg" => "audio/ogg",
        "webm" => "video/webm",
        "aac" => "audio/x-aac",
        "wav" => "audio/wav",
        "flac" => "audio/x-flac",
        _ => return None,
    })
}

fn etag_matches(if_none_match: &str, etag: &str) -> bool {
    if_none_match.split(',').map(str::trim).any(|m| m == "*" || m == etag || format!("W/{m}") == etag)
}

/// Sends a file with HTTP Range support (audio seeking), a weak ETag and the given `cache-control`. 404 if it doesn't exist.
pub async fn serve_file(path: &Path, cache_control: &str, req: Request) -> Res<Response> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file()).ok_or_else(|| AppError::not_found("File not found"))?;
    let mtime_ms = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
    let etag = format!("W/\"{:x}-{:x}\"", meta.len(), mtime_ms);
    let cache = HeaderValue::from_str(cache_control).ok();

    let not_modified = req.headers().get(header::RANGE).is_none()
        && req.headers().get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).map(|v| etag_matches(v, &etag)).unwrap_or(false);
    if not_modified {
        let mut res = Response::new(Body::empty());
        *res.status_mut() = axum::http::StatusCode::NOT_MODIFIED;
        if let Ok(v) = HeaderValue::from_str(&etag) {
            res.headers_mut().insert(header::ETAG, v);
        }
        if let Some(c) = cache {
            res.headers_mut().insert(header::CACHE_CONTROL, c);
        }
        return Ok(res);
    }

    let res = ServeFile::new(path).oneshot(req).await.map_err(|_| AppError::new(500, "Something went wrong on the server"))?;
    let mut res = res.map(Body::new);
    let h = res.headers_mut();
    if let Some(c) = cache {
        h.insert(header::CACHE_CONTROL, c);
    }
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    if let Some(t) = audio_type(path) {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(t));
    }
    Ok(res)
}
