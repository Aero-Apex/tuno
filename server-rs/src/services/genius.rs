//! Genius lyrics pages (genius.com/Artist-song-title-lyrics) answer 403 to anything but a real browser, so yt-dlp can never
//! read them. The link itself still names the song, which is enough to find it on YouTube Music, YouTube or SoundCloud.

use regex::Regex;
use std::sync::LazyLock;

pub fn is_genius_url(url: &str) -> bool {
    url::Url::parse(url).ok().and_then(|u| u.host_str().map(|h| h.eq_ignore_ascii_case("genius.com") || h.to_lowercase().ends_with(".genius.com"))).unwrap_or(false)
}

static LYRICS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^/([^/]+?)-lyrics/?$").unwrap());

/// The words of a lyrics link ("Alximo-paparazzi-dubstep-lyrics" -> ["Alximo", "paparazzi", "dubstep"]), or None for other Genius pages.
pub fn genius_song_words(link: &str) -> Option<Vec<String>> {
    if !is_genius_url(link) {
        return None;
    }
    let path = percent_encoding::percent_decode_str(url::Url::parse(link).ok()?.path()).decode_utf8().ok()?.into_owned();
    let m = LYRICS.captures(&path)?;
    let words: Vec<String> = m[1].split(|c: char| c == '-' || c == '_' || c.is_whitespace()).filter(|w| !w.is_empty()).map(str::to_string).collect();
    (!words.is_empty()).then_some(words)
}

pub fn title_case(words: &[String]) -> String {
    words
        .iter()
        .map(|w| {
            let mut c = w.chars();
            c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_song_words() {
        assert_eq!(genius_song_words("https://genius.com/Alximo-paparazzi-dubstep-lyrics").unwrap(), ["Alximo", "paparazzi", "dubstep"]);
        assert_eq!(title_case(&["Alximo".into(), "paparazzi".into()]), "Alximo Paparazzi");
        assert!(genius_song_words("https://genius.com/artists/Alximo").is_none());
        assert!(!is_genius_url("https://example.com/x-lyrics"));
    }
}
