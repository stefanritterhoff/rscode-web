#!/bin/sh
# Builds the feasibility page for wasm32-unknown-unknown and writes web/feasibility/dist.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here/feasibility"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$here/../../target-web}
cargo build --release --target wasm32-unknown-unknown
wasm=$(ls -t "$CARGO_TARGET_DIR"/wasm32-unknown-unknown/release/rscode-web-feasibility.wasm | head -1)
rm -rf dist
mkdir dist
wasm-bindgen --target web --out-dir dist --no-typescript "$wasm"
cp index.html dist/
echo "wasm $(stat -c%s "$wasm") bytes, gzip $(gzip -9 -c "$wasm" | wc -c) bytes"
