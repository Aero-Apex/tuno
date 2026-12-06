//! Spotify audio can't be downloaded, so we only read metadata and match each song on YouTube Music.

use crate::{db::get_setting, services::soundcloud::UA, state::AppState};
use base64::{engine::general_purpose::STANDARD, Engine};
use regex::Regex;
use serde_json::{json, Value};
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

#[derive(Clone, Debug, Default)]
pub struct SpotifyTrack {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_sec: Option<f64>,
    /// The song's own artwork (its album cover), when Spotify gives one.
    pub cover: Option<String>,
}

#[derive(Clone, Debug)]
pub struct SpotifyCollection {
    /// "track", "album", "playlist" or "artist"
    pub kind: String,
    pub name: String,
    pub cover: Option<String>,
    pub tracks: Vec<SpotifyTrack>,
}

#[derive(Clone, Debug, Default)]
pub struct SpotifyCreds {
    pub client_id: Option<String>,
    pub client_secret: Option<String>,
}

pub fn creds(st: &AppState) -> SpotifyCreds {
    let v = get_setting(&st.db.lock(), "spotify").unwrap_or(Value::Null);
    let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string);
    SpotifyCreds { client_id: s("clientId"), client_secret: s("clientSecret") }
}

static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(^spotify:|open\.spotify\.com/|spotify\.link/)").unwrap());
static WEB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)open\.spotify\.com/(?:intl-[a-z-]+/)?(?:embed/)?(track|album|playlist|artist)/([A-Za-z0-9]+)").unwrap());
static URI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^spotify:(track|album|playlist|artist):([A-Za-z0-9]+)").unwrap());
static NEXT_DATA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?s)<script id="__NEXT_DATA__" type="application/json">(.*?)</script>"#).unwrap());
static SHORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)spotify\.link/").unwrap());

pub fn is_spotify_url(url: &str) -> bool {
    LINK.is_match(url)
}

async fn parse(st: &AppState, url: &str) -> Result<(String, String), String> {
    let mut url = url.to_string();
    if SHORT.is_match(&url) {
        // Short links redirect to the real open.spotify.com URL.
        let res = st.http.get(&url).header("user-agent", UA).send().await.map_err(|e| e.to_string())?;
        url = res.url().to_string();
    }
    let m = WEB.captures(&url).or_else(|| URI.captures(&url)).ok_or("Unsupported Spotify link. Use a track, album, playlist or artist link.")?;
    Ok((m[1].to_lowercase(), m[2].to_string()))
}

fn artists_joined(list: &Value, key: &str) -> String {
    let names: Vec<&str> = list.as_array().map(|a| a.iter().filter_map(|x| x[key].as_str()).collect()).unwrap_or_default();
    if names.is_empty() { "Unknown artist".into() } else { names.join(", ") }
}

fn string_of(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

async fn from_embed(st: &AppState, kind: &str, id: &str) -> Result<SpotifyCollection, String> {
    let res = st.http.get(format!("https://open.spotify.com/embed/{kind}/{id}")).header("user-agent", UA).send().await.map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("Spotify returned {}", res.status().as_u16()));
    }
    let html = res.text().await.map_err(|e| e.to_string())?;
    let data = NEXT_DATA.captures(&html).ok_or("Could not read Spotify page")?;
    let json: Value = serde_json::from_str(&data[1]).map_err(|_| "Could not read Spotify page".to_string())?;
    let entity = &json["props"]["pageProps"]["state"]["data"]["entity"];
    if entity.is_null() {
        return Err("Spotify item not found".into());
    }
    // The widest picture in visualIdentity, else the last cover-art source.
    let cover = entity["visualIdentity"]["image"]
        .as_array()
        .and_then(|imgs| imgs.iter().max_by_key(|i| i["maxWidth"].as_i64().unwrap_or(0)).and_then(|i| string_of(&i["url"])))
        .or_else(|| entity["coverArt"]["sources"].as_array().and_then(|s| s.last()).and_then(|s| string_of(&s["url"])));
    let name = string_of(&entity["name"]).or_else(|| string_of(&entity["title"]));

    if kind == "track" {
        let title = name.clone().unwrap_or_default();
        return Ok(SpotifyCollection {
            kind: "track".into(),
            name: title.clone(),
            cover,
            tracks: vec![SpotifyTrack {
                title,
                artist: artists_joined(&entity["artists"], "name"),
                duration_sec: entity["duration"].as_f64().filter(|d| *d > 0.0).map(|d| d / 1000.0),
                ..Default::default()
            }],
        });
    }
    let tracks = entity["trackList"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|t| SpotifyTrack {
                    title: t["title"].as_str().unwrap_or("").to_string(),
                    artist: string_of(&t["subtitle"]).unwrap_or_else(|| "Unknown artist".into()),
                    album: if kind == "album" { name.clone() } else { None },
                    duration_sec: t["duration"].as_f64().filter(|d| *d > 0.0).map(|d| d / 1000.0),
                    cover: None,
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(SpotifyCollection { kind: kind.into(), name: name.unwrap_or_else(|| "Spotify".into()), cover, tracks })
}

struct Token {
    value: String,
    expires: Instant,
}

static TOKEN: LazyLock<Mutex<Option<Token>>> = LazyLock::new(|| Mutex::new(None));

async fn api_token(st: &AppState, c: &SpotifyCreds) -> Result<String, String> {
    let mut slot = TOKEN.lock().await;
    if let Some(t) = slot.as_ref() {
        if t.expires > Instant::now() + Duration::from_secs(30) {
            return Ok(t.value.clone());
        }
    }
    let basic = STANDARD.encode(format!("{}:{}", c.client_id.clone().unwrap_or_default(), c.client_secret.clone().unwrap_or_default()));
    let res = st
        .http
        .post("https://accounts.spotify.com/api/token")
        .header("authorization", format!("Basic {basic}"))
        .form(&[("grant_type", "client_credentials")])
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("Spotify login failed ({}). Check the Client ID and Secret in Settings.", res.status().as_u16()));
    }
    let data: Value = res.json().await.map_err(|e| e.to_string())?;
    let value = data["access_token"].as_str().ok_or("Spotify login failed")?.to_string();
    let expires = Instant::now() + Duration::from_secs(data["expires_in"].as_u64().unwrap_or(3600));
    *slot = Some(Token { value: value.clone(), expires });
    Ok(value)
}

async fn api(st: &AppState, c: &SpotifyCreds, url: &str) -> Result<Value, String> {
    let full = if url.starts_with("http") { url.to_string() } else { format!("https://api.spotify.com/v1{url}") };
    let token = api_token(st, c).await?;
    let res = st.http.get(full).bearer_auth(token).send().await.map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("Spotify API {}", res.status().as_u16()));
    }
    res.json().await.map_err(|e| e.to_string())
}

fn map_api_track(t: &Value, album: Option<&str>, cover: Option<&str>) -> SpotifyTrack {
    SpotifyTrack {
        title: t["name"].as_str().unwrap_or("").to_string(),
        artist: artists_joined(&t["artists"], "name"),
        album: album.map(str::to_string).or_else(|| string_of(&t["album"]["name"])),
        duration_sec: t["duration_ms"].as_f64().filter(|d| *d > 0.0).map(|d| d / 1000.0),
        cover: cover.map(str::to_string).or_else(|| string_of(&t["album"]["images"][0]["url"])),
    }
}

/// Full playlists/albums through the Web API (no 100-track limit). Needs a free Spotify developer app.
async fn from_api(st: &AppState, kind: &str, id: &str, c: &SpotifyCreds) -> Result<SpotifyCollection, String> {
    match kind {
        "track" => {
            let t = api(st, c, &format!("/tracks/{id}")).await?;
            Ok(SpotifyCollection { kind: "track".into(), name: t["name"].as_str().unwrap_or("").into(), cover: string_of(&t["album"]["images"][0]["url"]), tracks: vec![map_api_track(&t, None, None)] })
        }
        "album" => {
            let a = api(st, c, &format!("/albums/{id}")).await?;
            let (name, cover) = (a["name"].as_str().unwrap_or("").to_string(), string_of(&a["images"][0]["url"]));
            let mut tracks: Vec<SpotifyTrack> = a["tracks"]["items"].as_array().map(|i| i.iter().map(|t| map_api_track(t, Some(&name), cover.as_deref())).collect()).unwrap_or_default();
            let mut next = string_of(&a["tracks"]["next"]);
            while let Some(url) = next {
                let page = api(st, c, &url).await?;
                tracks.extend(page["items"].as_array().into_iter().flatten().map(|t| map_api_track(t, Some(&name), cover.as_deref())));
                next = string_of(&page["next"]);
            }
            Ok(SpotifyCollection { kind: "album".into(), name, cover, tracks })
        }
        "playlist" => {
            let p = api(st, c, &format!("/playlists/{id}?fields=name,images,tracks.next,tracks.items(track(name,duration_ms,artists(name),album(name,images)))")).await?;
            let named = |i: &&Value| i["track"]["name"].as_str().map(|n| !n.is_empty()).unwrap_or(false);
            let mut tracks: Vec<SpotifyTrack> = p["tracks"]["items"].as_array().into_iter().flatten().filter(named).map(|i| map_api_track(&i["track"], None, None)).collect();
            let mut next = string_of(&p["tracks"]["next"]);
            while let Some(url) = next {
                let page = api(st, c, &url).await?;
                tracks.extend(page["items"].as_array().into_iter().flatten().filter(named).map(|i| map_api_track(&i["track"], None, None)));
                next = string_of(&page["next"]);
            }
            Ok(SpotifyCollection { kind: "playlist".into(), name: p["name"].as_str().unwrap_or("").into(), cover: string_of(&p["images"][0]["url"]), tracks })
        }
        _ => {
            let artist = api(st, c, &format!("/artists/{id}")).await?;
            let top = api(st, c, &format!("/artists/{id}/top-tracks?market=US")).await?;
            Ok(SpotifyCollection {
                kind: "artist".into(),
                name: format!("{} — Top tracks", artist["name"].as_str().unwrap_or("")),
                cover: string_of(&artist["images"][0]["url"]),
                tracks: top["tracks"].as_array().into_iter().flatten().map(|t| map_api_track(t, None, None)).collect(),
            })
        }
    }
}

/// Saved Spotify developer keys (Settings → Spotify, admin only).
pub fn has_keys(st: &AppState) -> bool {
    let c = creds(st);
    c.client_id.is_some() && c.client_secret.is_some()
}

/// Spotify downloads are an admin switch that only works once the developer keys are saved. A server that already has
/// keys starts with the switch on, so Spotify links keep working after an update; the admin can turn it off.
pub fn downloads_on(st: &AppState) -> bool {
    let keys = has_keys(st);
    let flag = get_setting(&st.db.lock(), "spotifyDownloads").and_then(|v| v.as_bool()).unwrap_or(keys);
    flag && keys
}

/// Tracks and playlists from Spotify's search. Needs the developer keys.
pub async fn search(st: &AppState, q: &str) -> Result<Vec<Value>, String> {
    let c = creds(st);
    if c.client_id.is_none() || c.client_secret.is_none() {
        return Err("Add your Spotify Client ID and Secret in Settings to search Spotify.".into());
    }
    let qs = url::form_urlencoded::Serializer::new(String::new()).append_pair("q", q).append_pair("type", "track,playlist").append_pair("limit", "10").finish();
    let data = api(st, &c, &format!("/search?{qs}")).await?;
    let mut out = vec![];
    for t in data["tracks"]["items"].as_array().into_iter().flatten().filter(|t| !t.is_null()) {
        let id = t["id"].as_str().unwrap_or("");
        out.push(json!({
            "kind": "track", "id": id,
            "url": string_of(&t["external_urls"]["spotify"]).unwrap_or_else(|| format!("https://open.spotify.com/track/{id}")),
            "title": t["name"], "artist": artists_joined(&t["artists"], "name"), "album": string_of(&t["album"]["name"]),
            "duration": t["duration_ms"].as_f64().filter(|d| *d > 0.0).map(|d| d / 1000.0),
            "thumbnail": string_of(&t["album"]["images"][0]["url"]),
        }));
    }
    for p in data["playlists"]["items"].as_array().into_iter().flatten().filter(|p| !p.is_null()) {
        let id = p["id"].as_str().unwrap_or("");
        out.push(json!({
            "kind": "playlist", "id": id,
            "url": string_of(&p["external_urls"]["spotify"]).unwrap_or_else(|| format!("https://open.spotify.com/playlist/{id}")),
            "title": p["name"], "artist": string_of(&p["owner"]["display_name"]).unwrap_or_else(|| "Spotify".into()),
            "thumbnail": string_of(&p["images"][0]["url"]),
        }));
    }
    Ok(out)
}

pub async fn resolve(st: &AppState, url: &str) -> Result<SpotifyCollection, String> {
    let (kind, id) = parse(st, url).await?;
    let c = creds(st);
    if c.client_id.is_some() && c.client_secret.is_some() {
        if let Ok(col) = from_api(st, &kind, &id, &c).await {
            return Ok(col);
        }
        // Editorial playlists are blocked for API apps; the embed page still works for those.
    }
    let mut result = from_embed(st, &kind, &id).await?;
    if result.kind == "artist" {
        result.name = format!("{} — Top tracks", result.name);
    }
    Ok(result)
}
