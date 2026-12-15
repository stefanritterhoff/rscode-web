# rscode-web

The web target of [rscode](https://github.com/rokartur/rscode), which is a Rust and GPUI port of VS Code 1.150.

This repository is a fork of rscode that holds the web work: the browser build of the workbench, the proofs behind it and the page that serves the result. The port itself lives upstream, so a change here that belongs to every platform belongs in a pull request against `rokartur/rscode`.

## The goal

The goal is not to write a browser editor. It is to carry rscode into a tab: take `native/crates/app` and the crates it needs as they are, and patch only what a browser cannot do, until the page is roughly at parity with vscode.dev. Copy first, write second. A file that compiles on `wasm32-unknown-unknown` unchanged is the best outcome and the one to aim for; a rewrite is the last resort, and it is recorded as debt rather than as progress.

`web/feasibility` is not the product. It exists to answer one question - can the UI stack run on `wasm32-unknown-unknown` at all - and the answer is yes: `gpui_web` paints on a canvas, fonts and text render, the keyboard and mouse arrive, and a folder opens through the browser's file system. Everything it grew after that answer, however much of a workbench it now looks like, is a separate and disposable implementation of things `native/crates/app` already has. As pulled code lands, its own versions are replaced by it. `web/feasibility/README.md` states the rule and `web/tools/frozen.mjs` enforces it: that crate may shrink and may not grow, and CI goes red if it does.

"Parity with vscode.dev" in this repository means the v1 list and nothing more: open a folder from the disk, edit a file, save it with the colours it has on the desktop, find and replace in the file, search the folder, the command palette, tabs, menus, settings and keybindings. It does not mean the extension host, terminals, debugging, notebooks, webviews, remote targets, updates or a second instance - vscode.dev does not have most of those either, and the ones it does have it gets from a JavaScript extension host that a Rust build cannot host.

`web/plan.md` is the plan the work follows, and it is one file: where the port stands now, the invariant that a file compiling unchanged is the best outcome, stages S0-S10 with their state, the queue of what is next, the order to do it in, and the fence around v1. It carries no briefs and no per-phase notes - the spike-era plans were written against the hand-written page and are gone.

## Where things live

| Path | What it is | May it grow? |
|---|---|---|
| `native/` | rscode itself, as forked: the thing being ported, and where the port's work lands | yes - this is the product |
| `native/crates/app` | the workbench, 346,238 lines; in the wasm build, with the terminal and every process-backed feature gated out | yes |
| `web/feasibility/` | the page that proved the UI stack runs on wasm, and the page published from this repo | **no** - frozen, `web/tools/frozen.mjs` fails CI if it grows |
| `web/app/` | the port's own page shell: `native/crates/app` built for wasm and served at `/app/`, beside the feasibility page while the workbench is pulled back in | yes - this is the port's page |
| `web/visual/` | a pixel probe behind the `box-shadow` finding | **no** - frozen |
| `web/tools/` | `build.sh`, `serve.mjs`, the Playwright probes, `status.mjs`, `frozen.mjs` | yes |
| `web/*.md` | `plan.md` (the plan and the queue), `decisions.md` (the why), `status.md` (the numbers, generated), `env.md` (what a machine needs), the feasibility report | yes |
| `.github/workflows/web.yml` | builds the page, checks the tracker and the freeze, publishes `dist/` to `gh-pages` | yes |
| `gh-pages` | the published page, which is what the URL serves | machine-written |

The branch that carries the port is `web`. `main` mirrors upstream rscode and takes nothing from here directly; task branches (`task/<id>`) branch off `web` and merge back into it.

## What works today

The port boots in a tab. `web/app/` serves `native/crates/app` built for `wasm32-unknown-unknown`, and what it draws is the workbench's own window - the menu bar with its command center, the activity bar and the view containers with their codicons, the explorer with a real folder and its Seti file icons, a tab with the file's text, the gutter, the breadcrumbs, the panels, the status bar - at 41,712,828 bytes after `wasm-bindgen`, 13,214,732 gzipped, inside the 15 MB the plan allows.

A folder opens: `showDirectoryPicker()` where the browser has one, the origin private file system otherwise, walked once at boot and published to the crate as a synchronous file system (`files::browser`, `files::fs`). Typing, every editing key, undo and redo, `Ctrl+S` writing back through the page's folder, find and replace, `Ctrl+B`, the command palette with its modes, tabs and split groups, the menus, the settings editor, the keybindings editor, selection by pointer and by keyboard, the wheel and the scrollbar, the context menu, `Alt` mnemonics, chord sequences and IME composition all work.

Three things do not, each for one browser fact: paste (`navigator.clipboard` is a promise, and `gpui_web`'s synchronous read answers `None`), token colours (`Languages::new(&[])` - the grammars are read from a folder a page does not have), and searching the folder (the engine is ripgrep and a page spawns no process). A fourth did not work and was a bug rather than a fact: `KeybindingsEditor::new` back-dated a 200 ms fade with `Instant::now() - 200ms`, and a page's clock is the document's age, so a boot that finished inside 200 ms subtracted past the epoch and died in `web-time` (`d0cd85d`). The three are `web/plan.md`'s N5-N7 with their shapes; `web/decisions.md` has the reasons.

The page at `web/feasibility/` answers the question the rest of the plan waited behind: the UI stack runs on `wasm32-unknown-unknown`. It is not the workbench, but it has the shape of one: a title bar, an activity bar, an explorer that switches files, a tab per open buffer, a gutter with line numbers, a caret, a scrolling window that follows the caret, and a status bar with the file, position, length and language.
The editing is real but narrow: typing, backspace and delete, arrows, up and down keep the column, Home and End, Enter, Tab, undo with Ctrl or Cmd Z, a dirty marker with Ctrl or Cmd S, and a click in the text that puts the caret where you clicked. Everything else a VS Code user types by reflex, selection and clipboard among them, is not there yet.
A folder opens through `showDirectoryPicker()` where the browser has it, and through OPFS (`navigator.storage.getDirectory()`) where it does not; the handle is remembered in IndexedDB, `Ctrl` or `Cmd` `S` writes back through the file handle, and a reload re-reads the folder rather than a copy. `Ctrl` or `Cmd` with `Shift` and `P` opens a command palette, filtered as you type, and Enter runs the highlighted entry.

The page served from `gh-pages` is that page, built once and committed, so a visitor needs no toolchain.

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
| First load | an installer | served, nothing to install | an installer | 13,214,732 bytes gzipped, 2.0 s to a drawn frame |

The editor row is the desktop's editor code taking the same branches in the page: the probes behind `8e2d3fd` covered typing, every editing key, undo and redo, save, find and replace, selection, scroll, the menus, the palette, chords and IME; folding, multi-cursor and the minimap come from the same modules and have not each been probed.

Read the three columns together: rscode's `no`s are product decisions (AI, sync, remote, telemetry), and `vscode.dev`'s are its architecture - it has no process, so no terminal, no debugger, no tasks and no local git, and it makes up for that with a JavaScript extension host and the cloud. `rscode-web`'s are three browser facts (`web/plan.md` N5-N7) plus everything that needs a process, which is the gap `ferrite` is aimed at (`web/decisions.md`): a WASI host and a virtual file system in the page give the editor the half `vscode.dev` structurally cannot have, and the agent harness gives it something neither VS Code nor `vscode.dev` has.

## Track it

`web/status.md` holds the two numbers worth following: how much of a browser editor works, on a weighted capability table, and how many crates check for `wasm32-unknown-unknown`. That first number measures the page, not the port - a hand-written workbench in the spike scores the same as a pulled-in one - so read it together with whether `app` is in the wasm build, which is the measure of the goal above. `node web/tools/status.mjs` regenerates the crate table, the totals and the page weight from the code, and `--check` exits 1 when the file is stale. `web/plan.md` is where the work is chosen: a queue of browser facts with a named shape for each, and the order they are taken in.

## Build it

`web/tools/build.sh` builds the crate for `wasm32-unknown-unknown`, runs `wasm-bindgen` and copies `index.html` into `web/feasibility/dist`, printing the raw and gzip size of the module. It wants Rust 1.100.0, the target installed for that toolchain, and a `wasm-bindgen` whose version matches the `wasm-bindgen` crate the build resolves.

`web/tools/serve.mjs` serves that directory on loopback with the two cross-origin isolation headers, and `web/tools/probe.mjs` drives it with Playwright: it waits for the canvas, types into the view, writes a screenshot and exits non-zero when the console logged an error. Both take Playwright from npm.

## The numbers

Measured on the pinned toolchain with `gpui_web` built without its default `multithreaded` feature, so the page needs no shared memory and no cross-origin isolation.

| Measurement | Value |
|---|---|
| cargo output, raw | 17,232,703 bytes |
| cargo output, gzip | 4,794,995 bytes |
| after `wasm-bindgen`, raw | 15,077,682 bytes |
| after `wasm-bindgen`, gzip | 4,448,337 bytes |
| canvas in the DOM | 233 to 643 ms after load |
| canvas size | 1000x760 |
| backend | WebGL2, because WebGPU has no adapter in the test container |
| console errors | none |

`wasm-opt` has not been run on the module yet, so every size above is before it. `web/report-feasibility.md` has the details, including the three findings the planning document did not state.
