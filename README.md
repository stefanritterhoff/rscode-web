<p align="center">
  <img src="port/assets/icon.png" alt="" width="96" height="96">
</p>

<h1 align="center">rscode-web</h1>

<p align="center">
  <a href="https://stefanritterhoff.github.io/rscode-web/"><b>Open the hosted build</b></a>
  &nbsp;·&nbsp;
  <a href="README-web.md">What the web work is</a>
  &nbsp;·&nbsp;
  <a href="web/plan.md">The plan</a>
  &nbsp;·&nbsp;
  <a href="https://github.com/rokartur/rscode">Upstream rscode</a>
</p>

This is [rscode](https://github.com/rokartur/rscode) — Visual Studio Code 1.150.0 rebuilt in Rust on [GPUI](https://www.gpui.rs) — carried into a browser tab. **<https://stefanritterhoff.github.io/rscode-web/>** is rscode's own workbench compiled to `wasm32-unknown-unknown`: the same editor, menus, command palette, explorer, keybindings, settings and theme as the desktop app, in one page, in Chrome or Firefox.

## What this fork is for

Upstream rscode is a desktop application. This fork adds a second target to it — the same crates, built for the browser — and nothing else. It is a fork because a browser cannot do several things a desktop can, and every one of those needs a decision recorded in the code: no process, no `std::fs`, no threads, no window manager, no extension host, no pty, no system fonts.

The rule that shapes all of it: **copy first, write second.** A file of `native/crates/app` that type-checks for `wasm32-unknown-unknown` unchanged is the best outcome; where a browser cannot do something, the change goes behind a cfg gate or a capability flag, and the entry point that would have used it is hidden rather than stubbed. There is no second implementation — the page you open is `native/crates/app` itself, 346,000 lines of rscode, with the terminal, debugger, notebooks, webviews, extension host and updater gated out of the wasm build. The one place this fork's own Rust lives is what a page genuinely lacks: a clock that exists on wasm, the two icon fonts and their tables, a file-system provider over the browser's folder handle, and a `regex`-backed stand-in for Oniguruma.

That is the whole difference: **47 files this fork adds** — 33 of them Rust under `native/crates` — and **154 of rscode's edited**, where 30% of the added lines are one `#[cfg(...)]` attribute each and 4% are the one-line import that makes `Instant` portable.

## What works today

Open a folder with the browser's picker (or drop one on the page), and the workbench draws rscode's own window: menu bar with its command center, activity bar and view containers with their codicons, the explorer with Seti file icons over a real folder, tabs and split groups, the editor with its gutter and breadcrumbs, the panel, the status bar. Typing, every editing key, undo and redo, `Ctrl`/`Cmd`+`S` writing back through the page's folder handle, find and replace, `Ctrl`+`B`, the command palette with its modes, the menus with their `when` clauses, the settings and keybindings editors, selection by pointer and keyboard, the wheel and the scrollbar, the context menu, `Alt` mnemonics, chords and IME composition all work.

Three things do not, each for one browser fact: **paste** (`navigator.clipboard` is a promise, and `gpui_web`'s synchronous read answers `None`), **token colours** (the grammars are read from a folder a page does not have, so every file opens as Plain Text), and **searching the folder** (the engine is ripgrep, and a page spawns no process). Search inside the open file works.

Out of scope by decision, and gated out rather than stubbed: the extension host, the terminal, debugging, notebooks, webviews, remote targets, updates and a second window. `web/plan.md` has the queue for the rest and `web/decisions.md` the reasons.

## The branches

| Branch | What it is |
|---|---|
| `web` | this work: the browser target, its page and its tools. Everything published comes from here |
| `main` | a mirror of upstream rscode, and where a change that belongs to every platform goes |
| `feasibility` | the page that answered "does this UI stack run on wasm at all", kept buildable and no longer published |
| `gh-pages` | the published page, written by CI — not by hand |

## Build the web page

```sh
sh web/tools/build-app.sh          # native/crates/app for wasm32-unknown-unknown, into web/app/dist
```

That wants Rust 1.100.0 with the `wasm32-unknown-unknown` target, a `wasm-bindgen` CLI matching the version `native/Cargo.lock` pins, and a VS Code 1.150.0 checkout in `upstream/` (the commands are under [Build the desktop app](#build-the-desktop-app-upstream-rscode) below; the web build needs only the sparse `src/vs` plus `extensions/theme-defaults`, `extensions/theme-seti`, `extensions/rust` and `extensions/markdown-basics`, as `web/env.md` describes). Serve `web/app/dist` with any static server and open it. The first load is 13.1 MB gzipped against a 15 MB budget.

`node web/tools/status.mjs` regenerates `web/status.md`, the tracker; `sh web/tools/port-errors.sh` reports how far the crate is from the whole app (53 errors, all inside the gate). [README-web.md](README-web.md) is the long form: what the work is, how it is measured, and what it compares to.

The rest of this file is upstream rscode's own record — its benchmark against VS Code and Zed, its ledger
coverage, its translations, its releases and its build — kept because the code it describes is the code this
fork ports. Where a section says `main`, read it as upstream's branch of the same name.

## Benchmark

Opening the VS Code 1.148.0 source (21,627 files) with warm caches, median of 5 runs:

| | RSCode | VS Code 1.150.0 | Zed 1.32.0 |
|---|---|---|---|
| Window with the folder | **0.83 s** | 1.10 s | 1.07 s |
| Ready (CPU settled) | **1.9 s** | 12.6 s | 2.7 s |
| Peak memory (footprint, all processes) | **199 MiB** | 1153 MiB | 326 MiB |
| Peak memory (RSS, all processes) | **339 MiB** | 1956 MiB | 564 MiB |
| Memory at 90 s (footprint, all processes) | **176 MiB** | 747 MiB | 185 MiB |
| CPU time until ready | **1.3 s** | 10.0 s | 3.2 s |
| Idle CPU, 60 to 90 s after launch | **0.0 %** of a core | 0.3 % of a core | 0.4 % of a core |
| Quit | **0.14 s** | 0.98 s | 0.35 s |

Release builds of all three with default settings, the same built-in extensions in RSCode and VS Code, AI features off in VS Code and Zed (RSCode leaves them out), on a Mac Studio (M1 Max, 32 GB, macOS 27), RSCode from `main`, VS Code and Zed their newest releases on 2026-12-11. All are measured from outside the same way: [`port/tools/bench`](port/tools/bench) runs it, and [port/results/benchmark.md](port/results/benchmark.md) has the method, the raw samples and the command. The machine ran other jobs (1-minute load 9 to 24), so the times are slower than on a quiet machine, for all three alike.

## Coverage

<!-- coverage:start -->
**633 of 633 items done (100%).** 442 of the 442 parts of VS Code 1.150.0 the port covers match upstream 1:1. 156 more parts are left out on purpose. A part is one upstream folder: a feature, a service or a built-in extension; a work item is one row of a milestone's work (Linux, Windows, the uplift). Both are counted from the port's ledger, [port/ledger.md](port/ledger.md) and [port/ledger/](port/ledger).

```mermaid
%%{init: {"theme": "base", "themeVariables": {"pie1": "#2da44e", "pie2": "#d4a72c", "pie3": "#cf222e", "pie4": "#8c959f", "pieStrokeColor": "#ffffff", "pieOuterStrokeColor": "#ffffff", "pieSectionTextColor": "#ffffff", "pieLegendTextColor": "#8c959f", "pieTitleTextColor": "#8c959f"}}}%%
pie showData
    "Matches VS Code 1:1" : 442
    "Works, with open gaps" : 0
    "Work items still open" : 0
    "Left out on purpose" : 156
```

<details><summary>By area</summary>

| What | Matches 1:1 | With gaps | Left out | Done |
|---|---:|---:|---:|---|
| Platform services: files, configuration, keybindings, windows, updates | 69 | 0 | 43 | `████████████████████` 100% |
| Workbench features: debug, Git, terminal, search, settings, extensions view | 73 | 0 | 34 | `████████████████████` 100% |
| Workbench services: editors, views, layout, themes, storage | 67 | 0 | 30 | `████████████████████` 100% |
| Built-in extensions: languages, themes, Git, Markdown, npm | 90 | 0 | 6 | `████████████████████` 100% |
| Extension API: the calls extensions make into the editor | 59 | 0 | 31 | `████████████████████` 100% |
| Editor features: find, folding, suggest, hover, multi-cursor | 57 | 0 | 3 | `████████████████████` 100% |
| Window parts: title bar, activity bar, side bar, panel, status bar | 12 | 0 | 2 | `████████████████████` 100% |
| Extension host: runs unmodified VS Code extensions | 7 | 0 | 0 | `████████████████████` 100% |
| Base library | 0 | 0 | 5 | all left out |
| Whole-app checks: look, memory, no telemetry, Open VSX gallery | 5 | 0 | 0 | `████████████████████` 100% |
| Text editor core: model, view, cursor | 2 | 0 | 2 | `████████████████████` 100% |
| Port-only features: settings import from VS Code | 1 | 0 | 0 | `████████████████████` 100% |
| **All** | **442** | **0** | **156** | `████████████████████` 100% |

"Matches 1:1" means upstream's tests or a named check against VS Code pass. No part works with open gaps.

| Milestone work | Done | Open | Progress |
|---|---:|---:|---|
| M23 Linux | 29 | 0 | `████████████████████` 100% |
| M24 Windows | 36 | 0 | `████████████████████` 100% |
| M21 uplift | 54 | 0 | `████████████████████` 100% |
| M29 uplift | 72 | 0 | `████████████████████` 100% |

</details>
<!-- coverage:end -->

Left out on purpose: AI features, Microsoft services, telemetry, remote and tunnels, by decision ([port/notes.md](port/notes.md)), and upstream's test infrastructure and the Electron process, IPC and DOM layers the native app replaces.

## Translation

<!-- translation:start -->
**1534 of 3162 UI strings of the port go through the display language (48%).** The port takes its translations from the language packs of the 13 languages VS Code 1.150.0 ships, the latest on Open VSX. The rest of the UI shows English in every language. A UI string is a string the port shows that equals one of upstream's `localize` messages.

| Language | Pack | Translated |
|---|---|---|
| 中文(繁體) (zh-tw) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| 中文(简体) (zh-cn) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| 日本語 (ja) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| 한국어 (ko) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| Deutsch (de) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| français (fr) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| español (es) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| русский (ru) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| italiano (it) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| português (Brasil) (pt-br) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| Türkçe (tr) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| čeština (cs) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
| polski (pl) | 1.148.0 | `█████████░░░░░░░░░░░` 47% |
<!-- translation:end -->

## Download the desktop app (upstream rscode)

This fork publishes no desktop binaries; upstream rscode does. [Releases](https://github.com/rokartur/rscode/releases):

- macOS: `darwin-arm64` for Apple silicon, `darwin-x64` for Intel. Signed, notarized, updates itself.
- Linux: `linux-x64` and `linux-arm64` archives (`.tar.gz`) and AppImages (`.AppImage`), glibc 2.39 or newer: Ubuntu 24.04, Debian 13, with WebKitGTK 4.1, GTK 3 and OpenSSL 3 installed (Ubuntu, Debian: `sudo apt install libwebkit2gtk-4.1-0 libgtk-3-0t64 libssl3t64`; Fedora: `sudo dnf install webkit2gtk4.1 gtk3 'libssl.so.3()(64bit)'`). A preview: webviews in X11 sessions only (WebKitGTK 4.1), no self-update, the rest in the "M23 Linux" rows of [port/ledger.md](port/ledger.md).
- Windows: `win32-x64` and `win32-arm64` user setups (`RSCodeUserSetup-<arch>-<version>.exe`) and zips. Unsigned, so SmartScreen warns on the first run. The user setup adds `rscode` to PATH and updates itself; the zip links to the download.
- Nix: [flake.nix](flake.nix) packages the Linux archives and moves to each release once that release builds ([update-flake.yml](.github/workflows/update-flake.yml)). Run it with `nix run github:rokartur/rscode`, or install `packages.<system>.default` from a NixOS or Home Manager configuration.

## Build the desktop app (upstream rscode)

The desktop target is unchanged by this fork and builds as upstream documents it. Rust (stable) with [cargo-gc](https://cargo-gc.leostera.dev) 0.2.0, [Bun](https://bun.sh) 1.4.5, Node.js 24 and [Zig](https://ziglang.org) 0.17 (it builds the terminal's libghostty-vt):

```sh
git clone --branch 1.150.0 --depth 1 https://github.com/microsoft/vscode upstream
(cd upstream && npx -y pnpm@12.16.0 install && npx -y pnpm@12.16.0 run compile)
cargo install cargo-gc --version 0.2.0 --locked
bun port/tools/build-exthost
(cd native && cargo gc build --release -p app)
native/target/release/rscode
```

[CI](.github/workflows/ci.yml) runs the ledger, README coverage and license checks, and `cargo test --workspace` on macOS arm64 and Linux x64 and arm64, on every push to main and pull request. Windows runs by hand in [windows.yml](.github/workflows/windows.yml) while it is paused.

`port/tools/package-app` (macOS) and `port/tools/package-linux` make the release app. How the work is tracked and checked: [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md). Community rules: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## License

[Apache-2.0](LICENSE.txt): the port by Artur Rok, derived from VS Code by Microsoft, whose MIT notice [NOTICE.txt](NOTICE.txt) keeps. Third-party notices: VS Code's `ThirdPartyNotices.txt` in `upstream/`, which the packaged app ships with the licenses of the packages it adds.

<sub>Not affiliated with Microsoft. Visual Studio Code is a trademark of Microsoft.</sub>


Unmerged paths: README.md, native/crates/app/src/workbench/scm_view/tests.rs. Read the resolving-merge-conflicts skill and follow it to the end.