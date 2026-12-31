#!/bin/sh
# Refreshes public/ (the app) and src/core* (the shared engine code) from the Rust sources.
set -e
cd "$(dirname "$0")"
[ "$1" = core ] || { sh ../web/build.sh; rm -rf public; mkdir public; cp ../dist/index.html ../dist/snake.js ../dist/snake_bg.wasm public/; }
CARGO_TARGET_DIR=../target/core cargo build --release --target wasm32-unknown-unknown --manifest-path core/Cargo.toml
wasm-bindgen --target web --no-typescript --out-dir src --out-name core ../target/core/wasm32-unknown-unknown/release/snake_core.wasm
