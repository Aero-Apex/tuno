//! Tuno server, in Rust. Same API, database and files as the Node server in `server/`.

mod auth;
mod cli;
mod config;
mod db;
mod error;
mod routes;
mod services;
mod state;
mod util;

use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use config::Config;
use regex::Regex;
use serde_json::json;
use sha2::{Digest, Sha256};
use state::AppState;
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tokio::sync::broadcast;
use tower_http::compression::{
    predicate::{NotForContentType, Predicate, SizeAbove},
    CompressionLayer,
};

/// Library lists are re-requested after every change event. With an ETag the browser/app gets a tiny "304 not
/// modified" when nothing changed instead of the whole list again. Added before compression so it sees plain JSON.
static ETAG_ROUTES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/api/(tracks|home|albums|artists|playlists|storage)(/\d+)?$").unwrap());

async fn etag(req: Request, next: Next) -> Response {
    let cacheable = req.method() == Method::GET && ETAG_ROUTES.is_match(req.uri().path());
    let if_none_match = req.headers().get(header::IF_NONE_MATCH).cloned();
    let res = next.run(req).await;
    if !cacheable || res.status() != StatusCode::OK {
        return res;
    }
    let (mut parts, body) = res.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 64 * 1024 * 1024).await else { return StatusCode::INTERNAL_SERVER_ERROR.into_response() };
    let digest = Sha256::digest(&bytes);
    let tag = format!("W/\"{}\"", URL_SAFE_NO_PAD.encode(&digest[..15]));
    if let Ok(v) = HeaderValue::from_str(&tag) {
        parts.headers.insert(header::ETAG, v);
    }
    parts.headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    if if_none_match.as_ref().and_then(|v| v.to_str().ok()) == Some(tag.as_str()) {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(bytes))
}

/// Axum answers a malformed request (bad id in the URL, invalid JSON, wrong method) with plain text or nothing; the apps
/// expect `{"error": "..."}` like everywhere else.
async fn json_errors(req: Request, next: Next) -> Response {
    let res = next.run(req).await;
    let status = res.status();
    let plain = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(|v| v.starts_with("text/plain")).unwrap_or(false);
    if status == StatusCode::METHOD_NOT_ALLOWED {
        return not_found();
    }
    // An id in the URL that isn't a number can't name anything.
    if status == StatusCode::BAD_REQUEST && plain {
        let (_, body) = res.into_parts();
        let bytes = axum::body::to_bytes(body, 64 * 1024).await.unwrap_or_default();
        let message = String::from_utf8_lossy(&bytes).trim().to_string();
        if message.starts_with("Invalid URL") {
            return not_found();
        }
        return (status, Json(json!({ "error": message }))).into_response();
    }
    if (status.is_client_error() || status.is_server_error()) && plain {
        let (_, body) = res.into_parts();
        let bytes = axum::body::to_bytes(body, 64 * 1024).await.unwrap_or_default();
        let message = String::from_utf8_lossy(&bytes).trim().to_string();
        return (status, Json(json!({ "error": message }))).into_response();
    }
    res
}

fn not_found() -> Response {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Not found" }))).into_response()
}

/// The web app: files from the build folder, and index.html for page routes (single-page app). Missing API calls and
/// build files are real 404s, so a browser still running an old build gets an error it can recover from instead of HTML.
async fn web(State(st): State<AppState>, req: Request) -> Response {
    let path = req.uri().path().to_string();
    let index = st.cfg.web_dist.join("index.html");
    if !matches!(*req.method(), Method::GET | Method::HEAD) || path.starts_with("/api/") || !index.is_file() {
        return not_found();
    }
    let decoded = percent_encoding::percent_decode_str(&path).decode_utf8_lossy().into_owned();
    let safe = decoded.split('/').filter(|s| !s.is_empty()).all(|s| s != ".." && s != "." && !s.contains('\\') && !s.contains(':'));
    let rel = decoded.trim_matches('/');
    let file = st.cfg.web_dist.join(rel);
    if safe && !rel.is_empty() && file.is_file() {
        // Built assets have content hashes in their names, so browsers can keep them forever. Icons, manifest and
        // index.html keep their names between versions: always revalidate, otherwise a CDN keeps serving an old logo.
        let cache = if path.starts_with("/assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
        return routes::serve_file(&file, cache, req).await.unwrap_or_else(|e| e.into_response());
    }
    if path.starts_with("/assets/") {
        return not_found();
    }
    routes::serve_file(&index, "no-cache", req).await.unwrap_or_else(|e| e.into_response())
}

fn router(st: AppState) -> Router {
    use routes::{admin, assistant, jobs, library, playlists, search, settings, updates};
    Router::new()
        .route("/api/health", get(|| async { Json(json!({ "ok": true })) }))
        // Accounts
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/me", get(auth::me))
        .route("/api/admin/users", get(admin::list).post(admin::create))
        .route("/api/admin/users/{id}", axum::routing::patch(admin::patch).delete(admin::delete))
        // Library
        .route("/api/tracks", get(library::tracks))
        .route("/api/tracks/delete", post(library::delete_many))
        .route("/api/tracks/{id}", get(library::track).patch(library::patch_track).delete(library::delete_track))
        .route("/api/tracks/{id}/play", post(library::play))
        .route("/api/home", get(library::home))
        .route("/api/albums", get(library::albums))
        .route("/api/artists", get(library::artists))
        .route("/api/storage", get(library::storage))
        .route("/api/library/clear", post(library::clear_library))
        .route("/api/stream/{id}", get(library::stream))
        .route("/api/cover/{id}", get(library::cover))
        .route("/api/files/covers/{file}", get(library::custom_cover))
        // Playlists
        .route("/api/playlists", get(playlists::list).post(playlists::create))
        .route("/api/playlists/{id}", get(playlists::get).patch(playlists::patch).delete(playlists::delete))
        .route("/api/playlists/{id}/delete-others", post(playlists::delete_others))
        .route("/api/playlists/{id}/tracks", post(playlists::add_tracks))
        .route("/api/playlists/{id}/tracks/{track_id}", delete(playlists::remove_track))
        .route("/api/playlists/{id}/order", put(playlists::reorder))
        .route("/api/playlists/{id}/sync", post(playlists::sync))
        // Downloads
        .route("/api/import", post(jobs::import))
        .route("/api/jobs", get(jobs::list))
        .route("/api/jobs/retry-failed", post(jobs::retry_failed))
        .route("/api/jobs/cancel-all", post(jobs::cancel_all))
        .route("/api/jobs/finished", delete(jobs::clear_finished))
        .route("/api/jobs/{id}/cancel", post(jobs::cancel))
        .route("/api/jobs/{id}/retry", post(jobs::retry))
        .route("/api/events", get(jobs::events))
        // Search and previews
        .route("/api/search", get(search::search_route))
        .route("/api/img", get(search::img))
        .route("/api/preview/warm", post(search::warm))
        .route("/api/preview", get(search::preview))
        // Settings
        .route("/api/settings", get(settings::get))
        .route("/api/settings/assistant", put(settings::put_assistant))
        .route("/api/settings/spotify-downloads", put(settings::put_spotify_downloads))
        .route("/api/settings/theme", put(settings::put_theme))
        .route("/api/settings/spotify", put(settings::put_spotify))
        .route("/api/settings/cookies", put(settings::put_cookies).delete(settings::delete_cookies))
        .route("/api/settings/downloads", put(settings::put_downloads))
        .route("/api/system", get(settings::system))
        .route("/api/system/update-ytdlp", post(settings::update_ytdlp_route))
        // App update feed (public)
        .route("/api/app/latest", get(updates::latest))
        .route("/api/app/download/{platform}", get(updates::download))
        // Assistant
        .route("/api/assistant/chat", post(assistant::chat_route))
        .route("/api/assistant/actions/{id}/approve", post(assistant::approve))
        .route("/api/assistant/actions/{id}/reject", post(assistant::reject))
        .fallback(web)
        // Layers run outside-in in reverse order of adding: the login check is outermost, then compression, then the ETag
        // (which therefore sees uncompressed JSON).
        .layer(middleware::from_fn(etag))
        .layer(middleware::from_fn(json_errors))
        // gzip for JSON, JS and CSS. Audio isn't compressible so it's sent as-is, and the SSE stream must never be buffered.
        .layer(
            CompressionLayer::new().gzip(true).compress_when(
                SizeAbove::new(1024).and(NotForContentType::new("audio/")).and(NotForContentType::const_new("text/event-stream")).and(NotForContentType::IMAGES),
            ),
        )
        .layer(middleware::from_fn_with_state(st.clone(), auth::require_login))
        .layer(DefaultBodyLimit::max(20 * 1024 * 1024))
        .with_state(st)
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let filter = tracing_subscriber::EnvFilter::try_from_env("LOG_LEVEL").unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    // `tuno-server health`: exit 0 if the local server answers /api/health. Docker's HEALTHCHECK uses it, so the image needs no curl or Node.
    if std::env::args().nth(1).as_deref() == Some("health") {
        std::process::exit(health_check());
    }

    let cfg = Arc::new(Config::load());
    let db = match db::open(&cfg) {
        Ok(db) => Arc::new(db),
        Err(e) => {
            eprintln!("Could not open the database: {e}");
            std::process::exit(1);
        }
    };
    let (bus, _) = broadcast::channel(256);
    let http = reqwest::Client::builder().user_agent("Tuno").build().unwrap_or_default();
    let st = AppState {
        cfg: cfg.clone(),
        db,
        bus,
        attempts: Arc::new(Mutex::new(HashMap::new())),
        queue: Arc::new(services::queue::Queue::new()),
        http,
    };

    // `tuno-server cli`: account setup from the command line instead of starting the server.
    if std::env::args().nth(1).as_deref() == Some("cli") {
        let st2 = st.clone();
        let code = tokio::task::spawn_blocking(move || cli::run(&st2)).await.unwrap_or(1);
        std::process::exit(code);
    }

    // Storage limits need every song's size; the rest is housekeeping.
    {
        let st = st.clone();
        tokio::task::spawn_blocking(move || {
            services::library::backfill_sizes(&st);
            services::library::sweep_partials(&st);
            services::thumbs::sweep_thumbs(&st);
        });
    }
    {
        let st = st.clone();
        tokio::spawn(async move {
            let mut every_six_hours = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(6 * 3600), Duration::from_secs(6 * 3600));
            loop {
                every_six_hours.tick().await;
                let st = st.clone();
                let _ = tokio::task::spawn_blocking(move || services::library::sweep_partials(&st)).await;
            }
        });
    }

    let addr = format!("{}:{}", cfg.host, cfg.port);
    let listener = match tokio::net::TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("Could not listen on {addr}: {e}");
            std::process::exit(1);
        }
    };
    tracing::info!("Tuno is running on http://localhost:{} (library: {})", cfg.port, cfg.library_dir.display());
    st.queue.start(&st);
    if let Err(e) = axum::serve(listener, router(st).into_make_service_with_connect_info::<SocketAddr>()).await {
        eprintln!("Server stopped: {e}");
        std::process::exit(1);
    }
}

fn health_check() -> i32 {
    use std::io::{Read, Write};
    let port: u16 = std::env::var("PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(7070);
    let timeout = std::time::Duration::from_secs(4);
    let Ok(mut conn) = std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), timeout) else {
        return 1;
    };
    let _ = conn.set_read_timeout(Some(timeout));
    if conn.write_all(b"GET /api/health HTTP/1.0\r\nHost: localhost\r\n\r\n").is_err() {
        return 1;
    }
    let mut head = [0u8; 16];
    let n = conn.read(&mut head).unwrap_or(0);
    // "HTTP/1.1 200 ..."
    if n >= 12 && &head[9..12] == b"200" { 0 } else { 1 }
}
