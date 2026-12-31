#!/bin/sh
# Refreshes src/core* (the engine code the server shares with the app) from the Rust sources.
set -e
cd "$(dirname "$0")"
CARGO_TARGET_DIR=../target/core cargo build --release --target wasm32-unknown-unknown --manifest-path core/Cargo.toml
wasm-bindgen --target web --no-typescript --out-dir src --out-name core ../target/core/wasm32-unknown-unknown/release/snake_core.wasm
