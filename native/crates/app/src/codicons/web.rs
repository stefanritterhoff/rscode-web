//! The codicon glyphs, drawn from the font they are exported from.
//!
//! A page has no `node_modules` and no `std::fs::read` for gpui to load an `external_path` with, so the icons have to
//! be in the module. They used to be 663 SVG files copied out of `@vscode/codicons`'s `src/icons`, each one a 16x16
//! export of a glyph. The font those exports came from is the same set in one file - 663 code points, one glyph each,
//! no gaps - so this is that font plus a name table, and `file_icons::glyph_outline` turns a glyph into SVG path data,
//! which is exactly how the Seti file icons and every product icon theme already draw in the page.
//!
//! The documents are built once, on the first icon, and kept. `Svg::data` copies the bytes it is handed, so cutting
//! them per frame would allocate the set sixty times a second; 663 outlines are a few hundred kilobytes held for the
//! life of the page, in exchange for no lock and no per-frame work. `product_icons.rs` does the same arithmetic for a
//! theme's glyph, at the same 16px box, and is the authority this copies: centred on the advance, with the baseline
//! where `codicon.css`'s `font: 16px/1 codicon` puts it.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::codepoints::CODEPOINTS;
use crate::file_icons::glyph_outline;

/// `@vscode/codicons`'s `dist/codicon.ttf`: the glyph set its `src/icons` were exported from, committed beside the
/// Seti font this crate already draws. CC-BY 4.0, `codicon.LICENSE` beside it.
const FONT: &[u8] = include_bytes!("../../assets/codicon.ttf");

/// The box a glyph is cut to: `codicon.css` sets `font: 16px/1 codicon` and the package's SVGs are 16x16 exports of
/// these glyphs, so 16 is the box both representations were measured in.
const SIZE: f32 = 16.;

/// The SVG document of every name `codepoints.rs` holds, built on first use. A name the font has no glyph for is
/// absent, and draws nothing - as a missing file draws nothing natively.
static ICONS: LazyLock<HashMap<&'static str, Vec<u8>>> = LazyLock::new(|| {
    let Some(face) = ttf_parser::Face::parse(FONT, 0).ok() else { return HashMap::new() };
    let units_per_em = f32::from(face.units_per_em());
    let ascender = f32::from(face.ascender());
    let descender = f32::from(face.descender());
    let scale = SIZE / units_per_em;
    CODEPOINTS
        .iter()
        .filter_map(|&(name, character)| {
            let (outline, _) = glyph_outline(&face, character)?;
            let advance = face.glyph_index(character).and_then(|glyph| face.glyph_hor_advance(glyph)).map_or(units_per_em, f32::from);
            let x = (SIZE - advance * scale) / 2.;
            let baseline = (SIZE - (ascender - descender) * scale) / 2. + ascender * scale;
            Some((
                name,
                format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}" viewBox="0 0 {SIZE} {SIZE}"><path transform="translate({x} {baseline}) scale({scale} -{scale})" d="{outline}"/></svg>"#
                )
                .into_bytes(),
            ))
        })
        .collect()
});

/// The icon to draw for the codicon `name`: the glyph's outline as an SVG document, from memory.
pub(super) fn svg(name: &str) -> Option<gpui::Svg> {
    ICONS.get(name).map(|bytes| gpui::svg().data(bytes))
}
