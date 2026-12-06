# Tuno web app in Rust

The same web app as [`web/`](../web), written in Rust with [Leptos](https://leptos.dev) and compiled to WebAssembly.
It keeps the same Tailwind classes, the same API and the same `localStorage` keys, so it works with either server
(`server/` in Node or `server-rs/` in Rust) and the Windows, Mac and Android apps need no changes.

## Build

You need Rust with the `wasm32-unknown-unknown` target, `wasm-bindgen-cli` 0.2.130 (it must match `Cargo.lock`) and
Node (only for Tailwind's CSS build). `wasm-opt` from binaryen is optional and makes the bundle about 20% smaller.

```bash
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
./build.sh            # release build into ./dist  (use "./build.sh debug" for a faster, bigger one)
```

Serve it with the Rust server: `TUNO_WEB=$PWD/dist tuno-server` (from `../server-rs`). `Dockerfile.rust` at the repo
root builds both and runs them in one image.

The build is kept light on purpose: `.cargo/config.toml` limits Cargo to one job at a time.

## Layout

| Path | What it is |
| --- | --- |
| `src/main.rs` | Mounts the app into `#root` |
| `src/app.rs` | Sign-in gate, shell, routes, keyboard shortcuts, desktop-app bridge |
| `src/api.rs`, `src/query.rs` | The API client and a small cache (stands in for react-query) |
| `src/player.rs` | Queue and playback (audio element, Media Session, resume position) |
| `src/pages/` | One file per page |
| `src/components/` | Shared components |
| `src/icons_data.rs` | Lucide icon paths, generated from the icon names the app uses |
