#!/bin/sh
# Builds the port - native/crates/app - for wasm32-unknown-unknown and writes web/app/dist.
#
# This is the build the goal is about: the crate that is rscode, not the feasibility page that
# reimplements a slice of it (web/plan.md). It is served at /app/ beside that page so the two
# can be compared while the port is pulled in, module by module.
#
# First load is this target's budget - 15 MB gzip, web/plan.md S10 - and the knob that buys it lives
# here rather than in native/Cargo.toml: a workspace has one release profile and the desktop's is tuned for
# speed (a chord has to reach a pixel), so the wasm build overrides the size knob through the environment
# Cargo already reads instead of changing what the desktop compiles with. Measured on this module:
# opt-level "z" takes 59,322,813 bytes / 18,792,115 gzipped after wasm-bindgen to 41,712,060 / 13,214,724;
# `wasm-opt -Oz` over that buys a further 1.3 MB gzipped and is not used, because it also drops the name
# section, and with it the Rust frames a browser prints in a panic stack, while 13.2 MB is inside the ceiling.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$here/.." && pwd)
export VSCODE_SRC=${VSCODE_SRC:-$root/upstream}
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$here/../../target-web}
# `debug = "limited"` is 96 MB of DWARF in this module that wasm-bindgen strips off again, so the link pays
# for it and nothing reads it. It does not change what is served; it changes how long the build takes.
export CARGO_PROFILE_RELEASE_DEBUG=0
export CARGO_INCREMENTAL=0
# The size knob. Overridable, because a smaller module is worth measuring against a faster one
# (CARGO_PROFILE_RELEASE_OPT_LEVEL=3 sh web/tools/build-app.sh is the profile native/Cargo.toml names).
export CARGO_PROFILE_RELEASE_OPT_LEVEL=${CARGO_PROFILE_RELEASE_OPT_LEVEL:-z}

# Run from `native/`, not from the root: rustup picks the toolchain by walking up from the working directory, and the
# file that pins it (`native/rust-toolchain.toml`) is one level below the root. From the root cargo answers with the
# default toolchain, which has no `wasm32-unknown-unknown`, and the build fails in `cfg-if` with "can't find crate for
# `core`" - a message about a missing target on a machine where the target is installed.
cd "$root/native"
# The module's own build stamp: the status bar shows it (`workbench.rs` `build_status_item`), which is how a page
# answers "am I looking at the new build" without a reload guess. `native/crates/app/build.rs` declares
# `rerun-if-env-changed` for it, so a new stamp recompiles instead of caching the old one.
export RCSCODE_BUILD_STAMP=$(date -u +'%d %b %H:%M UTC')
cargo build -p app --release --target wasm32-unknown-unknown --manifest-path "$root/native/Cargo.toml"

wasm=$(ls -t "$CARGO_TARGET_DIR"/wasm32-unknown-unknown/release/rscode.wasm | head -1)
out=$here/app/dist
rm -rf "$out"
mkdir "$out"
wasm-bindgen --target web --out-dir "$out" --no-typescript "$wasm"
cp "$here/app/index.html" "$out/"

# The terminal's JavaScript and CSS, beside the page that imports them (web/terminal.md): the shell, the preview1
# shim, its Tree over the page's own tree, and the panel. One rule rather than four copies, so a new file is served as
# soon as it is written, and the module's own build stays the line above.
for asset in "$here"/app/*.js "$here"/app/*.css; do
  if [ -f "$asset" ]; then cp "$asset" "$out/"; fi
done

# busybox for wasm32-wasip1, which the page fetches only when the terminal is first opened. Built rather than
# committed, because it is a C program and the script that builds it pins the toolchain and the checksums
# (web/tools/build-busybox.sh). A machine without it costs a cache-warm rebuild; a page without it still boots, and
# says what is missing when the panel opens, so this warns instead of failing the build.
busybox=$here/busybox/busybox.wasm
if [ ! -f "$busybox" ]; then
  sh "$here/tools/build-busybox.sh" >&2 || echo "warning: could not build busybox.wasm: the terminal will run no command" >&2
fi
if [ -f "$busybox" ]; then
  cp "$busybox" "$out/"
  echo "terminal busybox $(stat -c%s "$busybox") bytes, gzip $(gzip -9 -c "$busybox" | wc -c) bytes, fetched on first open"
fi

# The grammars, beside the page that fetches them: `crates/app/build.rs` `emit_languages` copies every built-in
# extension's grammar files into `OUT_DIR/grammars` with a `manifest.json` that says which language needs which, and
# the page asks for them from its own origin (`web/app/index.html`, `files::grammar`). A build that emitted none is not
# a smaller page - the module carries the language metadata and no grammar text at all, so every file would open in the
# default foreground - which is why this fails rather than publishing (`web/decisions.md`).
# The build script's output folder is cargo's to name: `<build>/app-<hash>/out` before cargo's shared build directory
# and `<build>/app/<hash>/out` after it, so both shapes are searched and the newest one is the build that just ran.
grammars=$(ls -td "$CARGO_TARGET_DIR"/wasm32-unknown-unknown/release/build/app-*/out/grammars "$CARGO_TARGET_DIR"/wasm32-unknown-unknown/release/build/app/*/out/grammars 2>/dev/null | head -1)
if [ ! -f "$grammars/manifest.json" ]; then
  echo "no emitted grammars tree under $CARGO_TARGET_DIR: the build script wrote none" >&2
  exit 1
fi
cp -R "$grammars" "$out/grammars"

served=$out/rscode_bg.wasm
served_bytes=$(stat -c%s "$served")
served_gzip=$(gzip -9 -c "$served" | wc -c)
echo "module $(stat -c%s "$wasm") bytes, gzip $(gzip -9 -c "$wasm" | wc -c) bytes"
echo "served $served_bytes bytes, gzip $served_gzip bytes"
# The grammars are the other half of the first load: nothing is downloaded until a language is opened, and each file
# keeps its own cache lifetime, so what matters here is the tree's weight and that every language has its entry.
echo "grammars $(find "$out/grammars" -type f | wc -l) files, $(du -sb "$out/grammars" | cut -f1) bytes, each fetched when its language is opened"
# The ceiling, printed beside the number it judges (web/plan.md S10). A report and not a gate: the page
# still has to boot and answer a click, and that is a browser step, not this one.
if [ "$served_gzip" -le 15000000 ]; then
  echo "budget: $served_gzip bytes gzipped, under the 15000000 the plan allows"
else
  echo "budget: $served_gzip bytes gzipped, $((served_gzip - 15000000)) over the 15000000 the plan allows"
fi
