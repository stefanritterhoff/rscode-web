# Decisions

## Two crates crossed into wasm for free, and one of them was supposed to be impossible

`exthost` was listed as "target unsupported by a C dependency" and skipped, and its 239 errors were the largest single cause in the measurement. Both halves of that turned out to be wrong in useful ways. The C dependency was not a C dependency: `crates/exthost` failed because `getrandom` 0.3 has no backend for `wasm32-unknown-unknown` unless one is named, and `gpui` in this same workspace already asks for `wasm_js`, which is why `app` built and `exthost` alone did not. Naming the same feature in `exthost` and `storage` - two lines each - took its 20 errors to 19.

What was left was the host protocol's *transport*, which a browser genuinely has none of: `ExtensionHost` binds a Unix socket or a named pipe and spawns Bun, `session` speaks frames over it, `main_thread_*` are its RPC stubs, `request` shells out to the platform's HTTP client, and `main_thread_secret_state` talks to the OS keychain. Gating those gives a crate that compiles, links and never starts a host - which is exactly what v1 wants, because the workbench reads the *types* (`stores::Stores`, `proposed_api`, `extension_development`, `scan`) and the extension host is out of scope. `CURRENT_TARGET_PLATFORM` becomes `web`, the answer VS Code for the web gives for the same question.

`storage` was the one that genuinely could not be built: `rusqlite` is C, and there is no system SQLite in a browser. But `Storage` is a cache in front of a SQLite file, and the cache path was already written - `connection: None` means "in memory". So the wasm arm is the field gone, `open()` recording the path it would have used, and the writes that reach the database cfg'd out. `check_integrity` answers `ok` because there is no file to check. Nothing survives a reload, which is the decision this was always going to be (`web/briefs.md` B3) and is now a decision with a measurement behind it: **`exthost` 239 errors to 79, `storage` 42 to 12, the whole crate 453 to 286, and 11 of 13 crates now check for `wasm32-unknown-unknown`.**

Both still check on the host - `cargo check -p storage` and `cargo check -p exthost` pass unchanged - because every edit sits inside a `cfg(not(target_family = "wasm"))`.

## The regex engine is a dependency decision, not a hundred edits

`textmate` was the second-largest cause of wasm errors (51) and `onig` the sixth (7), and both had the same root: Oniguruma's C cannot be built for `wasm32-unknown-unknown`, so the crate that needs it - `crates/textmate`, whose grammar and rule matchers are Oniguruma patterns - was out of the wasm dependency graph entirely, and so were the twenty-five `crates/app` files that match text with it. The obvious fix is a stand-in in `app`, which is what `onig_wasm` was. The non-obvious and correct fix is one crate down: Oniguruma's API over the `regex` crate, published as its own crate (`crates/onig-wasm`), so that the thing swapped per target is the *dependency* and not the call sites.

That is worth spelling out because it changes the shape of the work. Cargo refuses one dependency name with two sources depending on the target (`Dependency 'onig' has different source paths depending on the build target`), so each consuming crate aliases the shim back to the name it already writes: `textmate` declares `onig = { version = "6.5", optional = true }` for native and `onig_wasm = { path = "../onig-wasm", package = "onig-wasm", optional = true }` for wasm behind the same `grammar` feature, then says `extern crate onig_wasm as onig;` at its root for wasm. `rule.rs` and `grammar.rs` do not know which engine they are on, and neither does a single `crates/app` call site, because `app/src/onig_wasm.rs` is now a one-line re-export. Measured: **539 errors to 476**, `textmate` 51 to 0, `onig` 7 to 0, and `syntax.rs` 28 to 3 - the editor's token colours are the same code in the browser, not a feature gated off.

The shim's API is derived from the call sites rather than from `onig`'s documentation, and the first version got three shapes wrong because nothing exercised them yet: `find` returns `(usize, usize)` (destructured as a pair in `brackets.rs`) and not a `Match`; `Captures::at` returns `&str` (collected into `Vec<&str>`, `trim().parse()`d) and not a `Match`; `Captures::pos`, `match_with_options` and a `Replacer` trait taking either a literal or a closure over the captures all exist. Writing it twice was the cost of learning that; the crate's tests now pin each shape, including that a lookaround pattern is an `Err` rather than a wrong match.

## The web build is a port: pull `crates/app` in, do not reimplement it

`web/feasibility` was built to answer one question - does the UI stack run on `wasm32-unknown-unknown` at all - and it answered yes. It then kept growing, because each capability row was easier to earn by writing the feature again in the spike than by pulling the module `native/crates/app` already has. That was a misreading of the goal: the goal is to carry rscode into the tab and patch only what a browser cannot do, until the page is roughly at parity with vscode.dev. A spike that reaches that parity by hand is a second editor, not a port of the first, and it inherits none of the port's tests, none of its upstream 1:1 behaviour, and none of the work that continues upstream while the spike is written.

What the crate looks like when you measure it, which is why the misreading has to be corrected rather than lived with: `native/crates/app` is 871 files and 343,858 lines. 563 of those files (206,760 lines, 60%) make no `std::fs`, `std::process`, `std::thread` or socket call at all, so they need cfg gates and type fixes and nothing else. 261 files (69,256 lines, 20%) are `tests.rs`, which do not build for wasm and are tagged instead of ported. About 70,595 lines (21%, overlapping the tests) are the features v1 cuts: terminal, updates, notebooks, webviews, debug, tasks, SCM, extensions. The seam work is 308 files and roughly 2,300 call sites, and the heaviest of them are tests. This is not a rewrite; it is a large but countable conversion, and every hour spent reimplementing one of those files in the spike is an hour spent twice.

So the order is: pull the pure modules first, because they are the cheapest and the spike has already reimplemented several of them, which means pulling them deletes spike code rather than adding to it. `fuzzy_scorer` (1,970 lines), `contextkey` (1,871), `menus` (1,890), `filters` (1,582), `keybindings` (2,140), `undo_redo` (1,086), `quick_input` (1,581), `list_tree` (357) and `snippets` (1,346) are about 14,000 lines with no OS call between them, and `editor` follows at 27,527 lines with only 15 `std::fs` sites. Before the views are pulled, one real view from `app/src/workbench` compiles for `wasm32-unknown-unknown` unchanged, because rscode's view layer is gpui-fast's retained mode and the browser path is upstream `gpui_web`; if that fails it is not a percentage of lines, it is the rendering layer of everything, and it decides the shape of this whole effort. That measurement comes before the pulling, not after.

Three rules follow. A spike file that duplicates a `crates/app` module is deleted in the same commit that pulls the module - two implementations of one feature are worse than either. New work goes into `native/crates/app` behind cfg gates and onto the host seam, not into the spike, and a brief that proposes otherwise names what blocks the pull. And a report says which `crates/app` files it moved into the wasm build, because that is the number the goal is measured in; the capability table measures the page and cannot tell a port from a reimplementation.

## Oniguruma cannot be linked into the module; the shim is where `onig.wasm` plugs in

`onig_sys` builds Oniguruma's C through `cc`, and that cannot work for `wasm32-unknown-unknown`: the target ships no libc headers, so the first `#include <stdlib.h>` fails (rust-onig#153, open since 2021). No `cc` invocation fixes it, because that target's standard library is deliberately import-free. What exists for the web is a different animal - `vscode-oniguruma`'s `onig.wasm`, Oniguruma built with emscripten, which carries its own libc inside a separate module and exposes a small ABI through a JS wrapper. It is a runtime peer, not a library to link.

So the route to real Oniguruma is a runtime bridge: the page instantiates `onig.wasm` beside `app.wasm` and the port calls its exports through wasm memory. That is unsafe FFI across a module boundary with an ABI Microsoft describes as not intended to become general Oniguruma wasm bindings. It is worth doing for one reason: `textmate`'s only C dependency is Oniguruma, so the bridge buys dialect parity *and* syntax colours at once, where the `regex`-backed shim cannot.

Until then `onig_wasm` stands in on the `regex` crate, and it was written as a shim for exactly this: the call sites are unchanged, so swapping its backend for the bridge is one file, not a hundred edits. Lookaround and backreferences are the casualty meanwhile, documented in its header: a pattern needing them fails to compile, so the feature is absent rather than silently wrong.

## Retained mode is not the blocker: gpui's view API checks for wasm

The risk this effort was planned around was that rscode's view layer is gpui-fast's retained mode while the browser path is upstream `gpui_web`, so if the two disagreed the port was a rendering-layer rewrite and not a conversion. Measured, they do not disagree. `gpui` at the pinned rev and its whole dependency stack - `resvg`, `image`, `taffy`, `accesskit`, `wgpu` and the rest - type-check for `wasm32-unknown-unknown`, because `web/feasibility` already depends on that same crate at that same rev and renders with it; it is one crate, not a fork of the browser path. What decides the port is then a much smaller question: which of gpui's functions are gated off for wasm, and how many of those does `crates/app` call.

The answer is 48 sites, 38 names that are not generic, and **9 of them used by `app/src`**: `open_window` (38 uses, window creation - the web platform opens its own), `block_on` and `block_test` (17, executor helpers), `run_command` (10, process spawn), the four clipboard-format functions `write_to_primary`, `read_from_primary`, `write_clipboard_format` and `read_clipboard_format` (14, the X11 selection APIs), and `guess_compositor` (2, X11). One more shows up only by compiling rather than by grepping: `Window::paint_backdrop_blur` is gated off and is called from `app/src/corner_lab.rs`. Every one of the ten is a host or platform concern that the `Host` seam and a capability flag already cover - not one is part of the element or layout API a view is written against.

The two probes that produced this, and the recipe for repeating it, since the crate that ran them is throwaway and is not in this repository: a scratch crate outside the checkout, depending on `gpui` at the pinned rev and nothing else, whose `src/lib.rs` is one `#[path = ".../native/crates/app/src/<file>.rs"] mod <file>;` line per file under test, then `cargo check --target wasm32-unknown-unknown`. `workbench/comment_thread_floating_layout.rs`, 556 lines of the editor's floating-widget geometry, compiled with **zero errors**. `corner_lab.rs`, 153 lines with a real `impl Render`, failed on exactly `paint_backdrop_blur`, plus `gpui::HeadlessAppContext` (a headless-only type) and a `serde_json` the scratch crate had simply not declared.

What this does not prove is that the workbench compiles, only that the API a workbench view is written against survives the target. Every real view reaches the `Workbench` struct, so a whole-workbench check needs the crate itself in the wasm build - and a type check cannot see `gpui_web` panicking or no-oping at runtime. So the next measurement is the pull of one pure module into `native/crates/app` for real, not another scratch crate. This check is a recipe, not a tool: if such a crate is ever checked in, it is deleted in the commit that records what it found, because a scratch crate that outlives its answer becomes a second implementation of the thing being measured.

## A probe compares parsed numbers, and the mirror is where it reads them

`web/tools/probe-sidebar.mjs` passed its first CI run with the caret bug still in the page. It
matched the mirror's label with `/Ln (\d+), Col (\d+)/`, but `a11y.rs`'s `position()` writes
`"Line {0}, Column {1}"` - upstream's `AnnounceCursorPosition` wording, not the status bar's
`Ln x, Col y`. The regex never matched, every position object came back with no `line` and no
`column`, and the equality checks that were supposed to catch the bug compared `undefined` with
`undefined` and went green. Only the two checks that asked for an integer failed, which is what
gave it away.

Two rules follow. A probe that reads a label parses it against the string the app actually writes,
and asserts the parsed value exists before comparing it to anything else. And where a number can be
read instead of clicked, it is: the accessible mirror's left edge is placed from the same insets the
canvas draws with (`a11y.rs`'s `place()`), so it is 238 with the sidebar open and 48 with it hidden.
That makes the geometry checkable without a single click - and a click in the sidebar is not a
caret test anyway, because it lands on an explorer row, opens that file, and resets the caret to
1:1, which is what it should do.

## The page's geometry lives in `metrics.rs`, in upstream's terms

The owner's order is geometry, fonts, colours, behaviour - and the geometry was the weakest:
numbers like 238, 52 and 26 written where they were used, a gutter whose line numbers sat flush
against the sidebar, and no way to change any of it without grepping. `web/feasibility/src/metrics.rs`
is now the table: `activity_bar_width`, `sidebar_width`, the four bands (`title_height`,
`tab_strip_height`, `breadcrumbs_height`, `status_height`), the text metrics (`ui_font_size`,
`line_height`) and the gutter model, with `editor_x()`, `editor_y()` and `chrome_height()` derived
rather than restated. Each field's comment names the upstream file that declares its value -
`activitybarpart.css`'s `--activity-bar-width, 48px`, `statusbarpart.css`'s 22px,
`editorTabsControl.ts`'s `EDITOR_TAB_HEIGHT` (35 normal, 32 modern, 22 compact), `sidebarPart.ts`'s
300 floor - so a difference from VS Code is a decision on the page rather than an accident.

Two things are copied before the numbers: upstream's **spacing scale** (`--vscode-spacing-sizeNN`,
where the number is the pixels times ten - `size240` is 24px), and its **`EditorLayoutInfo`** model
of the gutter, which is `glyphMarginWidth + lineNumbersWidth + lineDecorationsWidth` rather than
one picked width. That second one is what fixed the reported bug: `glyphMarginWidth` is the line
height times the lane count (`editorConfiguration.ts` defaults it to 1), the size of the inset left
of the line numbers, and the spike had none - so the digits began at the sidebar's edge. They now
start 20px in and are right-aligned against the text grid, which still begins at the same 52px, so
nothing else moved.

`theme.rs` keeps the old names as aliases into the table, so the hundred call sites did not have to
be rewritten to make the change. What is still wrong is the values that differ from upstream -
`sidebar_width: 190` against a 300 floor - and that is deliberate: moving it moves every probe's
pixel coordinates, so it belongs in one commit that derives those coordinates from this table.

## The Seti font is committed as a TTF, converted once

VS Code's file icons are not codicons: they come from `extensions/theme-seti`, whose font ships as
`seti.woff` - 37,284 bytes of WOFF 1.0, eleven tables zlib-compressed inside a container. No text
stack here loads a WOFF (cosmic-text, font-kit and gpui all want an sfnt), and CI clones `src/vs`
sparsely with no extension tree and no font-conversion tool, so a build script that read the
`woff` would be the codicon mistake again: a panic in a build script and a publish that doesn't
run. `web/tools/seti-icons.mjs` inflates the tables, rebuilds the sfnt and re-checksums it once,
and the 56,592-byte `seti.ttf` is committed beside `web/feasibility/build.rs` with the theme's
`ThirdPartyNotices.txt` as `seti.LICENSE`. The same script generates `file_icons.rs` from
`vs-seti-icon-theme.json`, so the font and its associations cannot drift: regenerating rewrites
both. The `*_light` definitions are dropped, because the spike draws the dark theme.

## `gpui_web` paints `box-shadow`, and ticks `with_animation`

Both were recorded the other way round and both were wrong, so the evidence lives here rather than
in a grep. The earlier claim was "`gpui_web` paints no `box-shadow` (no reference in its source)" -
true of `gpui_web/src`, which is a platform shim, and false of what it draws with. `gpui_web`
drives `gpui_wgpu::WgpuRenderer`: `Style::box_shadow` goes through `Window::paint_drop_shadows` and
`paint_inset_shadows` into `scene.shadows`, and the renderer has a `shadows` pipeline (`vs_shadow`,
`fs_shadow`) over those records. Both shader variants carry it, including `shaders_webgl.wgsl` -
the storage-buffer-less one that Pages runs - which decodes the same record layout in
`load_shadow`. Animation was the same shape of error: `with_animation` calls
`Window::request_animation_frame` on every unfinished frame, which is `on_next_frame` plus
`invalidator.wake_platform`, and `gpui_web`'s `frame_waker` is `wake_frame_loop` scheduling a real
`requestAnimationFrame`.

Measured, not argued: `web/tools/probe-visual.mjs` builds `web/visual` and asserts pixels. A
40px-blur shadow dims the sheet below its square 174.8, 202.0, 225.5, 245.8 against a 255.0 control
- a ramp, which is what separates a shadow from a 1px border - and bleeds to 212.4 beside it; a
`with_animation` fade with no input moved its patch 177 -> 43 in 1.4 s. Exit 0, no console errors.

Therefore: a surface VS Code lifts with a shadow can be lifted here too, and decorative motion needs
no fallback plan. The menu popup still draws its border alone and the indent guides are still 1px
lines rather than `paint_inset_shadows`; both are ordinary work now, not limitations.

## Visuals outrank accessibility, by the owner's call

The accessibility row is earned and correct: `a11y.rs` mirrors the editor's text into a hidden
ARIA surface with real DOM selection and aria-live announcements, behind
`editor.accessibilitySupport`, which defaults to off. It is **not** a priority for further work -
the project's owner does not use accessibility features deliberately and cares about visual
fidelity to vscode.dev instead. So nothing builds on the mirror, a new surface does not have to
gain a role, and an AccessKit-to-DOM bridge in `gpui_web` stays unbuilt. That is a priority call,
not a claim the work is impossible: AccessKit ships adapters for macOS, Windows, Unix and winit,
and none for the DOM (checked on crates.io and npm), so such a bridge would be written by hand -
and it remains the right fix whenever accessibility becomes a goal.

Settled calls, with the evidence that settled them, so they are not re-argued from
memory. New entries go on top. `web/status.md` stays the only progress source; this file
records *why* a road was taken, not what is done.

## The grammar engine stays Oniguruma, as upstream's wasm build

`textmate` executes TextMate grammars, and those grammars are authored in Oniguruma's
dialect. Upstream already ships the engine compiled to wasm —
`upstream/node_modules/vscode-oniguruma/release/onig.wasm`, 466,610 bytes — so the browser
loads a file instead of us compiling C. A pure-Rust engine was considered and deferred, not
rejected on taste: constructing it per grammar over the 84 `.tmLanguage` files in the tree
gives lookbehind 4,134, lookahead 7,401, backreferences 604, `\g<…>` subroutine calls 501,
`\k<` 60, class intersection 73, `\h` 79, `\R` 12, `\K` 3. Per language, Rust is 0/3/2/0 and
JSON 0/3/0/0 — `fancy-regex` reach; Markdown is 14/28/137/**9** and C++ 1200/1513/10/**130** —
no Rust engine implements `\g<…>`. So purity is per-language and measurable, and the matcher
facade behind `textmate/src/matcher.rs` is where a future Rust engine would slot in.

## The codicon font is committed, not read out of `$VSCODE_SRC`

VS Code does not track it: `src/vs/base/browser/ui/codicons/codicon/codicon.ttf` is in
`microsoft/vscode`'s `.gitignore`, and their build writes it from `node_modules/@vscode/codicons`.
CI clones `src/vs` sparsely with no pnpm install, so the file cannot exist there. A build
script that read it panicked, cargo exited 101, `Build the p0 spike` failed, and two pushes to
`web` published nothing (gh-pages stayed on `f5ed563`). The 158,364-byte font now sits in
`web/feasibility/codicon.ttf` with `codicon.LICENSE`, and the spike needs no VS Code tree at all.

## Closing a tab hides it; it never removes the file

The explorer keeps listing every file of the folder and a click reopens a closed one. U4's
first model removed the row instead, which drops the only route back to a closed file. One
implementation, `Workbench::close(index)`, flips an open flag; `close_others`/`close_all` and
the context menu items are built on it, and closing the last tab leaves the defined empty
editor rather than keeping a buffer back.

## Ctrl+W closes a tab, but a real Chromium tab wins

`Ctrl+W` is the browser's own close-page shortcut and a `keydown` handler cannot cancel it, so
in a tab the X is the reliable close. It works headless and in an installed PWA. Recorded
because it will look like a bug in a normal tab.

## Extensions are out of scope

The user does not want them, and `exthost` is the parent side of a *spawned* Node/Bun process
over a socket — a browser has no processes. That crate can stay red; the closest browser
answer is a Worker, and it is not on the roadmap.

## No branch-per-task, no pull requests

Agents get a worktree only because two concurrent edits to `workbench.rs`/`editor.rs` would
otherwise clobber each other. The coordinator merges `task/<ID>` into `web` directly,
reconciles overlapping edits by hand, runs the probes and pushes; no PR is opened for a
three-commit task.
