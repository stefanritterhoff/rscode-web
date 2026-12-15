// Generates the spike's file-icon assets from VS Code's own Seti theme: `web/feasibility/seti.ttf`
// (its font, converted from `seti.woff`) and `web/feasibility/src/file_icons.rs` (the associations,
// resolved to a glyph and a colour).
//
//   node web/tools/seti-icons.mjs [vscode-root]        (default: upstream/)
//
// Run it from the repository root with a VS Code checkout at the tag `native/rust-toolchain.toml`'s
// counterpart - `git -C upstream sparse-checkout set src/vs extensions/theme-seti` is enough, since
// only `extensions/theme-seti/icons/` is read. Both outputs are committed, for the reason
// `web/decisions.md` records for the codicon font: CI clones `src/vs` sparsely and has neither the
// extension nor a font-conversion tool, so a build script that read the tree would panic there.
//
// Two things this does not do. It does not pick the `_light` definitions: the spike draws the dark
// theme, and every `*_light` key is dropped. It does not read `workbench.iconTheme` either, so
// switching themes is a bigger change than regenerating this file.
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const root = process.argv[2] ?? "upstream";
const icons = path.join(root, "extensions/theme-seti/icons");
const theme = JSON.parse(fs.readFileSync(path.join(icons, "vs-seti-icon-theme.json"), "utf8"));
const woff = fs.readFileSync(path.join(icons, "seti.woff"));

/// A WOFF container's tables as a TrueType file: the same tables, decompressed and re-checksummed.
/// `seti.woff` is 56,592 bytes of TrueType once its eleven tables are inflated, which is what the
/// conversion below must produce exactly - the assertion at the end is that number.
function woffToTtf(bytes) {
  const flavour = bytes.readUInt32BE(4);
  const numTables = bytes.readUInt16BE(12);
  const totalSfnt = bytes.readUInt32BE(16);
  const tables = [];
  for (let index = 0; index < numTables; index += 1) {
    const at = 44 + index * 20;
    const tag = bytes.toString("latin1", at, at + 4);
    const offset = bytes.readUInt32BE(at + 4);
    const compLength = bytes.readUInt32BE(at + 8);
    const origLength = bytes.readUInt32BE(at + 12);
    const raw = bytes.subarray(offset, offset + compLength);
    const data = compLength < origLength ? zlib.inflateSync(raw) : raw;
    if (data.length !== origLength) throw new Error(`${tag}: inflated to ${data.length}, expected ${origLength}`);
    tables.push({ tag, data });
  }
  tables.sort((left, right) => (left.tag < right.tag ? -1 : left.tag > right.tag ? 1 : 0));

  const checksum = (data) => {
    const padded = Buffer.concat([data, Buffer.alloc((4 - (data.length % 4)) % 4)]);
    let sum = 0;
    for (let at = 0; at < padded.length; at += 4) sum = (sum + padded.readUInt32BE(at)) >>> 0;
    return sum >>> 0;
  };

  let entrySelector = 0;
  while (1 << (entrySelector + 1) <= tables.length) entrySelector += 1;
  const searchRange = (1 << entrySelector) * 16;
  const header = Buffer.alloc(12 + tables.length * 16);
  header.writeUInt32BE(flavour, 0);
  header.writeUInt16BE(tables.length, 4);
  header.writeUInt16BE(searchRange, 6);
  header.writeUInt16BE(entrySelector, 8);
  header.writeUInt16BE(tables.length * 16 - searchRange, 10);

  let offset = header.length;
  const body = [];
  let headAt = null;
  tables.forEach((table, index) => {
    header.write(table.tag, 12 + index * 16, 4, "latin1");
    header.writeUInt32BE(checksum(table.data), 12 + index * 16 + 4);
    header.writeUInt32BE(offset, 12 + index * 16 + 8);
    header.writeUInt32BE(table.data.length, 12 + index * 16 + 12);
    if (table.tag === "head") headAt = offset;
    const padded = Buffer.concat([table.data, Buffer.alloc((4 - (table.data.length % 4)) % 4)]);
    body.push(padded);
    offset += padded.length;
  });

  const sfnt = Buffer.concat([header, ...body]);
  if (headAt === null) throw new Error("no head table");
  sfnt.writeUInt32BE(0, headAt + 8);
  sfnt.writeUInt32BE((0xb1b0afba - checksum(sfnt)) >>> 0, headAt + 8);
  if (sfnt.length !== totalSfnt) throw new Error(`built ${sfnt.length} bytes, the WOFF records ${totalSfnt}`);
  return sfnt;
}

/// `#rrggbb` as the `0xrrggbb` the spike's theme constants use.
const colour = (hex) => Number.parseInt(hex.slice(1), 16);

const definitions = theme.iconDefinitions;
const resolve = (key) => {
  const definition = definitions[key];
  if (!definition) throw new Error(`no icon definition for ${key}`);
  // `fontCharacter` is a CSS escape: `\E001`.
  return {
    glyph: Number.parseInt(definition.fontCharacter.replace(/^\\/, ""), 16),
    colour: colour(definition.fontColor ?? "#cccccc"),
  };
};

const rows = (map, label) => {
  const seen = new Map();
  for (const [pattern, key] of Object.entries(map)) {
    if (pattern.endsWith("_light") || key.endsWith("_light")) continue;
    seen.set(pattern, resolve(key));
  }
  if (seen.size === 0) throw new Error(`${label}: nothing resolved`);
  return [...seen.entries()]
    .sort(([left], [right]) => (left < right ? -1 : left > right ? 1 : 0))
    .map(([pattern, icon]) => [pattern, icon]);
};

const names = rows(theme.fileNames ?? {}, "fileNames");
const extensions = rows(theme.fileExtensions ?? {}, "fileExtensions");
const languages = rows(theme.languageIds ?? {}, "languageIds");
const fallback = resolve(theme.file ?? "_default");

/// A Rust `char` literal, as an escape: the glyphs are private-use codepoints and belong in the
/// source as codepoints, not as characters no editor renders.
const charLiteral = (glyph) => `'\\u{${glyph.toString(16)}}'`;

const literal = ([pattern, icon]) =>
  `    ("${pattern}", ${charLiteral(icon.glyph)}, 0x${icon.colour
    .toString(16)
    .padStart(6, "0")}),`;

const rust = `//! The Seti file icons, as a table: which glyph a file name, an extension or a language gets, and
//! in which colour.
//!
//! Generated by \~web/tools/seti-icons.mjs\~ from \~extensions/theme-seti/icons/vs-seti-icon-theme.json\~
//! and its \~seti.woff\~, at the VS Code tag the port tracks - the same extension \~workbench.iconTheme\~
//! defaults to (\~vs-seti\~). Do not edit by hand: change the generator, or the checkout it reads, and
//! run it again. The \~*_light\~ definitions are dropped; this is the dark theme's set.
//!
//! The order a file is matched in is \~fileIconThemeData.ts\~'s: the whole name, then the longest
//! extension that matches, then the language, then \~_default\~. The glyphs are drawn with
//! \~seti.ttf\~, the theme's own font converted from \~seti.woff\~ by the same script, so a codepoint
//! here only means anything in that family.

/// One file's icon: the glyph in \~seti\~ and the colour the theme gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Icon {
    pub(crate) glyph: char,
    pub(crate) color: u32,
}

/// The font family \~seti.ttf\~ registers under, from its \~name\~ table (ids 1, 4 and 6 all say \~seti\~).
pub(crate) const FAMILY: &str = "seti";

/// \~fileNames\~: the icon of a file by its whole name.
static NAMES: &[(&str, char, u32)] = &[
${names.map(literal).join("\n")}
];

/// \~fileExtensions\~: the icon of a file by its extension.
static EXTENSIONS: &[(&str, char, u32)] = &[
${extensions.map(literal).join("\n")}
];

/// \~languageIds\~: the icon of a file by the language the workbench reports for it.
static LANGUAGES: &[(&str, char, u32)] = &[
${languages.map(literal).join("\n")}
];

/// \~file\~: the icon of a file nothing matched.
const DEFAULT: Icon = Icon { glyph: ${charLiteral(fallback.glyph)}, color: 0x${fallback.colour
  .toString(16)
  .padStart(6, "0")} };

fn lookup(table: &[(&str, char, u32)], key: &str) -> Option<Icon> {
    table
        .binary_search_by(|(candidate, _, _)| (*candidate).cmp(key))
        .ok()
        .map(|index| Icon { glyph: table[index].1, color: table[index].2 })
}

/// The icon of the file at \~name\~ - the last segment of it - reported as \~language\~.
pub(crate) fn icon(name: &str, language: &str) -> Icon {
    let name = name.rsplit('/').next().unwrap_or(name);
    if let Some(icon) = lookup(NAMES, name) {
        return icon;
    }
    // The longest extension wins, the way ~fileIconThemeData.ts~ walks ~getExtension~ from the
    // whole rest of the name downwards: \~a.tar.gz\~ is \~tar.gz\~ before it is \~gz\~.
    let mut rest = name;
    while let Some(dot) = rest.find('.') {
        if let Some(icon) = lookup(EXTENSIONS, &rest[dot + 1..]) {
            return icon;
        }
        rest = &rest[dot + 1..];
    }
    lookup(LANGUAGES, language).unwrap_or(DEFAULT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_name_beats_an_extension() {
        // ~changelog.md~ is a name the theme gives its own icon, and a plain ~.md~ file is not:
        // Markdown is matched by language id, because the theme has no ~md~ extension.
        let name = lookup(NAMES, "changelog.md").expect("changelog.md is a name in the theme");
        assert_eq!(icon("changelog.md", "markdown"), name);
        assert_ne!(icon("notes.md", "markdown"), name);
    }

    #[test]
    fn the_longest_extension_wins() {
        // ~spec.js~ is an extension and ~js~ is not, so only a walk that tries the whole rest of the
        // name reaches it: the loop's first candidate is ~spec.js~, not ~js~.
        let dotted = lookup(EXTENSIONS, "spec.js").expect("spec.js is an extension in the theme");
        assert_eq!(icon("main.spec.js", "javascript"), dotted);
    }

    #[test]
    fn a_known_extension_and_language_both_resolve() {
        // ~toml~ is an extension, which is the config icon; there is no ~rs~, so a Rust file is
        // matched by language and the theme carries ~languageIds.rust~ instead.
        assert_ne!(icon("Cargo.toml", "").glyph, DEFAULT.glyph);
        assert_eq!(icon("main.rs", "rust"), lookup(LANGUAGES, "rust").expect("rust is a language"));
        assert_ne!(icon("main.rs", "rust").glyph, DEFAULT.glyph);
    }

    #[test]
    fn a_path_is_matched_on_its_last_segment() {
        assert_eq!(icon("src/deep/main.rs", "rust"), icon("main.rs", "rust"));
    }

    #[test]
    fn nothing_matched_is_the_default() {
        assert_eq!(icon("mystery.zzz", "no-such-language"), DEFAULT);
    }
}
`;

fs.writeFileSync(path.join("web/feasibility/seti.ttf"), woffToTtf(woff));
fs.writeFileSync(path.join("web/feasibility/src/file_icons.rs"), rust.replaceAll("~", "`"));
console.log(
  `seti.ttf ${woffToTtf(woff).length} bytes; ${names.length} names, ${extensions.length} extensions, ${languages.length} languages`,
);
