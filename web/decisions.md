# Decisions

## A page reads its folder's settings before the first frame, through the port's own `std::fs`

A page opened on the editor's defaults whatever the folder said, and there were two causes in one read. `main.rs` hands the wasm `Settings` a `None` workspace (`Settings::load(registry, "/rscode/User", None)`), so there was no folder layer to be had; and every layer `Settings` read, it read with `std::fs`, which answers `Unsupported` on `wasm32-unknown-unknown`, so `.vscode/settings.json` was never opened even where a layer existed. The second cause is the one N10 answered for `keybindings.json`: `files::fs` is this port's `std::fs` - the standard library on a host, the folder the page published in a browser (`crates/files/src/fs.rs`) - and it is the call `workbench::text_files` `read_document` opens every document with. The layers now read through a `FileReader`: `std::fs` until something installs another, so a host is byte for byte what it was, and `Settings::load_page` installs it and reads every layer again in place - the folder's, the user's, the workspace's - which is where `editor.minimap.enabled` and `editor.fontSize` are then answered from.

That the folder's file is also the *workspace* layer is what makes it reach a setting read for no resource, and that is the half a page needed most. The port's `Configuration::get_value` consults a folder layer only for a resource inside that folder (`folder_for`), and an editor option is usually read for its own document (`editor_option`, `Overrides { resource, override_identifier }`) - but the View menu's toggles read `config.editor.minimap.enabled` and `config.editor.stickyScroll.enabled` as context keys, and `setting("editor.minimap.enabled")` reads for nothing at all. Upstream makes a single-folder window's `.vscode/settings.json` its workspace configuration for exactly this reason (`onWorkspaceFolderConfigurationChanged` calls `compareAndUpdateFolderConfiguration` and then, in a `WorkbenchState.FOLDER` window, `compareAndUpdateWorkspaceConfiguration` - `src/vs/workbench/services/configuration/browser/configurationService.ts`; `WORKSPACE_SCOPES` against `FOLDER_SCOPES` in `src/vs/workbench/services/configuration/common/configuration.ts`), and the port's `load_workspace` already answers the folder's model when the workspace has no file. So `load_page` reads the folders first and the workspace layer after them, in the order `initialize` uses.

Where the user's own file is follows N10's answer for `keybindings.json`. A page has no profile folder - `/rscode` has nothing behind it - and the one folder it holds is the one it opened, at `files::browser::root()`, so `workbench::configuration::user_settings_file` answers `settings.json` at that root and a host keeps the profile path it was handed. A page that puts a setting in either file gets it; for a file inside the folder the `.vscode` one wins, as upstream's does, and for a setting read for no resource at all the folder's file is the workspace layer, so it wins there too.

Nothing here is gated on `host.started`, and that is a deliberate difference from the folder settings the port already reads. `Workbench::read_provider_folder_settings` waits for the host because a folder of another scheme is read by *its* file system provider, on the host thread, once the provider's extension activated. A page's folder is a `file` folder and `files::fs` needs no host, so the read is synchronous in `Workbench::new`, before anything draws: the minimap and the sticky scroll are off (or on) from the first frame rather than after a change nobody sent.

What is not here: a change made *in* the page still goes nowhere, because `Workbench::update_setting` hands it to an extension host a page does not have (`task/N11a`), and nothing writes `.vscode/settings.json` back through `files::fs` yet. The layers are proven on the host by `crates/config/src/service.rs`'s `a_page_reads_the_folder_and_the_root_settings_file`, which builds the window `main.rs` builds (no workspace, a `std::fs` reader), hands over a reader over a real directory, and asserts that the folder's `application` scoped key is left out, its `language-overridable` one is not, and the root `settings.json` is the user layer. The page's own `files::fs` is the seam N10's probe already measured in the frame; the folder the owner opens is the check left.

## The regex shim is two engines: `regex` where it can, and a named refusal where it cannot

Oniguruma's API over the `regex` crate is what lets TextMate grammars tokenize in a page, and the honest version of that is a split, not a translation. Measured over the grammars `crates/app/build.rs` compiles in - 83 files, 17,387 `match`/`begin`/`end`/`while` patterns, counted twice (once by `rg` over the syntaxes, once by `tests/inventory.rs`, which compiles every pattern with this crate and with the vendored Oniguruma): **8,868 compile, 7,120 are Oniguruma's and not this crate's, 699 neither engine can run.** The fiction to avoid is the third case turning into a wrong match, and one did: `regex` reads `[^*]++` as `[^ *]+` nested in `+` and *compiles* it, so 1,545 possessive patterns were answering with the wrong span. Possessive quantifiers (1,673 patterns), atomic groups (516) and backreferences (442) are now refused by construct name rather than translated, because a silent wrong span paints the wrong colours on the right text, which is worse than no colour at all.

Lookaround is the whole of the rest of the gap: 13,469 patterns across 71 grammars, which is why `rust` loses block comments and half its operators and `javascript`, `typescript` and `css` lose half to two thirds. A lookaround-capable engine is the single change that would turn most grammars complete; an attempt was written and abandoned mid-debug rather than shipped unproven, so it is a queue item, not a debt.

Three details the shim's contract turns on. `^` and `$` mean a line's ends, as in Oniguruma - `regex`'s `$` is the end of the text, which is what kept every `//` comment and all Markdown markup in the default foreground. `\G` is approximate in one documented way: a branch that is not `\G` cannot match further down the line. And `REGEX_OPTION_MULTILINE` means dot-matches-newline here, not `regex`'s `m`, which is why `contextkey.rs` still bypasses the shim. `Scanner::new` already carries the other half of the contract: a refused pattern is reported and its rule dropped, never a panic.

## A page's OS is the browser's, and the user's keybindings are a file in the folder

Two facts about a page the port had assumed rather than asked, both one place: `keybindings.rs`. `OS` was `cfg!(target_os = ...)`, which is right for a host and wrong for the module that draws the page - one binary built for `wasm32-unknown-unknown` runs on every browser, so every page answered `Os::Linux`, loaded `default-linux.json` and drew Linux labels, and a `Cmd` chord on a Mac matched a table that has no `cmd+b` in it. And `user_keybindings` read through `std::fs::read_to_string`, which answers `Unsupported` on that target: the `keybindings.json` sitting in the page's own folder was never read, so the file was a decoration while the desktop obeyed the same file.

The OS did not need a new seam, because GPUI already has one for exactly this: `gpui::PlatformInfo` is "the host operating system and application target ... a browser on macOS follows Mac keyboard conventions without native Mac APIs", and `gpui_web` fills it from `navigator.platform` with the user agent as corroboration. `keybindings::os()` is now the one name every consumer reads - `default_keybindings` and so which table loads, `Chord::label`, `key_caps`, `aria_label`, `key_aria_label`, `user_settings_label`, `electron_accelerator` (the menus' accelerators), `contextkey::constant` (the `isMac` family), `menuExtensions`' `resolveKeybinding` platform key, `KeyboardMapper`'s `_OS` and `refresh`, the keybindings editor and Define Keybinding, and the title bar's layout - and in a page it answers what `init_os` recorded from `cx.platform_info()` in `Workbench::new`, before the first table is built. On every host target `os()` is a `const fn` returning the same compile-time constant as before, so the desktop is byte for byte what it was; the wasm arm answers `Os::Linux` until `init_os` runs, which is what `platform.ts` answers for every OS that is neither macOS nor Windows. The alternative was the shape `globalThis.rscode.fs` uses - the page publishing `rscode.platform` in `web/app/index.html` and Rust reading it - and it is worse twice over: `crates/host` does not exist in this tree (the plan's S2 line names it, the seam it describes lives in `files`, `crates/app/src/clock.rs` and the per-module wasm arms), and a second copy of a fact the platform layer already carries is one more thing to keep in step.

The file needed no second read path: `files::fs::read` is this port's `std::fs` - the standard library on a host, the folder the page published in a browser - and it is the call `workbench::text_files` `read_document` reads every document with, so `user_keybindings` reads through the same seam a file opened in the editor does. The path is a page fact: a host is handed `<user data>/User/keybindings.json`, and a page has no such folder - `/rscode` has nothing behind it - so `keybindings::user_keybindings_file` answers `keybindings.json` at `files::browser::root()` (`/opfs` for the origin private file system) and hands the profile path back untouched on a host. It resolves in `Workbench::load_keybindings`, the one place that path is stored, so the watcher, the palette's `resource ==` clauses and the keybindings editor name the same file. When `user_data` gets a home of its own (the plan's open decision), the file moves there and that arm goes.

`web/tools/probe-user-keys.mjs` measures it in the drawn frame, because a frame is what the page has. The rebound chord `ctrl+alt+u` - in none of the three default tables - moves **0** samples of a 60,000-sample grid before the file exists and **14.1%** after it, twice over, which is the primary side bar leaving and returning. The OS is proven twice and neither proof is that rebinding: the default table's own chords flip with the platform - `Ctrl+B` toggles and `Meta+B` does nothing on the Linux page, `Meta+B` toggles and `Ctrl+B` does nothing on the Mac page - and the two screenshots, taken with no key in play, differ in the title bar's left 292x12 pixels (where `os() != Macintosh` decides whether the app icon and the custom menu bar are drawn at all) and in the watermark's shortcut caps (`Ctrl`/`Shift` against the symbols, `Chord::key_caps`), and in 0.49% of the frame in total. On the Mac page the same `keybindings.json` with `cmd+alt+u` runs the same command, `navigator.platform` reads `MacIntel` and `navigator.userAgentData.platform` reads `macOS`, and both pages' consoles stayed empty (ready in 278 ms either way).

One note on the brief that asked for this work: it expected the OS half to live in `crates/host` and to arrive as a coordinator patch. There is no `crates/host` crate on `web` - `native/crates/*` is `app`, `color_theme`, `config`, `diff`, `exthost`, `files`, `ghostty_vt`, `onig-wasm`, `pixeldiff`, `search`, `storage`, `textmate`, `treesitter` - and `gpui::PlatformInfo` made one unnecessary, so no coordinator file is touched by this change.
## `?` in the palette filters nothing, in the port and in upstream, because it is a word separator

The fourth N9 item asked for `?` to behave as upstream's does and read upstream's `src/vs/platform/quickinput` for it. Upstream's answer is the opposite of the row's: `?` filters nothing, and "No matching commands" is what an *empty* result shows. The command palette's provider filters with `WORD_FILTER = or(matchesBaseContiguousSubString, matchesWords)` (`src/vs/platform/quickinput/browser/commandsQuickAccess.ts`, `AbstractCommandsQuickAccessProvider`), and in `src/vs/base/common/filters.ts` `isWordSeparator` counts `?` among the separators, `charactersMatch` matches any separator to any other, so `matchesWords("?", label)` consumes the first space of every label and every command stays. `noResultsPick` - the "No matching commands" pick - is only reached when the filter matches nothing at all. The port's `command_palette.rs::word_filter`, `filters.rs::matches_words`, `characters_match` and `is_word_separator` are that same code, ported, and the probe asserts both halves of the behaviour: the palette draws its list, the list after `>` + `?` is byte-identical to the list after `>` alone, and `>zzzz` is what shows "No matching commands". The help list the row may have been thinking of is a different provider - `HelpQuickAccessProvider` in `src/vs/platform/quickinput/browser/helpQuickAccess.ts`, prefix `?` - and it is reached from Quick Open, not from the command palette: `Ctrl+P` then `?` lists the thirteen provider prefixes and their keybindings, which the port's `workbench/quick_access.rs` `PROVIDER_HELP` also does. So the item closes on "the premise was wrong, the port already matches upstream", and the check it leaves behind is the probe's two assertions rather than a change.

## The find widget keeps its Escape while the pointer rests on the text

The third N9 item is real, reproduced, and still open: with the find widget open, `Escape` closes it - until the pointer comes near the text. The port's binding is upstream's row for row (`keybindings/default-win.json`: `escape` → `closeFindWidget`, `when: editorFocus && findWidgetVisible`; upstream registers it in `src/vs/editor/contrib/find/browser/findController.ts` as a `FindCommand` with `precondition: CONTEXT_FIND_WIDGET_VISIBLE`, `kbExpr: EditorContextKeys.focus`, `weight: KeybindingWeight.EditorContrib + 5`), so the question is not the binding but what the keystroke reaches instead. What the probe measures, in this order: `Ctrl+F` draws the widget; the pointer moving over a line of the text keeps it drawn; `Escape` then leaves it drawn too; a second `Escape` closes it, so the first one is spent on something that changes state without closing it (`Shift+Escape`, the same command's secondary binding, does not close it either). A pointer resting on the editor's *background* rather than on a line - or no pointer movement at all - closes it on the first `Escape`. The pointer's position, not the click, is what decides: the same failure happens when the pointer only moves over the text after `Ctrl+F`, with no click at all, and it survives moving the pointer away again after a click.

What is ruled out, measured: the focus never leaves the find input (a letter typed after the pointer rests on the text lands in the find input's box, with its focus ring), so this is not a focus change; no `command ... not found` notification appears, so the key was not dispatched to an unregistered command; and the hover the port draws for the pointer over plain text is an empty box at the editor's top-right corner, which upstream would not draw at all for a language with no hover provider. What is left to name is the rule the first `Escape` resolves to: `workbench/keyboard.rs::key_down` stops the keystroke before the resolution for `keybindings_editor_record_key`, `modal_blocks_command`, `terminal_key`, `list_type_navigation`, `content_hover_stop_key_down` and `workbench_hover_key_down`, and the last two are the only hover-shaped ones - `content_hover_stop_key_down` returns early for anything but Enter and Space, and `workbench_hover_key_down` requires the hover to hold the focus, which the measurement above says it does not. So the resolution runs and a `when` clause must be answering differently with a hover on screen; the next step is the port's own `+ Invoking command <id>.` line from `finish_dispatch`, read with `Developer: Toggle Keyboard Shortcuts Troubleshooting` and the output panel's `Log (Window)` channel, and the fix is whatever that id turns out to be - not a guard added here.

## The side bar's title actions are in the File view's header, where upstream puts them

The queue's second N9 item said the side bar's title actions "wrap onto the first tree row". They do not, and the row that reads as the first tree row is the header they belong in. Upstream draws a `ViewPane`'s header for every view whose `headerVisible` is true (`src/vs/workbench/browser/parts/views/viewPaneContainer.ts` `updateViewHeaders`, `isViewMergedWithContainer`), and the explorer's file view is one of them: `src/vs/workbench/contrib/files/browser/views/explorerView.ts` `renderHeader` sets that header's title to `this.name` - the folder's name - and the four actions under `MenuId.ViewTitle` (`New File...`, `New Folder...`, `Refresh Explorer`, `Collapse Folders in Explorer`) are that header's own. So the port's two rows under the composite "Explorer" title ("opfs" with a chevron and the four actions, then `main.rs`, then `notes.md`) are upstream's shape, and the row a reader mistakes for the tree's first row is the folder-named header - which is why it also collapses the pane when clicked, not the folder.

The probe holds it there from outside the canvas: with the tree focused, the band the four actions occupy (`x` 134-205, `y` 74-94, the pane header) spreads 342 levels from its most common colour - glyphs are drawn - and the first tree row's own band (`y` 98-116, the same columns, clear of the 1px selection outline) spreads 0: nothing is drawn over the row. It stays 0 at 1200 and at 700 CSS pixels wide, hovered, focused by a click and focused by the keyboard, and with the view collapsed and expanded again. What the probe cannot say is that the *rows* are where upstream puts them at every width; the numbers it samples are the port's own sizes (`metrics.rs` `sidebar_width` 238, `view_panes.rs` `HEADER_SIZE` 28, `explorer_keyboard.rs` `ROW_HEIGHT` 22, `side_bar_title_shared`'s 32), so a change to any of them moves the band and the failure message says so.

Two differences from upstream are visible in the same corner and are *not* this item, so they get named rather than quietly fixed: the port draws both the composite "Explorer" title and the file view's header, where upstream merges them into one when the container shows a single view (`mergeViewWithContainerWhenSingleView`, which the port's `view_pane_container` implements for one id and not for the three the explorer has); and the Search view's own title truncates to "Se…" at 238 px with its actions drawn, where upstream's `.title-label` keeps "Search" whole.

## The zoom chords are the host's page zoom, and a page cannot set it

The queue's N9 started with "the `workbench.action.zoom*` commands are registered nowhere, so the chord reaches nothing". Two things there are wrong and one is real, and all three were measured rather than read. First: upstream 1.150.0 has **three** such commands, not four - `workbench.action.zoomIn`, `zoomOut` and `zoomReset`, registered as `ZoomInAction`, `ZoomOutAction` and `ZoomResetAction` over `BaseZoomAction` in `src/vs/workbench/electron-browser/actions/windowActions.ts`; there is no `workbench.action.zoomToggle` anywhere in that tree, and none in the port's keybinding tables either (`rg zoomToggle` over `native/crates/app/src` finds nothing). The queue row looks for them under `src/vs/workbench/contrib/`, where no zoom contribution lives. Second: their effect is `applyZoom` in `src/vs/platform/window/electron-browser/window.ts`, which is `webFrame.setZoomLevel` - the **Electron host's** zoom of the whole workbench page, not sizing the workbench does itself - mirrored into `src/vs/base/browser/browser.ts`'s `WindowManager` so layers without Electron can read the factor back. The web workbench imports neither that file nor any zoom contribution, so on `vscode.dev` `Ctrl+=` is the browser's own page zoom and nothing else. That is the fact this item turns on: a page cannot set Chromium's zoom level. There is no API for it, and the probe measured that CDP keyboard input cannot press the browser's own accelerator either - `Control+Equal` on a `data:` page leaves `devicePixelRatio` and `innerWidth` at 1 and 400 - so no probe can drive the mechanism upstream uses, and a fix cannot be proved from outside the canvas the way the rest of the queue can.

What the port does today, measured on the page (`web/tools/probe-N9.mjs`): the chord resolves through the port's own default table, `workbench.action.zoomIn` has no handler, and the port says so in a notification (`command 'workbench.action.zoomIn' not found`); `devicePixelRatio`, `innerWidth`, the root element's computed `zoom` and the canvas' backing and CSS boxes are unchanged before and after `Ctrl+=`, `Ctrl+-` and `Ctrl+0`. So the row's third claim is real - the chord reaches no zoom - and it is not fixable in `native/crates/app` the way the other items are. Two shapes, both larger than one file: a workbench zoom factor of the port's own, which multiplies every UI dimension (the workbench's sizes are absolute `px()` and `Window::set_rem_size` scales only rem-based sizes, so the sites are the whole tree); or the chord left to the browser, which is what upstream's web build does by never binding it - a per-**target** keybinding table, and `keybindings::OS` being Linux on every page is N10's own item. The second is the cheaper and the more faithful to what a page can do, and it belongs to N10 rather than here.

## The feasibility page left the branch, and the port took the URL

The page that answered the platform question was 13,514 lines of hand-written workbench, and every line of it was a line `native/crates/app` already had in a better form. It stayed long after it had answered, guarded by `frozen.mjs` so nobody grew it by accident, and it was 27 files of Rust plus two fonts in every diff against rscode - work that existed to be deleted.

It is now the `feasibility` branch, one commit back from `web`, with everything that only existed to serve it: `web/tools/build.sh`, `serve.mjs`, `png.mjs`, the visual probe, the 25 Playwright probes, `frozen.mjs` with its baseline, and the report. `web` keeps the four documents, the port's page shell, `build-app.sh`, `status.mjs`, `port-errors.sh`, `port-batch.sh`, and the two asset generators (`codicon-font.mjs`, `seti-font.mjs`) because those produce files the port compiles in.

**gh-pages now serves the port, at `/`.** The proof page's build is dropped from Pages in the same commit that drops its source: the root is the module, its JS glue and `index.html`, with `.nojekyll`, and the same tree mirrored under `/app/` because every note and commit of the last months pointed there. The page's assets are all relative (`import("./rscode.js")`, and wasm-bindgen fetches the module beside its own glue), which is why it works at either path. What is genuinely given up: a visitor who came for the finished-looking page now gets the port, whose console is the port's console and whose gaps are the queue's. That is the point of publishing it - a URL that lies about progress is worse than one that shows it - but it is a product decision, not a build one. **The capability table in `web/status.md` keeps its rows.** They cite the spike's modules (`palette.rs`, `menubar.rs`, `syntax.rs`) because that is what earned the points, and the tracker says so instead of pretending the numbers describe the port. Re-earning a row against it is a queue item with a probe behind it, which is the only way a row was ever earned.

What this costs: the port has no automated browser check left. The 25 probes tested the spike's layout, so they could not have been pointed at `/app/` without rewriting them anyway, and the workflow lost the step that caught a build which reaches gh-pages and paints nothing. That check returns when a probe for the port exists; until then a build is verified by loading the page.

## A page's hands work; paste, colours and searching the folder do not yet, and each has a root cause

Stage S9's list was walked in the page with a folder open, one probe and one screenshot per interaction. It works: typing, Backspace, Delete, Enter, Tab, the arrows, Home and End, `Ctrl+Z` and `Ctrl+Shift+Z`, `Ctrl+S` writing through the page's folder, `Ctrl+F` and `Ctrl+H` with their keys going to the widget rather than the buffer, `Ctrl+B`, a click that puts the caret where the pointer is, shift-click and drag selection, the wheel and the scrollbar, the right-click menu, the menu bar with `Alt` mnemonics, double and triple click, chord sequences, `Ctrl+\` splitting the editor, and IME composition end to end. That is the desktop's own code taking the same branches, because the page dispatches the same `PlatformInput`.

Three items of the same list do not work, and all three are one browser fact each. **Paste**: `ctrl+v` is bound to `editor.action.clipboardPasteAction`, which calls `cx.read_from_clipboard()`, and `gpui_web`'s `Platform::read_from_clipboard` answers `None` because `navigator.clipboard` is a promise - the keydown is then `preventDefault`ed, so the browser's own `paste` never fires either. Proved by contrast: `Ctrl+Shift+V` has no binding, is not prevented, and inserts. The fix is upstream's own shape, an awaited `clipboardService.readText()` in the paste action, not a second paste path. **Colours**: every file opens as Plain Text, because the wasm `main` passes `Languages::new(&[])` - the built-in extensions' `contributes.languages` and `contributes.grammars` are scanned from the VS Code tree with `std::fs`, and `textmate`'s registry loads each grammar the same way. The fix is the pattern `theme/web.rs` already proves: compile the grammar list and the grammars in. **Searching the folder**: the engine is ripgrep and `std::process::Command` answers `Unsupported`; the page now says so instead of reporting the path missing, and the feature wants a Rust walk over the files `files::browser` already holds.

One trap is still open. `keybindings::OS` is `Os::Linux` for every page because it is compile-time, so on a Mac the `Cmd` chord produced `modifiers.platform` and matched nothing - it wants `OnceLock<Os>` set from `cx.platform_info()`.

The other one is closed, and the shape of it is worth keeping. Two boots in about seventeen panicked in `web-time`'s `Instant::sub` with `overflow when subtracting duration from instant`. The message names the operation exactly - `Instant - Duration`, whose `checked_sub` `expect`s that string - so the search was for that one operation, and the whole tree has exactly one of them in production code: `workbench/keybindings_editor_view.rs`, `table_hovered: (false, Instant::now() - TABLE_BORDER_FADE)`. `KeybindingsEditor::new` is built inside `Workbench::new`, so it runs at boot; `TABLE_BORDER_FADE` is 200 ms; and a page's clock is the document's age (`performance.now()`), not the machine's uptime. A boot that finishes inside 200 ms - which a warm wasm code cache makes, whatever the 2 s figure for an uncached load says - therefore subtracts past the epoch and panics, which is why it was two boots in seventeen and not all of them. It is `Instant::now().checked_sub(TABLE_BORDER_FADE).unwrap_or_else(Instant::now)` now: where the clock is too young for the back-date the border starts its fade instead of skipping it, which is what a fresh view draws anyway. The class of bug is the one `crate::clock` exists for - `std::time::Instant` is not implemented on `wasm32-unknown-unknown` at all - so a second occurrence would be a search for `- ` against `crate::clock::Instant`, not a hunt through a backtrace.

## What vscode.dev cannot have is a process, and that is where this can pass it

`README-web.md`'s comparison makes the shape of the gap plain: three of the port's missing rows are browser facts (token colours, searching the folder, paste - N5 to N7 in `web/plan.md`), and everything else missing needs a *process*. `vscode.dev` has the same hole from the other side: it has the extension host and the cloud, and no terminal, no debugger, no tasks and no local git, because a page runs nothing. Neither can copy the other's answer.

There is a second, separate project of the owner's - `ferrite-wasm-agent`, private - whose page already runs real programs: uutils coreutils built for `wasm32-wasip1`, over a WASI preview1 host (`app/src/wasi.js`, 663 lines) that binds into a wasm build of its kernel's file-system and console surface (`kernel/src/wasmfs.rs`, `app/public/ferrite.wasm`), with an agent harness (`app/src/agent.js`) that is itself a wasm program running in phases: it writes a request and exits, the page calls the model, the page starts it again, and the key never enters the sandbox. What it is *not* is the Linux kernel compiled to wasm - that is 224 inline-asm errors away and `docs/ISA-FOR-WASM.md` in that repo decides AArch64 is the right emulated userland, so nothing here waits on it.

The seam between the two is one adapter file and no build coupling: this page publishes the open folder on `globalThis.rscode.fs` (the tree, each file's text, and `write`/`mkdir`/`remove`), and a WASI host needs `path_open`, `fd_read`, `fd_readdir`, `fd_write` over it. Both sides are JavaScript in the same page, so the adapter delegates to the published tree and the write queue, and read-only applets - `ls`, `wc`, a grep - work off text that is already there. The probe that decides it: run one applet over the open folder and print its output into the editor's output panel. If that holds, `web/plan.md` N6 (searching the folder) has a second implementation worth weighing against the Rust walk, and the editor has the half `vscode.dev` cannot have.

Three things this does not buy, written down so they are not assumed: the marketplace's extensions (they are JavaScript; ferrite's programs are wasm, so an extension model there would be a new ecosystem, not an inherited one), a terminal (WASI preview1 has no spawn and no PTY - applets are one-shot with argv and stdio), and anything that waits on the kernel's own hardware ambitions. The coupling stays at the `wasi.js`-to-`rscode.fs` boundary: no merged repositories, no shared CI, no dependency from the editor's release on Ferrite's roadmap.

## The first load is 13.2 MB, and the whole of it was one profile knob

`opt-level = "z"` for the wasm release build takes the served module from 59,322,813 bytes (18,792,115 gzipped) to 41,712,828 (13,214,732 gzipped), which is 1,785,268 under the 15 MB ceiling `web/plan.md` S10 sets. Startup got faster rather than slower - 2,290 ms to 2,052 ms to a drawn frame - because a smaller module is less code to compile and instantiate.

The knob lives in `web/tools/build-app.sh` as a Cargo environment override, not in `native/Cargo.toml`, because a workspace has one release profile and the desktop's is tuned for speed. Measured on this module, raw and gzipped after `wasm-bindgen`: the speed profile 59,322,813 / 18,792,115; `wasm-opt -Oz` alone 47,466,880 / 17,636,141; `opt-level = "z"` 41,712,060 / 13,214,723; and `z` plus `wasm-opt -Oz` 29,628,882 / 11,902,015. The last is a further 1.3 MB for one thing this project needs more: `-Oz` drops the wasm name section, and with it the Rust frames a browser prints at the top of a panic stack - so it is measured, written down, and deliberately not in the pipeline while the ceiling is met. What is left as a lever if the module grows is the rest of S10: split and lazy load, and the first load is the number the workflow now prints and annotates on every run.

## The browser opens the workbench itself, and the theme is compiled into the module

Stage S6's question was whether the workbench's own layout draws in a tab, and the answer took three pieces rather than a rewrite. The first is the window: the wasm `main` builds `Workbench::new(theme, app_root, None, Languages::new(&[]), settings, HostSync::new(mpsc), cx)` - the shape the crate's own tests use - so the frame is drawn by `workbench.rs`, not by a second shell with numbers of its own (the placeholder `Boot` frame is deleted in the same change). What that constructor is handed is what a page can answer: no workspace (nothing is open yet), the registry's default settings, an empty language list, and a `HostSync` whose messages nobody reads, because there is no extension host to read them.

The second is the theme, and it is the interesting one. `theme::load_theme` reads a theme's JSON through `color_theme::Files`, and `DiskFiles` is that trait over `std::fs`, which a page does not have - so the wasm build compiles the theme in: `theme/web.rs` is a `Files` impl over `include_str!(concat!(env!("VSCODE_SRC"), "/extensions/theme-defaults/themes/…"))` for the four files the default theme's `include` chain reaches. Nothing is copied into the repository and nothing is fetched at run time; the build reads the same checkout it already requires, and `Theme::from_files` is the one parse both targets run. The settings id is `Dark 2026`, because that is what `workbench.colorTheme` defaults to in `config/core-settings.json` and `workbench/themes.rs`'s `DEFAULT_DARK` - a page whose theme were `Dark Modern` would disagree with the setting in the same workbench. Measured: the compiled-in chain and the on-disk load agree on 334 colors and 118 token rules, extensions' own contributed colors aside (there are none here: `vscode.theme-defaults` contributes themes, not colors).

The third is `AppState`, and it is above. The numbers: the workbench batch went 126 errors to zero across nine files owned by six agents plus the coordinator files, `cargo build -p app --release --target wasm32-unknown-unknown` links a 61.4 MB module (58,454,021 bytes after `wasm-bindgen`, 18,504,100 gzipped), and the page draws the menu bar, the empty editor column with its border, and the status bar at 1200x800. It is not yet an editor: nothing opens, and the icons are missing (below).

## An icon is an SVG file read from disk, so a page draws none yet

Every icon in the workbench is an `svg().external_path(path)` - `Workbench::styled_icon` picks the product icon theme's own bytes when it has them and otherwise points at `app_root`'s codicon file, and the activity bar, the view container titles, the chevrons, the status entries, the inline progress rings, the hover's gear and the file icons' masks all do the same. gpui reads that path with `std::fs::read` in `SvgAsset::load` (`gpui/src/elements/svg.rs`), which on `wasm32-unknown-unknown` answers `Unsupported`, so each element logs `gpui::elements::svg: operation not supported on this platform` once per frame and draws nothing.

Two consequences, both measured on the page. The frame draws without its icons - the activity bar is a bare column - and the console carries one error per icon per frame, which the page's own error mirror (`web/app/index.html`) faithfully paints over the canvas, so the workbench is hidden behind its own error log rather than merely unadorned.

The fix is the one the port already used twice for data that lives in the VS Code tree: compile it in. `svg().data(bytes)` renders from memory and works today (it is how a product icon theme's glyphs draw), so the codicon SVGs - which natively come from `node_modules/@vscode/codicons/src/icons`, a folder the sparse checkout does not even have - become a generated Rust table of `include_bytes!`, the way `file_icons.rs` is generated from `vs-seti-icon-theme.json` and the two fonts are committed. That also decides the file icon theme, whose masks are read the same way. Until then the page is missing every icon, which is the one thing between this frame and `vscode.dev`'s silhouette.

**Superseded in the file count, not in the seam.** That table was 663 `include_bytes!` of the package's `src/icons`: 794,498 bytes, 251,212 gzipped, and 85% of every diff against rscode - 663 of the 776 files the web tree has that `main` does not. The package ships the same glyphs as `dist/codicon.ttf`: 158,364 bytes, 76,463 gzipped, 663 cmap entries for the 663 SVG files, one glyph each and no gaps. The crate already turns a glyph into SVG path data - `file_icons::glyph_outline`, which the Seti file icons and every product icon theme draw through in the page today - so the table is now a name-to-code-point list (770 names over those 663 points, since `codiconsLibrary.ts` registers aliases) and `codicons/web.rs` cuts the outlines once, on the first icon, at the 16px box `codicon.css` gives the font: `units_per_em` is 300, so the em box is the box the SVGs were exported in. **174,749 bytes gzipped less and 662 fewer files**, with no call site touched, because `codicons::svg` still answers an `Svg` from memory. What it gives up: the SVGs inset the art by about a pixel on some icons (`account` fills 0..16 in both, `add` is 1..14 as an SVG and 0..14 from the font), so a glyph can draw fractionally larger than the file did. The desktop still reads `app_root/node_modules/...` and is untouched.

## `user_data` in a page is `/rscode`, and nothing is written through it yet

The desktop's data folder is `default_user_data()` in `crates/app/src/main.rs`: `$HOME/.rscode`, created at boot, and the folder the recent list, the window state, untitled workspaces, backups and the workspace storage database are written under, all through `std::fs`. A page has none of those things - no `HOME`, no path, and a `std::fs` that compiles for `wasm32-unknown-unknown` and answers every call with an error - so the field had to be answered with a decision rather than a lookup.

The answer is `Path::from("/rscode")`, the same `dataFolderName`-derived name the desktop uses, as an absolute and fixed prefix that will be the OPFS root when the browser provider lands (`files::BrowserFiles`, stage S2). Until then it is an identity and not a location: `is_own_untitled_workspace` asks whether a target sits under `user_data.join("Workspaces")` and gets a truthful no, and every write beneath it fails the way an unwritable path fails. Nothing calls `create_dir_all` on it, so no part of the build claims the folder exists.

Two alternatives are ruled out by what the field is asked. `Path::new("")` is not a name: a relative join under it resolves against wasm's `/`, which is where file URIs already point. And a name invented per boot would be a fresh identity on every reload, while the one thing the folder is read for - "is this file one of mine" - only works if the answer survives one. The cost is the one `web/plan.md` B3 already recorded: a reload loses the recent list, the window geometry, untitled workspaces and workspace storage, because there is still no provider under the path. `AppState`'s arm follows from it and is small: the wasm struct keeps `user_data` alone, `args`, `runtime`, `app_root`, `builtins`, `user_extensions_folder` and `shared_storage` are native-only, and `WindowRequest`, `open_window`, `open_window_or_log` and `windows_state` stay gated where a page has one window and no window manager.

## Two crates crossed into wasm for free, and one of them was supposed to be impossible

`exthost` was listed as "target unsupported by a C dependency" and skipped, and its 239 errors were the largest single cause in the measurement. Both halves of that turned out to be wrong in useful ways. The C dependency was not a C dependency: `crates/exthost` failed because `getrandom` 0.3 has no backend for `wasm32-unknown-unknown` unless one is named, and `gpui` in this same workspace already asks for `wasm_js`, which is why `app` built and `exthost` alone did not. Naming the same feature in `exthost` and `storage` - two lines each - took its 20 errors to 19.

What was left was the host protocol's *transport*, which a browser genuinely has none of: `ExtensionHost` binds a Unix socket or a named pipe and spawns Bun, `session` speaks frames over it, `main_thread_*` are its RPC stubs, `request` shells out to the platform's HTTP client, and `main_thread_secret_state` talks to the OS keychain. Gating those gives a crate that compiles, links and never starts a host - which is exactly what v1 wants, because the workbench reads the *types* (`stores::Stores`, `proposed_api`, `extension_development`, `scan`) and the extension host is out of scope. `CURRENT_TARGET_PLATFORM` becomes `web`, the answer VS Code for the web gives for the same question.

`storage` was the one that genuinely could not be built: `rusqlite` is C, and there is no system SQLite in a browser. But `Storage` is a cache in front of a SQLite file, and the cache path was already written - `connection: None` means "in memory". So the wasm arm is the field gone, `open()` recording the path it would have used, and the writes that reach the database cfg'd out. `check_integrity` answers `ok` because there is no file to check. Nothing survives a reload, which is the decision this was always going to be (`web/plan.md` B3) and is now a decision with a measurement behind it: **`exthost` 239 errors to 79, `storage` 42 to 12, the whole crate 453 to 286, and 11 of 13 crates now check for `wasm32-unknown-unknown`.**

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
