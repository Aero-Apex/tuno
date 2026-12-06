//! Resized covers. A list row shows a 40 px picture and a card about 150 px, but the stored cover can be 500 px or much
//! more, so clients ask for a width instead (?w=128|256|512) and get a small JPEG made once with ffmpeg and kept in
//! <data>/thumbs.

use crate::state::AppState;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::{Duration, SystemTime},
};
use tokio::{process::Command, sync::Semaphore};

/// Widths clients may ask for; any other value (or none) means the original image.
const WIDTHS: [u32; 3] = [128, 256, 512];

pub fn thumb_width(value: Option<&str>) -> Option<u32> {
    value.and_then(|v| v.parse::<u32>().ok()).filter(|w| WIDTHS.contains(w))
}

/// At most two resizes at a time, so opening a big library can't starve downloads and streaming.
static LIMIT: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));

fn scale_filter(width: u32) -> String {
    format!("scale='min({width},iw)':-2")
}

/// Path of a resized JPEG copy of an image file (made on first use), or None if it can't be made (send the original then).
pub async fn thumbnail(st: &AppState, src: &Path, width: u32) -> Option<PathBuf> {
    let meta = std::fs::metadata(src).ok()?;
    let mtime = meta.modified().ok()?.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_millis();
    let key: String = Sha256::digest(format!("{}|{}|{}", src.display(), mtime, meta.len()).as_bytes()).iter().take(12).map(|b| format!("{b:02x}")).collect();
    let dir = st.cfg.data_dir.join("thumbs");
    let _ = std::fs::create_dir_all(&dir);
    let out = dir.join(format!("{key}-{width}.jpg"));
    if out.exists() {
        return Some(out);
    }
    let _permit = LIMIT.acquire().await.ok()?;
    if out.exists() {
        return Some(out); // another request made it while we waited
    }
    let tmp = dir.join(format!("{key}-{width}.tmp.{}.jpg", std::process::id()));
    let mut ff = Command::new(&st.cfg.ffmpeg);
    crate::util::hide_window(&mut ff);
    let status = tokio::time::timeout(
        Duration::from_secs(15),
        ff
            .args(["-nostdin", "-loglevel", "error", "-y", "-i"])
            .arg(src)
            .args(["-frames:v", "1", "-vf", &scale_filter(width), "-q:v", "5"])
            .arg(&tmp)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await;
    match status {
        Ok(Ok(s)) if s.success() && tmp.exists() && std::fs::rename(&tmp, &out).is_ok() => Some(out),
        _ => {
            let _ = std::fs::remove_file(&tmp);
            None
        }
    }
}

/// Thumbnails not touched for 90 days are removed (they're made again on demand).
pub fn sweep_thumbs(st: &AppState) {
    let cutoff = SystemTime::now() - Duration::from_secs(90 * 86_400);
    let Ok(entries) = std::fs::read_dir(st.cfg.data_dir.join("thumbs")) else { return };
    for e in entries.flatten() {
        if e.metadata().and_then(|m| m.modified()).map(|m| m < cutoff).unwrap_or(false) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Same, for an image held in memory (remote artwork). Returns the JPEG bytes.
pub async fn thumbnail_buffer(st: &AppState, input: Vec<u8>, width: u32) -> Option<Vec<u8>> {
    use tokio::io::AsyncWriteExt;
    let _permit = LIMIT.acquire().await.ok()?;
    let mut ff = Command::new(&st.cfg.ffmpeg);
    crate::util::hide_window(&mut ff);
    let mut child = ff
        .args(["-nostdin", "-loglevel", "error", "-i", "pipe:0", "-frames:v", "1", "-vf", &scale_filter(width), "-q:v", "5", "-f", "mjpeg", "pipe:1"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    // Feed ffmpeg from a task so a full pipe in either direction can't deadlock us.
    tokio::spawn(async move {
        let _ = stdin.write_all(&input).await;
    });
    let out = tokio::time::timeout(Duration::from_secs(15), child.wait_with_output()).await.ok()?.ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

// ---- Fetching remote artwork safely ----

fn is_private_address(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            a == 0 || a == 10 || a == 127 || (a == 169 && b == 254) || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168) || (a == 100 && (64..=127).contains(&b))
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_private_address(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || v6.is_unspecified() || (first & 0xffc0) == 0xfe80 || (first & 0xfe00) == 0xfc00
        }
    }
}

/// True when the address of this URL is on the public internet (not this server, your LAN or a link-local address).
pub async fn is_public_url(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    let Some(host) = u.host_str() else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let addrs: Vec<std::net::IpAddr> = match host.parse::<std::net::IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => match tokio::net::lookup_host((host, u.port_or_known_default().unwrap_or(80))).await {
            Ok(it) => it.map(|a| a.ip()).collect(),
            Err(_) => return false,
        },
    };
    !addrs.is_empty() && addrs.iter().all(|a| !is_private_address(*a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses_are_refused() {
        for ip in ["127.0.0.1", "10.1.2.3", "192.168.0.5", "172.20.0.1", "169.254.1.1", "100.64.0.1", "::1", "fe80::1", "fd00::1", "::ffff:127.0.0.1"] {
            assert!(is_private_address(ip.parse().unwrap()), "{ip} should be private");
        }
        for ip in ["8.8.8.8", "93.184.216.34", "2606:4700::1111"] {
            assert!(!is_private_address(ip.parse().unwrap()), "{ip} should be public");
        }
    }
}
