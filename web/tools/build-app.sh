#!/bin/sh
# Builds the port - native/crates/app - for wasm32-unknown-unknown and writes web/app/dist.
#
# This is the build the goal is about: the crate that is rscode, not the feasibility page that
# reimplements a slice of it (web/port-plan.md). It is served at /app/ beside that page so the two
# can be compared while the port is pulled in, module by module.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$here/.." && pwd)
export VSCODE_SRC=${VSCODE_SRC:-$root/upstream}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$here/../../target-web}

cargo build -p app --release --target wasm32-unknown-unknown --manifest-path "$root/native/Cargo.toml"

wasm=$(ls -t "$CARGO_TARGET_DIR"/wasm32-unknown-unknown/release/rscode.wasm | head -1)
out=$here/app/dist
rm -rf "$out"
mkdir "$out"
wasm-bindgen --target web --out-dir "$out" --no-typescript "$wasm"
cp "$here/app/index.html" "$out/"

echo "module $(stat -c%s "$wasm") bytes, gzip $(gzip -9 -c "$wasm" | wc -c) bytes"
echo "served $(stat -c%s "$out/rscode_bg.wasm") bytes, gzip $(gzip -9 -c "$out/rscode_bg.wasm" | wc -c) bytes"
