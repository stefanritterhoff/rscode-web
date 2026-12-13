# Web status

The tracker for the web target, in one file so a number cannot drift away from the code. `web/tools/status.mjs` regenerates everything between the markers below: it runs `cargo check --target wasm32-unknown-unknown` for every crate in `native/crates`, rewrites the crate table, adds up the capability points and reads the size of the last build. `node web/tools/status.mjs --check` exits 1 when the file is stale, which is what a CI job would run.

<!-- headline:begin -->
- editor capabilities in a browser tab: **62%** (62 of 100 points)
- crates that check for `wasm32-unknown-unknown`: **5 of 11**
- page weight after `wasm-bindgen`: 15,104,504 bytes, 4,494,207 bytes gzipped
<!-- headline:end -->

The capability table is the one part a script cannot decide: the points are a judgement about how much of a browser editor each row is worth, so they are written by hand and only the totals are computed. Raising a row's earned points is the definition of progress; adding a row means the definition changed, which is worth a sentence in the commit.

<!-- capabilities:begin -->
| capability | points | state | earned |
|---|---:|---|---:|
| open a real folder | 12 | `showDirectoryPicker()` where the browser has it, OPFS through `navigator.storage.getDirectory()` otherwise; the folder lists in the explorer | 12 |
| save to disk | 8 | Ctrl or Cmd S writes back through the `FileSystemFileHandle`; a reload re-reads the folder, not local storage | 8 |
| syntax colours | 8 | none | 0 |
| text input | 8 | typing, backspace, delete, Enter, Tab, arrows, Home, End | 8 |
| window, canvas, text rendering | 6 | one canvas through WebGL2, fonts embedded | 6 |
| multi-buffer and tabs | 6 | three buffers, tabs and explorer switch them | 6 |
| selection | 6 | an anchor and a caret: shift-click, shift-arrows and drag, painted per row | 6 |
| caret and mouse placement | 5 | a block caret, a click puts it where the pointer is | 5 |
| clipboard | 5 | Ctrl or Cmd with C, X and V, through `navigator.clipboard` | 5 |
| find and replace | 5 | none | 0 |
| command palette | 5 | five commands, filtered, Enter runs one | 1 |
| scrolling | 4 | follows the caret only; no wheel or scrollbar | 1 |
| undo and redo | 4 | undo only | 2 |
| settings | 4 | none | 0 |
| keybindings | 4 | none: the keys are hard-coded | 0 |
| menus and context menus | 4 | none | 0 |
| diff editor | 2 | none | 0 |
| status bar | 2 | file, position, length, language, store | 2 |
| accessibility | 2 | none: a canvas has no tree to read | 0 |
| **total** | **100** | | **62** |
<!-- capabilities:end -->

## Crates for the browser

Every crate in `native/crates`, checked for `wasm32-unknown-unknown` on the toolchain `native/rust-toolchain.toml` pins. The wasm target has to be installed for that toolchain, not for the default one: `rustup target add wasm32-unknown-unknown --toolchain 1.100.0`, or every crate fails with "can't find crate for `core`".

<!-- crates:begin -->
| crate | wasm32-unknown-unknown | first blocker |
|---|---|---|
| `app` | fail | error: The target OS is "unknown" or "none", so it's unsupported by the errno crate. |
| `config` | **pass** | — |
| `diff` | **pass** | — |
| `exthost` | fail | error: The wasm32-unknown-unknown targets are not supported by default; you may need to  |
| `files` | **pass** | — |
| `ghostty_vt` | fail | error: failed to run custom build command for `libghostty-vt-sys v0.2.1 (https://github. |
| `pixeldiff` | **pass** | — |
| `search` | **pass** | — |
| `storage` | fail | error: The wasm32-unknown-unknown targets are not supported by default; you may need to  |
| `textmate` | fail | error: failed to run custom build command for `onig_sys v69.9.3` |
| `treesitter` | fail | error: The target OS is "unknown" or "none", so it's unsupported by the errno crate. |
<!-- crates:end -->

Every remaining blocker is a dependency that assumes an operating system. Three are C or Zig build scripts — `onig_sys`, `zstd-sys` and `libghostty-vt-sys` — and those crates cannot build for the browser at all, so they need a provider behind a trait, not a feature flag. `storage` fails in `rusqlite`; `app` and `treesitter` fail in `errno` and `zstd-sys`; `exthost` fails in `getrandom`, which wants its `wasm_js` backend selected. The port's own build scripts are not a blocker: they read the VS Code tree through `VSCODE_SRC` and that is a host-side build, so nothing has to be generated and checked in.
Five crates pass, three of them already useful: `config` is the settings model the plan puts in S4, `pixeldiff` is the screenshot comparison the H3 parity check needs, and `diff` checks for the browser now that the upstream tree is present. `files` passes behind a `cfg` that drops `trash` for a target with no OS, and `search` passes with it, because its only blocker came through `files`.

## What moves the number

The largest single block is file access (open 12 + save 8): one task that reads a real folder and writes it back is worth more than everything else left, and it is also the piece that decides whether `std::fs` becomes a `host` trait. Syntax colours are the next 8, and they carry a real question, because `textmate` cannot build for the browser and `treesitter` pulls `wasmtime`.

Sizes, for the plan's budgets: 4.4 MB gzip today, against a 15 MB ceiling, on a page that reads 4.4 MB before the workbench exists at all.
