# The port plan

This replaces the spike-era plan (M0–M5, P0–P8, waves) for everything after the feasibility page. That plan is kept only as the record of how the `wasm32-unknown-unknown` question was answered; the work from here is a port of `native/crates/app` into the browser, not a set of experiments.

## The invariant

Copy first, write second. A file of `native/crates/app` that type-checks for `wasm32-unknown-unknown` unchanged is the best outcome. Where a browser cannot do something, the change goes behind the host seam or a capability flag — never into a second implementation. `web/feasibility` is frozen (`web/feasibility/README.md`) and may only shrink.

## How progress is measured, in order

1. `cargo check -p app --target wasm32-unknown-unknown` — count the errors that are `app`'s own code, not a dependency's.
2. Which `app` modules are in the wasm build.
3. The page's capability table (`web/status.md`) — necessary, not sufficient: a hand-written page earns the same rows.

## Stages

Each stage ends with a check that can fail, and a commit that moves the first number above.

| # | Stage | What it does | Done when |
|---|---|---|---|
| S0 | Structure | branch `web`, proofs frozen, `frozen.mjs` in CI | **done** - CI green on `web` |
| S1 | Dependency graph | `app/Cargo.toml` split by target: `ghostty_vt`, `exthost`, `storage`, `onig`, `textmate`, `treesitter`, `libc`, `gpui_platform`'s platform features are native-only; `gpui_platform` loses its `multithreaded` default, which pulls `wasm_thread` and needs nightly | **done** - `cargo check -p app --target wasm32-unknown-unknown` reaches `app`'s source: 608 errors, 0 in a dependency |
| S1b | Gate the native-only modules | `#[cfg(not(target_family = "wasm"))]` on the module declarations and items that reach `exthost`, `storage`, `onig`, `textmate`, `ghostty_vt`, `treesitter`: 109 modules and 15 items, found by compiling and gating what fails, three rounds to converge | **done** - 608 → 0 errors; `app` is 7 of 12 crates and `web/status.md` says so |
| S2 | Host seam | **The file half already exists**: `files::FileSystem` is upstream's `IFileSystemProvider` shape - `Resource`, `Stat`, `capabilities`, `read_dir`, `read_file`, `write_file`, `mkdir`, `delete`, `rename`, `copy` - and `files::Disk` is its native provider. A new `trait Fs` would be a second abstraction for the same job, so the browser provider implements `files::FileSystem` over the File System Access API and OPFS instead (`files::BrowserFiles`, gated to wasm). What `files` does not cover - process, terminal, env, clock, clipboard, dialogs - is what `crates/host` is for, and it is smaller than this row first claimed | `cargo test -p files` passes natively; `cargo check -p files --target wasm32-unknown-unknown` includes a browser provider |
| S3 | wasm entry | `main.rs`: `#[wasm_bindgen(start)]`, wasm arms for `bundled`/`app_root`, no CLI, no second instance, no updater | an empty `app` window draws in a browser from `trunk build`-equivalent glue |
| S4 | `files` on the seam | replace `Disk`'s `std::fs` with `host::fs()`; `trash`/`notify` out of the wasm build | `cargo check -p files --target wasm32-unknown-unknown`; native tests still pass |
| S5 | Pure modules | `filters`, `fuzzy_scorer` and `list_tree` already compile for wasm; the keybinding cluster landed - `keybindings`, `keyboard_mapper`, `keyboard_layout` (with a wasm arm, `keyboard_layout/web.rs`), `contextkey` (Oniguruma replaced by the `regex` crate on wasm) and a `no_extensions` stand-in for `ScannedExtension`. What is left needs the core: `menus` imports `workbench` and `command_palette`, `snippets` imports `editor`, `languages`, `suggest` and `theme`, `undo_redo` imports `editor`, `quick_input` imports `main_thread_quick_open`. So the earlier claim that ~14,000 lines could come in before the workbench was wrong: only the keybinding cluster is independent of it | each compiles for wasm; each replaces the feasibility page's own copy |
| S6 | Workbench shell | Measured by removing every module gate at once: the whole crate is **476 errors**, not thousands, and they group into causes rather than a per-module order. The core is one strongly-connected component - `editor` is referenced by 509 files, `workbench` by 417, `commands` by 281, `menus` by 171, `theme` by 149 - so there is no smallest-first order inside it; what orders the work is the *cause*, and each cause is a decision about one removed crate: `exthost` 243 (stand-ins, or the extension surface gated), platform functions 44 (wasm arms, as `keyboard_layout/web.rs`), `storage` 42 (a store, or persistence gated), references to gated modules 30 (falls out), `ghostty_vt` 22 and `treesitter` 14 (terminal and folding, gated as features). `onig` and `textmate` are at **zero**: `crates/onig-wasm` is the engine as a per-target dependency (`decisions.md`) | the VS Code grid draws in the browser. **Done**: the batch's 126 errors are zero, the module links, and `/app/` draws the frame (`web/decisions.md`) |
| S7 | Editor view | `workbench/editor_view`, `editor`, text model, gutter, scrolling, selection, caret | typing edits a buffer in the browser |
| S8 | Explorer, settings, palette, panels, find, search, diff | in that order, each one module at a time | each row of the capability table is earned by `app`'s code, not the page's |
| S9 | Input and accessibility | keyboard, IME, pointer, clipboard, the `a11y` mirror | typing, paste and shortcuts work; a screen reader reads the editor |
| S10 | Budget and deploy | `wasm-opt`, split, lazy load; COOP/COEP; size and startup budgets | first load ≤ 15 MB gzip, ready ≤ 3 s, key-to-pixel ≤ 50 ms |

The numbers above are the distance to the *whole* app. Two measurements move the work from causes to modules, and one of them settles what S6 actually costs.

**The shell is not the wall, and the workbench is closer than its size suggests.** With `mod workbench;` in and every one of its 294 submodules closed, `workbench.rs` alone is 28 errors and all of them are imports of the core. With the submodules left as upstream, so the whole 215,838 lines compile, the crate is **848 errors and 799 of them are inside `workbench/`** - not thousands, and all of one kind: `cannot find module or crate`. Retained mode is not the problem it was feared to be; what is missing is the crates and app modules the workbench imports.

Opening the modules the shell genuinely needs - `menus` (150 of those errors), `main_thread_quick_open` (39), `host_sync` (19), `file_icons`, `product_icons`, `recently_opened`, `policy`, `workspace_trust`, `update`, `webview`, `notebook`, `terminal`, `debug`, `storage` - takes the same tree to **409**. The remainder groups by what the code asks for, in this order: `exthost` 170, `debug` 77, `terminal` 62, `notebook` 49, `storage` 29, `clipboard` 13, `webview` 15, `update` 10, `ghostty_vt` 8. Every one of those is a feature v1 cuts, so the work is gating each out of the file that names it - `extension_management`, `extensions_view`, `debug_service`, `terminal_view`, `notebook_editor` and the entry points that open them - rather than porting them.

The gate state the shell needs is a tool now - `sh web/tools/port-batch.sh`, which opens the workbench and its core, closes the five cut features and reports what is left - and it is **395 errors**, all references to those five from files that stay. `onig` and `textmate` are at zero, and `exthost` and `storage` came into the wasm build for the price of a `getrandom` feature and a `cfg` per transport: 11 of 13 crates check, and only `ghostty_vt` and `treesitter` do not, both out of scope.

The next increment is the workbench batch itself - open `menus` and the core it needs, gate the five cut features out of the files that reference them, and the count walks from 409 to zero. The 52-error measurement that motivated the earlier "one agent's session" claim was this same set with `workbench` still closed, which understated it: the editor and the workbench reference each other, so they arrive together.

Out of scope for v1, and cfg'd out rather than stubbed: extension host (`exthost`), terminal (`ghostty_vt`), debug adapters, notebooks, webviews, remote, updates, second instance, native menus. Features the port cannot offer are hidden behind a capability flag; nothing calls `unimplemented!` or `panic!` to hide work.

## Local builds with many worktrees

Agents working in parallel should each get their **own** `CARGO_TARGET_DIR`, not one shared directory, and should build through [`trucker`](https://github.com/alfredjeanlab/trucker) (`cargo install trucker`, then `[build] rustc-wrapper = "trucker"` in `.cargo/config.toml`). It is a `RUSTC_WRAPPER` that keeps compiled crates in `~/.cache/trucker` and restores them into each worktree by reflink, so a fresh worktree builds in a fraction of the time without a shared target directory.

A shared `target/` looks like the obvious saving and is the wrong one: cargo takes a lock on it, so parallel worktrees wait for each other. Trucker's own benchmarks, four worktrees of one commit: Zed builds its first worktree in 39 s against 422 s with a shared target directory, and a deep edit in 157 s against 420 s. Disk use also falls — 23 GB against 90 GB for plain cargo across four worktrees of Zed — because each artifact is stored once. Requirements: cargo 1.100 or newer (this workspace pins 1.100.0), and the store and the target directory on one filesystem (APFS on macOS; ext4 works and copies instead of reflinking).

This does not apply to CI. The tool's own documentation says it is not designed for GitHub Actions-like runners and points them at `rust-cache`, which is what `.github/workflows/web.yml` implements with `actions/cache`; runners are ephemeral, so there is no second worktree to save from.

## Build tooling

Three tools keep coming up, and they are not competitors so much as three different bets. None of them is on the publish path today.

- **`actions/cache` on `native/target`** (what `.github/workflows/web.yml` does). Keeps a run's compiled dependencies for the next run. Coarse - one key, one blob, and the whole entry lives inside the repository's 10 GB cache budget - but it is the right tool for an ephemeral runner, and after the save-on-miss bug in `decisions.md` it takes the port build from 214 s to 115 s.
- **[trucker](https://github.com/alfredjeanlab/trucker)**. Shares compiled crates between worktrees on one machine, in `~/.cache/trucker`. For the local swarm, not for CI (see "Local builds with many worktrees" above).
- **[blaze](https://github.com/indexable-inc/blaze)**. Not a cache at all: a from-scratch Rust compiler and build system with its own frontend, its own LLVM-free codegen and a per-*item* store, marketed at agents that want to check every edit. It is the fastest thing here when it works and the least proven.

Blaze cannot produce our artifact yet: what it builds for wasm is `wasm32-wasip1` executables and `wasm32-unknown-unknown` **cdylibs**, and the port ships a `wasm32-unknown-unknown` **binary**. So the publish path stays rustc, and the question worth answering is only whether `blaze check` typechecks this workspace quickly enough to speed up the module-by-module pull.

**Measured, 2026-12-15: it cannot be installed here.** The installer refuses on both machines this project runs on - `error: blaze release v0.20261203.1 has no build for Linux on x86-64` - so CI (`ubuntu-*` x64) and a Linux desktop are both out, whatever the README's platform table says about Linux x86-64. Only macOS arm64 is shipping a binary today. `.github/workflows/blaze.yml` stays as the tripwire: it is dispatch-only (or a push that touches only itself), it prints a `cargo check -p app` timing beside blaze's, and it costs one red check to learn when an x64 build appears.

## Rules

- One module per change where possible; the check is the stage's own command, run locally, not a full test sweep.
- `native/Cargo.toml`, `native/Cargo.lock`, `crates/app/Cargo.toml`, `crates/app/src/main.rs`, `crates/host/src/lib.rs` and `native/vendor/*` are coordinator files: they move once per stage, not once per module.
- A module is not "ported" because the page looks right; it is ported when `app`'s own file compiles for wasm and is what draws.
- Deleting the feasibility page's copy of a module is part of the commit that ports it, and the freeze baseline is re-blessed in that same commit.
