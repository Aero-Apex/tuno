use crate::{
    auth::CurrentUser,
    error::{AppError, Res},
    routes::body_or_empty,
    services::{
        search::{search, SOURCES},
        thumbs::{is_public_url, thumb_width, thumbnail_buffer},
        ytdlp::{resolve_stream, StreamInfo},
    },
    state::AppState,
};
use axum::{
    body::{Body, Bytes},
    extract::{Query, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::{future::BoxFuture, future::Shared, FutureExt, StreamExt};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::AsyncReadExt,
    process::{Child, ChildStdout, Command},
};

pub async fn search_route(State(st): State<AppState>, CurrentUser(user): CurrentUser, Query(q): Query<HashMap<String, String>>) -> Res<Response> {
    let Some(query) = q.get("q").filter(|s| !s.is_empty()) else { return Ok(Json(json!([])).into_response()) };
    let source = q.get("source").map(String::as_str).unwrap_or("");
    if !SOURCES.contains(&source) {
        return Err(AppError::bad_request("Unknown source"));
    }
    match search(&st, query, source, Some(user.id)).await {
        Ok(results) => {
            let mut out = serde_json::to_value(results).unwrap_or_else(|_| json!([]));
            // Playlists from the account's own library have no album or length (the keys are left out, like before).
            for r in out.as_array_mut().into_iter().flatten() {
                if r["source"] == "library" && r["kind"] == "playlist" {
                    if let Some(o) = r.as_object_mut() {
                        o.remove("album");
                        o.remove("duration");
                    }
                }
            }
            Ok(Json(out).into_response())
        }
        Err(e) => Err(AppError::new(502, e)),
    }
}

// ---- Remote artwork ----

/// Remote artwork, kept in memory. Bounded by bytes (not just count) so a few big images can't eat the container's memory.
const IMG_CACHE_BYTES: usize = 24 * 1024 * 1024;
const IMG_MAX_ENTRY: usize = 2_000_000;
const IMG_MAX_DOWNLOAD: usize = 10_000_000;

#[derive(Default)]
struct ImgCache {
    map: HashMap<String, (String, Bytes)>,
    order: VecDeque<String>,
    bytes: usize,
}

static IMGS: LazyLock<Mutex<ImgCache>> = LazyLock::new(Default::default);

fn remember_img(key: String, content_type: String, body: Bytes) {
    let mut c = IMGS.lock().unwrap_or_else(|e| e.into_inner());
    if body.len() > IMG_MAX_ENTRY || c.map.contains_key(&key) {
        return;
    }
    c.bytes += body.len();
    c.order.push_back(key.clone());
    c.map.insert(key, (content_type, body));
    while c.bytes > IMG_CACHE_BYTES {
        let Some(oldest) = c.order.pop_front() else { break };
        if let Some((_, b)) = c.map.remove(&oldest) {
            c.bytes -= b.len();
        }
    }
}

/// A client that never follows redirects by itself: every hop is checked before it is requested.
static IMG_CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(10)).build().unwrap_or_default()
});

/// Fetches a public image, following a few redirects but never into the private network.
async fn fetch_image(url: &str) -> Option<reqwest::Response> {
    let mut url = url.to_string();
    for _ in 0..4 {
        if !is_public_url(&url).await {
            return None;
        }
        let res = IMG_CLIENT.get(&url).header("user-agent", "Mozilla/5.0").send().await.ok()?;
        let next = if res.status().is_redirection() { res.headers().get(header::LOCATION).and_then(|v| v.to_str().ok()).map(str::to_string) } else { None };
        match next {
            None => return Some(res),
            Some(loc) => url = url::Url::parse(&url).ok()?.join(&loc).ok()?.to_string(),
        }
    }
    None
}

fn image_response(content_type: &str, body: Bytes) -> Response {
    let mut res = Response::new(Body::from(body));
    let h = res.headers_mut();
    if let Ok(v) = HeaderValue::from_str(content_type) {
        h.insert(header::CONTENT_TYPE, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("public, max-age=86400"));
    res
}

/// Proxies remote artwork so the browser can read its colors (canvas needs same-origin images).
pub async fn img(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Res<Response> {
    let url = q.get("url").filter(|u| u.starts_with("http://") || u.starts_with("https://")).ok_or_else(|| AppError::bad_request("Missing url"))?;
    let width = thumb_width(q.get("w").map(String::as_str)); // ?w=128|256|512 returns a small copy (list rows don't need the 1 MB original)
    let key = match width {
        Some(w) => format!("{url}|{w}"),
        None => url.clone(),
    };
    let hit = IMGS.lock().unwrap_or_else(|e| e.into_inner()).map.get(&key).cloned();
    if let Some((ctype, body)) = hit {
        return Ok(image_response(&ctype, body));
    }

    let unavailable = || AppError::new(502, "Image unavailable");
    let res = fetch_image(url).await.ok_or_else(unavailable)?;
    let ctype = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let declared = res.content_length().unwrap_or(0) as usize;
    if !res.status().is_success() || !ctype.starts_with("image/") || declared > IMG_MAX_DOWNLOAD {
        return Err(unavailable());
    }
    let mut body: Vec<u8> = vec![];
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        body.extend_from_slice(&chunk.map_err(|_| unavailable())?);
        if body.len() > IMG_MAX_DOWNLOAD {
            return Err(unavailable());
        }
    }
    let (ctype, body) = match width {
        Some(w) => match thumbnail_buffer(&st, body.clone(), w).await {
            Some(small) => ("image/jpeg".to_string(), Bytes::from(small)),
            None => (ctype, Bytes::from(body)),
        },
        None => (ctype, Bytes::from(body)),
    };
    remember_img(key, ctype.clone(), body.clone());
    Ok(image_response(&ctype, body))
}

// ---- Previews: playing a search result without downloading it ----

type StreamFuture = Shared<BoxFuture<'static, Result<Arc<StreamInfo>, String>>>;

static STREAMS: LazyLock<Mutex<HashMap<String, (Instant, StreamFuture)>>> = LazyLock::new(Default::default);
const STREAM_TTL: Duration = Duration::from_secs(20 * 60);
/// googlevideo throttles or rejects large open-ended ranges, so we fetch in chunks.
const CHUNK: u64 = 8 * 1024 * 1024;

/// Cached and de-duplicated: a warm-up and the real play request share one yt-dlp lookup.
async fn get_stream(st: &AppState, url: &str, fresh: bool) -> Result<Arc<StreamInfo>, String> {
    let fut = {
        let mut cache = STREAMS.lock().unwrap_or_else(|e| e.into_inner());
        match cache.get(url).filter(|(at, _)| !fresh && at.elapsed() < STREAM_TTL) {
            Some((_, f)) => f.clone(),
            None => {
                let (st2, u) = (st.clone(), url.to_string());
                let f: StreamFuture = async move { resolve_stream(&st2, &u).await.map(Arc::new) }.boxed().shared();
                cache.insert(url.to_string(), (Instant::now(), f.clone()));
                while cache.len() > 200 {
                    let Some(oldest) = cache.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) else { break };
                    cache.remove(&oldest);
                }
                f
            }
        }
    };
    let result = fut.await;
    if result.is_err() {
        STREAMS.lock().unwrap_or_else(|e| e.into_inner()).remove(url);
    }
    result
}

fn is_http(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// Starts looking up a stream URL early (on hover / for the next queued song) so playback starts instantly.
pub async fn warm(State(st): State<AppState>, body: Option<Json<Value>>) -> Json<Value> {
    let b = body_or_empty(body);
    if let Some(url) = b.get("url").and_then(Value::as_str).filter(|u| is_http(u)) {
        let (st, url) = (st.clone(), url.to_string());
        tokio::spawn(async move {
            let _ = get_stream(&st, &url, false).await;
        });
    }
    Json(json!({ "ok": true }))
}

/// A running ffmpeg turning an HLS/DASH manifest into an MP3 stream, and the first chunk it produced.
struct Transcode {
    child: Child,
    stdout: ChildStdout,
    first: Vec<u8>,
}

/// Starts ffmpeg on a manifest. Resolves once there is audio to send; fails if ffmpeg errors, finishes, or stalls before that.
async fn start_transcode(st: &AppState, manifest: &str) -> Result<Transcode, String> {
    let mut ff = Command::new(&st.cfg.ffmpeg);
    crate::util::hide_window(&mut ff);
    let mut child = ff
        .args(["-nostdin", "-loglevel", "error", "-i", manifest, "-vn", "-c:a", "libmp3lame", "-b:a", "192k", "-f", "mp3", "pipe:1"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stdout = child.stdout.take().ok_or("ffmpeg has no output")?;
    let mut stderr = child.stderr.take().ok_or("ffmpeg has no output")?;
    let mut buf = vec![0u8; 64 * 1024];
    let n = match tokio::time::timeout(Duration::from_secs(20), stdout.read(&mut buf)).await {
        Ok(Ok(n)) => n,
        Ok(Err(e)) => return Err(e.to_string()),
        Err(_) => return Err("ffmpeg took too long to start".into()),
    };
    if n == 0 {
        // No audio at all: report why.
        let mut err = String::new();
        let _ = tokio::time::timeout(Duration::from_secs(2), stderr.read_to_string(&mut err)).await;
        let status = child.wait().await.ok().and_then(|s| s.code());
        return Err(err.trim().lines().last().map(str::to_string).unwrap_or_else(|| format!("ffmpeg exited with code {}", status.map(|c| c.to_string()).unwrap_or_default())));
    }
    buf.truncate(n);
    Ok(Transcode { child, stdout, first: buf })
}

/// Transcodes a manifest. If ffmpeg fails before producing audio (a stale or hiccuped manifest), resolves the stream once more and tries again.
async fn transcode_manifest(st: &AppState, url: &str, manifest: &str) -> Result<Transcode, String> {
    match start_transcode(st, manifest).await {
        Ok(t) => Ok(t),
        Err(_) => {
            let fresh = get_stream(st, url, true).await?;
            start_transcode(st, &fresh.url).await
        }
    }
}

fn upstream_request(st: &AppState, info: &StreamInfo, range: Option<&str>) -> reqwest::RequestBuilder {
    let mut req = st.http.get(&info.url);
    if let Some(h) = info.headers.as_object() {
        for (k, v) in h {
            if let (Ok(name), Some(val)) = (HeaderName::from_bytes(k.as_bytes()), v.as_str().and_then(|v| HeaderValue::from_str(v).ok())) {
                if name != header::HOST && name != header::RANGE {
                    req = req.header(name, val);
                }
            }
        }
    }
    if let Some(range) = range {
        let parsed = range.strip_prefix("bytes=").and_then(|r| r.split_once('-'));
        let value = match parsed {
            Some((start, end)) if info.url.contains("googlevideo.com") && start.parse::<u64>().is_ok() => {
                let start: u64 = start.parse().unwrap_or(0);
                let end = end.parse::<u64>().map(|e| e.min(start + CHUNK - 1)).unwrap_or(start + CHUNK - 1);
                format!("bytes={start}-{end}")
            }
            _ => range.to_string(),
        };
        req = req.header(header::RANGE, value);
    }
    req
}

fn guess_mime(ext: &str) -> &'static str {
    match ext {
        "m4a" | "mp4" => "audio/mp4",
        "webm" => "audio/webm",
        "opus" | "ogg" => "audio/ogg",
        _ => "audio/mpeg",
    }
}

/// Streams a search result straight from its source, without downloading it into the library.
pub async fn preview(State(st): State<AppState>, CurrentUser(_): CurrentUser, Query(q): Query<HashMap<String, String>>, headers: HeaderMap) -> Res<Response> {
    let url = q.get("url").filter(|u| is_http(u)).ok_or_else(|| AppError::bad_request("Missing url"))?.clone();
    let bad_gateway = |e: String| AppError::new(502, e);
    let mut info = get_stream(&st, &url, false).await.map_err(bad_gateway)?;

    if !info.protocol.starts_with("http") {
        // HLS/DASH manifests: let ffmpeg turn them into a plain MP3 stream (no seeking).
        let t = transcode_manifest(&st, &url, &info.url).await.map_err(bad_gateway)?;
        let stream = futures_util::stream::unfold((t.child, t.stdout, Some(t.first)), |(child, mut stdout, first)| async move {
            if let Some(first) = first {
                return Some((Ok::<Bytes, std::io::Error>(Bytes::from(first)), (child, stdout, None)));
            }
            let mut buf = vec![0u8; 64 * 1024];
            match stdout.read(&mut buf).await {
                Ok(0) | Err(_) => None, // the stream ends (and `child` is dropped, which kills ffmpeg) when the client goes away too
                Ok(n) => {
                    buf.truncate(n);
                    Some((Ok(Bytes::from(buf)), (child, stdout, None)))
                }
            }
        });
        let mut res = Response::new(Body::from_stream(stream));
        res.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("audio/mpeg"));
        return Ok(res);
    }

    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).map(str::to_string);
    let mut upstream = upstream_request(&st, &info, range.as_deref()).send().await.map_err(|e| AppError::new(502, e.to_string()))?;
    if matches!(upstream.status().as_u16(), 403 | 410) {
        info = get_stream(&st, &url, true).await.map_err(bad_gateway)?;
        upstream = upstream_request(&st, &info, range.as_deref()).send().await.map_err(|e| AppError::new(502, e.to_string()))?;
    }
    if !upstream.status().is_success() {
        return Err(AppError::new(502, format!("Source returned {}", upstream.status().as_u16())));
    }

    let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::OK);
    let mut out_headers = HeaderMap::new();
    for h in [header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ACCEPT_RANGES] {
        if let Some(v) = upstream.headers().get(&h) {
            out_headers.insert(h, v.clone());
        }
    }
    let ctype = upstream.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).filter(|c| c.starts_with("audio")).map(str::to_string);
    if let Ok(v) = HeaderValue::from_str(&ctype.unwrap_or_else(|| guess_mime(&info.ext).to_string())) {
        out_headers.insert(header::CONTENT_TYPE, v);
    }
    out_headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Dropping the body (client left) drops the upstream connection with it.
    Ok((status, out_headers, Body::from_stream(upstream.bytes_stream())).into_response())
}
