#!/bin/sh
# Builds the p0 spike for wasm32-unknown-unknown and writes web/spike/p0/dist.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here/spike/p0"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$here/../../target-web}
cargo build --release --target wasm32-unknown-unknown
wasm=$(ls -t "$CARGO_TARGET_DIR"/wasm32-unknown-unknown/release/rscode-web-p0.wasm | head -1)
rm -rf dist
mkdir dist
wasm-bindgen --target web --out-dir dist --no-typescript "$wasm"
cp index.html dist/
echo "wasm $(stat -c%s "$wasm") bytes, gzip $(gzip -9 -c "$wasm" | wc -c) bytes"
