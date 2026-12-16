# rscode-web

The web target of [rscode](https://github.com/rokartur/rscode), which is a Rust and GPUI port of VS Code 1.150.

This repository is a fork of rscode that holds the web work: the browser build of the workbench, the proofs behind it and the page that serves the result. The port itself lives upstream, so a change here that belongs to every platform belongs in a pull request against `rokartur/rscode`.

## The goal

The goal is not to write a browser editor. It is to carry rscode into a tab: take `native/crates/app` and the crates it needs as they are, and patch only what a browser cannot do, until the page is roughly at parity with vscode.dev. Copy first, write second. A file that compiles on `wasm32-unknown-unknown` unchanged is the best outcome and the one to aim for; a rewrite is the last resort, and it is recorded as debt rather than as progress.

The feasibility page is not the product, and it is not on this branch. It exists to answer one question - can the UI stack run on `wasm32-unknown-unknown` at all - and the answer is yes: `gpui_web` paints on a canvas, fonts and text render, the keyboard and mouse arrive, and a folder opens through the browser's file system. Everything it grew after that answer, however much of a workbench it looked like, is a separate and disposable implementation of things `native/crates/app` already has. It was 13,514 lines of exactly that, and it left `web` for the `feasibility` branch, where its generator scripts and its Playwright probes went with it. The URL serves the port now: `/` is `native/crates/app` built for wasm, with the same tree mirrored under `/app/`, and the proof page is a branch you can check out rather than a site you can visit (`web/decisions.md`).

"Parity with vscode.dev" in this repository means the v1 list and nothing more: open a folder from the disk, edit a file, save it with the colours it has on the desktop, find and replace in the file, search the folder, the command palette, tabs, menus, settings and keybindings. It does not mean the extension host, terminals, debugging, notebooks, webviews, remote targets, updates or a second instance - vscode.dev does not have most of those either, and the ones it does have it gets from a JavaScript extension host that a Rust build cannot host.

`web/plan.md` is the plan the work follows, and it is one file: where the port stands now, the invariant that a file compiling unchanged is the best outcome, stages S0-S10 with their state, the queue of what is next, the order to do it in, and the fence around v1. It carries no briefs and no per-phase notes - the spike-era plans were written against the hand-written page and are gone.

## Where things live

| Path | What it is | May it grow? |
|---|---|---|
| `native/` | rscode itself, as forked: the thing being ported, and where the port's work lands | yes - this is the product |
| `native/crates/app` | the workbench, 346,238 lines; in the wasm build, with the terminal and every process-backed feature gated out | yes |
| `web/app/` | the port's own page shell: `native/crates/app` built for wasm, served at `/app/` | yes - this is the port's page |
| `web/tools/` | `build-app.sh`, `status.mjs` (the tracker), `port-errors.sh` and `port-batch.sh` (the measurements), the two asset generators | yes |
| `web/*.md` | `plan.md` (the plan and the queue), `decisions.md` (the why), `status.md` (the numbers, generated), `env.md` (what a machine needs) | yes |
| `.github/workflows/web.yml` | builds the port, checks the tracker, publishes it to `gh-pages` | yes |
| `gh-pages` | the published port, at `/` and under `/app/`, which is what the URL serves | machine-written |

The branch that carries the port is `web`. `main` mirrors upstream rscode and takes nothing from here directly; task branches (`task/<id>`) branch off `web` and merge back into it.

## What works today

The port boots in a tab. `web/app/` serves `native/crates/app` built for `wasm32-unknown-unknown`, and what it draws is the workbench's own window - the menu bar with its command center, the activity bar and the view containers with their codicons, the explorer with a real folder and its Seti file icons, a tab with the file's text, the gutter, the breadcrumbs, the panels, the status bar - at 41,638,169 bytes after `wasm-bindgen`, 13,122,290 gzipped, inside the 15 MB the plan allows - the last run of the `Web` workflow, which is the only place a release build happens.

A folder opens: `showDirectoryPicker()` where the browser has one, the origin private file system otherwise, walked once at boot and published to the crate as a synchronous file system (`files::browser`, `files::fs`). Typing, every editing key, undo and redo, `Ctrl+S` writing back through the page's folder, find and replace, `Ctrl+B`, the command palette with its modes, tabs and split groups, the menus, the settings editor, the keybindings editor, selection by pointer and by keyboard, the wheel and the scrollbar, the context menu, `Alt` mnemonics, chord sequences and IME composition all work.

Three things do not, each for one browser fact: paste (`navigator.clipboard` is a promise, and `gpui_web`'s synchronous read answers `None`), token colours (`Languages::new(&[])` - the grammars are read from a folder a page does not have), and searching the folder (the engine is ripgrep and a page spawns no process). A fourth did not work and was a bug rather than a fact: `KeybindingsEditor::new` back-dated a 200 ms fade with `Instant::now() - 200ms`, and a page's clock is the document's age, so a boot that finished inside 200 ms subtracted past the epoch and died in `web-time` (`d0cd85d`). The three are `web/plan.md`'s N5-N7 with their shapes; `web/decisions.md` has the reasons.

The proof page is on the `feasibility` branch: a title bar, an activity bar, an explorer that switches files, a tab per open buffer, a gutter with line numbers, a caret, a scrolling window that follows the caret, a status bar, a command palette and a folder opened through `showDirectoryPicker()` with `Ctrl` or `Cmd` `S` writing back through the file handle. It is what answered the platform question, and it is kept because it is what answered the platform question, and because a page that answered a question should still be buildable from somewhere.


## How it compares

For orientation: where the port stands against VS Code, against `vscode.dev` (the v1 target in "The goal" above) and against rscode, whose code this is. rscode's column is its own ledger - `port/ledger.md` counts 442 of 442 upstream parts matching 1:1 and 41 rows `removed` on purpose - so its `no`s are decisions, not gaps. This repo's column is `sh web/tools/port-batch.sh` at zero errors plus the page probes; `vscode.dev`'s is Microsoft's documented web limits and the only column not measured here, so re-read it from the docs before quoting it.

Legend: **yes**; **partial**, with the gap named; **no**.

### Editor

| | VS Code desktop | vscode.dev | rscode | rscode-web |
|---|---|---|---|---|
| Typing, keys, selection, undo/redo, multi-cursor, folding, word-based suggest, minimap | yes | yes | yes | yes |
| Syntax colours | yes | yes | yes - textmate and tree-sitter | no - plain text, N5 |
| Find and replace in the file | yes | yes | yes | yes |
| Find in files | yes - ripgrep | yes - in the workspace | yes - `crates/search` over rg | no - N6 |
| Large files | yes | partial - DOM text degrades | yes - 21,627 files ready in 1.9 s, 199 MiB peak | partial - GPU canvas, not measured on big files |

### Files and clipboard

| | VS Code desktop | vscode.dev | rscode | rscode-web |
|---|---|---|---|---|
| Open a local folder | yes | partial - File System Access, Chromium only | yes | partial - File System Access in Chromium, OPFS otherwise |
| Save | yes | partial - same limit | yes | yes - through the page's handle |
| Paste | yes | yes | yes | no - the clipboard is a promise, N7 |
| Drag files in from the OS | yes | partial | yes | no |

### Workbench

| | VS Code desktop | vscode.dev | rscode | rscode-web |
|---|---|---|---|---|
| Palette, quick open, menus, context menus | yes | yes | yes | yes |
| Keybindings | yes | yes | yes | partial - upstream's defaults; `keybindings.json` unread and `Cmd` unmatched on a Mac, N10 |
| Settings and keybindings editors | yes | yes | yes | yes - settings writes the folder's `settings.json` |
| Icons and themes | yes - every theme | yes | yes | partial - Dark Modern and Seti compiled in, no theme picker |
| Terminal | yes | no | yes - ghostty, real PTYs | no |
| Tasks, debugging, testing | yes | no | yes - DAP and the built-in extensions | no - each needs a process |
| Source control (git) | yes | partial - GitHub repositories only | yes - the built-in git extension | no |
| Notebooks | yes | partial - web kernels only | yes - no notebook diff view | no - outputs need webviews |
| Webviews | yes | yes - iframes | yes - native views | no - `supported()` is false |
| Windows | yes | partial - browser tabs | yes - multi-window, restored | no - one page |

### Extensions and platform

| | VS Code desktop | vscode.dev | rscode | rscode-web |
|---|---|---|---|---|
| Extension host | yes - Node | partial - web extensions only | yes - VS Code's own, unchanged, on Bun | no - none in the page |
| Gallery | Marketplace | Marketplace, web extensions only | Open VSX, plus stores | - |
| Remote, tunnels, Codespaces | yes | yes | no - removed on purpose | no |
| Settings Sync | yes | yes | no - removed on purpose | no |
| AI, chat, agents | yes | yes | no - removed on purpose | no |
| Telemetry | yes, on | yes, Microsoft's | no - removed | no |
| Updates | yes | served | yes - own signed feed | no - a reload is the update |
| Offline | yes | partial | yes | yes - the module is cached, nothing is fetched |
| First load | an installer | served, nothing to install | an installer | 13,122,290 bytes gzipped, 2.0 s to a drawn frame |

The editor row is the desktop's editor code taking the same branches in the page: the probes behind `8e2d3fd` covered typing, every editing key, undo and redo, save, find and replace, selection, scroll, the menus, the palette, chords and IME; folding, multi-cursor and the minimap come from the same modules and have not each been probed.

Read the three columns together: rscode's `no`s are product decisions (AI, sync, remote, telemetry), and `vscode.dev`'s are its architecture - it has no process, so no terminal, no debugger, no tasks and no local git, and it makes up for that with a JavaScript extension host and the cloud. `rscode-web`'s are three browser facts (`web/plan.md` N5-N7) plus everything that needs a process, which is the gap `ferrite` is aimed at (`web/decisions.md`): a WASI host and a virtual file system in the page give the editor the half `vscode.dev` structurally cannot have, and the agent harness gives it something neither VS Code nor `vscode.dev` has.

## Track it

`web/status.md` holds the two numbers worth following: how many crates check for `wasm32-unknown-unknown`, and what the port's page weighs once built. It also carries a weighted capability table, and that one measures a page rather than the port - a hand-written workbench in the spike earned the same points - so its rows are the record of what the feasibility page established, cited by that page's module names, and re-earning one against `/app/` is a queue item in `web/plan.md` rather than a line to edit. `node web/tools/status.mjs` regenerates the crate table, the totals and the page weight from the code, and `--check` exits 1 when the file is stale. `web/plan.md` is where the work is chosen: a queue of browser facts with a named shape for each, and the order they are taken in.

**Startup measures itself.** Every load writes one line to the console and one object on `globalThis.rscode.metrics`:
`readyMs`, split into `folderMs` (reading the folder before the module is fetched), `glueMs` (the 158 KB of
JavaScript), `initMs` (fetching, compiling and instantiating the 41 MB module) and `frameMs` (the workbench's own
first paint) - beside what the module cost on the wire, `transferBytes` against `decodedBytes`, and whether it came
from the cache.

`initMs` holds both the transfer and the compilation, and they cannot be added: `instantiateStreaming` compiles
while the bytes arrive. The way to tell which dominates needs no tool - **load the page twice**. GitHub Pages sends
`max-age=600`, so a reload inside ten minutes is a cache hit: if the second `initMs` collapses while `wasm.ms` goes
to zero, transfer was the cost; if the second `initMs` is nearly the first with nothing on the wire, compilation was.

## Build it

`web/tools/build-app.sh` builds `native/crates/app` for `wasm32-unknown-unknown`, runs `wasm-bindgen` and writes `web/app/dist`, printing the raw and gzip size of the served module beside the 15 MB budget. It sets `CARGO_PROFILE_RELEASE_OPT_LEVEL=z` in the environment, because the workspace's release profile is tuned for the desktop's speed. It wants Rust 1.100.0, the target installed for that toolchain, and a `wasm-bindgen` CLI whose version matches the `wasm-bindgen` crate `native/Cargo.lock` pins.

A local look needs only a static server for that directory; `web/app/dist/index.html` fetches the module beside it. There is no Playwright probe for the port yet - the probes belong to the feasibility page and went with it - so a change is checked by loading the page.


## The numbers

Measured on the pinned toolchain with `gpui_web` built without its default `multithreaded` feature, so the page needs no shared memory and no cross-origin isolation, and with `opt-level = "z"`:

| Measurement | Value |
|---|---|
| the port after `wasm-bindgen`, raw | 41,638,169 bytes |
| the port after `wasm-bindgen`, gzip | 13,122,290 bytes, against a 15,000,000 ceiling |
| ready to type | 2,052 ms to a drawn frame |
| backend | WebGL2 |
| console errors | none |

Those are the last `Web` workflow's numbers, and they are the first build that carries the grammars: CI's sparse VS Code checkout had been missing `extensions/rust` and `extensions/markdown-basics` since N5, so the module registered no language and every file opened as Plain Text while the source said otherwise. A folder the build script names but cannot find now fails the build instead of being skipped (`web/env.md`), and the published module was checked for `source.rust` by content.

Measured on that module, the bundle's remaining levers are brotli (-29%, a hosting decision, since Pages serves gzip only), 946 KB of JSON schema a page has no use for, and possibly the image/SVG stack. Debug information stays: the name section is a quarter of the file and `fmt` is 2.4% of its code, and both were weighed against what they buy (`web/decisions.md`).

`wasm-opt` is measured and deliberately not used: `-Oz` buys 1.3 MB gzipped and drops the name section, and with it the Rust frames a panic prints. `web/status.md` carries the current numbers, and `web/tools/status.mjs` regenerates them from the code.
