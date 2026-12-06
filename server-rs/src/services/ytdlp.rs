use crate::{
    services::{
        library::DownloadedInfo,
        limits::{format_for, get_download_settings},
        metadata::RawMeta,
    },
    state::AppState,
};
use serde_json::Value;
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::watch,
    time::{sleep_until, Instant},
};

/// Cancels a running job: the sender flips to `true`, receivers see it and kill the process.
pub type CancelRx = watch::Receiver<bool>;

pub struct RunResult {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Netscape-format cookies file, used when YouTube asks to "confirm you're not a bot".
pub fn cookies_file(st: &AppState) -> PathBuf {
    st.cfg.data_dir.join("cookies.txt")
}

/// Base flags used for every yt-dlp call.
fn base_args(st: &AppState) -> Vec<String> {
    // The on-PC edition ships a standalone yt-dlp.exe; the server edition runs yt-dlp as a Python module.
    let mut args: Vec<String> = if st.cfg.ytdlp_exe.is_empty() { vec!["-m".into(), "yt_dlp".into()] } else { vec![] };
    args.extend(["--no-colors", "--ignore-config", "--js-runtimes"].map(String::from));
    args.push(st.cfg.js_runtime.clone());
    if cookies_file(st).exists() {
        args.push("--cookies".into());
        args.push(cookies_file(st).to_string_lossy().into_owned());
    }
    args
}

async fn wait_cancel(rx: &mut Option<CancelRx>) {
    match rx {
        None => std::future::pending::<()>().await,
        Some(rx) => loop {
            if *rx.borrow() {
                return;
            }
            if rx.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        },
    }
}

pub async fn run_ytdlp(
    st: &AppState,
    args: Vec<String>,
    mut cancel: Option<CancelRx>,
    timeout: Option<Duration>,
    mut on_line: impl FnMut(&str),
) -> std::io::Result<RunResult> {
    let mut all = base_args(st);
    all.extend(args);
    // Run at low priority (yt-dlp and the ffmpeg it starts) so downloads never slow the rest of the server.
    let mut cmd = if !st.cfg.ytdlp_exe.is_empty() {
        let mut c = Command::new(&st.cfg.ytdlp_exe);
        c.args(&all);
        c
    } else if cfg!(windows) {
        let mut c = Command::new(&st.cfg.python);
        c.args(&all);
        c
    } else {
        let mut c = Command::new("nice");
        c.args(["-n", "10", &st.cfg.python]).args(&all);
        c
    };
    crate::util::hide_window(&mut cmd);
    cmd.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = cmd.spawn()?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let err_task = tokio::spawn(async move {
        let mut text = String::new();
        let mut buf = vec![0u8; 8192];
        while let Ok(n) = stderr.read(&mut buf).await {
            if n == 0 {
                break;
            }
            text.push_str(&String::from_utf8_lossy(&buf[..n]));
            if text.len() > 200_000 {
                let cut = text.len() - 100_000;
                text = text[text.char_indices().map(|(i, _)| i).find(|&i| i >= cut).unwrap_or(0)..].to_string();
            }
        }
        text
    });

    let deadline = timeout.map(|t| Instant::now() + t);
    let (mut out, mut line_buf) = (String::new(), String::new());
    let mut buf = vec![0u8; 8192];
    let mut pending_utf8: Vec<u8> = vec![];
    let mut killed = false;
    loop {
        tokio::select! {
            n = stdout.read(&mut buf) => {
                let n = n.unwrap_or(0);
                if n == 0 { break; }
                pending_utf8.extend_from_slice(&buf[..n]);
                // Keep an incomplete trailing UTF-8 sequence for the next read.
                let valid = match std::str::from_utf8(&pending_utf8) { Ok(_) => pending_utf8.len(), Err(e) => e.valid_up_to() };
                let chunk = String::from_utf8_lossy(&pending_utf8[..valid]).into_owned();
                pending_utf8.drain(..valid);
                out.push_str(&chunk);
                line_buf.push_str(&chunk);
                while let Some(idx) = line_buf.find(['\r', '\n']) {
                    let line = line_buf[..idx].trim().to_string();
                    line_buf.drain(..=idx);
                    if !line.is_empty() { on_line(&line); }
                }
            }
            _ = wait_cancel(&mut cancel) => { let _ = child.start_kill(); killed = true; break; }
            _ = async { match deadline { Some(d) => sleep_until(d).await, None => std::future::pending().await } } => { let _ = child.start_kill(); killed = true; break; }
        }
    }
    let status = child.wait().await?;
    let stderr_text = err_task.await.unwrap_or_default();
    Ok(RunResult { code: if killed { -1 } else { status.code().unwrap_or(-1) }, stdout: out, stderr: stderr_text })
}

/// Last meaningful error line from yt-dlp's stderr.
pub fn ytdlp_error(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let err = lines.iter().rev().find(|l| l.starts_with("ERROR")).or(lines.last()).copied().unwrap_or("yt-dlp failed");
    let err = err.strip_prefix("ERROR:").map(str::trim_start).unwrap_or(err);
    err.chars().take(500).collect()
}

/// Quick metadata lookup: tells a single track apart from a playlist and lists the entries.
pub async fn probe(st: &AppState, url: &str, no_playlist: bool) -> Result<Value, String> {
    let mut args: Vec<String> = ["-J", "--flat-playlist", "--no-warnings"].map(String::from).to_vec();
    if no_playlist {
        args.push("--no-playlist".into());
    }
    args.push(url.to_string());
    let res = run_ytdlp(st, args, None, Some(Duration::from_secs(120)), |_| {}).await.map_err(|e| e.to_string())?;
    if res.code != 0 {
        let msg = ytdlp_error(&res.stderr);
        if msg.to_lowercase().contains("http error 403") {
            return Err("That site refuses automated downloads (HTTP 403). Try the song's YouTube, SoundCloud or Spotify link instead.".into());
        }
        return Err(msg);
    }
    serde_json::from_str(&res.stdout).map_err(|e| e.to_string())
}

const OUTPUT: &str = "%(artist,uploader,channel|Unknown artist).80B/%(track,title).120B [%(id)s].%(ext)s";

fn string_field(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_string)
}

/// Downloads one track as audio (keeping the original codec), with cover art and tags embedded.
pub async fn download_audio(
    st: &AppState,
    url: &str,
    mut on_progress: impl FnMut(f64),
    cancel: Option<CancelRx>,
    // Folder to download into (each account has its own).
    out_dir: &std::path::Path,
) -> Result<DownloadedInfo, String> {
    let limits = get_download_settings(st);
    let mut args: Vec<String> = vec![
        "--no-playlist".into(),
        // --print would otherwise silence yt-dlp, including the message saying why a video was skipped.
        "--no-quiet".into(),
        // Skip endless uploads (DJ sets, 10-hour loops) and anything huge before it can eat the disk.
        "--match-filter".into(),
    ];
    args.push(if limits.max_minutes > 0 { format!("duration<=?{} & !is_live", limits.max_minutes * 60) } else { "!is_live".into() });
    let tail: Vec<String> = [
        "--max-filesize",
        "80M",
        // Picks a smaller stream (no re-encoding) depending on the quality setting.
        "-f",
        format_for(&limits.quality),
        "-x",
        "--embed-metadata",
        // The cover is kept as a separate small file (the app shows that one), not duplicated inside the audio.
        "--write-thumbnail",
        "--convert-thumbnails",
        "jpg",
        // Square crop, at most 500 px: plenty for the app and about a third of the original's size.
        "--ppa",
        "ThumbnailsConvertor+ffmpeg_o:-vf \"crop='min(iw,ih)':'min(iw,ih)',scale='min(500,iw)':-2\" -q:v 4",
        "--windows-filenames",
        "--newline",
        "--progress",
        "--progress-template",
        "download:TUNOPROG %(progress._percent_str)s",
        "--print",
        "after_move:TUNOJSON %(.{id,title,track,artist,artists,creator,uploader,channel,album,duration,extractor_key,webpage_url,filepath,thumbnail})j",
        "-P",
    ]
    .map(String::from)
    .to_vec();
    args.extend(tail);
    args.push(out_dir.to_string_lossy().into_owned());
    args.extend(["-o".to_string(), OUTPUT.to_string(), url.to_string()]);

    let mut info: Option<Value> = None;
    let res = run_ytdlp(st, args, cancel.clone(), None, |line| {
        if let Some(rest) = line.strip_prefix("TUNOPROG") {
            if let Ok(pct) = rest.trim().trim_end_matches('%').trim().parse::<f64>() {
                on_progress(pct);
            }
        } else if let Some(json) = line.strip_prefix("TUNOJSON ") {
            info = serde_json::from_str(json).ok();
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    if cancel.as_ref().map(|c| *c.borrow()).unwrap_or(false) {
        return Err("Canceled".into());
    }
    if res.code == 0 && info.is_none() {
        // yt-dlp skips filtered videos without failing; tell the user why nothing was downloaded.
        let out = format!("{}{}", res.stdout, res.stderr).to_lowercase();
        if out.contains("does not pass filter") {
            return Err(format!("Skipped: longer than {} minutes (change this in Settings → System)", limits.max_minutes));
        }
        if out.contains("larger than max-filesize") {
            return Err("Skipped: the file is larger than 80 MB".into());
        }
        return Err(format!(
            "Skipped: longer than {} minutes or larger than 80 MB",
            if limits.max_minutes > 0 { limits.max_minutes.to_string() } else { "the allowed".into() }
        ));
    }
    let Some(info) = info.filter(|_| res.code == 0) else { return Err(ytdlp_error(&res.stderr)) };
    Ok(DownloadedInfo {
        id: string_field(&info, "id").unwrap_or_default(),
        extractor_key: string_field(&info, "extractor_key"),
        webpage_url: string_field(&info, "webpage_url"),
        duration: info["duration"].as_f64(),
        album: string_field(&info, "album"),
        filepath: string_field(&info, "filepath"),
        meta: RawMeta {
            title: string_field(&info, "title"),
            track: string_field(&info, "track"),
            artist: string_field(&info, "artist"),
            artists: info["artists"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()),
            creator: string_field(&info, "creator"),
            uploader: string_field(&info, "uploader"),
            channel: string_field(&info, "channel"),
        },
    })
}

pub struct StreamInfo {
    pub url: String,
    pub protocol: String,
    pub ext: String,
    pub headers: Value,
}

/// Direct media URL for streaming a result without downloading it. Prefers plain HTTP formats so seeking works.
pub async fn resolve_stream(st: &AppState, url: &str) -> Result<StreamInfo, String> {
    let args: Vec<String> = [
        "--no-playlist",
        "--no-warnings",
        "-f",
        "bestaudio[protocol^=http][ext=m4a]/bestaudio[protocol^=http]/bestaudio/best",
        "--print",
        "%(url)s",
        "--print",
        "%(protocol)s",
        "--print",
        "%(ext)s",
        "--print",
        "%(http_headers)j",
    ]
    .map(String::from)
    .into_iter()
    .chain([url.to_string()])
    .collect();
    let res = run_ytdlp(st, args, None, Some(Duration::from_secs(60)), |_| {}).await.map_err(|e| e.to_string())?;
    if res.code != 0 {
        return Err(ytdlp_error(&res.stderr));
    }
    let mut lines = res.stdout.trim().lines();
    let (url, protocol, ext, headers) = (lines.next().unwrap_or(""), lines.next().unwrap_or(""), lines.next().unwrap_or(""), lines.next().unwrap_or("{}"));
    Ok(StreamInfo { url: url.into(), protocol: protocol.into(), ext: ext.into(), headers: serde_json::from_str(headers).unwrap_or(Value::Null) })
}

pub async fn version(st: &AppState) -> Result<String, String> {
    let res = run_ytdlp(st, vec!["--version".into()], None, Some(Duration::from_secs(30)), |_| {}).await.map_err(|e| e.to_string())?;
    let v = res.stdout.trim();
    Ok(if v.is_empty() { "unknown".into() } else { v.into() })
}

pub async fn update(st: &AppState) -> Result<String, String> {
    if !st.cfg.ytdlp_exe.is_empty() {
        // yt-dlp.exe updates itself in place.
        let res = run_ytdlp(st, vec!["-U".into()], None, Some(Duration::from_secs(300)), |_| {}).await.map_err(|e| e.to_string())?;
        return if res.code == 0 { Ok(res.stdout) } else { Err(ytdlp_error(&res.stderr)) };
    }
    let mut pip = Command::new(&st.cfg.python);
    crate::util::hide_window(&mut pip);
    let out = pip
        .args(["-m", "pip", "install", "-U", "--disable-pip-version-check", "yt-dlp[default]"])
        .stdin(Stdio::null())
        .output()
        .await
        .map_err(|e| e.to_string())?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() {
        Ok(text)
    } else {
        let tail: String = text.chars().rev().take(1000).collect::<Vec<_>>().into_iter().rev().collect();
        Err(tail)
    }
}

/// Picks the largest thumbnail from a yt-dlp thumbnail list.
pub fn best_thumb(thumbs: Option<&Value>, fallback: Option<&str>) -> Option<String> {
    let list = thumbs.and_then(Value::as_array).filter(|l| !l.is_empty());
    let Some(list) = list else { return fallback.map(str::to_string) };
    let best = list.iter().max_by_key(|t| t["width"].as_i64().unwrap_or(0)); // first of equals is kept by stable sort in Node; max_by_key keeps the last
    let first_widest = list.iter().filter(|t| t["width"].as_i64().unwrap_or(0) == best.map(|b| b["width"].as_i64().unwrap_or(0)).unwrap_or(0)).next();
    first_widest.and_then(|t| t["url"].as_str()).or_else(|| list.last().and_then(|t| t["url"].as_str())).map(str::to_string).or_else(|| fallback.map(str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_widest_thumbnail() {
        let t = json!([{ "url": "a", "width": 120 }, { "url": "b", "width": 640 }, { "url": "c", "width": 640 }]);
        assert_eq!(best_thumb(Some(&t), None).as_deref(), Some("b"));
        assert_eq!(best_thumb(None, Some("fallback")).as_deref(), Some("fallback"));
    }

    #[test]
    fn extracts_last_error_line() {
        assert_eq!(ytdlp_error("WARNING: x\nERROR: Sign in to confirm you're not a bot\n"), "Sign in to confirm you're not a bot");
        assert_eq!(ytdlp_error(""), "yt-dlp failed");
    }
}
