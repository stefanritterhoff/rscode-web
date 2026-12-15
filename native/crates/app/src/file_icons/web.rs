//! The wasm build's file icon theme: `vscode.theme-seti`'s own `vs-seti-icon-theme.json`, compiled in, over the font
//! this repository commits.
//!
//! A page has neither an extension host to contribute an icon theme nor a folder to read one from, so the theme the
//! settings default to arrives the way the color theme does: the definitions and associations as text at compile time,
//! from the same VS Code tree the build already requires (`VSCODE_SRC`, `native/vscode_src.rs`, whose sparse checkout
//! carries `extensions/theme-seti`). No copy of upstream's data lives in this repo, and the page fetches nothing at run
//! time.
//!
//! The font is the one exception, and the reason is the one `web/decisions.md` records: the theme names `seti.woff`, and
//! `ttf_parser` - which turns a definition's `fontCharacter` into the outline `super::Glyph` draws - reads an sfnt. The
//! committed `assets/seti.ttf` is that woff converted once by `web/tools/seti-font.mjs`, with the extension's notice
//! beside it as `seti.LICENSE`, so a build needs no font-conversion tool and no second read of the tree.
//!
//! What is *not* here is any icon that is a file: `iconPath` and `iconMaskPath` name files beside the theme, and a page
//! cannot read them, so `FileIconTheme::from_document` is given no folder and every definition keeps `None` there. The
//! Seti theme is glyphs only, so nothing the page draws is lost by it.

/// `vs-seti-icon-theme.json`: `iconDefinitions`, `file`, `fileNames`, `fileExtensions`, `languageIds` and the `light`
/// section, exactly as the extension ships them.
pub(super) fn document() -> &'static str {
    include_str!(concat!(env!("VSCODE_SRC"), "/extensions/theme-seti/icons/vs-seti-icon-theme.json"))
}

/// `icons/seti.woff` as an sfnt, converted once by `web/tools/seti-font.mjs` and committed beside this crate's other
/// assets: the glyphs every definition's `fontCharacter` resolves to.
pub(super) const FONT: &[u8] = include_bytes!("../../assets/seti.ttf");
