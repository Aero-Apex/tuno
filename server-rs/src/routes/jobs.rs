use crate::{
    auth::CurrentUser,
    error::{AppError, Res},
    routes::body_or_empty,
    services::queue::{import_url, job_stats, list_jobs},
    state::AppState,
};
use axum::{
    body::{Body, Bytes},
    extract::{Path, State},
    http::{header, HeaderValue},
    response::Response,
    Json,
};
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::{convert::Infallible, time::Duration};
use tokio::sync::broadcast::error::RecvError;

pub async fn import(State(st): State<AppState>, CurrentUser(user): CurrentUser, body: Option<Json<Value>>) -> Res<Json<Value>> {
    let b = body_or_empty(body);
    let url = b.get("url").and_then(Value::as_str).unwrap_or("");
    if url.is_empty() {
        return Err(AppError::bad_request("Missing link"));
    }
    let playlist_id = b.get("playlistId").and_then(Value::as_i64).filter(|id| *id != 0);
    if let Some(pid) = playlist_id {
        let owned = st.db.lock().query_row("SELECT 1 FROM playlists WHERE id = ? AND user_id = ?", [pid, user.id], |_| Ok(())).optional()?.is_some();
        if !owned {
            return Err(AppError::not_found("Playlist not found"));
        }
    }
    // Everything that goes wrong here is shown to the user as a plain "can't import that" message.
    import_url(&st, user.id, url, playlist_id).await.map(Json).map_err(|e| AppError::bad_request(e.message))
}

pub async fn list(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Json<Value> {
    Json(json!({ "jobs": list_jobs(&st, user.id, 500), "stats": job_stats(&st, user.id) }))
}

fn ok() -> Json<Value> {
    Json(json!({ "ok": true }))
}

pub async fn cancel(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>) -> Json<Value> {
    st.queue.cancel_job(&st, id, Some(user.id));
    ok()
}

pub async fn retry(State(st): State<AppState>, CurrentUser(user): CurrentUser, Path(id): Path<i64>) -> Json<Value> {
    st.queue.retry_job(&st, id, user.id);
    ok()
}

pub async fn retry_failed(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Json<Value> {
    st.queue.retry_failed(&st, user.id);
    ok()
}

pub async fn cancel_all(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Json<Value> {
    st.queue.cancel_all(&st, user.id);
    ok()
}

pub async fn clear_finished(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Json<Value> {
    st.queue.clear_finished(&st, user.id);
    ok()
}

/// Server-Sent Events: this account's live job progress and library changes.
pub async fn events(State(st): State<AppState>, CurrentUser(user): CurrentUser) -> Response {
    let rx = st.bus.subscribe();
    let ticker = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(25), Duration::from_secs(25));
    let uid = user.id;
    let stream = futures_util::stream::unfold((rx, ticker, false), move |(mut rx, mut ticker, started)| async move {
        if !started {
            return Some((Ok::<Bytes, Infallible>(Bytes::from_static(b"retry: 3000\n\n")), (rx, ticker, true)));
        }
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Ok((target, event)) => {
                        if target.is_none() || target == Some(uid) {
                            return Some((Ok(Bytes::from(format!("data: {event}\n\n"))), (rx, ticker, true)));
                        }
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return None,
                },
                _ = ticker.tick() => return Some((Ok(Bytes::from_static(b": ping\n\n")), (rx, ticker, true))),
            }
        }
    });
    let mut res = Response::new(Body::from_stream(stream));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache, no-transform"));
    h.insert("x-accel-buffering", HeaderValue::from_static("no"));
    res
}
