//! VS Code's own icon font, for the pane icons and the explorer's rows.
//!
//! VS Code draws these with `codicon.ttf` (`upstream/src/vs/base/browser/ui/codicons/codicon`),
//! whose family name is `codicon`. The spike embeds Lilex and IBM Plex Sans for text and neither
//! has the codepoints below, so drawing them as characters in the text font gives .notdef boxes -
//! the tofu in the activity bar. `build.rs` copies the font out of `VSCODE_SRC`; the codepoints
//! are the ones upstream registers in `src/vs/base/common/codiconsLibrary.ts`.

use gpui::prelude::*;
use gpui::{AnyElement, div, px, rgb};

/// The font family the embedded codicon font registers under (its `name` records 1, 4 and 6).
pub(crate) const FAMILY: &str = "codicon";

/// `files: register('files', 0xeaf0)` - the activity bar's explorer icon.
pub(crate) const FILES: char = '\u{eaf0}';
/// `search: register('search', 0xea6d)` - the activity bar's search icon.
pub(crate) const SEARCH: char = '\u{ea6d}';
/// `sourceControl: register('source-control', 0xea68)` - the activity bar's source control icon.
pub(crate) const SOURCE_CONTROL: char = '\u{ea68}';
/// `debug: register('debug', 0xead8)` - the activity bar's run and debug icon.
pub(crate) const DEBUG: char = '\u{ead8}';
/// `folder: register('folder', 0xea83)` - a folder in the explorer's tree.
pub(crate) const FOLDER: char = '\u{ea83}';
/// `file: register('file', 0xea7b)` - a file in the explorer's tree.
pub(crate) const FILE: char = '\u{ea7b}';
/// `close: register('close', 0xea76)` - the tab's close button.
pub(crate) const CLOSE: char = '\u{ea76}';
/// `chevron-down: register('chevron-down', 0xeab4)` - `folding-expanded`, the gutter's folding
/// control on a line whose range is open (`foldingDecorations.ts`). The collapsed control is
/// `chevron-right`, `register('chevron-right', 0xeab6)`; nothing draws it yet, because a range is
/// drawn as a chevron and not folded.
pub(crate) const CHEVRON_DOWN: char = '\u{eab4}';
/// `check: register('check', 0xeab2)` - `menu-selection` is registered as an alias of it, and a menu
/// row's tick is drawn with it (`.menu-item-check`, `base/browser/ui/menu/menu.ts`).
pub(crate) const CHECK: char = '\u{eab2}';
/// `ellipsis: register('ellipsis', 0xea7c)` - the tab strip's overflow button, which
/// `multiEditorTabsControl.ts` puts on the bar when the tabs do not fit.
pub(crate) const ELLIPSIS: char = '\u{ea7c}';
/// `chevronRight: register('chevron-right', 0xeab6)` - the arrow of a submenu row
/// (`.submenu-indicator`).
/// `chevronRight: register('chevron-right', 0xeab6)` - the breadcrumb band's separator, which
/// `breadcrumbsControl.ts` registers as `registerIcon('breadcrumb-separator', Codicon.chevronRight)`.
pub(crate) const CHEVRON_RIGHT: char = '\u{eab6}';

/// One glyph of the icon font, `size` pixels square and in `color`.
pub(crate) fn codicon(glyph: char, size: f32, color: u32) -> AnyElement {
    div()
        .flex_shrink_0()
        .font_family(FAMILY)
        .text_size(px(size))
        .text_color(rgb(color))
        .child(glyph.to_string())
        .into_any_element()
}

/// One file's icon, drawn with the Seti font in the colour the theme gives it: what
/// `fileIconThemeData.ts` resolves for a name and a language (`file_icons.rs`), at `size`.
///
/// The colour is the theme's, not the row's, so the icon does not dim with an inactive row - which
/// is how VS Code draws them, and the only part of the row that stays coloured.
pub(crate) fn file(name: &str, language: &str, size: f32) -> AnyElement {
    let icon = crate::file_icons::icon(name, language);
    div()
        .flex_shrink_0()
        .font_family(crate::file_icons::FAMILY)
        .text_size(px(size))
        .text_color(rgb(icon.color))
        .child(icon.glyph.to_string())
        .into_any_element()
}
