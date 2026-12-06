// Signing for the Mac app's self-updates. Like the Windows app, the Mac app only installs an update whose checksum and
// ECDSA (P-256, SHA-256) signature check out against a public key built into it, so a hacked server or a stranger on the
// network can't make Tuno run their code. The private key stays on the developer's Mac.
//
//   pack new-key <private key file> <public key file>      makes a key pair (refuses to overwrite)
//   pack publish <Tuno-x.y.z-mac.zip> <private key file> <out dir> [notes]
//                                                          writes <out dir>/Tuno-x.y.z.zip and <out dir>/mac.json
//
// The files go into the server's <data>/updates folder (scripts/publish-mac-update.sh uploads them there).
use std::{fs, io::Read, path::Path};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use p256::ecdsa::{signature::Signer, Signature, SigningKey, VerifyingKey};
use sha2::{Digest, Sha256};

fn fail(message: &str) -> ! {
    eprintln!("pack: {message}");
    std::process::exit(1);
}

pub fn run(args: &[String]) {
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new-key", private, public] => new_key(private, public),
        ["publish", zip, private, out] => publish(zip, private, out, ""),
        ["publish", zip, private, out, notes] => publish(zip, private, out, notes),
        _ => fail("usage: pack new-key <private key file> <public key file> | pack publish <zip> <private key file> <out dir> [notes]"),
    }
}

fn new_key(private: &str, public: &str) {
    if Path::new(private).exists() {
        fail(&format!("{private} already exists; keeping it (a new key would stop installed apps from updating)"));
    }
    // Any 32 random bytes below the curve's order are a key; the operating system's generator is the source.
    let mut bytes = [0u8; 32];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).unwrap_or_else(|e| fail(&format!("no random numbers: {e}")));
    let key = SigningKey::from_bytes((&bytes).into()).unwrap_or_else(|_| fail("bad random key, run it again"));
    if let Some(dir) = Path::new(private).parent() {
        let _ = fs::create_dir_all(dir);
    }
    fs::write(private, format!("{}\n", B64.encode(key.to_bytes()))).unwrap_or_else(|e| fail(&e.to_string()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(private, fs::Permissions::from_mode(0o600));
    }
    // The public key is a plain 65-byte uncompressed point (0x04, X, Y), base64.
    let point = VerifyingKey::from(&key).to_encoded_point(false);
    fs::write(public, format!("{}\n", B64.encode(point.as_bytes()))).unwrap_or_else(|e| fail(&e.to_string()));
    println!("==> Wrote the private key to {private} (keep it safe and private) and the public key to {public}");
}

fn publish(zip: &str, private: &str, out: &str, notes: &str) {
    let name = Path::new(zip).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let version = name
        .strip_prefix("Tuno-")
        .and_then(|n| n.strip_suffix("-mac.zip"))
        .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
        .unwrap_or_else(|| fail("the file should be named Tuno-<version>-mac.zip"));
    let data = fs::read(zip).unwrap_or_else(|e| fail(&format!("{zip}: {e}")));
    let secret = fs::read_to_string(private).unwrap_or_else(|e| fail(&format!("{private}: {e} (make one with: pack new-key)")));
    let secret = B64.decode(secret.trim()).unwrap_or_else(|_| fail("the private key file isn't valid"));
    let key = SigningKey::from_slice(&secret).unwrap_or_else(|_| fail("the private key file isn't valid"));
    let signature: Signature = key.sign(&data); // SHA-256, then ECDSA; r and s side by side (64 bytes)

    let file = format!("Tuno-{version}.zip");
    fs::create_dir_all(out).unwrap_or_else(|e| fail(&e.to_string()));
    fs::write(Path::new(out).join(&file), &data).unwrap_or_else(|e| fail(&e.to_string()));
    let mut manifest = serde_json::json!({
        "version": version,
        "file": file,
        "sha256": Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect::<String>(),
        "size": data.len(),
        "signature": B64.encode(signature.to_bytes()),
    });
    if !notes.is_empty() {
        manifest["notes"] = notes.into();
    }
    // The manifest is written last, so a server never points at a file that isn't there yet.
    let tmp = Path::new(out).join("mac.json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&manifest).unwrap_or_default()).unwrap_or_else(|e| fail(&e.to_string()));
    fs::rename(&tmp, Path::new(out).join("mac.json")).unwrap_or_else(|e| fail(&e.to_string()));
    println!("==> Wrote {file} and mac.json to {out}");
}
