//! The spike's palette and metrics: VS Code's dark default colours, in hex, with the few
//! widths the layout and the hit test share.

pub(crate) const LINE_HEIGHT: f32 = 20.0;
/// The four bands the editor's rows are not: the title bar, the tab strip, the breadcrumb band and
/// the status bar. Every measurement below is derived from them, so the metrics live in one place.
/// `web/spike/p0/src/chrome.rs` is to own all of them; when it lands, [`TITLE_HEIGHT`],
/// [`TAB_STRIP_HEIGHT`], [`BREADCRUMBS_HEIGHT`] and [`STATUS_HEIGHT`] are its rows to take over and
/// [`EDITOR_Y`], [`CHROME_HEIGHT`] and [`LINE_HEIGHT`] are the ones they derive.
pub(crate) const TITLE_HEIGHT: f32 = 26.0;
pub(crate) const TAB_STRIP_HEIGHT: f32 = 30.0;
pub(crate) const STATUS_HEIGHT: f32 = 22.0;
/// Every band that is not the editor's own rows.
pub(crate) const CHROME_HEIGHT: f32 = TITLE_HEIGHT + TAB_STRIP_HEIGHT + BREADCRUMBS_HEIGHT + STATUS_HEIGHT;
pub(crate) const EDITOR_X: f32 = 238.0;
/// Where the editor's first row starts: under the title bar, the tab strip and the breadcrumbs.
pub(crate) const EDITOR_Y: f32 = TITLE_HEIGHT + TAB_STRIP_HEIGHT + BREADCRUMBS_HEIGHT;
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

// The decorations in and around a line, besides its text. Each is named by the theme key it comes
// from and carries that key's Dark Modern value beside it, so a theme engine can replace the
// constant with a lookup and nothing else moves. Dark Modern (`extensions/theme-defaults/themes/
// dark_modern.json`) includes Dark+ (`dark_plus.json`), which includes Dark (Visual Studio)
// (`dark_vs.json`); a key none of the three sets reads as its registry default, which is where the
// value below then comes from - `src/vs/editor/common/core/editorColorRegistry.ts`.

/// `editor.lineHighlightBorder`, which is the key that draws the caret's line in Dark Modern: the
/// theme sets neither `editor.lineHighlightBackground` nor `editor.inactiveLineHighlightBackground`,
/// so both read as the registry's `null` and only the border is painted
/// (`editorColorRegistry.ts` and `currentLineHighlight.ts`'s theming participant). Dark's value is
/// #282828. The box is opaque and unfilled, so the row's own background shows through it.
pub(crate) const LINE_HIGHLIGHT_BORDER: u32 = 0x282828;
/// The box's border width, from currentLineHighlight.ts's rule `border: 2px solid`.
pub(crate) const LINE_HIGHLIGHT_BORDER_WIDTH: f32 = 2.0;

/// `editorIndentGuide.background1`, Dark's #404040, which Dark Modern inherits.
pub(crate) const INDENT_GUIDE_BACKGROUND: u32 = 0x404040;
/// `editorIndentGuide.activeBackground1`, Dark's #707070: the guide at the caret's own indentation.
pub(crate) const INDENT_GUIDE_ACTIVE_BACKGROUND: u32 = 0x707070;
/// indentGuides.ts registers the guide as `box-shadow: 1px 0 0 0 <colour> inset`, so it is one
/// pixel wide and as tall as the row it is drawn in.
pub(crate) const INDENT_GUIDE_WIDTH: f32 = 1.0;

/// `editorBracketHighlight.foreground1`: Dark Modern's #FFD700, the colour of the outermost pair.
pub(crate) const BRACKET_HIGHLIGHT_1: u32 = 0xffd700;
/// `editorBracketHighlight.foreground2`: Dark Modern's #DA70D6.
pub(crate) const BRACKET_HIGHLIGHT_2: u32 = 0xda70d6;
/// `editorBracketHighlight.foreground3`: Dark Modern's #179FFF. `foreground4..6` default to
/// #00000000, which the theming participant drops, so the pool is these three colours and a deeper
/// pair wraps back to the first.
pub(crate) const BRACKET_HIGHLIGHT_3: u32 = 0x179fff;
/// `editorBracketHighlight.unexpectedBracket.foreground`, the registry's RGBA(255,18,18,0.8)
/// composited onto `BG` because this spike paints opaque colours: 0.8*(255,18,18) +
/// 0.2*(30,30,30), which is #D21414 - the same arithmetic `DIFF_REMOVED` documents.
pub(crate) const BRACKET_HIGHLIGHT_UNEXPECTED: u32 = 0xd21414;

/// `editorBracketMatch.background`, the registry's #0064001A, composited onto `BG`: 26/255 of
/// (0,100,0) over #1e1e1e is #1B251B.
pub(crate) const BRACKET_MATCH_BACKGROUND: u32 = 0x1b251b;
/// `editorBracketMatch.border`, the registry's dark #888.
pub(crate) const BRACKET_MATCH_BORDER: u32 = 0x888888;
/// bracketMatching.css `.bracket-match { border: 1px solid }`: one pixel around the character.
pub(crate) const BRACKET_MATCH_BORDER_WIDTH: f32 = 1.0;

/// `editorGutter.foldingControlForeground`, which defaults to `icon.foreground`: Dark Modern's
/// #CCCCCC.
pub(crate) const FOLDING_CONTROL_FOREGROUND: u32 = 0xcccccc;
/// folding.css draws the chevron at `font-size: 140%` of the editor's own text.
pub(crate) const FOLDING_CONTROL_SCALE: f32 = 1.4;

/// `editorOverviewRuler.border`: Dark Modern's #010409, one pixel down the ruler's left edge
/// (`decorationsOverviewRuler.ts` strokes x 0 and y 0 of its canvas).
pub(crate) const OVERVIEW_RULER_BORDER: u32 = 0x010409;
/// The ruler's mark for the caret's line: `decorationsOverviewRuler.ts` paints it in
/// `editorCursor.foreground` at 0.7, so #AEAFAD at 0.7 over `BG` is 0.7*(174,175,173) +
/// 0.3*(30,30,30) = #838482.
pub(crate) const OVERVIEW_RULER_CURSOR: u32 = 0x838482;
/// `editorOverviewRuler.selectionHighlightForeground`, the registry's #A0A0A0CC, over `BG`:
/// 204/255 of #A0A0A0 over #1e1e1e is #868686.
pub(crate) const OVERVIEW_RULER_SELECTION: u32 = 0x868686;
/// decorationsOverviewRuler.ts `cursorHeight = 2 * pixelRatio`: the caret's mark is two pixels tall.
pub(crate) const OVERVIEW_RULER_CURSOR_HEIGHT: f32 = 2.0;
/// decorationsOverviewRuler.ts `Constants.MIN_DECORATION_HEIGHT = 6`: a decoration's mark is at
/// least six pixels tall even when its range maps to less.
pub(crate) const OVERVIEW_RULER_MIN_MARK: f32 = 6.0;
/// decorationsOverviewRuler.ts `_initLanes(1, ...)`: the border owns the ruler's first column and
/// the lanes start one pixel in.
pub(crate) const OVERVIEW_RULER_BORDER_WIDTH: f32 = 1.0;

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
/// `editorGroup.dropBackground`: what a drag carrying files from the operating system lays over
/// the editor group (`editorDropTarget.ts`'s overlay; workbench/common/theme.ts). Dark's is
/// #53595D at 50%, painted here as a filled rectangle at `opacity 0.5` so GPUI blends it over the
/// rows the way the browser blends a translucent background.
pub(crate) const DROP_OVERLAY: u32 = 0x53595d;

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

/// The minimap's slider: `minimapSlider.background`, `.hoverBackground` and `.activeBackground`
/// (platform/theme/common/colors/minimapColors.ts), each its `scrollbarSlider` colour at half its
/// alpha - `transparent(scrollbarSliderBackground, 0.5)` - which is the scrollbar's 0.4, 0.7 and 0.4
/// halved to 0.2, 0.35 and 0.2. Composited onto `BG`, because this spike paints opaque colours:
/// 0.2*#79 + 0.8*#1e, 0.35*#64 + 0.65*#1e and 0.2*#bf + 0.8*#1e.
pub(crate) const MINIMAP_SLIDER: u32 = 0x303030;
pub(crate) const MINIMAP_SLIDER_HOVER: u32 = 0x373737;
pub(crate) const MINIMAP_SLIDER_ACTIVE: u32 = 0x3e3e3e;
/// The three alphas above, which a line run *under* the slider needs: the same tint over that run
/// instead of over `BG`, so the run reads `slider + (1 - alpha) * (run - BG)` - the composite
/// upstream's translucent slider produces over the minimap's canvas.
pub(crate) const MINIMAP_SLIDER_ALPHA: f32 = 0.2;
pub(crate) const MINIMAP_SLIDER_HOVER_ALPHA: f32 = 0.35;

/// `BreadcrumbsControl.HEIGHT` (workbench/browser/parts/editor/breadcrumbsControl.ts): the band
/// `breadcrumbs-below-tabs` takes above the editor's first row.
pub(crate) const BREADCRUMBS_HEIGHT: f32 = 22.0;
/// `breadcrumb.background` is `editorBackground` (platform/theme/common/colors/editorColors.ts), so
/// the band is `BG` and needs no constant of its own.
/// `breadcrumb.foreground`: `transparent(foreground, 0.8)`, composited onto `BG` because this spike
/// paints opaque colours - 0.8*#d4 + 0.2*#1e. It is the ink of every segment's label.
pub(crate) const BREADCRUMB_FG: u32 = 0xb0b0b0;
/// The separator between two segments. Upstream has no colour of its own for it: the chevron is
/// `color: inherit` (base/browser/ui/breadcrumbs/breadcrumbsWidget.css), so it is the item's own
/// `breadcrumb.foreground`. This surface is asked for separators that read dimmer than the labels,
/// so they are drawn in `descriptionForeground` - `transparent(foreground, 0.7)`
/// (platform/theme/common/colors/baseColors.ts) - composited the same way: 0.7*#d4 + 0.3*#1e.
pub(crate) const BREADCRUMB_SEPARATOR: u32 = 0x9d9d9d;
/// `breadcrumb.focusForeground`: `lighten(foreground, 0.1)` for the dark theme. `Color.lighten` works
/// in HSL (`base/common/color.ts`), so a grey's lightness is the only channel that moves: #d4 is
/// 212/255 and 10% lighter is 0.9145, i.e. #e9. Opaque, so nothing is composited onto it. It is the
/// current file's segment - the item `BreadcrumbsWidget.domFocus` focuses, which is the last one.
pub(crate) const BREADCRUMB_FG_CURRENT: u32 = 0xe9e9e9;
/// The hovered segment's background: `list.hoverBackground` (listColors.ts, #2A2D2E in the dark
/// theme), the theme's hover ink for a row of items and the colour the explorer's rows already
/// hover in. An addition to upstream rather than a quotation of it: `breadcrumbsWidget.ts` `_style`
/// writes no background for `:hover`, only `breadcrumb.focusForeground` as its colour. The brief for
/// this surface asks for a hover background, so it takes the theme's own.
pub(crate) const BREADCRUMB_HOVER: u32 = 0x2a2d2e;
/// The separator's slot and glyph: `editortitlecontrol.css` gives the `breadcrumbs-below-tabs`
/// separator a 16px wide, 22px high box, and `codicon.css` sets the icon font at `16px/1`.
pub(crate) const BREADCRUMB_SEPARATOR_WIDTH: f32 = 16.0;
pub(crate) const BREADCRUMB_SEPARATOR_SIZE: f32 = 16.0;
