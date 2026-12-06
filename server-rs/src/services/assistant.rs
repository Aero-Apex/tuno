//! The in-app assistant. It talks to an OpenAI-compatible chat endpoint and can use a few tools:
//! reading the account's library (always allowed) and proposing changes (playlists, downloads).
//! Changes wait in `pending` until the account approves them, unless that account turned on bypass.

use crate::{
    db::get_user_setting,
    error::{AppError, Res},
    services::{
        library::{add_to_playlist, create_playlist, NewPlaylist},
        queue::import_url,
        search::{search, SOURCES},
    },
    state::AppState,
};
use rand::RngCore;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Map, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

const SYSTEM: &str = "You are the assistant inside Tuno, a self-hosted music app. You can read the user's library and playlists, search for music, and propose changes: creating or editing playlists and downloading songs.
Every change waits for the user's approval unless they turned that off, so say what you proposed in a sentence or two.
Look at search_library or list_playlists before suggesting songs, and only use track ids those tools returned.
Keep replies short and plain.";

const SEARCH_SOURCES: [&str; 4] = ["youtube", "ytmusic", "soundcloud", "spotify"];
const ACTIONS: [&str; 3] = ["create_playlist", "add_to_playlist", "download_song"];

/// Tools as the model sees them. Action tools change something and need approval.
fn tools() -> Value {
    let f = |name: &str, description: &str, parameters: Value| json!({ "type": "function", "function": { "name": name, "description": description, "parameters": parameters } });
    json!([
        f("search_library", "Find songs in the user's library. An empty query gives the most played and newest songs.", json!({
            "type": "object",
            "properties": { "query": { "type": "string" }, "limit": { "type": "integer", "minimum": 1, "maximum": 200 } }
        })),
        f("list_playlists", "List the user's playlists with how many songs each has.", json!({ "type": "object", "properties": {} })),
        f("get_playlist", "List the songs in one of the user's playlists.", json!({
            "type": "object", "properties": { "playlistId": { "type": "integer" } }, "required": ["playlistId"]
        })),
        f("search_music", "Search an online source for songs and playlists that may not be downloaded yet.", json!({
            "type": "object",
            "properties": { "query": { "type": "string" }, "source": { "type": "string", "enum": SEARCH_SOURCES } },
            "required": ["query", "source"]
        })),
        f("create_playlist", "Create a playlist from songs in the library. Needs the user's approval.", json!({
            "type": "object",
            "properties": { "name": { "type": "string" }, "trackIds": { "type": "array", "items": { "type": "integer" } } },
            "required": ["name", "trackIds"]
        })),
        f("add_to_playlist", "Add songs from the library to one of the user's playlists. Needs the user's approval.", json!({
            "type": "object",
            "properties": { "playlistId": { "type": "integer" }, "trackIds": { "type": "array", "items": { "type": "integer" } } },
            "required": ["playlistId", "trackIds"]
        })),
        f("download_song", "Download a song, album or playlist from a link that search_music returned. Needs the user's approval.", json!({
            "type": "object", "properties": { "url": { "type": "string" } }, "required": ["url"]
        })),
    ])
}

struct Pending {
    user_id: i64,
    name: String,
    args: Value,
    description: String,
    at: Instant,
}

static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(Default::default);

fn pending_map() -> std::sync::MutexGuard<'static, HashMap<String, Pending>> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner())
}

fn sweep_pending() {
    pending_map().retain(|_, p| p.at.elapsed() < Duration::from_secs(3600));
}

fn uuid() -> String {
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// JavaScript's `Number(v)` for the JSON values a model sends.
fn number(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(*b as i64 as f64),
        _ => None,
    }
    .filter(|n| n.is_finite())
}

fn clamp_int(v: Option<&Value>, fallback: i64, min: i64, max: i64) -> i64 {
    number(v).map(|n| (n.floor() as i64).clamp(min, max)).unwrap_or(fallback)
}

fn text<'a>(a: &'a Value, key: &str) -> &'a str {
    a.get(key).and_then(Value::as_str).unwrap_or("")
}

fn playlist_name(a: &Value) -> String {
    let name: String = text(a, "name").trim().chars().take(200).collect();
    if name.is_empty() { "New playlist".into() } else { name }
}

/// Track ids the account owns, without repeats. Anything else is dropped.
fn owned_track_ids(st: &AppState, user_id: i64, value: Option<&Value>) -> Vec<i64> {
    let mut seen = HashSet::new();
    let ids: Vec<i64> = value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| number(Some(v)))
        .filter(|n| n.fract() == 0.0)
        .map(|n| n as i64)
        .filter(|id| seen.insert(*id))
        .take(500)
        .collect();
    let conn = st.db.lock();
    ids.into_iter().filter(|id| conn.query_row("SELECT 1 FROM tracks WHERE id = ? AND user_id = ?", params![id, user_id], |_| Ok(())).optional().ok().flatten().is_some()).collect()
}

fn owned_playlist(st: &AppState, user_id: i64, value: Option<&Value>) -> Result<(i64, String), String> {
    let id = number(value).unwrap_or(f64::NAN);
    let found = if id.is_nan() {
        None
    } else {
        st.db.lock().query_row("SELECT id, name FROM playlists WHERE id = ? AND user_id = ?", params![id as i64, user_id], |r| Ok((r.get(0)?, r.get(1)?))).optional().ok().flatten()
    };
    found.ok_or_else(|| "That playlist is not in this account".to_string())
}

fn rows_json(st: &AppState, sql: &str, args: &[&dyn rusqlite::ToSql], cols: &[&str]) -> Value {
    let conn = st.db.lock();
    let Ok(mut stmt) = conn.prepare(sql) else { return json!([]) };
    let rows = stmt
        .query_map(args, |r| {
            let mut o = Map::new();
            for (i, c) in cols.iter().enumerate() {
                let v: rusqlite::types::Value = r.get(i)?;
                o.insert((*c).to_string(), match v {
                    rusqlite::types::Value::Null => Value::Null,
                    rusqlite::types::Value::Integer(n) => json!(n),
                    rusqlite::types::Value::Real(f) => json!(f),
                    rusqlite::types::Value::Text(t) => json!(t),
                    rusqlite::types::Value::Blob(_) => Value::Null,
                });
            }
            Ok(Value::Object(o))
        })
        .map(|rows| rows.flatten().collect::<Vec<_>>())
        .unwrap_or_default();
    Value::Array(rows)
}

/// The read-only tools. They run straight away.
async fn run_read(st: &AppState, user_id: i64, name: &str, a: &Value) -> Option<Result<Value, String>> {
    Some(match name {
        "search_library" => {
            let q = text(a, "query").trim().replace(['%', '_'], "");
            let like = format!("%{q}%");
            let limit = clamp_int(a.get("limit"), 100, 1, 200);
            Ok(rows_json(
                st,
                "SELECT id, title, artist, album, duration FROM tracks WHERE user_id = ? AND (? = '' OR title LIKE ? OR artist LIKE ? OR album LIKE ?)
                 ORDER BY play_count DESC, added_at DESC LIMIT ?",
                &[&user_id, &q, &like, &like, &like, &limit],
                &["id", "title", "artist", "album", "duration"],
            ))
        }
        "list_playlists" => Ok(rows_json(
            st,
            "SELECT p.id, p.name, COUNT(pt.track_id) AS songs FROM playlists p
             LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id WHERE p.user_id = ? GROUP BY p.id ORDER BY p.name",
            &[&user_id],
            &["id", "name", "songs"],
        )),
        "get_playlist" => owned_playlist(st, user_id, a.get("playlistId")).map(|(id, name)| {
            let tracks = rows_json(
                st,
                "SELECT t.id, t.title, t.artist FROM playlist_tracks pt JOIN tracks t ON t.id = pt.track_id
                 WHERE pt.playlist_id = ? ORDER BY pt.position, pt.rowid LIMIT 300",
                &[&id],
                &["id", "title", "artist"],
            );
            json!({ "id": id, "name": name, "tracks": tracks })
        }),
        "search_music" => {
            let source = a.get("source").map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).unwrap_or_else(|| "undefined".into());
            if !SEARCH_SOURCES.contains(&source.as_str()) || !SOURCES.contains(&source.as_str()) {
                return Some(Err(format!("Unknown source {source}")));
            }
            search(st, text(a, "query").trim(), &source, Some(user_id)).await.map(|results| {
                Value::Array(
                    results
                        .iter()
                        .take(10)
                        .map(|r| {
                            let mut o = json!({ "kind": r.kind, "title": r.title, "artist": r.artist, "source": r.source, "url": r.url });
                            if let Some(id) = r.track_id {
                                o["libraryTrackId"] = json!(id);
                            }
                            o
                        })
                        .collect(),
                )
            })
        }
        _ => return None,
    })
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "song" } else { "songs" }
}

fn describe(st: &AppState, user_id: i64, name: &str, a: &Value) -> Result<String, String> {
    Ok(match name {
        "create_playlist" => {
            let n = owned_track_ids(st, user_id, a.get("trackIds")).len();
            let title: String = text(a, "name").trim().chars().take(200).collect();
            format!("Create the playlist “{}” with {n} {}", if title.is_empty() { "New playlist" } else { &title }, plural(n))
        }
        "add_to_playlist" => {
            let (_, pname) = owned_playlist(st, user_id, a.get("playlistId"))?;
            let n = owned_track_ids(st, user_id, a.get("trackIds")).len();
            format!("Add {n} {} to “{pname}”", plural(n))
        }
        _ => format!("Download {}", text(a, "url")),
    })
}

async fn execute_action(st: &AppState, user_id: i64, name: &str, a: &Value) -> Result<Value, String> {
    match name {
        "create_playlist" => {
            let ids = owned_track_ids(st, user_id, a.get("trackIds"));
            let id = create_playlist(st, user_id, &playlist_name(a), NewPlaylist { description: None, cover_url: None, source_url: None }).map_err(|e| e.message)?;
            for tid in &ids {
                add_to_playlist(st, id, *tid, None);
            }
            Ok(json!({ "playlistId": id, "added": ids.len() }))
        }
        "add_to_playlist" => {
            let (pid, _) = owned_playlist(st, user_id, a.get("playlistId"))?;
            let ids = owned_track_ids(st, user_id, a.get("trackIds"));
            for tid in &ids {
                add_to_playlist(st, pid, *tid, None);
            }
            Ok(json!({ "playlistId": pid, "added": ids.len() }))
        }
        "download_song" => {
            let url = text(a, "url").trim().to_string();
            if url.is_empty() {
                return Err("Missing link".into());
            }
            import_url(st, user_id, &url, None).await.map_err(|e| e.message)
        }
        _ => Err(format!("Unknown action {name}")),
    }
}

async fn run_tool(st: &AppState, user_id: i64, name: &str, a: &Value, bypass: bool, pending_out: &mut Vec<Value>, done_out: &mut Vec<Value>) -> Value {
    let attempt = async {
        if let Some(read) = run_read(st, user_id, name, a).await {
            return read;
        }
        if !ACTIONS.contains(&name) {
            return Ok(json!({ "error": format!("There is no tool called {name}") }));
        }
        let description = describe(st, user_id, name, a)?;
        if bypass {
            let result = execute_action(st, user_id, name, a).await?;
            done_out.push(json!({ "description": description, "result": result }));
            return Ok(json!({ "ok": true, "result": result }));
        }
        let id = uuid();
        pending_map().insert(id.clone(), Pending { user_id, name: name.to_string(), args: a.clone(), description: description.clone(), at: Instant::now() });
        pending_out.push(json!({ "id": id, "description": description }));
        Ok(json!({ "status": "waiting_for_approval", "note": "Shown to the user with Approve and Reject buttons. Do not repeat it; say what you proposed." }))
    };
    attempt.await.unwrap_or_else(|e: String| json!({ "error": e }))
}

fn parse_args(raw: &str) -> Value {
    match serde_json::from_str::<Value>(if raw.is_empty() { "{}" } else { raw }) {
        Ok(v) if v.is_object() => v,
        _ => json!({}),
    }
}

async fn call_model(st: &AppState, messages: &[Value]) -> Res<Value> {
    if st.cfg.ai_key.is_empty() {
        return Err(AppError::new(503, "The assistant is not set up on this server yet (it needs a TUNO_AI_KEY)."));
    }
    let res = st
        .http
        .post(format!("{}/chat/completions", st.cfg.ai_url))
        .bearer_auth(&st.cfg.ai_key)
        .json(&json!({ "model": st.cfg.ai_model, "messages": messages, "tools": tools(), "tool_choice": "auto", "max_tokens": 1500 }))
        .timeout(Duration::from_secs(90))
        .send()
        .await
        .map_err(|_| AppError::new(502, "The assistant could not be reached. Try again in a moment."))?;
    let status = res.status();
    let body = res.text().await.unwrap_or_default();
    let data: Option<Value> = serde_json::from_str(&body).ok();
    let msg = data.as_ref().map(|d| d["choices"][0]["message"].clone()).filter(|m| m.is_object());
    match msg {
        Some(m) if status.is_success() => Ok(m),
        _ => {
            let why = data.as_ref().and_then(|d| d["error"]["message"].as_str().map(str::to_string)).unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
            Err(AppError::new(502, format!("The assistant service said: {why}")))
        }
    }
}

/// Runs one request: the model may call tools for several rounds, then answers in text. Proposed changes come back as `pending`.
pub async fn chat(st: &AppState, user_id: i64, history: Vec<(String, String)>) -> Res<Value> {
    sweep_pending();
    let bypass = get_user_setting(&st.db.lock(), user_id, "assistantBypass").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut convo: Vec<Value> = vec![json!({ "role": "system", "content": SYSTEM })];
    convo.extend(history.into_iter().map(|(role, content)| json!({ "role": role, "content": content })));
    let (mut pending_out, mut done_out) = (vec![], vec![]);

    for _ in 0..8 {
        let msg = call_model(st, &convo).await?;
        let calls = msg["tool_calls"].as_array().cloned().unwrap_or_default();
        let mut entry = json!({ "role": "assistant", "content": msg["content"].clone() });
        if !calls.is_empty() {
            entry["tool_calls"] = Value::Array(calls.clone());
        }
        convo.push(entry);
        if calls.is_empty() {
            let reply = msg["content"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Done.");
            return Ok(json!({ "reply": reply, "pending": pending_out, "done": done_out, "bypass": bypass }));
        }
        for call in &calls {
            let args = parse_args(call["function"]["arguments"].as_str().unwrap_or(""));
            let out = run_tool(st, user_id, call["function"]["name"].as_str().unwrap_or(""), &args, bypass, &mut pending_out, &mut done_out).await;
            let content: String = out.to_string().chars().take(20_000).collect();
            convo.push(json!({ "role": "tool", "tool_call_id": call["id"], "content": content }));
        }
    }
    Ok(json!({ "reply": "That took too many steps. Try a smaller request.", "pending": pending_out, "done": done_out, "bypass": bypass }))
}

/// Takes a waiting change out of the queue, if it belongs to this account.
fn take_pending(user_id: i64, id: &str) -> Res<Pending> {
    sweep_pending();
    let mut map = pending_map();
    match map.get(id) {
        Some(p) if p.user_id == user_id => Ok(map.remove(id).expect("checked above")),
        _ => Err(AppError::not_found("That change is no longer waiting for approval")),
    }
}

pub async fn approve_action(st: &AppState, user_id: i64, id: &str) -> Res<Value> {
    let p = take_pending(user_id, id)?;
    // The change was refused (a playlist that's gone, a link that won't download): say why, as a client error.
    let result = execute_action(st, user_id, &p.name, &p.args).await.map_err(AppError::bad_request)?;
    Ok(json!({ "ok": true, "description": p.description, "result": result }))
}

pub fn reject_action(user_id: i64, id: &str) -> Res<Value> {
    take_pending(user_id, id)?;
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_like_javascript() {
        assert_eq!(number(Some(&json!("5"))), Some(5.0));
        assert_eq!(number(Some(&json!(7))), Some(7.0));
        assert_eq!(number(Some(&json!("x"))), None);
        assert_eq!(clamp_int(Some(&json!(999)), 100, 1, 200), 200);
        assert_eq!(clamp_int(None, 100, 1, 200), 100);
    }

    #[test]
    fn uuids_look_right() {
        let u = uuid();
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
    }

    #[test]
    fn bad_arguments_become_an_empty_object() {
        assert_eq!(parse_args("not json"), json!({}));
        assert_eq!(parse_args(""), json!({}));
        assert_eq!(parse_args("[1]"), json!({}));
        assert_eq!(parse_args("{\"a\":1}"), json!({"a":1}));
    }
}
