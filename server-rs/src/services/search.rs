//! Searching YouTube Music, YouTube, SoundCloud, Spotify and the account's own library, plus matching a song known only
//! by its metadata to a downloadable upload (Spotify audio is DRM-protected, so its songs are found elsewhere).
//!
//! YouTube and YouTube Music are searched through the same public InnerTube endpoints their websites use.

use crate::{
    db::TrackRow,
    services::{
        metadata::{clean_meta, norm, similarity, strip_topic, RawMeta},
        soundcloud, spotify,
        ytdlp::{best_thumb, run_ytdlp, ytdlp_error},
    },
    state::AppState,
};
use futures_util::future::join_all;
use regex::Regex;
use rusqlite::params;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

pub const SOURCES: [&str; 5] = ["youtube", "ytmusic", "soundcloud", "spotify", "library"];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub key: String,
    pub source: String,
    pub kind: String,
    pub url: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration: Option<f64>,
    pub thumbnail: Option<String>,
    /// Library track id when this result is already downloaded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<i64>,
}

impl SearchResult {
    fn new(key: String, source: &str, kind: &str, url: String, title: String, artist: String) -> Self {
        SearchResult { key, source: source.into(), kind: kind.into(), url, title, artist, album: None, duration: None, thumbnail: None, track_id: None }
    }
}

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";
const TTL: Duration = Duration::from_secs(300);

static CACHE: LazyLock<Mutex<HashMap<String, (Instant, Vec<SearchResult>)>>> = LazyLock::new(Default::default);

fn cache_get(key: &str) -> Option<Vec<SearchResult>> {
    let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.get(key).filter(|(at, _)| at.elapsed() < TTL).map(|(_, data)| data.clone())
}

fn cache_put(key: String, data: Vec<SearchResult>) {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.insert(key, (Instant::now(), data));
    while cache.len() > 300 {
        let Some(oldest) = cache.iter().min_by_key(|(_, (at, _))| *at).map(|(k, _)| k.clone()) else { break };
        cache.remove(&oldest);
    }
}

// ---- InnerTube (YouTube / YouTube Music) ----

/// YT Music search filters (the `params` its website sends for "Songs", "Albums" and "Community playlists").
const YTM_SONGS: &str = "EgWKAQIIAWoMEA4QChADEAQQCRAF";
const YTM_ALBUMS: &str = "EgWKAQIYAWoMEA4QChADEAQQCRAF";
const YTM_PLAYLISTS: &str = "EgeKAQQoAEABagwQDhAKEAMQBBAJEAU%3D";
const YT_VIDEOS: &str = "EgIQAQ%3D%3D";

async fn innertube(st: &AppState, music: bool, query: &str, params: &str) -> Result<Value, String> {
    let (host, name, version, origin) = if music {
        ("music.youtube.com", "WEB_REMIX", "1.20250310.01.00", "https://music.youtube.com")
    } else {
        ("www.youtube.com", "WEB", "2.20250310.01.00", "https://www.youtube.com")
    };
    // `params` is already URL-encoded in the constants above; the API wants it decoded in the JSON body.
    let params = percent_encoding::percent_decode_str(params).decode_utf8_lossy().into_owned();
    let body = json!({
        "context": { "client": { "clientName": name, "clientVersion": version, "hl": "en", "gl": "US" } },
        "query": query,
        "params": params,
    });
    let res = st
        .http
        .post(format!("https://{host}/youtubei/v1/search?prettyPrint=false"))
        .header("origin", origin)
        .header("user-agent", UA)
        .json(&body)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !res.status().is_success() {
        return Err(format!("YouTube returned {}", res.status().as_u16()));
    }
    res.json().await.map_err(|e| e.to_string())
}

/// The list items of the first results shelf of a YT Music search.
fn ytm_items(data: &Value) -> Vec<&Value> {
    let sections = data["contents"]["tabbedSearchResultsRenderer"]["tabs"][0]["tabRenderer"]["content"]["sectionListRenderer"]["contents"].as_array();
    sections
        .into_iter()
        .flatten()
        .find_map(|s| s["musicShelfRenderer"]["contents"].as_array())
        .map(|items| items.iter().map(|i| &i["musicResponsiveListItemRenderer"]).filter(|i| i.is_object()).collect())
        .unwrap_or_default()
}

/// The text runs of one of an item's columns.
fn runs(item: &Value, column: usize) -> &[Value] {
    item["flexColumns"][column]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// A subtitle's runs split at the " • " separators, each part joined back into text.
fn subtitle_parts(item: &Value) -> Vec<(String, Vec<String>)> {
    let mut parts: Vec<(String, Vec<String>)> = vec![];
    let mut cur = (String::new(), Vec::<String>::new());
    for run in runs(item, 1) {
        let text = run["text"].as_str().unwrap_or("");
        if text.trim() == "•" {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.0.push_str(text);
            if run["navigationEndpoint"].is_object() {
                cur.1.push(text.to_string());
            }
        }
    }
    parts.push(cur);
    parts
}

fn parse_clock(s: &str) -> Option<f64> {
    let nums: Vec<f64> = s.trim().split(':').map(|p| p.parse::<f64>()).collect::<Result<_, _>>().ok()?;
    (!nums.is_empty() && nums.len() <= 3).then(|| nums.iter().fold(0.0, |acc, n| acc * 60.0 + n))
}

static YTM_SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"=w\d+-h\d+").unwrap());

/// YT Music thumbnails come tiny; ask for a bigger square.
fn big_ytm_thumb(item: &Value) -> Option<String> {
    let url = item["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"][0]["url"].as_str()?;
    Some(YTM_SIZE.replace(url, "=w544-h544").into_owned())
}

fn first_run_text(item: &Value, column: usize) -> Option<String> {
    runs(item, column).first().and_then(|r| r["text"].as_str()).map(str::to_string)
}

fn ytm_songs(data: &Value) -> Vec<SearchResult> {
    let mut out = vec![];
    for item in ytm_items(data) {
        let Some(id) = item["playlistItemData"]["videoId"].as_str() else { continue };
        let parts = subtitle_parts(item);
        let (artist_text, artist_links) = parts.first().cloned().unwrap_or_default();
        let artist = if !artist_links.is_empty() { artist_links.join(", ") } else { artist_text };
        let duration = parts.last().and_then(|(t, _)| parse_clock(t));
        let album = if parts.len() >= 3 { Some(parts[1].0.clone()).filter(|a| !a.is_empty()) } else { None };
        let mut r = SearchResult::new(
            format!("ytm:{id}"),
            "ytmusic",
            "track",
            format!("https://music.youtube.com/watch?v={id}"),
            first_run_text(item, 0).unwrap_or_else(|| "Untitled".into()),
            if artist.is_empty() { "Unknown artist".into() } else { artist },
        );
        r.album = album;
        r.duration = duration;
        r.thumbnail = big_ytm_thumb(item);
        out.push(r);
    }
    out
}

fn ytm_albums(data: &Value) -> Vec<SearchResult> {
    let mut out = vec![];
    for item in ytm_items(data).into_iter().take(8) {
        let Some(id) = item["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str() else { continue };
        let parts = subtitle_parts(item);
        // "Album • Daft Punk • 2013"
        let artist = parts.get(1).map(|p| p.0.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| "Unknown artist".into());
        let mut r = SearchResult::new(
            format!("ytm-album:{id}"),
            "ytmusic",
            "album",
            format!("https://music.youtube.com/browse/{id}"),
            first_run_text(item, 0).unwrap_or_else(|| "Untitled album".into()),
            artist,
        );
        r.album = parts.get(2).map(|p| p.0.clone()).filter(|y| !y.is_empty());
        r.thumbnail = big_ytm_thumb(item);
        out.push(r);
    }
    out
}

fn ytm_playlists(data: &Value) -> Vec<SearchResult> {
    let mut out = vec![];
    for item in ytm_items(data).into_iter().take(8) {
        let Some(id) = item["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str() else { continue };
        let list_id = id.strip_prefix("VL").unwrap_or(id);
        let parts = subtitle_parts(item);
        // Community playlists read "Author • 5.9M views", YouTube's own "YouTube Music • 35 songs".
        let author = parts.first().map(|p| p.0.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| "YouTube Music".into());
        let mut r = SearchResult::new(
            format!("ytm-playlist:{list_id}"),
            "ytmusic",
            "playlist",
            format!("https://music.youtube.com/playlist?list={list_id}"),
            first_run_text(item, 0).unwrap_or_else(|| "Untitled playlist".into()),
            author,
        );
        r.thumbnail = big_ytm_thumb(item);
        out.push(r);
    }
    out
}

async fn search_ytmusic(st: &AppState, q: &str) -> Result<Vec<SearchResult>, String> {
    let (songs, albums, playlists) = tokio::join!(
        innertube(st, true, q, YTM_SONGS),
        innertube(st, true, q, YTM_ALBUMS),
        innertube(st, true, q, YTM_PLAYLISTS),
    );
    // Songs are the point of the search: if they fail, the whole search fails (albums and playlists are a bonus).
    let mut out = ytm_songs(&songs?);
    if let Ok(a) = albums {
        out.extend(ytm_albums(&a));
    }
    if let Ok(p) = playlists {
        out.extend(ytm_playlists(&p));
    }
    Ok(out)
}

async fn search_youtube(st: &AppState, q: &str) -> Result<Vec<SearchResult>, String> {
    let data = innertube(st, false, q, YT_VIDEOS).await?;
    let sections = data["contents"]["twoColumnSearchResultsRenderer"]["primaryContents"]["sectionListRenderer"]["contents"].as_array();
    let mut out = vec![];
    for v in sections.into_iter().flatten().flat_map(|s| s["itemSectionRenderer"]["contents"].as_array().into_iter().flatten()).filter_map(|c| c.get("videoRenderer")) {
        let Some(id) = v["videoId"].as_str() else { continue };
        let title = v["title"]["runs"][0]["text"].as_str().map(str::to_string);
        let uploader = v["ownerText"]["runs"][0]["text"].as_str().map(str::to_string);
        let (title, artist) = clean_meta(&RawMeta { title, uploader, ..Default::default() });
        let mut r = SearchResult::new(format!("yt:{id}"), "youtube", "track", format!("https://www.youtube.com/watch?v={id}"), title, artist);
        r.duration = v["lengthText"]["simpleText"].as_str().and_then(parse_clock);
        r.thumbnail = Some(v["thumbnail"]["thumbnails"][0]["url"].as_str().map(str::to_string).unwrap_or_else(|| format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")));
        out.push(r);
    }
    Ok(out)
}

// ---- SoundCloud, Spotify ----

async fn search_soundcloud(st: &AppState, q: &str) -> Result<Vec<SearchResult>, String> {
    match soundcloud::search(st, q, 20).await {
        Ok(tracks) => Ok(tracks
            .into_iter()
            .map(|t| {
                let artist = (t.artist != t.uploader).then(|| t.artist.clone());
                let (title, artist) = clean_meta(&RawMeta { title: Some(t.title.clone()), artist, uploader: Some(t.uploader.clone()), ..Default::default() });
                let mut r = SearchResult::new(format!("sc:{}", t.id), "soundcloud", "track", t.url.clone(), title, artist);
                r.duration = (t.duration > 0.0).then_some(t.duration);
                r.thumbnail = t.artwork.clone();
                r
            })
            .collect()),
        Err(_) => search_soundcloud_ytdlp(st, q).await,
    }
}

/// Slow fallback if SoundCloud's web API changes.
async fn search_soundcloud_ytdlp(st: &AppState, q: &str) -> Result<Vec<SearchResult>, String> {
    let args = vec!["-J".into(), "--flat-playlist".into(), "--no-warnings".into(), format!("scsearch20:{q}")];
    let res = run_ytdlp(st, args, None, Some(Duration::from_secs(45)), |_| {}).await.map_err(|e| e.to_string())?;
    if res.code != 0 {
        return Err(ytdlp_error(&res.stderr));
    }
    let data: Value = serde_json::from_str(&res.stdout).map_err(|e| e.to_string())?;
    let mut out = vec![];
    for e in data["entries"].as_array().into_iter().flatten() {
        let Some(id) = e["id"].as_str().map(str::to_string).or_else(|| e["id"].as_i64().map(|i| i.to_string())) else { continue };
        let s = |k: &str| e[k].as_str().filter(|v| !v.is_empty()).map(str::to_string);
        let meta = RawMeta {
            title: s("title"),
            track: s("track"),
            artists: e["artists"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()),
            uploader: s("uploader"),
            ..Default::default()
        };
        let (title, artist) = clean_meta(&meta);
        let url = s("webpage_url").or_else(|| s("url")).unwrap_or_default();
        let mut r = SearchResult::new(format!("sc:{id}"), "soundcloud", "track", url, title, artist);
        r.duration = e["duration"].as_f64();
        r.thumbnail = best_thumb(e.get("thumbnails"), None).map(|t| t.replace("-original.", "-t500x500."));
        out.push(r);
    }
    Ok(out)
}

/// Spotify's tracks and playlists. Tracks can't be streamed, so they're only ever downloaded (and only when downloads are on).
async fn search_spotify(st: &AppState, q: &str) -> Result<Vec<SearchResult>, String> {
    let hits = spotify::search(st, q).await?;
    Ok(hits
        .iter()
        .map(|h| {
            let s = |k: &str| h[k].as_str().unwrap_or("").to_string();
            let playlist = h["kind"] == "playlist";
            let mut r = SearchResult::new(
                format!("sp{}:{}", if playlist { "-pl" } else { "" }, s("id")),
                "spotify",
                if playlist { "playlist" } else { "track" },
                s("url"),
                s("title"),
                s("artist"),
            );
            r.album = h["album"].as_str().map(str::to_string);
            r.duration = h["duration"].as_f64();
            r.thumbnail = h["thumbnail"].as_str().map(str::to_string);
            r
        })
        .collect())
}

// ---- The account's own library ----

fn like_pattern(q: &str) -> String {
    format!("%{}%", q.replace(['%', '_'], ""))
}

/// Playlists in this account's library whose name matches. Clicking one opens it instead of downloading.
fn search_library_playlists(st: &AppState, q: &str, user_id: i64) -> Vec<SearchResult> {
    let conn = st.db.lock();
    let Ok(mut stmt) = conn.prepare(
        "SELECT p.id, p.name, p.cover_url, COUNT(pt.track_id) AS songs FROM playlists p
         LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
         WHERE p.user_id = ? AND p.name LIKE ? GROUP BY p.id ORDER BY p.updated_at DESC LIMIT 30",
    ) else {
        return vec![];
    };
    let rows = stmt
        .query_map(params![user_id, like_pattern(q)], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, i64>(3)?)))
        .map(|rows| rows.flatten().collect::<Vec<_>>())
        .unwrap_or_default();
    rows.into_iter()
        .map(|(id, name, cover, songs)| {
            let mut r = SearchResult::new(
                format!("libpl:{id}"),
                "library",
                "playlist",
                format!("/playlist/{id}"),
                name,
                format!("{songs} {}", if songs == 1 { "song" } else { "songs" }),
            );
            r.thumbnail = cover;
            r
        })
        .collect()
}

fn search_library(st: &AppState, q: &str, user_id: i64) -> Vec<SearchResult> {
    let like = like_pattern(q);
    let conn = st.db.lock();
    let Ok(mut stmt) = conn.prepare(
        "SELECT * FROM tracks WHERE user_id = ? AND (title LIKE ? OR artist LIKE ? OR album LIKE ?) ORDER BY play_count DESC, added_at DESC LIMIT 50",
    ) else {
        return vec![];
    };
    let rows: Vec<TrackRow> = stmt
        .query_map(params![user_id, like, like, like], TrackRow::from_row)
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default();
    rows.into_iter()
        .map(|t| {
            let mut r = SearchResult::new(format!("lib:{}", t.id), "library", "track", t.source_url.clone(), t.title.clone(), t.artist.clone());
            r.album = t.album.clone();
            r.duration = t.duration;
            r.thumbnail = t.cover_path.as_ref().map(|_| format!("/api/cover/{}?v={}", t.id, t.added_at));
            r.track_id = Some(t.id);
            r
        })
        .collect()
}

/// Marks results that are already in this account's library.
fn mark_owned(st: &AppState, results: Vec<SearchResult>, user_id: i64) -> Vec<SearchResult> {
    let conn = st.db.lock();
    results
        .into_iter()
        .map(|mut r| {
            if r.kind != "track" || r.source == "library" {
                return r;
            }
            let id = r.key.split(':').nth(1).unwrap_or("").to_string();
            let src = if r.source == "soundcloud" { "soundcloud" } else { "youtube" };
            let found: Option<i64> =
                conn.query_row("SELECT id FROM tracks WHERE user_id = ? AND source = ? AND source_id = ?", params![user_id, src, id], |row| row.get(0)).ok();
            // Songs the account owns carry their id; the rest get an explicit "no" so apps can tell "checked" from "unknown".
            r.track_id = found;
            r
        })
        .collect()
}

/// Searches a source. With a user id, results already in that account's library are marked (and "library" searches it).
pub async fn search(st: &AppState, q: &str, source: &str, user_id: Option<i64>) -> Result<Vec<SearchResult>, String> {
    let q = q.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    if source == "library" {
        return Ok(match user_id {
            Some(uid) => {
                let mut r = search_library(st, q, uid);
                r.extend(search_library_playlists(st, q, uid));
                r
            }
            None => vec![],
        });
    }
    let key = format!("{source}:{}", q.to_lowercase());
    let results = match cache_get(&key) {
        Some(hit) => hit,
        None => {
            let run = || async {
                match source {
                    "ytmusic" => search_ytmusic(st, q).await,
                    "youtube" => search_youtube(st, q).await,
                    "spotify" => search_spotify(st, q).await,
                    _ => search_soundcloud(st, q).await,
                }
            };
            let data = match run().await {
                Ok(d) => d,
                // A YouTube request can fail transiently; try once more before giving up.
                Err(_) if matches!(source, "ytmusic" | "youtube") => run().await?,
                Err(e) => return Err(e),
            };
            cache_put(key, data.clone());
            data
        }
    };
    Ok(match user_id {
        Some(uid) => mark_owned(st, results, uid),
        None => results,
    })
}

// ---- Matching a song by its metadata ----

/// Words that mark a different version of a song; a match should agree on these.
const VERSION_TAGS: [&str; 13] = ["slowed", "reverb", "sped", "nightcore", "remix", "live", "acoustic", "instrumental", "karaoke", "cover", "8d", "boosted", "phonk"];
const EXTRA_FILLER: [&str; 12] = ["up", "ultra", "super", "bass", "edit", "version", "mix", "radio", "extended", "remaster", "remastered", "official"];
const MORE_FILLER: [&str; 5] = ["audio", "video", "lyrics", "feat", "ft"];

fn is_filler(t: &str) -> bool {
    VERSION_TAGS.contains(&t) || EXTRA_FILLER.contains(&t) || MORE_FILLER.contains(&t) || t == "prod"
}

fn token_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || ('\u{0400}'..='\u{04ff}').contains(&c) || ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c)
}

fn tokens(s: &str) -> Vec<String> {
    use unicode_normalization::UnicodeNormalization;
    let folded: String = s.to_lowercase().nfkd().filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect();
    folded.split(|c: char| !token_char(c)).filter(|t| !t.is_empty()).map(str::to_string).collect()
}

static FEAT_TAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(feat|ft)\.?\s.*$").unwrap());

fn core_tokens(s: &str) -> Vec<String> {
    tokens(&FEAT_TAIL.replace(s, "")).into_iter().filter(|t| !is_filler(t)).collect()
}

fn tags(s: &str) -> HashSet<String> {
    tokens(s).into_iter().filter(|t| VERSION_TAGS.contains(&t.as_str())).collect()
}

static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*[(\[].*?[)\]]").unwrap());
static VERSION_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s+[-–—]\s+(slowed|sped up|reverb|nightcore|remix|live|acoustic|instrumental|remaster(ed)?|radio edit|extended).*$").unwrap()
});
static ARTIST_SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i),|&| x ").unwrap());

/// Strips "- Slowed", "(feat. X)", "[Remix]" etc. to get the bare song name.
pub fn core_title(title: &str) -> String {
    VERSION_SUFFIX.replace(&BRACKETS.replace_all(title, ""), "").trim().to_string()
}

#[derive(Clone, Debug)]
pub struct SongMatch {
    pub url: String,
    pub id: String,
    /// "youtube" or "soundcloud"
    pub source: String,
    pub title: String,
    pub thumbnail: Option<String>,
    pub score: f64,
}

pub struct Want<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub duration: Option<f64>,
}

/// 0–1 confidence that a search result is the song described by Spotify-style metadata.
pub fn score_match(want: &Want, r: &SearchResult) -> f64 {
    let want_core = core_tokens(want.title);
    let have_text = format!("{} {}", r.title, r.artist);
    let have: HashSet<String> = tokens(&have_text).into_iter().collect();
    let coverage = if want_core.is_empty() { 0.0 } else { want_core.iter().filter(|t| have.contains(*t)).count() as f64 / want_core.len() as f64 };
    let title = 0.7 * coverage + 0.3 * similarity(want.title, &r.title);

    let artists: Vec<String> = ARTIST_SPLIT.split(want.artist).map(norm).filter(|a| !a.is_empty()).collect();
    let have_artist = norm(&format!("{} {}", strip_topic(&r.artist), r.title));
    let artist = if artists.iter().any(|a| have_artist.contains(a.as_str())) { 1.0 } else { similarity(want.artist, &r.artist) };

    let mut duration = 0.5;
    if let (Some(w), Some(h)) = (want.duration.filter(|d| *d != 0.0), r.duration.filter(|d| *d != 0.0)) {
        let diff = (w - h).abs();
        duration = if diff <= 3.0 { 1.0 } else { (1.0 - (diff - 3.0) / 20.0).max(0.0) };
    }

    // "Slowed" should match "Slowed", not the original (and vice versa).
    let (a, b) = (tags(want.title), tags(&have_text));
    let penalty = (a.difference(&b).count() + b.difference(&a).count()) as f64 * 0.1;

    let bonus = if r.source == "ytmusic" { 0.03 } else { 0.0 };
    title * 0.4 + artist * 0.3 + duration * 0.3 - penalty.min(0.3) + bonus
}

const ACCEPT: f64 = 0.6;
const CONFIDENT: f64 = 0.82;

fn to_match(r: &SearchResult, score: f64) -> SongMatch {
    SongMatch {
        url: r.url.clone(),
        id: r.key.split(':').nth(1).unwrap_or("").to_string(),
        source: if r.source == "soundcloud" { "soundcloud".into() } else { "youtube".into() },
        title: format!("{} - {}", r.artist, r.title),
        thumbnail: r.thumbnail.clone(),
        score,
    }
}

/// Finds a downloadable upload for a song known only by metadata (used for Spotify, whose audio is DRM-protected).
/// Tries YT Music first; if that isn't a confident match, searches YT Music, YouTube and SoundCloud with a few query
/// variants and takes the best-scoring result.
pub async fn match_song(st: &AppState, title: &str, artist: &str, duration: Option<f64>, skip_soundcloud: bool) -> Option<SongMatch> {
    let want = Want { title, artist, duration };
    let main_artist = artist.split(',').next().unwrap_or("").trim();
    let core = core_title(title);
    let mut queries: Vec<String> = vec![];
    for q in [format!("{main_artist} {title}"), format!("{main_artist} {core}"), title.to_string()] {
        if !queries.contains(&q) {
            queries.push(q);
        }
    }

    let best = |results: &[SearchResult]| -> Option<(SearchResult, f64)> {
        results
            .iter()
            .filter(|r| r.kind == "track" && r.source != "library")
            .map(|r| (r.clone(), score_match(&want, r)))
            .max_by(|x, y| x.1.partial_cmp(&y.1).unwrap_or(std::cmp::Ordering::Equal))
    };

    let first_results = search(st, &queries[0], "ytmusic", None).await.unwrap_or_default();
    let first = best(&first_results);
    if let Some((r, s)) = &first {
        if *s >= CONFIDENT {
            return Some(to_match(r, *s));
        }
    }

    let mut jobs = vec![];
    for q in &queries {
        for source in ["ytmusic", "youtube", "soundcloud"] {
            if *q == queries[0] && source == "ytmusic" {
                continue;
            }
            if source == "soundcloud" && skip_soundcloud {
                continue;
            }
            jobs.push((q.clone(), source));
        }
    }
    let all: Vec<SearchResult> =
        join_all(jobs.iter().map(|(q, source)| async move { search(st, q, source, None).await.unwrap_or_default() })).await.into_iter().flatten().collect();
    let mut pool = first.map(|(r, _)| vec![r]).unwrap_or_default();
    pool.extend(all);
    let (r, s) = best(&pool)?;
    (s >= ACCEPT).then(|| to_match(&r, s))
}

/// Finds a song when all we have is the words of its name, with no way to tell artist from title (the
/// "Alximo-paparazzi-dubstep" of a Genius link). The best result contains every word and as few extras as possible.
pub async fn match_words(st: &AppState, words: &[String]) -> Option<SongMatch> {
    let query = words.join(" ");
    let mut want: Vec<String> = vec![];
    for t in tokens(&query) {
        if !want.contains(&t) {
            want.push(t);
        }
    }
    if want.is_empty() {
        return None;
    }
    let want_tags = tags(&query);
    let lists = join_all(["ytmusic", "youtube", "soundcloud"].map(|src| {
        let q = query.clone();
        async move { search(st, &q, src, None).await.unwrap_or_default() }
    }))
    .await;

    let mut best: Option<(SearchResult, f64)> = None;
    for r in lists.into_iter().flatten() {
        if r.kind != "track" || r.source == "library" {
            continue;
        }
        let have = tokens(&format!("{} {}", r.title, r.artist));
        let have_set: HashSet<&String> = have.iter().collect();
        let coverage = want.iter().filter(|t| have_set.contains(t)).count() as f64 / want.len() as f64;
        if coverage < 0.8 {
            continue;
        }
        let extras = have.iter().filter(|t| !want.contains(t) && !is_filler(t)).count() as f64;
        // "slowed", "cover"... unless the link says so
        let penalty = tags(&r.title).iter().filter(|t| !want_tags.contains(*t)).count() as f64 * 0.15;
        let s = coverage - (extras * 0.03).min(0.3) - penalty.min(0.3) + if r.source == "ytmusic" { 0.05 } else { 0.0 };
        if best.as_ref().map(|(_, b)| s > *b).unwrap_or(true) {
            best = Some((r, s));
        }
    }
    let (r, s) = best?;
    (s >= 0.6).then(|| to_match(&r, s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(source: &str, title: &str, artist: &str, duration: f64) -> SearchResult {
        let mut r = SearchResult::new("yt:abc".into(), source, "track", "https://x".into(), title.into(), artist.into());
        r.duration = Some(duration);
        r
    }

    #[test]
    fn core_title_strips_versions() {
        assert_eq!(core_title("Get Lucky (feat. Pharrell Williams)"), "Get Lucky");
        assert_eq!(core_title("Song - Slowed + Reverb"), "Song");
    }

    #[test]
    fn exact_song_scores_high_and_wrong_version_lower() {
        let want = Want { title: "Get Lucky", artist: "Daft Punk", duration: Some(248.0) };
        let exact = score_match(&want, &result("ytmusic", "Get Lucky", "Daft Punk", 249.0));
        let slowed = score_match(&want, &result("youtube", "Get Lucky (Slowed + Reverb)", "Daft Punk", 249.0));
        let other = score_match(&want, &result("youtube", "Something Else", "Someone", 120.0));
        assert!(exact >= CONFIDENT, "exact scored {exact}");
        assert!(slowed < exact);
        assert!(other < ACCEPT, "other scored {other}");
    }

    #[test]
    fn parses_clock_times() {
        assert_eq!(parse_clock("4:09"), Some(249.0));
        assert_eq!(parse_clock("1:02:03"), Some(3723.0));
        assert_eq!(parse_clock("Album"), None);
    }

    #[test]
    fn tokens_fold_accents_and_split() {
        assert_eq!(tokens("Beyoncé – Halo!"), ["beyonce", "halo"]);
    }
}
