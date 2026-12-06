//! Self-update feed for the Android, Windows and Mac apps. Builds are published into <data>/updates with
//! scripts/publish-update.ps1: a <platform>.json manifest plus the file it names. Nothing here is account data
//! (anyone could download the same apps from a release page), so these routes skip the login check.
//!
//! The apps verify what they download: Android checks the APK's checksum and signing certificate, Windows and the Mac check the
//! checksum and an ECDSA signature made with a key that never leaves the developer's computer, so a compromised server
//! can't push code to the apps.

use crate::{
    error::{AppError, Res},
    routes::serve_file,
    state::AppState,
};
use axum::{
    extract::{Path, Query, Request, State},
    http::{header, HeaderValue},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::{collections::HashMap, path::PathBuf};

const PLATFORMS: [&str; 3] = ["android", "windows", "mac"];

fn updates_dir(st: &AppState) -> PathBuf {
    st.cfg.data_dir.join("updates")
}

/// The manifest and the path of the file it names (always inside the updates folder, never a path of its own).
fn read_manifest(st: &AppState, platform: &str) -> Option<(Value, PathBuf, String)> {
    let dir = updates_dir(st);
    let text = std::fs::read_to_string(dir.join(format!("{platform}.json"))).ok()?;
    let manifest: Value = serde_json::from_str(&text).ok()?;
    let file = manifest.get("file")?.as_str()?.to_string();
    let plain = std::path::Path::new(&file).file_name().map(|f| f.to_string_lossy() == file).unwrap_or(false);
    let path = dir.join(&file);
    (!file.is_empty() && plain && path.exists()).then_some((manifest, path, file))
}

fn check_platform(p: &str) -> Res<&str> {
    PLATFORMS.iter().copied().find(|x| *x == p).ok_or_else(|| AppError::bad_request("platform must be android, windows or mac"))
}

pub async fn latest(State(st): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Res<Response> {
    let platform = check_platform(q.get("platform").map(String::as_str).unwrap_or(""))?;
    let (mut manifest, _, _) = read_manifest(&st, platform).ok_or_else(|| AppError::not_found("No update has been published"))?;
    manifest["url"] = json!(format!("/api/app/download/{platform}"));
    let mut res = Json(manifest).into_response();
    res.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Ok(res)
}

pub async fn download(State(st): State<AppState>, Path(platform): Path<String>, req: Request) -> Res<Response> {
    let platform = check_platform(&platform)?;
    let (_, path, file) = read_manifest(&st, platform).ok_or_else(|| AppError::not_found("No update has been published"))?;
    let mut res = serve_file(&path, "no-cache", req).await?;
    let h = res.headers_mut();
    let ctype = match platform {
        "android" => "application/vnd.android.package-archive",
        "mac" => "application/zip",
        _ => "application/vnd.microsoft.portable-executable",
    };
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ctype));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{file}\"")) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platforms() {
        for p in ["android", "windows", "mac"] {
            assert_eq!(check_platform(p).ok(), Some(p));
        }
        assert!(check_platform("linux").is_err());
        assert!(check_platform("").is_err());
    }
}
