# Plan: the behaviour left

`web/plan-visuals.md` is about what a screenshot shows. This is about what the page *does*: the
rules VS Code applies to a click, a keystroke or a window size, and where the spike has not got
them. The owner's words are "I want it to look and behave like VS Code because that is what I am
familiar with", so a difference here is a bug even when the pixels agree.

Same conventions as the visuals note: sizes are S (an afternoon), M (a day or two), L (a week of
agent time), and each item names the upstream file and the check that would prove it. Every entry
below was read out of the code before it was written down - "verified" means the code was read, not
that a browser was opened, because the module is now too large for the sandbox that writes these
notes (16.2 MB served, and CI is the only browser).

## 1. The window is 1100x720 whatever the viewport is - M

`web/spike/p0/src/main.rs` opens the window at `Bounds::centered(None, size(px(1100.), px(720.)),
cx)` and `gpui_web` sizes the canvas to the window it was given, so a 390x844 phone draws a
1100x720 canvas: the activity bar and the sidebar are visible, the editor starts at x=238, and the
rest is off screen. The status bar sits at the canvas's bottom edge, 720px down, below the fold.
Nobody has reported this - it is what the two files say - so it is worth a look on a phone before
it is believed, but if it holds, it is the whole of "does this work on a phone".

Work: open at the viewport's own size, keep it there across an orientation change or a resize (the
platform's `on_resize` is what says the canvas moved), and decide the sidebar's fate under a
breakpoint - VS Code's web client keeps the 48px activity bar and lets the user toggle the sidebar,
which is item 2 below. A phone then gets a 390px-wide workbench with the editor in the column that
is left, and the status bar on the screen.

Not verified: whether the soft keyboard opens when the canvas takes focus on a phone. `gpui_web`
keeps a hidden `textarea` as the IME mirror and the spike's keys comment says a press reaches it,
but nothing has been typed on a touch device.

## 2. Clicking the active activity-bar icon hides the sidebar - S

`drawer()` in `workbench.rs` always calls `open_explorer`/`open_search`, so pressing the icon that
is already active re-opens the same view and nothing ever collapses. Upstream toggles: an active
container with a visible sidebar hides it, an active container with a hidden sidebar shows it, and
a different container shows the sidebar with that view. The port's own schema carries the setting -
`workbench.activityBar.iconClickBehavior`, `enum: [toggle, focus]`, default `toggle`
(`native/crates/config/core-settings.json`).

Work: a `sidebar_visible` flag, the branch in `drawer()`, and the editor column takes the space -
which the flex row already does, because the sidebar is `w(190.).flex_shrink_0()`.

## 3. Ctrl+B toggles the sidebar - S, with a visible gap behind it

`workbench.action.toggleSidebarVisibility` is not in the keymap (`keybindings.rs`, the
`ctr`/`ctrl-` table) and the View menu's rows only switch views. Work: bind it, and add the command
to the keybinding registry so the palette and the menu bar see it too - the spike's registry is the
single table those three read.

## 4. Single click previews, double click pins - M

VS Code's explorer opens a *preview* tab on a single click (`workbench.editor.enablePreview`,
default true): the label is italic, one preview slot exists per group, and the next single click
replaces it. Double click, or an edit, pins it. The page pins everything on the first click, so
opening five files by single click leaves five permanent tabs where VS Code would leave one preview
and the last click.

Work: a `preview` flag per tab, the italic label (`editorTab.italic` is not in the dark theme; VS
Code draws the label in `editorTab.italic` colour or slants it), replacement of the existing
preview slot, and pinning on edit or double click. `web/tools/probe-tabs.mjs` already asks which
tab opens which file, so the check is an extension of it.

## 5. Ctrl+Tab, Ctrl+Shift+Tab and Ctrl+1..9 - S

No MRU switching and no select-by-index: `keybindings.rs` binds `ctrl-s`, `ctrl-p`, `ctrl-w` and
the rest, but nothing that walks the tab strip. Upstream's
`workbench.action.quickOpenPreviousEditor` (ctrl+tab) is MRU order, and `openEditorAtIndex1`..`9`
select by position. Work: an MRU list beside `tab_order`, and nine bindings that clamp to the
number of open tabs.

## 6. The explorer lists files in reverse of the folder's order - S, and known

Row 0 opens `main.rs` when the folder's first file is `Cargo.toml`: the rows are built in the order
the page publishes its listing, which is the reverse of the folder's. Recorded in `web/briefs.md`
as a follow-up and never fixed. Work: sort the listing where it is read (`fs.rs`) rather than at
each draw, so the explorer, the palette's file mode and the tab strip's initial order agree.

## 7. Reopen the last closed editor, and middle-click to close - S

Closing every tab leaves the editor empty with no way back except the explorer, and a middle click
on a tab does nothing. Upstream: `workbench.action.reopenClosedEditor` (ctrl+shift+t) restores the
last closed one, and a middle press on a tab closes it. Work: a small closed-stack beside the tab
strip, one binding, and `MouseButton::Middle` in `tab()`.

## 8. Zoom keys - S, and it needs the visuals note's item 7

`ctrl+=`, `ctrl+-` and `ctrl+0` are `workbench.action.zoomIn/Out/Reset`, absent here. They are the
same multiplication the setting performs, so they land with the zoom setting rather than before it.

## What cannot match, and is not a task

- **Ctrl+W in a real browser tab** closes the page and cannot be cancelled (recorded in
`web/decisions.md`). The X on the tab is the reliable close.
- **Touch**: a canvas has no text field, so no native selection handles, no magnifier, no
long-press menu. What the page can do is the wheel-to-scroll translation it already has and the IME
mirror for typing. Anything more is a surface of its own.
- **Extension-contributed behaviour** (menus, commands, views) stays out, per `decisions.md`.

## Order

1. The window size (item 1) - if it reads the way the code says, it is the whole of "works on a
   phone".
2. The activity bar toggle and Ctrl+B (2, 3) - one afternoon, and the first thing a VS Code hand
   reaches for.
3. Preview tabs and the explorer's order (4, 6) - the two ways the explorer surprises you.
4. Ctrl+Tab, reopen-closed, middle-click (5, 7).
5. Zoom keys (8) when the zoom setting lands.
