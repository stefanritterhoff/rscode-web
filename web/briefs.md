# Briefs for one agent each

A brief is one agent's whole job: the files it owns, what to do, the check it must show, and the number it moves. Two agents can run at once when their file sets do not overlap; the coordinator files (`native/Cargo.toml`, `native/Cargo.lock`, `crates/app/Cargo.toml`, `crates/app/src/main.rs`, `crates/host/src/lib.rs`, `native/vendor/*`) belong to whoever merges, and the briefs below say so where it matters.

The goal is to pull `native/crates/app` into the wasm build and patch what a browser cannot do, not to grow `web/feasibility` (`README-web.md`, "The goal"; the first entry of `web/decisions.md`). A brief that asks for a feature to be written again in the spike has to say why the module in `native/crates/app` cannot be pulled instead, and the owner agrees before that work starts.

Every brief is aimed at one number: what `sh web/tools/port-errors.sh` reports. It lifts every module gate in `main.rs`, compiles for `wasm32-unknown-unknown`, prints the total, the same total grouped by *cause*, the worst files and the first errors, and writes the whole list to `/tmp/port-errors.txt`. It restores `main.rs` on the way out, including on Ctrl-C, so a run never leaves the tree lifted. `sh web/tools/port-errors.sh --filter workbench` narrows the file tables to one path. The gates that survive the run are the port's current answer; the errors are what the gates are hiding.

Today: **zero errors** with the workbench in and the five cut features gated out - the batch below is closed, and `native/crates/app` draws its own workbench in a browser (`web/decisions.md`). `port-errors.sh`, which lifts *every* gate including the cut features', is the other number and reads what the terminal, the notebooks and the debug session would cost.

## Open briefs, one per cause

The order of the work is the order of this table, not the order of the file tree: the core of `app` is one strongly-connected component (`editor` is referenced by 509 files, `workbench` by 417), so there is no smallest-first order inside it and what orders the work is what has to be *decided* — one removed crate at a time.

| # | Cause | Errors | The decision it needs |
|---|---|---:|---|
| B1 | `exthost` | 245 | hide the extension surface, or stand the types up |
| B2 | `textmate` + `onig` | **0** | **done** - a per-target dependency, `crates/onig-wasm` |
| B3 | `storage` | 42 | a store, or persistence gated |
| B4 | platform functions | 45 + 32 | wasm arms, as `keyboard_layout/web.rs` |
| B5 | `ghostty_vt` + `treesitter` | 22 + 14 | terminal and folding gated as features |

## B1 `exthost`: hide the extension surface

Owns the extension files: `crates/app/src/extensions_model.rs`, `extension_enablement.rs`, `extension_point_messages.rs`, `extension_host_start.rs`, `extension_host_restart.rs`, `host_sync.rs`, `cli_process.rs`, and under `workbench/`: `extension_management.rs`, `extensions_view.rs`, `extensions_list_view.rs`, `extension_editor.rs`, `manage_stores.rs`. Do not touch `editor/`, `syntax.rs`, or any crate outside `app`.

Do: the extension host is out of scope for v1 (`web/port-plan.md`), so these files come *out* of the wasm build rather than being ported. Gate the `mod` declarations that reach them, in `main.rs` for the top-level ones and in `workbench.rs` for its own, and then follow the compiler into the files that stay: `workbench.rs` itself carries 8 `exthost` errors from extension-related fields, methods and view registration, and each of those becomes either a `#[cfg(not(target_family = "wasm"))]` item or a capability flag that hides the entry point (the Extensions icon in the activity bar, its palette commands, its keybindings).

Do not stand up a fake `exthost` crate. The rule from the port plan is hide, not stub: a stand-in type compiles the extension UI that then has nothing behind it, which is a worse state than the UI being absent, and it is the shape of change that turns a port into a rewrite. Where a *type* is all that a surviving file needs — an extension id, a description — this crate already has the pattern: `no_extensions::ScannedExtension` is `extensions`' own struct with the same fields, gated to wasm.

Done when: `sh web/tools/port-errors.sh` loses the `exthost` cause, `cargo check -p app --target wasm32-unknown-unknown` still passes with the gates that are left, and the extension entry points are gone from the wasm build rather than disabled at runtime.

Check: `sh web/tools/port-errors.sh`, then `cargo check -p app --target wasm32-unknown-unknown` (with the default gates, which must stay at 0 errors), then `sh web/tools/build-app.sh` and load `/app/` in a browser to confirm nothing about the extension surface is drawn.

Report: the before and after total, the modules that came out, and every place you had to touch a file you did not own.

## B2 `textmate` and `onig`: a grammar engine, or colours gated - **done**

Owns `crates/app/src/syntax.rs`, `syntax/tree_sitter.rs`, `crates/app/src/onig_wasm.rs`, and `workbench/inspect_tokens.rs`.

Do: `syntax.rs` carries 25 of the 51 `textmate` errors and the theme's token colours go through it, so this is the difference between a monochrome editor and a coloured one. `crates/app/src/onig_wasm.rs` already is the seam: Oniguruma's API over the `regex` crate, with `use crate::onig_wasm as onig;` aliasing every call site on wasm, and 74 `onig` errors went to 7 when it landed. The 7 that are left are the API it does not implement yet — `Region`, `SearchOptions`, and whatever `editor/find/search.rs`, `editor/section_headers.rs` reach for — so the first half of this brief is finishing that shim.

The second half is the question the shim does not answer: `textmate`'s own grammar and theme loading, which is the layer *above* Oniguruma. Oniguruma itself cannot be linked (`onig_sys` needs libc headers, and `vscode-oniguruma`'s `onig.wasm` is an emscripten build the page loads as a peer, not something cargo links), so the options are the ones in `web/decisions.md`: a wasm grammar engine that reads the same `.tmLanguage.json` files `textmate` reads, an `onig.wasm` runtime bridge behind the `onig_wasm` seam, or no colours in v1. Write which one and why in `web/decisions.md` before writing the code, and prefer the option that keeps `syntax.rs` compiling unchanged.

Done when: either the `textmate` cause is gone and a Rust file in the browser has the native theme's colours, or the decision is written and `syntax.rs` is gated so the cause is gone and the editor draws monochrome.

Check: `sh web/tools/port-errors.sh --filter syntax`, then the same for `onig`, then the page.

Report: the before and after counts, the decision, and what the mechanism you chose does not provide that `textmate` would have.

## B3 `storage`: a store, or persistence gated

Owns `crates/app/src/user_data_profile.rs`, `profile_template.rs`, `settings_import.rs`, `workbench/profiles_editor_view.rs`, `workbench/testing_profiles.rs`, and the `storage` call sites in `workbench/workspace_editing.rs`.

Do: `storage` is system SQLite, and the port's answer is `sqlite-wasm-rs` over OPFS. That is a whole provider and it needs the OPFS seam that is not written yet, so the cheaper correct move is the one that matches v1's scope: gate persistence out of the wasm build for now — profiles, workspace storage, the state database — and keep the in-memory state the app already builds at boot, so the editor works and forgets. Say in `web/decisions.md` what a reload loses, so nothing silently claims to persist.

Done when: the `storage` cause is gone from the error table, the app still compiles for wasm, and `web/decisions.md` has the entry that says which state does not survive a reload.

Check: `sh web/tools/port-errors.sh --filter storage`, then `cargo check -p app --target wasm32-unknown-unknown`.

Report: the count before and after, and the list of state that does not persist.

## B4 platform functions: wasm arms

Owns `crates/app/src/power.rs`, `system_wide_keybindings.rs`, `webview.rs`, `crates/app/src/workbench/process_explorer.rs`, `workbench/host.rs`, `workbench/localization.rs`, and `crates/app/src/cli.rs`.

Do: these are the sites where the code calls something the platform crate does not offer on wasm — the 45 "not found in this scope" errors — plus the 32 "no such item in `crate::`" that follow from a module being gated. The pattern is already proven twice: `keyboard_layout/web.rs` is a wasm arm behind the same three public functions, and `product.rs` has a wasm `is_bundled` that answers `false`. Each of these becomes a wasm arm returning the honest answer — no power state, no global hotkey, no webview, no process to explore — never a `panic!` or `unimplemented!`, and never a native-only module pulled back in for one call.

Done when: the "not found in this scope" and `crate::` causes are gone, and every capability the arms declare is a capability the UI hides.

Check: `sh web/tools/port-errors.sh --filter power` (and each other file), then the page.

Report: each site, what it called, and what the wasm arm answers.

## B5 `ghostty_vt` and `treesitter`: terminal and folding as features

Owns `crates/app/src/terminal*`, `workbench/terminal_view*`, `workbench/terminal_*.rs`, `workbench/inspect_tokens.rs`'s tree-sitter half, `languages/grammars.rs`, `syntax/tree_sitter.rs`.

Do: both crates are already out of the wasm dependency graph, and both features are out of scope for v1 — the terminal needs `ghostty_vt` fed by something with a pty, and folding needs grammars the port does not load. Gate the modules that reach them and hide the entry points (the Terminal panel and its palette command, the folding commands and the outline), rather than leaving them present and broken.

Done when: both causes are gone from the error table and the wasm build has no terminal or folding entry point.

Check: `sh web/tools/port-errors.sh --filter terminal` and `--filter tree_sitter`.

Report: the count, the modules gated, and the entry points hidden.

## What is left, and why it is a batch and not a cause

**Closed.** The batch walked 126 to zero: five workers on disjoint files, the coordinator on `main.rs`, `workbench.rs`, `editor.rs` and the eight sites their gates orphaned. The workbench is in the wasm build, `cargo build -p app --release --target wasm32-unknown-unknown` links, and `/app/` draws the menu bar, the editor column and the status bar (`web/decisions.md`, "The browser opens the workbench itself"). What that leaves open is in "The next increment" below.

The causes were answered. `onig` and `textmate` are at zero, and two crates that were listed as impossible now build: **`exthost` and `storage` check for `wasm32-unknown-unknown`**, so `web/status.md` reads 11 of 13 crates and only `ghostty_vt` and `treesitter` fail, both out of scope for v1.

What remains is a gate state, and there is a tool for it: **`sh web/tools/port-batch.sh`**. It opens the set the workbench shell needs - `workbench`, its core, and the modules both import - closes the five features v1 cuts, and reports what is left, grouped by file and by what is missing. It restores `main.rs` and `editor.rs` on the way out. `port-errors.sh` answers a different question ("how far is the whole crate", 190 errors) and counts files that are already out of the build, which is why the two numbers differ.

Today: **126 errors**, and they are no longer one shape. The name-resolution layer is done: the surviving files no longer *name* a cut feature, because the features kept their names - `workbench/editor_ids.rs` and `workbench/view_ids.rs` hold the schemes, the serializer ids, the container id and the quick-open prefixes, `crate::mime`, `crate::terminal_text` and `crate::ansi` hold the table, the format string and the palette, and `webview` grew the wasm arm the three desktops already had (`supported()` is false, so the webview views compile and show nothing). What the compiler reports now is one layer down, and it is five kinds of work:

| Kind | Count | What it is |
|---|---:|---|
| methods on `Workbench` | ~25 | `create_terminal`, `terminal_editor_body`, `run_terminal_quick_fix`, `serialized_terminal_editor`, `record_terminal_command`, `begin_tree_sitter_jobs` and their like are defined in the cut files; the callers are surviving views |
| the second window | ~20 | `AppState`, `WindowRequest`, `open_window(_or_log)`, `windows_state`, `add_recently_opened`: a page has one window and no window manager |
| `onig-wasm`'s API | ~6 | the shim returns tuples where `onig::Match` is expected, and has no `foreach_name`; `editor/section_headers.rs` and the snippet transform are what reach for them |
| the terminal core | 22 | `ghostty_vt` itself, which v1 cuts |

The clock is done (`crate::clock`), and so are the pure parts: `crate::mime`, `crate::terminal_text`, `crate::ansi`, `workbench/editor_ids.rs`, `workbench/view_ids.rs` and `webview/web.rs`. What is left is per-file gates plus the two decisions below.

## The next increment

The workbench batch closed at zero errors, and the four rows that followed it are closed too: the icons, a folder, the file icon theme, and the first load under budget (13,214,732 gzipped against 15,000,000, from `opt-level = "z"` alone). What is left is the list below, each item a browser fact with a named shape.

| # | Work | Why it is next | Done when |
|---|---|---|---|
| N5 | **Token colours**: compile the built-in languages' `contributes.languages`/`grammars` and the grammars themselves into the module, the way `theme/web.rs` compiles the theme | the wasm `main` passes `Languages::new(&[])` and `textmate`'s registry reads each grammar with `std::fs`, so every file opens as Plain Text; it is the difference between a workbench and an editor | a Rust and a Markdown file draw the theme's token colours in the page |
| N6 | **Search the folder in Rust**: a walk over the files `files::browser` holds, using `crates/search`'s query and `regex` for the matching, with the wasm arm of `spawn_text_search` calling it instead of answering `Err` | the engine is ripgrep and `std::process::Command` is `Unsupported`; the page now says so rather than claiming the path is missing | `Ctrl+Shift+F` returns hits for a query in the page |
| N7 | **Paste** through an awaited clipboard read in the paste action (upstream's `await clipboardService.readText()`), not a second paste path | `gpui_web`'s `Platform::read_from_clipboard` answers `None` because `navigator.clipboard` is a promise, and the consumed keydown stops the browser's own `paste` | `Ctrl+V` and the context menu's Paste both put the clipboard in the buffer, multi-line and with indentation |
| N8 | **The `web-time` panic** - **fixed**, proof outstanding | it was `KeybindingsEditor::new`'s `Instant::now() - TABLE_BORDER_FADE`, the tree's only production `Instant - Duration`, run at boot; `checked_sub` now (`web/decisions.md`) | 50 reloads of the page with no panic in the console - needs a browser, so it is the next session's first check |
| N9 | **Small surfaces**: the four `workbench.action.zoom*` commands are registered nowhere, the sidebar's title actions wrap onto the first tree row, the find widget's Escape stops closing after a click moves the focus, and the palette's `?` filters to nothing where upstream shows "No matching commands" | found while walking the v1 list; each is one small fix in a file nobody has open | each behaves as upstream does, proved by a probe |
| N10 | **The user's own files**: `keybindings::OS` is Linux on every page, and `keybindings::user_keybindings` reads through `std::fs` instead of `files::fs` | a Mac page's `Cmd` chord matches nothing, and a `keybindings.json` in the page's folder is never read | a rebound key works in the page, on a page that says it is a Mac |

## The two decisions left

**One window.** `AppState` is the global every window shares, and the wasm build has nowhere to put it yet: it holds the runtime, the scanned extensions, the app root and `user_data`. A page needs one field of it (`user_data`, which the workspace mtime and the recent list write through), so the arm is small - but where `user_data` *points* is stage F7's decision (OPFS, and a path under it), and inventing one here would put a made-up path in the build. Answer F7 first, then add `#[cfg(target_family = "wasm")] struct AppState { user_data: PathBuf }` and set it in the wasm `main`, which is three lines in `crates/app/src/main.rs`. The five callers in `workspace_editing`, `workspace_actions`, `lifecycle` and `unattended_restart` then keep working, and `WindowRequest`/`open_window`/`windows_state` stay gated where a page has no window manager.

**The terminal's methods.** ~25 call sites in surviving views call `Workbench` methods that live in `terminal_view`, `terminal_editor`, `terminal_contrib` and `terminal_host`. Every one is a view asking a terminal to do something no page can do, so every one is a gate on the call site - not a stub on the `Workbench`, which would compile the call and leave it doing nothing at runtime.

## The wall, in order of how much it buys

1. the ~25 terminal method calls (5-10 a file, all one shape)
2. the multi-window call sites, once F7 answers where `user_data` is (~15)
3. `crates/onig-wasm`'s remaining API (~6, one crate, its own tests)
4. `&Vec<ScannedExtension>` where a `&[_]` is expected (3), `SoundPlayer::play` and `ExtensionHost::terminate` arms (2)

So a brief here owns one file and one cut feature: gate the references out of that file, run `sh web/tools/port-batch.sh`, and show the total falling. Nothing in this batch needs a feature written.

## The residue, by file

After B1–B5 the remaining errors are per-file work, not per-cause work. The queue, worst first, as measured: `syntax.rs` 28, `workbench.rs` 19, `workbench/extension_management.rs` 19, `workbench/extensions_view.rs` 18, `workbench/profiles_editor_view.rs` 16, `cli_process.rs` 15, `workbench/workspace_editing.rs` 13, `extension_host_start.rs` 13, `workbench/inspect_tokens.rs` 12, `workbench/extension_editor.rs` 10, `workbench/configuration.rs` 10, `webview_panels.rs` 9, `manage_stores.rs` 9, `extension_host_restart.rs` 9, `host_sync.rs` 9, `process_explorer.rs` 8, `workbench/host.rs` 8, `power.rs` 8, `launch.rs` 8. A brief that takes one of these owns exactly that file and nothing else.

## A rule every brief inherits

Do not re-gate a module that `main.rs` deliberately brought into the wasm build. Bringing one back in is the work; taking one out to make a number smaller is not, and the measurement only means something because the gates on the way in were each a decision recorded in `web/status.md` or `web/decisions.md`.

## Merged briefs

The five spike-era briefs, kept as the record of what the feasibility page earned. Each is one row of the capability table in `web/status.md`, which is the authoritative account.

| Brief | Outcome |
|---|---|
| W1 file access | `showDirectoryPicker()` where the browser has it, OPFS otherwise; a dropped folder opens through the same path; Ctrl or Cmd S writes back through the `FileSystemFileHandle` |
| W2 selection and clipboard | an anchor and a caret with shift-click, shift-arrows and drag, painted per row; copy, cut and paste through `navigator.clipboard` |
| W3 syntax colours | Rust, Markdown and TOML through a tokenizer written for the page, in the native theme's colours — the temporary engine B2 replaces |
| W4 crate triage | `files` and `search` check for wasm; the blocker was `trash`'s per-OS module, not the build script |
| W5 tracker in CI | `status.mjs --check` in the workflow, comparing each crate's pass/fail only, because the blocker column depends on which dependency cargo reports first |

## Follow-ups found while merging

Two things the first four briefs left behind, each small enough to ride along with the next change in its area.

The explorer lists files in the reverse of the order the page publishes them, so row 0 opens `main.rs` rather than `Cargo.toml`. A list that depends on `enumerate` order will keep doing this; sort by name with folders first and assert it in the probe.

`main.rs` needed a real merge, not the two lines W1 and W2 assumed: the line renderer now cuts a syntax span wherever a selection or caret background starts or stops, so a selected keyword keeps its colour. Anyone else adding a highlight goes through that one function, or colour and selection will disagree again.
