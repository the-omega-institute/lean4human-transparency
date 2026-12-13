#!/bin/sh
set -eu
rustup run 1.97.0 cargo build --manifest-path web/Cargo.toml --locked --target wasm32-unknown-unknown --release
mkdir -p web/dist/assets
wasm-bindgen --target web --no-typescript --out-dir web/dist/assets "${CARGO_TARGET_DIR:-web/target}/wasm32-unknown-unknown/release/log_web.wasm"
cp web/index.html web/dist/
cp web/src/style.css web/dist/assets/
