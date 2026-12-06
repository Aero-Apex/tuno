// Self-update for the Mac app. The server publishes a newer Tuno.app (a zip) with a checksum and an ECDSA signature made
// with a private key that only lives on the developer's Mac; the matching public key is built into this app
// (mac/update-public.key). A download is used only if the size, the checksum, the signature and the version inside the
// app all check out, so a hacked server or a stranger on the network can't make Tuno run their code.
//
// The download is kept as a zip next to the settings. It is installed when Tuno is idle or closed: macOS lets a running
// app's folder be renamed, so the swap needs no helper program. Nothing here links against Apple's frameworks: the
// network goes through the system's curl (the same trust store as Safari), unzipping through ditto, and the version is
// read with plutil.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use sha2::{Digest, Sha256};

use crate::common::{home, origin, Version};

const MAX_SIZE: u64 = 64 * 1024 * 1024;
/// The public half of the update signing key: a 65-byte uncompressed P-256 point, base64. See `pack new-key`.
const PUBLIC_KEY: &str = include_str!("../../../mac/update-public.key");

fn dir() -> PathBuf {
    home().join("update")
}
fn pending_zip() -> PathBuf {
    dir().join("pending.zip")
}
fn pending_info() -> PathBuf {
    dir().join("pending.txt")
}

pub struct CheckResult {
    /// The version now ready to install, if any.
    pub ready: Option<Version>,
    pub message: String,
    /// True when the server answered (even "you're up to date"): the next check can wait the full six hours.
    pub answered: bool,
}

/// Asks the server for the latest build and downloads it if it's newer.
pub fn check_and_download(server: &str) -> CheckResult {
    let result = check(server);
    let when = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let line = format!("{when}  {}\n", result.message); // seconds since 1970; `date -r <number>` shows it
    let _ = fs::create_dir_all(home());
    let _ = fs::OpenOptions::new().create(true).append(true).open(home().join("update.log")).and_then(|mut f| {
        use std::io::Write;
        f.write_all(line.as_bytes())
    });
    result
}

/// GET `url` through the system's curl into `out`; returns the HTTP status. Fails if more than `max` bytes arrive.
fn fetch(url: &str, out: &Path, max: u64, seconds: u32) -> Result<u16, String> {
    let output = Command::new("/usr/bin/curl")
        .args(["-sS", "-L", "--max-redirs", "3", "--proto", "=http,https", "--max-time", &seconds.to_string(), "--max-filesize", &max.to_string()])
        .args(["-A", &format!("Tuno-Mac/{}", Version::current()), "-o"])
        .arg(out)
        .args(["-w", "%{http_code}", url])
        .output()
        .map_err(|e| format!("can't run curl: {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let err = err.lines().last().unwrap_or("the connection failed").trim_start_matches("curl: ").to_string();
        return Err(err);
    }
    String::from_utf8_lossy(&output.stdout).trim().parse().map_err(|_| "the server's answer isn't valid".to_string())
}

fn check(server: &str) -> CheckResult {
    let fail = |message: String| CheckResult { ready: None, message, answered: false };
    let Some(base) = origin(server) else { return fail("Couldn't check for updates: the server address is invalid".into()) };
    let _ = fs::create_dir_all(dir());
    let feed = dir().join("latest.json");
    let status = match fetch(&format!("{base}/api/app/latest?platform=mac"), &feed, 64 * 1024, 30) {
        Ok(s) => s,
        Err(e) => return fail(format!("Couldn't check for updates: {e}")),
    };
    if status == 404 {
        let _ = fs::remove_file(&feed);
        return CheckResult { ready: None, message: "Your server has no Mac update published.".into(), answered: true };
    }
    let info: serde_json::Value = match fs::read(&feed).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(v) if status == 200 => v,
        _ => return fail(format!("Couldn't check for updates: the server answered {status}")),
    };
    let _ = fs::remove_file(&feed);
    let current = Version::current();
    let Some(latest) = info["version"].as_str().and_then(Version::parse) else {
        return fail("Couldn't check for updates: the server's answer is invalid".into());
    };
    if latest <= current {
        return CheckResult { ready: None, message: format!("Tuno {current} is the latest version."), answered: true };
    }
    if let Some(ready) = pending_version() {
        if ready >= latest {
            return CheckResult { ready: Some(ready), message: format!("Tuno {ready} is ready to install."), answered: true };
        }
    }
    match download(&base, latest, &info) {
        Ok(()) => CheckResult { ready: Some(latest), message: format!("Tuno {latest} has been downloaded."), answered: true },
        Err(e) => {
            let _ = fs::remove_file(part_path());
            fail(format!("Couldn't check for updates: {e}"))
        }
    }
}

fn part_path() -> PathBuf {
    dir().join("pending.zip.part")
}

fn download(base: &str, latest: Version, info: &serde_json::Value) -> Result<(), String> {
    let sha = info["sha256"].as_str().unwrap_or("").to_ascii_lowercase();
    let signature = info["signature"].as_str().unwrap_or("").to_string();
    let size = info["size"].as_u64().unwrap_or(0);
    if size == 0 || size > MAX_SIZE || signature.is_empty() {
        return Err("the update's details are invalid".into());
    }
    let part = part_path();
    let status = fetch(&format!("{base}/api/app/download/mac"), &part, size, 300)?;
    if status != 200 {
        return Err(format!("the server answered {status}"));
    }
    let data = fs::read(&part).map_err(|e| e.to_string())?;
    if data.len() as u64 != size {
        return Err(if data.len() as u64 > size { "the download is larger than announced" } else { "the download is incomplete" }.into());
    }
    if hex(&Sha256::digest(&data)) != sha {
        return Err("the download is corrupt (checksum mismatch)".into());
    }
    if !verify_signature(&data, &signature) {
        return Err("the update isn't signed with your Tuno key, so it was ignored".into());
    }
    // The app inside must be the version the feed promised (an old, signed build can't be passed off as a new one).
    let probe = dir().join("probe");
    let found = unpack(&part, &probe).and_then(|app| app_version(&app).ok_or_else(|| "the file isn't a Tuno app".to_string()));
    let _ = fs::remove_dir_all(&probe);
    if found?.as_str() != latest.to_string() {
        return Err("the file isn't the version it claims to be".into());
    }
    let _ = fs::remove_file(pending_zip());
    fs::rename(&part, pending_zip()).map_err(|e| e.to_string())?;
    fs::write(pending_info(), format!("version={latest}\nsignature={signature}\n")).map_err(|e| e.to_string())?;
    Ok(())
}

/// Unzips `zip` into the (new, empty) folder `into` and returns the Tuno.app inside.
fn unpack(zip: &Path, into: &Path) -> Result<PathBuf, String> {
    let _ = fs::remove_dir_all(into);
    fs::create_dir_all(into).map_err(|e| e.to_string())?;
    let status = Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(zip).arg(into).status().map_err(|e| e.to_string())?;
    let app = into.join("Tuno.app");
    if !status.success() || !app.join("Contents/MacOS/Tuno").is_file() {
        return Err("the file isn't a Tuno app".into());
    }
    Ok(app)
}

/// CFBundleShortVersionString of an .app.
fn app_version(app: &Path) -> Option<String> {
    let out = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleShortVersionString", "raw", "-o", "-"])
        .arg(app.join("Contents/Info.plist"))
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn read_info(key: &str) -> Option<String> {
    let text = fs::read_to_string(pending_info()).ok()?;
    text.lines().find_map(|l| l.strip_prefix(&format!("{key}=")).map(|v| v.trim().to_string()))
}

/// The version of a downloaded, verified update waiting to be installed.
pub fn pending_version() -> Option<Version> {
    if !pending_zip().exists() {
        return None;
    }
    read_info("version").and_then(|v| Version::parse(&v))
}

/// The Tuno.app this program is running from, if it is running from one.
pub fn bundle_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let app = exe.parent()?.parent()?.parent()?; // Tuno.app/Contents/MacOS/Tuno
    (app.extension()? == "app").then(|| app.to_path_buf())
}

fn old_path(app: &Path) -> Option<PathBuf> {
    Some(app.parent()?.join(".Tuno.old.app"))
}

fn staging_path(app: &Path) -> Option<PathBuf> {
    Some(app.parent()?.join(".Tuno.new"))
}

/// Checks the downloaded file once more and puts it in place of the running app. Returns false if there's nothing
/// (valid) to install, or Tuno sits in a folder it can't write to: then it just keeps running this version.
pub fn try_apply_pending() -> bool {
    let Some(v) = pending_version() else { return false };
    if v <= Version::current() {
        return false;
    }
    let Ok(data) = fs::read(pending_zip()) else { return false };
    let signature = read_info("signature").unwrap_or_default();
    if !verify_signature(&data, &signature) {
        let _ = fs::remove_file(pending_zip());
        return false;
    }
    let Some(app) = bundle_path() else { return false };
    let (Some(old), Some(staging)) = (old_path(&app), staging_path(&app)) else { return false };
    // Unpack beside the app (the same disk, so the swap is two renames), and check what's inside before touching anything.
    let result = (|| {
        let new_app = unpack(&pending_zip(), &staging).ok()?;
        if app_version(&new_app)? != v.to_string() {
            return None;
        }
        let _ = fs::remove_dir_all(&old);
        fs::rename(&app, &old).ok()?;
        if fs::rename(&new_app, &app).is_err() {
            let _ = fs::rename(&old, &app);
            return None;
        }
        Some(())
    })();
    let _ = fs::remove_dir_all(&staging);
    if result.is_none() {
        return false;
    }
    let _ = fs::remove_file(pending_zip());
    let _ = fs::remove_file(pending_info());
    true
}

/// Opens the (new) app once this one has had a moment to quit.
pub fn restart() -> bool {
    let Some(app) = bundle_path() else { return false };
    // A portable copy (TUNO_HOME set) keeps its settings folder across the restart.
    let home = std::env::var("TUNO_HOME").unwrap_or_default();
    Command::new("/bin/sh")
        .arg("-c")
        .arg("sleep 1; if [ -n \"$1\" ]; then exec /usr/bin/open -n --env \"TUNO_HOME=$1\" \"$0\"; else exec /usr/bin/open -n \"$0\"; fi")
        .arg(app)
        .arg(home)
        .spawn()
        .is_ok()
}

/// Removes what an update leaves behind. Called when Tuno starts.
pub fn clean_up_old_version() {
    if let Some(app) = bundle_path() {
        for p in [old_path(&app), staging_path(&app)].into_iter().flatten() {
            let _ = fs::remove_dir_all(p);
        }
    }
    let _ = fs::remove_dir_all(dir().join("probe"));
}

fn verify_signature(data: &[u8], signature_b64: &str) -> bool {
    let Ok(point) = B64.decode(PUBLIC_KEY.trim()) else { return false };
    let Ok(key) = VerifyingKey::from_sec1_bytes(&point) else { return false };
    let Ok(sig_bytes) = B64.decode(signature_b64.trim()) else { return false };
    // r and s, 32 bytes each (the same form the Windows updates use).
    let Ok(sig) = Signature::from_slice(&sig_bytes) else { return false };
    key.verify(data, &sig).is_ok()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_key_parses() {
        let point = B64.decode(PUBLIC_KEY.trim()).unwrap();
        assert_eq!(point.len(), 65);
        assert!(VerifyingKey::from_sec1_bytes(&point).is_ok());
    }

    /// A real published update must verify, and a changed copy must not. Point TUNO_TEST_ZIP at a zip from the feed and
    /// TUNO_TEST_SIG at its signature (the feed's "signature" field); skipped when they aren't set.
    #[test]
    fn real_update_verifies() {
        let (Ok(zip), Ok(sig)) = (std::env::var("TUNO_TEST_ZIP"), std::env::var("TUNO_TEST_SIG")) else { return };
        let mut data = fs::read(zip).unwrap();
        assert!(verify_signature(&data, &sig), "the published update should verify");
        let last = data.len() - 1;
        data[last] ^= 1;
        assert!(!verify_signature(&data, &sig), "a changed file must not verify");
    }

    #[test]
    fn garbage_signatures_fail() {
        assert!(!verify_signature(b"data", ""));
        assert!(!verify_signature(b"data", "AAAA"));
    }
}
