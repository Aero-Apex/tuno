use crate::{
    db::{get_setting, set_setting},
    error::{AppError, Res},
    state::AppState,
};
use serde_json::{json, Value};

/// Server-wide download limits, set by the admin in Settings → System. They keep the server's disk and CPU safe no
/// matter how many accounts there are or what anyone pastes in.
#[derive(Clone, Debug)]
pub struct DownloadSettings {
    /// Which audio stream to pick: "saver", "balanced" or "best". A smaller stream costs no CPU (nothing is re-encoded).
    pub quality: String,
    /// Longer uploads (DJ sets, 10-hour loops) are skipped. 0 = no limit.
    pub max_minutes: i64,
    /// Downloads stop while less than this much disk is free, so the server itself never fills up.
    pub min_free_gb: f64,
}

pub const QUALITIES: [&str; 3] = ["saver", "balanced", "best"];

impl DownloadSettings {
    pub fn json(&self) -> Value {
        json!({ "quality": self.quality, "maxMinutes": self.max_minutes, "minFreeGb": self.min_free_gb })
    }
}

pub fn get_download_settings(st: &AppState) -> DownloadSettings {
    let saved = get_setting(&st.db.lock(), "downloads").unwrap_or(Value::Null);
    let quality = saved.get("quality").and_then(Value::as_str).filter(|q| QUALITIES.contains(q)).unwrap_or("saver").to_string();
    let max_minutes = saved.get("maxMinutes").and_then(Value::as_f64).filter(|m| *m >= 0.0).map(|m| m.round() as i64).unwrap_or(30);
    let min_free_gb = saved.get("minFreeGb").and_then(Value::as_f64).filter(|m| *m >= 0.0).unwrap_or(20.0);
    DownloadSettings { quality, max_minutes, min_free_gb }
}

pub fn save_download_settings(st: &AppState, patch: &Value) -> Res<DownloadSettings> {
    let mut next = get_download_settings(st);
    if let Some(q) = patch.get("quality").filter(|v| !v.is_null()) {
        let q = q.as_str().filter(|q| QUALITIES.contains(q)).ok_or_else(|| AppError::bad_request("Unknown quality"))?;
        next.quality = q.to_string();
    }
    if let Some(m) = patch.get("maxMinutes").filter(|v| !v.is_null()) {
        let m = m.as_f64().filter(|m| (0.0..=1440.0).contains(m)).ok_or_else(|| AppError::bad_request("Invalid maximum length"))?;
        next.max_minutes = m.round() as i64;
    }
    if let Some(g) = patch.get("minFreeGb").filter(|v| !v.is_null()) {
        let g = g.as_f64().filter(|g| (0.0..=10_000.0).contains(g)).ok_or_else(|| AppError::bad_request("Invalid free-space limit"))?;
        next.min_free_gb = g;
    }
    set_setting(&st.db.lock(), "downloads", &next.json())?;
    Ok(next)
}

/// yt-dlp format selectors, most wanted first. AAC/M4A is preferred because it plays on every device. Quality is chosen
/// by picking a stream YouTube/SoundCloud already offers at that bitrate, never by re-encoding.
pub fn format_for(quality: &str) -> &'static str {
    match quality {
        // ~50 kbps HE-AAC / ~70 kbps Opus: about 0.4 MB per minute.
        "saver" => "bestaudio[abr<=70][ext=m4a]/bestaudio[abr<=70]/bestaudio[abr<=130][ext=m4a]/bestaudio[ext=m4a]/bestaudio/best",
        // ~128 kbps AAC: about 1 MB per minute.
        "balanced" => "bestaudio[abr<=130][ext=m4a]/bestaudio[abr<=130]/bestaudio[ext=m4a]/bestaudio/best",
        _ => "bestaudio[ext=m4a]/bestaudio/best",
    }
}

pub struct DiskInfo {
    pub free: u64,
    pub total: u64,
}

impl DiskInfo {
    pub fn json(&self) -> Value {
        json!({ "free": self.free, "total": self.total })
    }
}

#[cfg(unix)]
pub fn disk_info(st: &AppState) -> Option<DiskInfo> {
    let path = std::ffi::CString::new(st.cfg.library_dir.to_string_lossy().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a valid NUL-terminated string and `s` is a properly sized, writable statvfs.
    if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
        return None; // not available: skip the check rather than block downloads
    }
    let frsize = s.f_frsize as u64;
    Some(DiskInfo { free: s.f_bavail as u64 * frsize, total: s.f_blocks as u64 * frsize })
}

#[cfg(windows)]
pub fn disk_info(st: &AppState) -> Option<DiskInfo> {
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = st.cfg.library_dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: `wide` is NUL-terminated and the three out-pointers are valid, writable u64s.
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) };
    (ok != 0).then_some(DiskInfo { free: available, total })
}

/// Refuses new downloads while the server's disk is nearly full.
pub fn assert_disk_room(st: &AppState) -> Res<()> {
    let Some(disk) = disk_info(st) else { return Ok(()) };
    let reserve = (get_download_settings(st).min_free_gb * 1024.0 * 1024.0 * 1024.0) as u64;
    if disk.free < reserve {
        return Err(AppError::bad_request("The server is almost out of disk space, so downloads are paused. Ask the admin to free some space."));
    }
    Ok(())
}
