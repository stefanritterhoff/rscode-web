#!/bin/sh
# Builds the visual probe spike for wasm32-unknown-unknown and writes web/spike/visual/dist.
#
# The page answers two questions web/plan-visuals.md used to leave open - does gpui_web paint a
# box-shadow, does it tick with_animation - and web/tools/probe-visual.mjs asserts both on pixels.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here/spike/visual"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$here/../target-web}
cargo build --release --target wasm32-unknown-unknown
wasm=$(ls -t "$CARGO_TARGET_DIR"/wasm32-unknown-unknown/release/rscode-web-visual.wasm | head -1)
rm -rf dist
mkdir dist
wasm-bindgen --target web --out-dir dist --no-typescript "$wasm"
cp index.html dist/
echo "wasm $(stat -c%s "$wasm") bytes, gzip $(gzip -9 -c "$wasm" | wc -c) bytes"
