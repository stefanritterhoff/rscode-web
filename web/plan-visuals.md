# Plan: the visual work left

Colours, geometry, fonts, decorations, minimap, breadcrumbs, menus, cursors and tab drag are
either landed or in flight. This is what is left, ordered by what a screenshot shows first, with
what RSCode already implements for each - the native port is the reuse target, as it was for
menus (2,140 lines of model with no OS coupling) and for the theme engine.

Behaviour - what a click, a keystroke or a window size does - has its own note, `web/plan-behaviour.md`.

Costs are the coordinator's estimate for one agent with a probe: S is an afternoon, M is a day or
two, L is a week of agent time. Every item ends the same way: a probe that fails before the change,
pixels asserted rather than intent described.

## 1. Bottom panel - L, biggest missing block

VS Code: `src/vs/workbench/browser/parts/panel` - a part with its own title bar, tabbed views
(Problems, Output, Debug Console, Terminal), a sash above it, and a collapsed/expanded state kept
in the workbench layout. `panel.background`, `panelTitle.*`, `panelSectionHeader.*`.

Native: `workbench/panel.rs`, 1,204 lines, plus `webview_panels.rs`. Already carries the view
container model, the title bar with its tabs and actions, and the panel's placement in the grid.

Page: nothing. The editor runs to the status bar.

Work: a `panel.rs` in the spike holding the part (title bar, tab strip, one view body, collapsed
state), the sash that resizes it, and two honest views to start - Output and Problems, both driven
by data the page has (build log, buffer diagnostics). Terminal needs `ghostty_vt` and is out.
Needs the sash from item 5 first.

## 2. Tab strip overflow - S, and native already solved it

VS Code: `editor/browser/widget/multiDiffEditor` no - it is
`src/vs/workbench/browser/parts/editor/editorTabsControl.ts` and `tabOptions`:
`workbench.editor.tabSizing` (`fit` | `shrink` | `fixed`), with the overflow chevron and the
"open editors" dropdown once the labels cannot shrink further.

Native: `workbench/editor_view/tab_scroll.rs` solves the *scrolling* half - `TabClip`,
`connected_tab_clip`, the wheel, the reveal of the active tab - and none of the sizing, which is in
`multiEditorTabsControl.ts`. `expand_tabs`, `line_overflow` and `show_more_width` are not tab-strip
code at all: they are `crate::editor`'s long-line helpers, "Show more (N)" in the editor
(`native/crates/app/src/editor.rs`). An earlier version of this note named them as the port target.

Page: tabs were laid out in a row that squeezed the fixed columns; with enough files the strip
overflowed (M2 had to make the sidebar and activity bar `flex_shrink_0` to stop it).

Work: the sizing model and the overflow, and a dropdown listing the open tabs; the left/right fade
is still owed.

Landed: `web/feasibility/src/tabstrip.rs`, `workbench.editor.tabSizing` as a settings entry, the
ellipsis and its open-editors list, and six tests in the module. The arithmetic is the spike's own
because `doLayoutTabsNonWrapping` is not in a source-only VS Code tree - the model is upstream's.

## 3. File-type icons - S, native has the tables

VS Code: `extensions/theme-seti` for the default file icons, `base/browser/ui/iconLabel` for the
label that pairs icon and text; the workbench resolves extension -> icon id through
`workbench/services/themes`.

Native: `file_icons.rs` 476 lines, `product_icons.rs` 152, `symbol_icons.rs` 221, plus
`icon_registry.json`, `icon_picker.json`, `icon_search_terms.json` - a working mapping from file
name and extension to a codicon/product icon.

Page: one generic `FILE` codicon in the explorer and on tabs.

Work: port the mapping (or generate a table from the JSON the native side uses), and use it on the
explorer rows, tabs, breadcrumbs and the palette's file mode. S.

Landed: `web/feasibility/src/file_icons.rs` and `seti.ttf`, both generated from the theme's own
`vs-seti-icon-theme.json` and `seti.woff` by `web/tools/seti-icons.mjs`, drawn on the explorer rows
and the tabs. Breadcrumbs and the palette's file mode still owe theirs; so does the light theme,
whose `*_light` definitions the generator drops.

## 4. Status bar groups and codicons - S

VS Code: `workbench/browser/parts/statusbar/statusbar.ts` and
`workbench/services/statusbar` - entries with an alignment (left/right), a priority, an optional
codicon, and a hover. `statusBarItem.*` colours.

Native: `editor_status.rs`, `language_status.rs`, `notebook_status_bar.rs`,
`main_thread_status_bar.rs` - the same entries with their ids.

Page: plain text - file, position, length, language, store.

Work: entries with alignment and priority, codicons for errors/warnings and the remote indicator,
hover backgrounds. S.

## 5. Sashes, focus rings, keyboard focus - S, mostly `chrome.rs`

VS Code: `base/browser/ui/sash/sash.css` (1px hover line, widen on hover), `focusBorder` on a
focused widget, and `list.focusOutline` for keyboard focus in a list.

Native: `split_view.rs` 447 lines for the panes; the sash drawing is inside the workbench layout.

Page: none; `chrome.rs` (in flight) brings the builders.

Work: a sash element between parts with the hover colour and cursor (`ResizeLeftRight` is already
mapped by `gpui_web`), a focus ring on the focused widget, and keyboard focus outlines on lists.
Needed by item 1. S.

## 6. Editor view options - S each, native has the pieces

- Rulers: `editor.browser.viewParts/rulers` upstream; native has the option and draws them in the
  editor's view parts. Page: none. One vertical 1px line per column in `editorRuler.foreground`.
- Whitespace: native `editor/whitespace.rs` 70 lines (`renderWhitespace` in `viewParts/whitespace`);
  dots for spaces, arrows for tabs in `editorWhitespace.foreground`.
- Line number modes: `editor.lineNumbers` on/off/relative and `editor.glyphMargin`; native has both
  in the editor's view state; the page has one fixed mode.
Each S, and they share the row renderer with N2's decorations.

## 7. Zoom - S, now that metrics derive

VS Code: `window.zoomLevel` (the whole page) and `editor.zoomLevel` (just the editor, multiplied
into `BareFontInfo`). Native: `editor_zoom.multiplier()` in `font_info.rs`, and the workbench
applies the window level.

Page: none. With `fonts.rs` landing, the editor level is a multiplier on `FontInfo` and the window
level a multiplier on every metric in `chrome.rs`.

Work: two settings, one multiplication each, and a probe that asserts both change row height and
neither changes the other. S.

## 8. Empty states - M, and they are the first thing anyone sees

VS Code: the editor watermark (`workbench/contrib/codeEditor/browser/watermark` - the large glyph
and the keybinding hints) and the welcome/start page (`welcomeGettingStarted`: start, recent,
walkthroughs, and the theme picker).

Native: no watermark module; the start screen lives outside the workbench.

Page: a start screen with one button, and an empty editor with nothing in it.

Work: the watermark (glyph, "Show All Commands Ctrl+Shift+P" style hints read from the keybinding
registry, so they stay true when a key is rebound) and a start page listing recent folders and the
shipped themes. M.

## 9. Split editors - L, and it unlocks tab-drag-to-split

VS Code: `grid`/`gridview` - the workbench layout is a grid of groups; `split_view.rs` in native is
the port of the group's split behaviour (447 lines, horizontal and vertical, with the sash).

Page: one editor group. M2 could not implement dragging a tab down to split because there is no
group model to split.

Work: a group model (one buffer set per group, active group, sashes between), then the drop target.
Prerequisite for real split; L, and it interacts with item 1's sash.

## 10. Sticky scroll, hovers, notifications - M each

- Sticky scroll: native `workbench/editor_view/sticky_scroll_view.rs` 527 lines and
  `editor/sticky_scroll.rs` - the enclosing scopes pinned at the top of the viewport.
- Hovers: native `content_hover_view.rs`, `debug_hover.rs` - a bordered card with the arrow.
- Notifications: native `notifications.rs` 482 lines - toasts with severity icons and actions.
All three draw as a bordered card with a drop shadow, which we can do: `gpui_web` paints
`box-shadow` (see the shadow note).

## 11. Animation - M, and verified: it ticks

`gpui` has `with_animation`, and the native workbench uses it in `activity.rs`, `code_lens.rs`,
`content_hover_view.rs`, `context_menu.rs`, `debug_hover.rs` and more. `gpui_web` drives them:
`WebWindow::frame_waker` returns `wake_frame_loop`, which schedules a `requestAnimationFrame` whose
callback feeds `on_request_frame`. `Window::request_animation_frame` - what `with_animation` calls
on every frame that is not finished - is `on_next_frame` plus `invalidator.wake_platform`, and
`wake_platform` uses that waker. The loop is closed: the platform half is in
`crates/gpui_web/src/window.rs`, the gpui half in `crates/gpui/src/window.rs`. Measured by
`web/tools/probe-visual.mjs`: a `with_animation` fade with no input moved its patch from 177 to 43
in 1.4 s, so no verify step is owed and the quick-input fade, the panel slide and list hovers can
be promised.

The one path not measured is `Animation::with_max_fps`, which schedules through a timer rather than
the next frame. Nothing in the list above needs it.

## What was thought not to match

Surfaces: they do. `gpui_web` paints `box-shadow`. An earlier version of this note said it could
not, on the strength of a grep of `gpui_web/src` - but the renderer is not in that crate. `gpui_web`
drives `gpui_wgpu::WgpuRenderer`, which has a `shadows` pipeline (`vs_shadow`/`fs_shadow` in
`shaders.wgsl`) fed by `scene.shadows`, and `shaders_webgl.wgsl` - the WebGL2 variant, the one Pages
runs - carries a `load_shadow` decoder for the same records. `Style::box_shadow` reaches it through
`Window::paint_drop_shadows`. Measured by `web/tools/probe-visual.mjs`: a 40px-blur shadow dims the
sheet below its square 174.8, 202.0, 225.5, 245.8 against a 255.0 control - a ramp, which is what
separates a shadow from a 1px border - and bleeds to 212.4 beside the square.

So menus, the palette, hovers and toasts get VS Code's own shadow rather than a stand-in, and the
indent guides can be `paint_inset_shadows` instead of 1px lines. Neither is done yet: the menu popup
still draws its border alone, which is a change with a `probe-menu.mjs` assertion to move, not a
limitation.

## Order

1. Sashes and focus rings (item 5) - the panel needs them.
2. Bottom panel (1), then tab overflow (2) once the panel's sash exists.
3. File icons (3), status bar (4), view options (6), zoom (7) - cheap and visible, parallelisable.
4. Empty states (8) - first impression.
5. Split editors (9), then sticky scroll and hovers (10).
6. Animation (11), now that it is known to work.
