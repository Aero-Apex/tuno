//! Turns messy upload titles ("Artist - Song (Official Video) [HD]") into clean title/artist pairs.

use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};
use unicode_normalization::UnicodeNormalization;

static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\s*[(\[](official\s*(music\s*)?(video|audio|lyric(s)?\s*video|visualizer)|lyrics?|lyric video|audio|hd|hq|4k|mv|m/v|visualizer|explicit|clean|free download|out now)[)\]]\s*",
    )
    .unwrap()
});
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}").unwrap());
static TOPIC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s*-\s*Topic$").unwrap());
static DASH: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(.+?)\s+[-–—]\s+(.+)$").unwrap());

pub fn strip_noise(s: &str) -> String {
    SPACES.replace_all(&NOISE.replace_all(s, " "), " ").trim().to_string()
}

pub fn strip_topic(s: &str) -> String {
    TOPIC.replace(s, "").trim().to_string()
}

#[derive(Default, Clone, Debug)]
pub struct RawMeta {
    pub title: Option<String>,
    pub track: Option<String>,
    pub artist: Option<String>,
    pub artists: Option<Vec<String>>,
    pub creator: Option<String>,
    pub uploader: Option<String>,
    pub channel: Option<String>,
}

fn non_empty(s: &Option<String>) -> Option<&str> {
    s.as_deref().filter(|v| !v.is_empty())
}

pub fn clean_meta(raw: &RawMeta) -> (String, String) {
    let declared: Option<String> = match raw.artists.as_ref().filter(|a| !a.is_empty()) {
        Some(a) => Some(a.join(", ")),
        None => non_empty(&raw.artist).or_else(|| non_empty(&raw.creator)).map(str::to_string),
    };
    let uploader = strip_topic(non_empty(&raw.uploader).or_else(|| non_empty(&raw.channel)).unwrap_or(""));
    let mut title = strip_noise(non_empty(&raw.track).or_else(|| non_empty(&raw.title)).unwrap_or("Untitled"));
    let mut artist = declared.as_deref().map(strip_topic).unwrap_or_default();

    if let Some(c) = DASH.captures(&title.clone()) {
        let (left, right) = (c[1].to_string(), c[2].to_string());
        let main = if artist.is_empty() { uploader.to_lowercase() } else { artist.to_lowercase() };
        if !main.is_empty() && right.to_lowercase() == main {
            title = left;
            if artist.is_empty() {
                artist = right;
            }
        } else if !main.is_empty() && left.to_lowercase() == main {
            title = right;
            if artist.is_empty() {
                artist = left;
            }
        } else if declared.is_none() {
            // "Artist - Title" is the common convention for uploads without music metadata.
            artist = left;
            title = right;
        }
    }
    let title = strip_noise(&title);
    let artist = if !artist.is_empty() {
        artist
    } else if !uploader.is_empty() {
        uploader
    } else {
        "Unknown artist".to_string()
    };
    (if title.is_empty() { "Untitled".to_string() } else { title }, artist)
}

static PARENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(.*?\)|\[.*?\]").unwrap());
static FEAT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"feat\.?|ft\.?|featuring").unwrap());
static JUNK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-z0-9\u{0400}-\u{04ff}\u{3040}-\u{30ff}\u{4e00}-\u{9fff}]+").unwrap());

/// Normalized string for fuzzy comparison.
pub fn norm(s: &str) -> String {
    let folded: String = s.to_lowercase().nfkd().filter(|c| !('\u{0300}'..='\u{036f}').contains(c)).collect();
    let no_parens = PARENS.replace_all(&folded, " ");
    let no_feat = FEAT.replace_all(&no_parens, " ");
    JUNK.replace_all(&no_feat, " ").trim().to_string()
}

/// Token overlap score between 0 and 1.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (na, nb) = (norm(a), norm(b));
    let ta: HashSet<&str> = na.split(' ').filter(|t| !t.is_empty()).collect();
    let tb: HashSet<&str> = nb.split(' ').filter(|t| !t.is_empty()).collect();
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let common = ta.iter().filter(|t| tb.contains(*t)).count();
    common as f64 / ta.len().max(tb.len()) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(title: &str, uploader: &str) -> RawMeta {
        RawMeta { title: Some(title.into()), uploader: Some(uploader.into()), ..Default::default() }
    }

    #[test]
    fn strips_video_noise() {
        assert_eq!(strip_noise("Song (Official Video) [HD]"), "Song");
    }

    #[test]
    fn splits_artist_and_title() {
        assert_eq!(clean_meta(&meta("Rukkus - Bass Down Low (Official Audio)", "Some Channel")), ("Bass Down Low".into(), "Rukkus".into()));
    }

    #[test]
    fn uses_uploader_when_title_has_no_dash() {
        assert_eq!(clean_meta(&meta("Waterflame", "Artist - Topic")), ("Waterflame".into(), "Artist".into()));
    }

    #[test]
    fn similarity_ignores_accents_and_punctuation() {
        assert!(similarity("Beyoncé - Halo (feat. X)", "beyonce halo") > 0.6);
    }
}
