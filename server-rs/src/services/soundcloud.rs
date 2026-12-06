//! Fast SoundCloud search through the same public api-v2 the soundcloud.com website uses (~0.5 s instead of ~8 s for
//! spawning yt-dlp). The website's client_id is read from its JS bundle and cached; it is refreshed automatically when
//! SoundCloud rotates it.

use crate::state::AppState;
use regex::Regex;
use serde_json::Value;
use std::{sync::LazyLock, time::Duration};
use tokio::sync::Mutex;

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";
const TIMEOUT: Duration = Duration::from_secs(10);

static CLIENT_ID: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));
static SCRIPT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<script[^>]+src="(https://a-v2\.sndcdn\.com/assets/[^"]+\.js)""#).unwrap());
static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"client_id\s*:\s*"([0-9a-zA-Z]{32})""#).unwrap());

async fn get_text(st: &AppState, url: &str) -> Result<String, String> {
    let res = st.http.get(url).header("user-agent", UA).timeout(TIMEOUT).send().await.map_err(|e| e.to_string())?;
    res.text().await.map_err(|e| e.to_string())
}

async fn fetch_client_id(st: &AppState) -> Result<String, String> {
    // Bounded: a stalled SoundCloud must fail fast, not hold the search open until a proxy gives up.
    let html = get_text(st, "https://soundcloud.com/").await?;
    let scripts: Vec<String> = SCRIPT.captures_iter(&html).map(|c| c[1].to_string()).collect();
    // The id usually lives in one of the last bundles.
    for src in scripts.iter().rev() {
        let js = get_text(st, src).await?;
        if let Some(m) = ID.captures(&js) {
            return Ok(m[1].to_string());
        }
    }
    Err("Could not find SoundCloud client id".into())
}

async fn client_id(st: &AppState, fresh: bool) -> Result<String, String> {
    let mut slot = CLIENT_ID.lock().await;
    if fresh || slot.is_none() {
        *slot = None;
        *slot = Some(fetch_client_id(st).await?);
    }
    Ok(slot.clone().unwrap_or_default())
}

#[derive(Clone, Debug)]
pub struct ScTrack {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub uploader: String,
    pub duration: f64,
    pub url: String,
    pub artwork: Option<String>,
}

fn map_track(t: &Value, use_avatar: bool) -> ScTrack {
    let s = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let artwork = s(&t["artwork_url"]).or_else(|| if use_avatar { s(&t["user"]["avatar_url"]) } else { None }).map(|u| u.replace("-large.", "-t500x500."));
    ScTrack {
        id: t["id"].as_i64().unwrap_or(0),
        title: t["title"].as_str().unwrap_or("").to_string(),
        artist: s(&t["publisher_metadata"]["artist"]).or_else(|| s(&t["user"]["username"])).unwrap_or_else(|| "Unknown artist".into()),
        uploader: t["user"]["username"].as_str().unwrap_or("").to_string(),
        duration: t["full_duration"].as_f64().or_else(|| t["duration"].as_f64()).unwrap_or(0.0) / 1000.0,
        url: t["permalink_url"].as_str().unwrap_or("").to_string(),
        artwork,
    }
}

/// Title/artist/length of one track by id, e.g. to find a DRM-protected song elsewhere.
pub async fn get_track(st: &AppState, id: &str) -> Option<ScTrack> {
    for attempt in 0..2 {
        let cid = client_id(st, attempt > 0).await.ok()?;
        let url = format!("https://api-v2.soundcloud.com/tracks/{}?client_id={cid}", percent_encoding::utf8_percent_encode(id, percent_encoding::NON_ALPHANUMERIC));
        let res = st.http.get(&url).header("user-agent", UA).timeout(TIMEOUT).send().await.ok()?;
        if matches!(res.status().as_u16(), 401 | 403) {
            continue;
        }
        if !res.status().is_success() {
            return None;
        }
        let t: Value = res.json().await.ok()?;
        return Some(map_track(&t, false));
    }
    None
}

pub async fn search(st: &AppState, q: &str, limit: usize) -> Result<Vec<ScTrack>, String> {
    for attempt in 0..2 {
        let cid = client_id(st, attempt > 0).await?;
        let url = format!(
            "https://api-v2.soundcloud.com/search/tracks?q={}&limit={limit}&client_id={cid}",
            percent_encoding::utf8_percent_encode(q, percent_encoding::NON_ALPHANUMERIC)
        );
        let res = st.http.get(&url).header("user-agent", UA).timeout(TIMEOUT).send().await.map_err(|e| e.to_string())?;
        if matches!(res.status().as_u16(), 401 | 403) {
            continue; // client id rotated
        }
        if !res.status().is_success() {
            return Err(format!("SoundCloud returned {}", res.status().as_u16()));
        }
        let data: Value = res.json().await.map_err(|e| e.to_string())?;
        return Ok(data["collection"]
            .as_array()
            .map(|a| a.iter().filter(|t| t["kind"] == "track" && t["permalink_url"].as_str().map(|u| !u.is_empty()).unwrap_or(false)).map(|t| map_track(t, true)).collect())
            .unwrap_or_default());
    }
    Err("SoundCloud rejected the request".into())
}
