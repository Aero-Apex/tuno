#!/usr/bin/env bash
# Builds the web app into ./dist: the WebAssembly bundle, its JS glue, the stylesheet and the static files.
# Needs: rustup (wasm32-unknown-unknown target), wasm-bindgen-cli 0.2.130, node + npm (for Tailwind).
set -euo pipefail
cd "$(dirname "$0")"
PROFILE="${1:-release}"

if [ "$PROFILE" = "release" ]; then
  cargo build --release
  OUT=target/wasm32-unknown-unknown/release/tuno-web.wasm
else
  cargo build
  OUT=target/wasm32-unknown-unknown/debug/tuno-web.wasm
fi

rm -rf dist
mkdir -p dist
wasm-bindgen "$OUT" --target web --no-typescript --out-dir dist --out-name tuno-web
# Optional: binaryen's wasm-opt makes the bundle noticeably smaller (skipped when it isn't installed).
if [ "$PROFILE" = "release" ] && command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext --enable-mutable-globals --enable-reference-types -o dist/tuno-web_bg.opt.wasm dist/tuno-web_bg.wasm \
    && mv dist/tuno-web_bg.opt.wasm dist/tuno-web_bg.wasm \
    || { echo "wasm-opt failed; keeping the unoptimized bundle"; rm -f dist/tuno-web_bg.opt.wasm; }
fi
[ -d node_modules ] || npm install --no-audit --no-fund
npx tailwindcss -i index.css -o dist/app.css --minify
cp index.html dist/index.html
cp ../web/public/* dist/
# index.html pulls the stylesheet in alongside the app
sed -i.bak 's#</head>#    <link rel="stylesheet" href="/app.css" />\n  </head>#' dist/index.html && rm dist/index.html.bak
ls -la dist
