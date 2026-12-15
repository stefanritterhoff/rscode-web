// Writes the app crate's Seti font: `native/crates/app/assets/seti.ttf`, VS Code's
// `extensions/theme-seti/icons/seti.woff` as the sfnt it holds, and the extension's notice beside it as
// `seti.LICENSE`.
//
//   node web/tools/seti-font.mjs [vscode-root]        (default: upstream/)
//
// Run it from the repository root with a VS Code checkout at the tag the port tracks -
// `git -C upstream sparse-checkout add extensions/theme-seti` is enough, since only `icons/seti.woff` and the
// notice are read. Both outputs are committed, for the reason `web/decisions.md` records for the two fonts:
// the page's build compiles them in (`crates/app/src/file_icons/web.rs`) and CI clones `src/vs` sparsely with
// neither the extension nor a font-conversion tool, so a build that read the `woff` would fail there. A WOFF is
// eleven tables zlib-compressed inside a container, and `ttf_parser` - which turns each definition's
// `fontCharacter` into the outline `file_icons.rs` draws - reads an sfnt, so the conversion happens here once.
//
// The conversion is the one the spike's generator made (it is on the `feasibility` branch now), and the number it
// must produce is the
// WOFF's own `totalSfntSize`: the assertion below is that the rebuilt file is exactly that many bytes.
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const root = process.argv[2] ?? "upstream";
const extension = path.join(root, "extensions/theme-seti");
const icons = path.join(extension, "icons");
const target = "native/crates/app/assets";
const woff = fs.readFileSync(path.join(icons, "seti.woff"));

/// A WOFF container's tables as a TrueType file: the same tables, decompressed and re-checksummed.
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

const ttf = woffToTtf(woff);
fs.mkdirSync(target, { recursive: true });
fs.writeFileSync(path.join(target, "seti.ttf"), ttf);
fs.copyFileSync(path.join(extension, "ThirdPartyNotices.txt"), path.join(target, "seti.LICENSE"));
console.log(`${target}/seti.ttf: ${ttf.length} bytes from ${woff.length} bytes of woff`);
