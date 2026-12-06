#!/bin/bash
# Publishes the Mac app to your Tuno server so installed copies update themselves (the Mac twin of publish-update.ps1).
#   bash scripts/publish-mac-update.sh                 # mac/dist/Tuno-<version>-mac.zip, signed with your Mac update key
#   bash scripts/publish-mac-update.sh -n "What changed"
#   bash scripts/publish-mac-update.sh --out-dir ~/tuno/data/updates     # write the files to a local folder instead
# Needs SSH key login to the server (like deploy.ps1), Rust, and a signing key made once with:
#   cargo run --release --manifest-path desktop/pack/Cargo.toml -- new-key ~/.tuno/mac-update-signing.key mac/update-public.key
# The public key (mac/update-public.key) is built into the app, so make the key BEFORE building the app you ship, and keep
# the private key safe: if it's lost, installed Macs can't be updated and need a fresh download.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
notes=""; out_dir=""; server="serverr@192.168.88.32"; dir="tuno"
key="$HOME/.tuno/mac-update-signing.key"
zip="$root/mac/dist/Tuno-$(tr -d '[:space:]' < "$root/mac/VERSION")-mac.zip"
while [ $# -gt 0 ]; do
  case "$1" in
    -n|--notes) notes="$2"; shift 2 ;;
    --out-dir) out_dir="$2"; shift 2 ;;
    --server) server="$2"; shift 2 ;;
    --dir) dir="$2"; shift 2 ;;
    --key) key="$2"; shift 2 ;;
    *) zip="$1"; shift ;;
  esac
done
[ -f "$zip" ] || { echo "Build it first: $zip not found (bash mac/build.sh)" >&2; exit 1; }
[ -f "$key" ] || { echo "Signing key not found at $key (see the note at the top of this script)" >&2; exit 1; }

tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
cargo run --release --quiet --manifest-path "$root/desktop/pack/Cargo.toml" -- publish "$zip" "$key" "$tmp" "$notes"
file="$(sed -n 's/.*"file": "\(.*\)".*/\1/p' "$tmp/mac.json")"

if [ -n "$out_dir" ]; then
  mkdir -p "$out_dir"
  cp "$tmp/$file" "$out_dir/$file"
  cp "$tmp/mac.json" "$out_dir/mac.json"
  echo "==> Wrote $file and mac.json to $out_dir"
else
  echo "==> Uploading $file to $server"
  ssh "$server" "mkdir -p $dir/data/updates"
  scp -q "$tmp/$file" "$server:$dir/data/updates/$file"
  scp -q "$tmp/mac.json" "$server:$dir/data/updates/mac.json.tmp"
  # The manifest goes live last, in one step, so an app never sees it before the file is there. Keep the two newest builds.
  ssh "$server" "cd $dir/data/updates && mv -f mac.json.tmp mac.json && ls -t Tuno-*.zip | tail -n +3 | xargs -r rm --"
  echo "==> Published $file"
fi
