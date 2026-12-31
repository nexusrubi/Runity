#!/bin/sh
# Builds the browser version into dist/. Needs: rustup target add wasm32-unknown-unknown,
# and wasm-bindgen-cli of the same version as the wasm-bindgen crate in Cargo.lock.
set -e
cd "$(dirname "$0")/.."
cargo build --release --lib --target wasm32-unknown-unknown
wasm-bindgen --target web --no-typescript --out-dir dist target/wasm32-unknown-unknown/release/runity.wasm
sed "s/SIZE,/$(wc -c < dist/runity_bg.wasm | tr -d ' '),/" web/index.html > dist/index.html
