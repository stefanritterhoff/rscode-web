//! The spike's palette and metrics: VS Code's dark default colours, in hex, with the few
//! widths the layout and the hit test share.

pub(crate) const LINE_HEIGHT: f32 = 20.0;
pub(crate) const CHROME_HEIGHT: f32 = 78.0;
pub(crate) const EDITOR_X: f32 = 238.0;
pub(crate) const EDITOR_Y: f32 = 56.0;
/// The line-number column's width, and where the text's character grid starts in a row.
pub(crate) const GUTTER_NUMBER_WIDTH: f32 = 52.0;
/// `editor.cursorWidth` 0: a 2px caret. `editor.cursorStyle` defaults to "line".
pub(crate) const CARET_WIDTH: f32 = 2.0;
pub(crate) const FONT_SIZE: f32 = 12.0;
pub(crate) const BG: u32 = 0x1e1e1e;
pub(crate) const BG_BAR: u32 = 0x323233;
pub(crate) const BG_SIDE: u32 = 0x252526;
pub(crate) const BG_TAB_ACTIVE: u32 = 0x1e1e1e;
pub(crate) const BG_TAB_IDLE: u32 = 0x2d2d2d;
pub(crate) const BG_ACTIVE_ROW: u32 = 0x37373d;
pub(crate) const BG_PALETTE: u32 = 0x252526;
pub(crate) const BG_SELECTED: u32 = 0x094771;
pub(crate) const BORDER: u32 = 0x454545;
pub(crate) const FG: u32 = 0xd4d4d4;
pub(crate) const FG_DIM: u32 = 0x858585;
pub(crate) const FG_GUTTER: u32 = 0x6e7681;
pub(crate) const ACCENT: u32 = 0x007acc;
/// `editorCursor.foreground`: the caret's own colour, Dark+'s #AEAFAD
/// (src/vs/editor/common/core/editorColorRegistry.ts).
pub(crate) const CARET: u32 = 0xaeafad;
/// The diff view's two tints, from the dark theme's `diffEditor.removedLineBackground` and
/// `diffEditor.insertedLineBackground` (src/vs/platform/theme/common/colors/editorColors.ts:
/// RGBA(255,0,0,.2) and RGBA(155,185,85,.2)). Upstream draws them translucent over whatever is
/// behind; the canvas paints opaque rows, so each is composited over `BG` here: a removed row
/// is 0.8*#1e1e1e + 0.2*(255,0,0) and an added one 0.8*#1e1e1e + 0.2*(155,185,85).
pub(crate) const DIFF_REMOVED: u32 = 0x4b1818;
pub(crate) const DIFF_ADDED: u32 = 0x373d29;
/// The diff view's header band: the file's two sides, above the panes.
pub(crate) const DIFF_HEADER: f32 = 22.0;
/// `editor.findMatchHighlightBackground` - Dark+'s #EA5C00 at 33% - composited onto `BG`, because
/// this spike paints opaque colours: every match of the find widget that is not the current one.
/// Orange, so it cannot be mistaken for the selection's blue.
pub(crate) const FIND_MATCH: u32 = 0x613214;
/// `editor.findMatchBackground`, the block the search landed on: Dark Modern's #9E6A03. The
/// brighter of the two oranges, which is how VS Code tells the current match from the rest.
pub(crate) const FIND_MATCH_CURRENT: u32 = 0x9e6a03;

/// The vertical scrollbar's three states, `scrollbarSlider.background`, `.hoverBackground` and
/// `.activeBackground` (platform/theme/common/colors/miscColors.ts: #797979 at 0.4, #646464 at
/// 0.7 and #BFBFBF at 0.4) composited onto `BG`, because this spike paints opaque colours: 0.4*#79
/// + 0.6*#1e, 0.7*#64 + 0.3*#1e and 0.4*#bf + 0.6*#1e. Hovering the thumb takes the hover colour
/// and dragging it the active one, which is what `.slider:hover` and `.slider.active` do
/// (base/browser/ui/scrollbar/media/scrollbars.css); the width does not change.
pub(crate) const SCROLLBAR_THUMB: u32 = 0x424242;
pub(crate) const SCROLLBAR_THUMB_HOVER: u32 = 0x4f4f4f;
pub(crate) const SCROLLBAR_THUMB_ACTIVE: u32 = 0x5e5e5e;
/// `editor.scrollbar.verticalScrollbarSize` and `verticalSliderSize`: the bar's width, and the
/// thumb's - the two defaults are the same 14px (editor/common/config/editorOptions.ts), so the
/// thumb spans the whole bar.
pub(crate) const SCROLLBAR_WIDTH: f32 = 14.0;
/// roundedCorners.css `cornerRadius.small`: every `.scrollbar > .slider` under the modern UI is
/// rounded 4px, which is how the thumb is drawn here (see `native/crates/app/src/workbench/`
/// `list_scroll.rs` `SLIDER_RADIUS`).
pub(crate) const SCROLLBAR_THUMB_RADIUS: f32 = 4.0;

/// `input.background` in Dark+, which is the search view's query box.
pub(crate) const BG_INPUT: u32 = 0x3c3c3c;
/// `search.resultsInfoForeground`: `foreground` - Dark+'s #CCCCCC, not the editor's #D4D4D4 - at 65%
/// transparency, composited over the sidebar because this spike paints opaque colours: 0.65*#cc +
/// 0.35*#25.
pub(crate) const RESULTS_INFO: u32 = 0x929292;
/// `badge.background` and `badge.foreground`, the count badge a file row carries at its right edge.
pub(crate) const BADGE_BG: u32 = 0x4d4d4d;
pub(crate) const BADGE_FG: u32 = 0xffffff;
/// The matched run of a search result: `editor.findMatchHighlightBackground` - Dark+'s #EA5C00 at
/// 33% - is what `.search-view .findInFileMatch` paints, composited over `BG_SIDE` here rather than
/// over the editor's `BG`, so 0.8*#25 + 0.2*(234,92,0). Orange for the same reason `FIND_MATCH` is:
/// it cannot be mistaken for the selection's blue.
pub(crate) const SEARCH_MATCH: u32 = 0x4c301e;

/// `focusBorder`, Dark+'s #007FD4: the ring the bar draws around the title the keyboard is on
/// (`base/browser/ui/menu/menubar.css`, `.menubar:not(.compact) > .menubar-menu-button:focus
/// .menubar-menu-title`, `outline: 1px solid var(--vscode-focusBorder)` at `outline-offset: -1px`).
pub(crate) const FOCUS_BORDER: u32 = 0x007fd4;

// The menu bar and its menus. Every value is the theme key that Dark+ resolves to, which the spike
// paints as an opaque colour instead of a translucent one.

/// `menubar.selectionForeground`, which defaults to `titleBar.activeForeground` - #CCCCCC. The bar's
/// own background is the title bar's, `titleBar.activeBackground` - #3C3C3C, the colour the spike's
/// top row already had.
pub(crate) const MENU_BAR_BG: u32 = 0x3c3c3c;
pub(crate) const MENU_BAR_FG: u32 = 0xcccccc;
/// `menubar.selectionBackground`, which defaults to `toolbar.hoverBackground` - #5a5d5e at 0x50 -
/// composited over the bar: 0.314*(0x5a,0x5d,0x5e) + 0.686*(0x3c,0x3c,0x3c).
pub(crate) const MENU_BAR_SELECTION: u32 = 0x464647;

/// `menu.background`, which defaults to `selectBackground` - #252526, the sidebar's own grey.
pub(crate) const MENU_BG: u32 = BG_SIDE;
/// `menu.foreground`, which defaults to `selectForeground`. The spike draws a menu's labels in the same
/// #D4D4D4 as the editor's text and the palette's rows, which is the colour `probe-menu.mjs` measures.
pub(crate) const MENU_FG: u32 = FG;
/// `menu.selectionBackground`, which defaults to `list.activeSelectionBackground` - #04395E in
/// VS Code 1.150 and #094771 in the Dark+ the spike paints.
pub(crate) const MENU_SELECTED: u32 = BG_SELECTED;
/// The row under the pointer, before the keyboard's selection lands on it: the list's hover grey.
pub(crate) const MENU_HOVER: u32 = BG_ACTIVE_ROW;
/// `menu.separatorBackground`, which defaults to `foreground` at 20% - 0.2*(0xcc,0xcc,0xcc) +
/// 0.8*(0x25,0x25,0x26) over the popup.
pub(crate) const MENU_SEPARATOR: u32 = 0x464647;
/// The popup's edge. Upstream lifts a menu with `.context-view`'s box-shadow, and gpui_web paints no
/// box-shadow at all, so the lift becomes a 1px line. Dark+ sets `menu.border` and `widget.border` to
/// null (both are contrast-theme only), so this is the spike's chrome border colour, which is what
/// `probe-menu.mjs` asserts.
pub(crate) const MENU_BORDER: u32 = BORDER;
/// A row's accelerator: `.keybinding { opacity: 0.7 }` composites #CCCCCC to about #9A9A9A over the
/// popup, but the dim grey the spike has always drawn is what `probe-menu.mjs` measures, and it is
/// what the palette's own rows draw too.
pub(crate) const MENU_ACCELERATOR: u32 = FG_DIM;
