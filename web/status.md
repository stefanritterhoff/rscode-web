# Web status

The tracker for the web target, in one file so a number cannot drift away from the code. `web/tools/status.mjs` regenerates everything between the markers below: it runs `cargo check --target wasm32-unknown-unknown` for every crate in `native/crates`, rewrites the crate table, adds up the capability points and reads the size of the last build. `node web/tools/status.mjs --check` exits 1 when a crate's pass/fail changed, which is what a CI job runs; the blocker column is informational, because which dependency cargo reports first depends on build order, so it is regenerated but never compared.

<!-- headline:begin -->
- editor capabilities in a browser tab: **98%** (98 of 100 points)
- crates that check for `wasm32-unknown-unknown`: **5 of 11**
- page weight after `wasm-bindgen`: 15,717,283 bytes, 4,690,672 bytes gzipped
<!-- headline:end -->

The capability table is the one part a script cannot decide: the points are a judgement about how much of a browser editor each row is worth, so they are written by hand and only the totals are computed. Raising a row's earned points is the definition of progress; adding a row means the definition changed, which is worth a sentence in the commit.

<!-- capabilities:begin -->
| capability | points | state | earned |
|---|---:|---|---:|
| open a real folder | 12 | `showDirectoryPicker()` where the browser has it, OPFS through `navigator.storage.getDirectory()` otherwise; the folder lists in the explorer | 12 |
| save to disk | 8 | Ctrl or Cmd S writes back through the `FileSystemFileHandle`; a reload re-reads the folder, not local storage | 8 |
| syntax colours | 8 | Rust, Markdown and TOML through `syntax.rs`, a temporary tokenizer: keywords, strings, comments and numbers in the native theme's colours | 8 |
| text input | 8 | typing, backspace, delete, Enter, Tab, arrows, Home, End | 8 |
| window, canvas, text rendering | 6 | one canvas through WebGL2, fonts embedded | 6 |
| multi-buffer and tabs | 6 | the folder's files start open as tabs; tabs switch buffers, close with the X on the tab or Ctrl+W, and a click in the explorer reopens a closed one | 6 |
| selection | 6 | an anchor and a caret: shift-click, shift-arrows and drag, painted per row | 6 |
| caret and mouse placement | 5 | a thin blinking bar in the theme's caret colour, a click puts it where the pointer is | 5 |
| clipboard | 5 | Ctrl or Cmd with C, X and V, through `navigator.clipboard` | 5 |
| find and replace | 5 | `find.rs`: Ctrl or Cmd F opens a widget at the editor's top right, Ctrl or Cmd H the same widget with its replace row; typing goes to the widget and not the buffer, Enter and Shift+Enter step through the matches with wrapping and the landed one is selected, scrolled into view and painted in the find colours apart from the match highlights; the count reads "n of m", Aa and Alt+C toggle case sensitivity, and Replace and Replace All go through the editor's own edit path, so one Ctrl+Z undoes a Replace All | 5 |
| command palette | 5 | `palette.rs`: Ctrl or Cmd with Shift and P opens it in command mode and Ctrl or Cmd P in file mode, and the input's first character picks the provider the way `quickAccess.ts` does - `>` the commands, nothing the folder's files, `:` go to line, which moves the caret to the line and column typed. The filter and the order are VS Code's own scorer, ported from `native/crates/app/src/fuzzy_scorer.rs`: a subsequence of the label, ranked by contiguous run, word boundary, the start of the label and a shorter label behind a prefix, and at equal scores by the command used most recently. A row is the command's title with its keybinding dim at the right edge, Up and Down move one, PageUp and PageDown a page, Enter or a click runs the row through the entry point its shortcut already used, and hovering a row selects it in the list's selection colour. Escape closes it and the next keystroke is the editor's again; only one of palette, menu, find and diff is ever open. `@` and `#` are symbols and text search, which this spike has no provider for | 5 |
| scrolling | 4 | the wheel scrolls by lines through `scroll_top`, clamped so the last line ends at the bottom of the view; a 14px vertical scrollbar on the editor's right edge whose thumb is the viewport's share of the buffer at the scroll position's share (`scrollbarState.ts`), dragged by the thumb, jumped to by a press on the track (`editor.scrollbar.scrollByPage` defaults to false), painted in the idle, hover and active `scrollbarSlider` colours and rounded 4px; PageUp and PageDown move the caret a page (`pageSize` is the viewport's rows - 2), Ctrl or Cmd with Home and End go to the first and last line, Ctrl or Cmd with Up and Down scroll a line and leave the caret; the caret is revealed only when it moved, so a wheel scroll keeps it off screen, and the status bar and the gutter's current line follow the view. Drawn whenever the buffer is taller than the viewport, where VS Code's `editor.scrollbar.vertical` "auto" fades it in on scroll and out again | 4 |
| undo and redo | 4 | `Buffer::revert` and `Buffer::reapply` are the two ends of one stack: Ctrl or Cmd Z undoes, Ctrl or Cmd Shift Z and Ctrl or Cmd Y redo, and the editor menu's Undo and Redo rows follow the two sizes; redo restores exactly the text and caret an undo removed, so one Ctrl+Z still undoes a Replace All and one redo puts all of it back, and a fresh edit empties the redo branch the way `undoRedoService.ts` `pushElement` removes the future | 4 |
| settings | 4 | `settings.rs`: six typed entries (`id`, scope, kind, default, current value, description) with upstream's ids and defaults from `native/crates/config/core-settings.json` - `editor.fontSize`, `editor.tabSize`, `editor.cursorBlinking`, `editor.wordWrap`, `editor.find.loop`, `editor.find.seedSearchStringFromSelection` - read from a `settings.json` in the open folder through the `fs` seam and written back with only the changes in it, so a reload keeps them; applied live: Tab inserts `tabSize` spaces, `fontSize` sizes the text and derives the row height, `wordWrap` wraps at the editor's width, `cursorBlinking` stops the blink at "solid", the find widget's loop and selection seeding follow; Ctrl/Cmd+, opens an editor over the editor's column that lists them with a filter, Tab/Up/Down onto a row, Enter to toggle a boolean, cycle a string or type a number, each change written on change, Escape to close | 4 |
| keybindings | 4 | `keybindings.rs`: 30 commands under upstream's ids, the keystroke-to-command table resolved at runtime - the `match` arm per key that `keys.rs` held is gone, and the editor, quick input, find widget, menu and diff view all reach the same table, so a rebound key is rebound everywhere; a `keybindings.json` in the open folder overrides a default and removes one with upstream's `-command` form, re-read when the view opens; Ctrl/Cmd+K Ctrl/Cmd+S lists the resolved bindings with a filter (it lists, it does not edit - the file is the editor); when-free, so the editing commands run only where the editor has the keys | 4 |
| menus and context menus | 4 | one popup in `menu.rs`, opened by a right click on a tab (Close, Close Others, Close All), an explorer row (Open, Close) and the editor body (Cut, Copy, Paste, Select All, Undo, Redo); Up/Down/Enter run a row, Escape or a click elsewhere closes it; Redo is greyed, the undo stack has no redo half | 4 |
| diff editor | 2 | two panes in the editor's own column, the saved text left and the buffer right, line numbers on both and the rows aligned by the hunks of `native/crates/diff` (the port's `DefaultLinesDiffComputer`), removed lines tinted left and added right; File: Compare Active File with Saved in the palette and Ctrl/Cmd+Shift+D open it, Escape closes it; a read-only snapshot of the buffer against the text the page has stored, with no intra-line emphasis and no moved-line blocks | 2 |
| status bar | 2 | file, position, length, language, store | 2 |
| accessibility | 2 | none: a canvas has no tree to read | 0 |
| **total** | **100** | | **98** |
<!-- capabilities:end -->

## Crates for the browser

Every crate in `native/crates`, checked for `wasm32-unknown-unknown` on the toolchain `native/rust-toolchain.toml` pins. The result depends on the machine as much as on the code — a checkout with no upstream VS Code tree reports four extra failures — so `web/env.md` records what a working environment contains. The wasm target has to be installed for that toolchain, not for the default one: `rustup target add wasm32-unknown-unknown --toolchain 1.100.0`, or every crate fails with "can't find crate for `core`".

<!-- crates:begin -->
| crate | wasm32-unknown-unknown | blocker |
|---|---|---|
| `app` | fail | build script: libghostty-vt-sys, onig_sys, tree-sitter, zstd-sys |
| `config` | **pass** | — |
| `diff` | **pass** | — |
| `exthost` | fail | target unsupported by a C dependency |
| `files` | **pass** | — |
| `ghostty_vt` | fail | build script: libghostty-vt-sys |
| `pixeldiff` | **pass** | — |
| `search` | **pass** | — |
| `storage` | fail | target unsupported by a C dependency |
| `textmate` | fail | build script: onig_sys |
| `treesitter` | fail | build script: tree-sitter, zstd-sys |
<!-- crates:end -->

Every remaining blocker is a dependency that will not cross into the browser. Four crates stop in a C or Zig build script — `onig_sys` in `textmate`, and `zstd-sys`, `tree-sitter` and `libghostty-vt-sys` across `treesitter`, `app` and `ghostty_vt` — and those cannot build for wasm at all, so they need a provider behind a trait, not a feature flag; which of a crate's scripts cargo names before it gives up depends on build order, so the column shows the set one run saw and is regenerated but never compared. `storage` stops in `rusqlite` and `exthost` in `getrandom`, which wants its `wasm_js` backend selected; the table calls both "target unsupported by a C dependency" from the message they share, which is exact for `rusqlite` and approximate for `getrandom`. The port's own build scripts are not a blocker: they read the VS Code tree through `VSCODE_SRC` while building on the host, so nothing has to be generated and checked in.
Five crates pass, three of them already useful: `config` is the settings model the plan puts in S4, `pixeldiff` is the screenshot comparison the H3 parity check needs, and `diff` checks for the browser now that the upstream tree is present. `files` passes behind a `cfg` that drops `trash` for a target with no OS, and `search` passes with it, because its only blocker came through `files`.

## What moves the number

What is left is one row: accessibility (2), because a canvas has no tree a screen reader can read, which is a piece of work rather than a switch. The two blocks that looked large both landed, and both answered a question the plan had left open: `std::fs` did not have to become a `host` trait, because a four-function seam in `fs.rs` reads and writes a folder through the page; and syntax colours did not need `textmate` or `treesitter`, because neither can cross into the browser, so the spike tokenizes in `syntax.rs` until a grammar engine replaces it.

Sizes, for the plan's budgets: 4.5 MB gzip today, against a 15 MB ceiling, on a page that reads 4.5 MB before the workbench exists at all.
