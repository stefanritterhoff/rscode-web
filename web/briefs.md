# Briefs for one agent each

Five briefs for parallel work on the web target. Each owns a disjoint set of files, so two agents can run at once without touching each other; the shared files (`Cargo.toml`, `main.rs`, `web/status.md`) belong to whoever merges, and a brief says so where it matters. Every brief ends with the same reporting line: what changed, the check output, which row of `web/status.md` moved, and what it unblocks.

Before starting, an agent needs the toolchain the briefs assume: Rust 1.100.0, `rustup target add wasm32-unknown-unknown --toolchain 1.100.0`, and a `wasm-bindgen` whose version matches the one the build resolves. `web/tools/build.sh` builds and prints the size; `web/tools/serve.mjs` serves the output on loopback; `web/tools/probe.mjs` drives it in a browser and fails on a console error.

The goal is to pull `native/crates/app` into the wasm build and patch what a browser cannot do, not to grow `web/feasibility` (`README-web.md`, "The goal"; `web/decisions.md`, the first entry). A brief that asks for a feature to be written again in the spike has to say why the module in `native/crates/app` cannot be pulled instead, and the owner agrees before that work starts.

## W1 File access

Owns `web/feasibility/src/fs.rs` (new) and `web/feasibility/index.html`. Do not touch `main.rs` beyond the two lines that call into the new module, and do not touch `native/`.

Do: give the spike a real file system. Open a folder with `showDirectoryPicker()` where the browser has it and fall back to OPFS through `navigator.storage.getDirectory()`, list the folder's files into the explorer, load one when it is clicked, and write it back on `Ctrl` or `Cmd` `S` through a `FileSystemFileHandle`. Keep the async in JavaScript: the page prepares the listing before `init()` and hands the contents over as strings, so Rust never needs a future.

Done when: a folder opens, its files list in the explorer, editing one and saving writes the file, and a reload re-reads it from the folder rather than from local storage.

Check: `CARGO_TARGET_DIR=... sh web/tools/build.sh`, then `node web/tools/serve.mjs web/feasibility/dist 8080` and `node web/tools/probe.mjs`. Report the numbers the build prints and the row it moves: `open a real folder` and `save to disk`, 20 points together.

## W2 Selection and clipboard

Owns `web/feasibility/src/selection.rs` (new). Do not touch `fs.rs`, the palette, or the explorer.

Do: hold an anchor and a caret so `Shift` with the arrows or a click extends a selection, draw it as a background behind the selected range on each row, and wire `Ctrl` or `Cmd` `C` and `X` to `navigator.clipboard.writeText`. Paste needs `read_text`, which is async and needs a user gesture, so a key handler may have to hand the request to JavaScript and apply the result through a callback; if that proves awkward, land copy and cut first and say so in the report.

Done when: shift-click and shift-arrows select, copy puts the selection on the system clipboard, cut removes it, and paste either works or is documented as blocked with the reason.

Check: build, serve and probe as in W1, with a probe step that selects a known range and reads the clipboard back. Report the two rows it moves: `selection` and `clipboard`.

## W3 Syntax colours

Owns `web/feasibility/src/syntax.rs` (new). Do not touch the editor row rendering beyond what it takes to draw coloured spans, and do not touch `native/`.

Do: colour Rust, Markdown and TOML with a small tokenizer written for this, not with `textmate` or `treesitter`: `textmate` cannot build for the browser (`onig_sys` is C) and `treesitter` drags `wasmtime` in. Split each line into spans with a keyword, string, comment, number or plain kind and draw the spans with the theme colours the native port uses.

Done when: keywords, strings and comments are visibly distinct in all three file types, and the caret still lands on the right character inside a coloured line.

Check: build, serve and probe with a screenshot per file type. Report the `syntax colours` row, 8 points, and note in the report that this is a temporary tokenizer that a real grammar engine will replace.

## W4 Crate triage: files, then search

Owns `native/crates/files` only, and only on its own branch. Do not touch `web/`, `native/Cargo.toml`, or any other crate.

Do: make `files` check for `wasm32-unknown-unknown`. Its build script reads the VS Code tree through `VSCODE_SRC`, which a browser build cannot do, so the generated data has to become something checked in, and `notify` and `trash` have to be dropped from the wasm build behind a `cfg`. Keep the native build and its tests exactly as they are; the check for both is in the brief.

Done when: `cargo check -p files --target wasm32-unknown-unknown` passes, `cargo test -p files` still passes on the host, and `node web/tools/status.mjs` counts one more crate. Do not start `search` until `files` is merged, and do not change any trait to make the call sites fit.

Check: `cargo check --workspace`, `cargo test -p files`, `cargo check -p files --target wasm32-unknown-unknown`, then the status script. Report the new count against the old one, `2 of 11`.

## Follow-ups found while merging

Two things the first four briefs left behind, each small enough to ride along with the next change in its area.

The explorer lists files in the reverse of the order the page publishes them, so row 0 opens `main.rs` rather than `Cargo.toml`. A list that depends on `enumerate` order will keep doing this; sort by name with folders first and assert it in the probe that W1 added.

`main.rs` needed a real merge, not the two lines W1 and W2 assumed: the line renderer now cuts a syntax span wherever a selection or caret background starts or stops, so a selected keyword keeps its colour. Anyone else adding a highlight goes through that one function, or colour and selection will disagree again.

## W5 Tracker in CI

Owns `.github/workflows/web.yml` (new). Do not touch `web/status.md`'s prose or the spike.

Do: a job that installs the pinned toolchain with the wasm target, builds the spike with `web/tools/build.sh`, runs `node web/tools/status.mjs --check`, and fails when either the build or the tracker drifts. Do not edit `web/tools/status.mjs` or rewrite `web/status.md`: `--check` now compares only each crate's pass/fail, because the blocker column depends on which dependency cargo happens to report first and cannot be compared. If the check still flakes, report it with both runs. Cache the cargo registry and the target directory, because the job is useless if it takes longer than the change it checks. Keep it off the native CI workflows; they run on a Mac Studio and this one does not need one.

Done when: the workflow runs on a pull request to this fork, goes green on a current branch, and goes red when a row of `web/status.md` is stale, which is easy to prove by editing one by hand.

Check: push a branch and read the run. Report the run time and the failure message a stale row produces.
