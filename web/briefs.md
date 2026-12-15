# Briefs for one agent each

A brief is one agent's whole job: the files it owns, what to do, the check it must show, and the number it moves. Two agents can run at once when their file sets do not overlap; the coordinator files (`native/Cargo.toml`, `native/Cargo.lock`, `crates/app/Cargo.toml`, `crates/app/src/main.rs`, `crates/host/src/lib.rs`, `native/vendor/*`) belong to whoever merges, and the briefs below say so where it matters.

The goal is to pull `native/crates/app` into the wasm build and patch what a browser cannot do, not to grow `web/feasibility` (`README-web.md`, "The goal"; the first entry of `web/decisions.md`). A brief that asks for a feature to be written again in the spike has to say why the module in `native/crates/app` cannot be pulled instead, and the owner agrees before that work starts.

Every brief is aimed at one number: what `sh web/tools/port-errors.sh` reports. It lifts every module gate in `main.rs`, compiles for `wasm32-unknown-unknown`, prints the total, the same total grouped by *cause*, the worst files and the first errors, and writes the whole list to `/tmp/port-errors.txt`. It restores `main.rs` on the way out, including on Ctrl-C, so a run never leaves the tree lifted. `sh web/tools/port-errors.sh --filter workbench` narrows the file tables to one path. The gates that survive the run are the port's current answer; the errors are what the gates are hiding.

Today: **476 errors**, in 152 files. 51 of 126 top-level modules are in the wasm build, `textmate` and `onig` are at **zero** (B2 landed), and the next increment is not a cause but a batch - see "What is left" below.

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

The causes are answered - `onig` and `textmate` are at zero. What remains is the workbench and the core it shares references with, and these are the numbers, all from `sh web/tools/port-errors.sh` unless said otherwise:

- **34 of the 75 gated modules are already clean** when every gate is lifted: `theme`, `commands`, `output`, `explorer`, `snippets`, `suggest`, `undo_redo`, `semantic_tokens`, `brackets`, `dialog`, `diff_editor`, `merge_editor`, `navigation`, `symbol_icons` and the rest of that list in `web/port-plan.md`. They cannot be un-gated one at a time, because each imports another gated module.
- **With `mod workbench;` in and its submodules as upstream, the crate is 848 errors, 799 of them inside `workbench/`** - all `cannot find module or crate`, none of them retained-mode problems. Closing the submodules instead does not help: the pieces outside the workbench reference them, which is 809 the other way.
- **Opening the modules the shell needs takes that to 409**: `menus` alone is 150 of the 848, then `main_thread_quick_open` 39, `host_sync` 19, `file_icons`, `product_icons`, `recently_opened`, `policy`, `workspace_trust`, `update`, `webview`, `notebook`, `terminal`, `debug`, `storage`.
- What is left of the 409 is five cut features the workbench names: `exthost` 170, `debug` 77, `terminal` 62, `notebook` 49, `storage` 29, plus `clipboard` 13, `webview` 15, `update` 10 and `ghostty_vt` 8. Each is gated out of the file that names it, not ported.

So the next increment is one batch: open `menus` and the core, gate the five cut features out of `extension_management`, `extensions_view`, `debug_service`, `terminal_view`, `notebook_editor` and the entry points that open them, and walk 409 to zero. That is the commit after which the workbench draws.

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
