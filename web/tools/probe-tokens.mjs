// Checks that the page colours tokens, and that it knows which language it is colouring: a Rust file and a Markdown
// file open with the theme's token colours and the status bar names them.
//
//   node web/tools/probe-tokens.mjs http://127.0.0.1:8080/ /tmp/tokens
//
// The canvas is the editor, so nothing here can be read as DOM state: a token's colour, the line grid it sits on and the
// status bar's language label are all found in the picture. Every number the probe aims with is measured from the page
// first, and checked in the report, because a probe that guesses a pixel proves nothing:
//
//   - the explorer's rows: the ink bands of the side bar, so a file is opened by clicking the row it is drawn on. The
//     page sorts a folder's children by name (`index.html`'s `walk` does, and the explorer does), so after the folder
//     row the rows are the seeded names sorted, and the status bar's label then confirms which file opened.
//   - the text grid, vertically: the current line's highlight is the one band of the editor's background that is not
//     the editor's background, and it is exactly one line tall. Its height is the editor's line height -
//     `crates/app/src/workbench/editor_view/font_info.rs` `bare_font_info` rounds `GOLDEN_LINE_HEIGHT_RATIO` 1.35 times
//     `editor.fontSize` 12 to 16px - and every line below it is that far down. The click the check calls for goes into
//     the editor on that band, so the caret stays on line 0 and the grid still starts where the highlight does.
//   - the text grid, horizontally: the first glyph of a line whose first character is column 0 gives the text origin,
//     and the character advance is the port's own - `editor.fontSize` 12 at Lilex's 0.6 em advance, the 7.2px
//     `crates/app/src/editor/view.rs` uses in its own viewport. The grid is then *checked* against the ink: every
//     column of `fn main() {` that holds a character has to hold ink and both its spaces have to hold none. A wrong
//     origin or advance fails that check rather than silently sampling the wrong pixel.
//   - the status bar: the bottom `status_bar_height()` of `workbench/part_grid.rs`, 28px. Its entries are the ink groups
//     of that strip, and the language is the one before the last - the last is the notification bell, a codicon in the
//     far corner. What it says is a width: the nearest of the three names measured in the page's own font at the size
//     the strip draws at.
//
// A token's colour is the core of its glyphs, not the colour most of its pixels hold: a glyph is thinner than its
// 7.2px cell, so every pixel in a cell but the middle of a stem is a blend with the line's background, and the middle
// of a stem is where the token's colour still is. "The line's background" is the strip of the same rows right of the
// text, which on the caret's line is the highlight rather than the editor's background, so a decoration drawn for the
// click cannot pass for a token's colour either.
//
// "The editor's default foreground" is not a constant read out of a theme file either: `plain.txt` holds the same text
// as `main.rs` and no grammar tokenizes it, so the same glyphs in the same cells are the default foreground. A
// difference between them is the tokenizer's and not the font's.
import fs from "node:fs";
import { launch, openPage, seedFolder, waitForWorkbench, canvasOf, pixels, distance } from "./probe-page.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8080/";
const out = process.argv[3] ?? "/tmp";

/// One buffer, three files: the same text as `.rs` (the Rust grammar) and as `.txt` (Plain Text, the reference), plus a
/// Markdown file with a heading and a block quote, which Dark 2026 draws in two different colours.
const RUST = ["// a comment", "fn main() {", '    let greeting = "hello";', "}", ""].join("\n");
const MARKDOWN = ["# Notes", "", "> quoted", "", "A `code` span.", ""].join("\n");
const FILES = { "main.rs": RUST, "notes.md": MARKDOWN, "plain.txt": RUST };

/// Where each token sits: line, first column, one past the last. The columns are the text's own, so the pixel a probe
/// samples is derived from the grid it measured rather than aimed at by eye.
/// What each is: the comment's words, the `fn` keyword, the string's contents, the heading's text, the quote's text.
const TARGETS = {
  "main.rs": {
    comment: { line: 0, first: 3, last: 11 },
    keyword: { line: 1, first: 0, last: 2 },
    string: { line: 2, first: 20, last: 25 },
  },
  "plain.txt": {
    keyword: { line: 1, first: 0, last: 2 },
  },
  "notes.md": {
    heading: { line: 0, first: 2, last: 7 },
    quote: { line: 2, first: 2, last: 8 },
  },
};

/// `workbench/part_grid.rs` `status_bar_height()`: 28px at the default density.
const STATUS_BAR_HEIGHT = 28;
/// `font_info.rs` `bare_font_info`: 16px for `editor.fontSize` 12, and `editor/view.rs`'s 7.2px advance for it.
const LINE_HEIGHT = Math.round(1.35 * 12);
const ADVANCE = 12 * 0.6;

const failures = [];
function check(what, ok, detail) {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}${detail === undefined ? "" : `: ${detail}`}`);
  if (!ok) failures.push(what);
}

/** Every pixel of a box, as `[x, y, [r, g, b]]`. */
function* box(image, { left, top, right, bottom }) {
  for (let y = Math.max(0, top); y < Math.min(image.height, bottom); y += 1) {
    for (let x = Math.max(0, left); x < Math.min(image.width, right); x += 1) yield [x, y, image.at(x, y)];
  }
}

/** Colours of a box by how many pixels hold them. */
function histogram(image, box_) {
  const counts = new Map();
  for (const [, , pixel] of box(image, box_)) {
    const key = pixel.join(",");
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return [...counts.entries()].sort((a, b) => b[1] - a[1]).map(([key, count]) => ({ colour: key.split(",").map(Number), count }));
}

/** The most frequent colour of a box: a background, unless the box is a glyph. */
function background(image, box_) {
  return histogram(image, box_)[0].colour;
}

/** The rows of a box that hold ink, as bands: one band per line of text (or one per explorer row). */
function bands(image, { left, top, right, bottom }, behind, threshold = 24) {
  const out = [];
  let current = null;
  for (let y = top; y <= bottom; y += 1) {
    let inked = 0;
    let first = null;
    let last = null;
    for (let x = left; x <= right; x += 1) {
      if (distance(image.at(x, y), behind) > threshold) {
        inked += 1;
        if (first === null) first = x;
        last = x;
      }
    }
    if (inked > 0) current = current ? { top: current.top, bottom: y, left: Math.min(current.left, first), right: Math.max(current.right, last) } : { top: y, bottom: y, left: first, right: last };
    else if (current) { out.push(current); current = null; }
  }
  if (current) out.push(current);
  return out;
}

/** The column runs of one band, merged into the groups a reader would call entries (a word, a label, an icon). */
function runs(image, { top, bottom }, left, right, behind, { threshold = 30, gap = 4 } = {}) {
  const out = [];
  let current = null;
  for (let x = left; x <= right; x += 1) {
    let inked = false;
    for (let y = top; y <= bottom && !inked; y += 1) inked = distance(image.at(x, y), behind) > threshold;
    if (inked) current = current ? { left: current.left, right: x } : { left: x, right: x };
    else if (current) { out.push(current); current = null; }
  }
  if (current) out.push(current);
  return out.reduce((merged, run) => {
    const last = merged[merged.length - 1];
    if (last && run.left - last.right <= gap) last.right = run.right;
    else merged.push({ ...run });
    return merged;
  }, []);
}

/** The colour a cell is drawn in: the ink farthest from the line's background, which is the glyph's core, the pixel a
/// font covers completely. A glyph is thinner than its 7.2px cell, so most of its pixels are a blend with the
/// background; the core is the only one that is the token's colour, and a decoration drawn near the cell is closer to
/// the background than that. Two pixels at least, so one stray pixel cannot answer for a token. */
function ink(image, box_, behind) {
  const colours = histogram(image, box_).filter(({ colour }) => distance(colour, behind) > 40);
  const inked = colours.reduce((sum, { count }) => sum + count, 0);
  let colour = behind;
  let farthest = 0;
  for (const entry of colours) {
    if (entry.count < 2) continue;
    const spread = distance(entry.colour, behind);
    if (spread > farthest) {
      farthest = spread;
      colour = entry.colour;
    }
  }
  return { colour, ink: inked };
}

const browser = await launch();
const { page, errors } = await openPage(browser, url);
const report = { grid: {}, colours: {}, status: {} };
try {
  await seedFolder(page, FILES);
  const metrics = await waitForWorkbench(page);
  const canvas = await canvasOf(page);
  report.metrics = metrics ? { readyMs: metrics.readyMs, initMs: metrics.initMs, frameMs: metrics.frameMs } : null;
  check("the page has a canvas", canvas !== null, canvas ? `${canvas.width}x${canvas.height}` : "none");

  // The explorer's rows, from its own ink: the folder first, then its files in the order the page sorted them.
  const boot = await pixels(page, `${out}/tokens-folder.png`);
  const sidebar = background(boot, { left: 60, top: 300, right: 220, bottom: 500 });
  const rows = bands(boot, { left: 68, top: 64, right: 200, bottom: 400 }, sidebar, 12);
  const names = Object.keys(FILES).sort();
  check("the explorer draws the folder and its three files", rows.length === names.length + 1, `${rows.length} rows for a folder and ${names.length} files`);
  report.rows = rows.map((row) => ({ top: row.top, bottom: row.bottom }));

  /** Opens a file the way a person does: the explorer row it is drawn on. */
  const open = async (name) => {
    const index = names.indexOf(name);
    const row = rows[index + 1];
    if (!row) throw new Error(`no explorer row for ${name}`);
    await page.mouse.click(90, Math.round((row.top + row.bottom) / 2));
    await page.waitForTimeout(1200);
    return pixels(page, `${out}/tokens-${name.replace(".", "-")}.png`);
  };

  // The grid, on `main.rs`. The current line's highlight is the first band of the editor that is a different
  // background across its whole width, and it is one line tall.
  let first = await open("main.rs");
  // The editor's background, the band of a different background that is the caret line's highlight, and the grid it
  // gives: the highlight is exactly one line tall, so every line below it is `LINE_HEIGHT` further down.
  const measure = (image) => {
    const editorBackground = background(image, { left: 700, top: 300, right: 1000, bottom: 500 });
    const rows = [];
    for (let y = 84; y < 260; y += 1) rows.push({ y, colour: background(image, { left: 500, top: y, right: 900, bottom: y + 1 }) });
    const band = rows.filter(({ colour }) => distance(colour, editorBackground) > 8);
    const top = band.length ? band[0].y : 0;
    return { editorBackground, top0: top, height: band.length ? band[band.length - 1].y - top + 1 : 0 };
  };
  const before = measure(first);
  report.grid = { editorBackground: before.editorBackground, highlight: { top: before.top0, height: before.height }, advance: ADVANCE };
  check("the current line's highlight is one line tall and locates the first line", before.height === LINE_HEIGHT, `${before.height}px for LINE_HEIGHT ${LINE_HEIGHT}`);

  // Click into the editor, on the line the highlight marks: the probe then reads a picture of an editor that has been
  // clicked in, and the caret is still on line 0 where the grid below puts it.
  await page.mouse.click(400, before.top0 + Math.round(LINE_HEIGHT / 2));
  await page.waitForTimeout(600);
  first = await pixels(page, `${out}/tokens-main-rs-clicked.png`);
  const after = measure(first);
  report.grid.afterClick = { top: after.top0, height: after.height };
  check("the highlight stays one line tall on line 0 after a click in the editor", after.top0 === before.top0 && after.height === LINE_HEIGHT, `highlight at ${after.top0}..${after.top0 + after.height - 1}, was ${before.top0}..${before.top0 + before.height - 1}`);
  const editorBackground = after.editorBackground;
  const top0 = after.top0;

  const lineCentre = (line) => top0 + Math.round(LINE_HEIGHT / 2) + LINE_HEIGHT * line;
  // A character cell, inset by a pixel on each side: a glyph's antialiased edge bleeds into its neighbour's cell, and
  // the advance is 7.2px, so the outermost column of pixels belongs to the glyph next door more often than not.
  const cell = (line, column) => {
    const left = Math.round(originX - 1 + column * ADVANCE) + 1;
    const right = Math.round(originX - 1 + (column + 1) * ADVANCE) - 1;
    return { left, right, top: lineCentre(line) - 6, bottom: lineCentre(line) + 6 };
  };
  // The text origin: line 1 starts at column 0, and right of the side bar the only ink before it is the line number,
  // which the gutter right-aligns away from the text.
  const lineOneInk = runs(first, { top: lineCentre(1) - 7, bottom: lineCentre(1) + 7 }, 236, 900, editorBackground, { gap: 15 });
  const originX = lineOneInk.length > 1 ? lineOneInk[1].left : 0;
  report.grid.originX = originX;
  check("the first glyph of line 1 locates the text origin, right of the line numbers", lineOneInk.length === 2, `ink groups at ${lineOneInk.map((run) => `${run.left}..${run.right}`).join(", ")}`);

  // The grid is checked against the ink of `fn main() {`, which names every one of its columns: 0 `f`, 1 `n`, 2 space,
  // 3..6 `main`, 7 `(`, 8 `)`, 9 space, 10 `{`. A wrong origin or advance fails here instead of sampling elsewhere.
  const expected = ["fg", "fg", "bg", "fg", "fg", "fg", "fg", "fg", "fg", "bg", "fg"];
  const measured = expected.map((want, column) => {
    const area = cell(1, column);
    const behind = background(first, { left: 520, top: area.top, right: 900, bottom: area.bottom });
    return { column, want, count: ink(first, area, behind).ink };
  });
  const agrees = measured.every(({ want, count }) => (want === "fg" ? count > 3 : count <= 3));
  check("every column of `fn main() {` holds ink where a character is and none where a space is", agrees, measured.map(({ column, want, count }) => `${column}:${want}=${count}`).join(" "));

  // One picture per file, and the colour of each token in it.
  const shots = { "main.rs": first };
  for (const name of ["notes.md", "plain.txt"]) shots[name] = await open(name);
  for (const [name, targets] of Object.entries(TARGETS)) {
    const image = shots[name];
    for (const [token, target] of Object.entries(targets)) {
      const area = cell(target.line, target.first);
      area.right = Math.round(originX - 1 + target.last * ADVANCE) - 1;
      const behind = background(image, { left: 520, top: area.top, right: 900, bottom: area.bottom });
      const drawn = ink(image, area, behind);
      report.colours[`${name} ${token}`] = drawn.colour;
      check(`${name}'s ${token} is drawn at columns ${target.first}..${target.last} of line ${target.line}`, drawn.ink > 3, `${drawn.ink} inked pixels in x ${area.left}..${area.right}, y ${area.top}..${area.bottom}, colour ${drawn.colour.join(",")}`);
    }
  }

  // The check itself: three token kinds, three colours, none of them the editor's default foreground.
  const plain = report.colours["plain.txt keyword"];
  const rust = { keyword: report.colours["main.rs keyword"], string: report.colours["main.rs string"], comment: report.colours["main.rs comment"] };
  const markdown = { heading: report.colours["notes.md heading"], quote: report.colours["notes.md quote"] };
  report.foreground = plain;
  for (const [token, colour] of Object.entries(rust)) check(`the Rust ${token} differs from the default foreground`, distance(colour, plain) > 40, `${colour.join(",")} vs ${plain.join(",")}`);
  for (const [one, other] of [["keyword", "string"], ["keyword", "comment"], ["string", "comment"]]) {
    check(`the Rust ${one} differs from the ${other}`, distance(rust[one], rust[other]) > 40, `${rust[one].join(",")} vs ${rust[other].join(",")}`);
  }
  for (const [token, colour] of Object.entries(markdown)) check(`the Markdown ${token} differs from the default foreground`, distance(colour, plain) > 40, `${colour.join(",")} vs ${plain.join(",")}`);
  check("the Markdown heading differs from its block quote", distance(markdown.heading, markdown.quote) > 40, `${markdown.heading.join(",")} vs ${markdown.quote.join(",")}`);

  // The status bar's language: its entries are the ink groups of the strip, and the language is the one before the
  // notification bell. What it says is a width: the nearest of the three names measured in the page's own font.
  const strip = (image) => ({ top: image.height - STATUS_BAR_HEIGHT + 3, bottom: image.height - 3 });
  const stripGroups = (image) => {
    const behind = background(image, { left: 0, top: strip(image).top, right: image.width, bottom: strip(image).bottom });
    return runs(image, strip(image), 0, image.width, behind, { gap: 10 });
  };
  const groups = stripGroups(shots["main.rs"]);
  const label = groups.length >= 2 ? groups[groups.length - 2] : null;
  report.status = { groups: groups.map((group) => `${group.left}..${group.right}`), label };
  check("the status bar draws its entries, the last of them the notification bell", label !== null, groups.map((group) => `${group.left}..${group.right}`).join(", "));
  if (label) {
    const fonts = {
      "IBM Plex Sans": "native/vendor/gpui-fast/assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf",
      Lilex: "native/vendor/gpui-fast/assets/fonts/lilex/Lilex-Regular.ttf",
    };
    const measuredFonts = await page.evaluate(async (faces) => {
      const out = {};
      for (const [name, base64] of Object.entries(faces)) {
        const family = `probe-${name.replace(/\s/g, "")}`;
        const face = new FontFace(family, `url(data:font/ttf;base64,${base64})`);
        await face.load();
        document.fonts.add(face);
        const context = document.createElement("canvas").getContext("2d");
        for (const size of [11, 12, 13]) {
          context.font = `${size}px ${family}`;
          for (const text of ["Rust", "Markdown", "Plain Text"]) out[`${name} ${size}px ${text}`] = Number(context.measureText(text).width.toFixed(2));
        }
      }
      return out;
    }, Object.fromEntries(Object.entries(fonts).map(([name, path]) => [name, fs.readFileSync(path).toString("base64")])));
    report.status.fonts = measuredFonts;
    for (const [name, expectedName] of Object.entries({ "main.rs": "Rust", "notes.md": "Markdown", "plain.txt": "Plain Text" })) {
      const image = shots[name];
      const behind = background(image, { left: 0, top: strip(image).top, right: image.width, bottom: strip(image).bottom });
      const glyphs = runs(image, strip(image), label.right - 90, label.right, behind, { gap: 10 });
      const word = glyphs[glyphs.length - 1];
      const width = word ? word.right - word.left + 1 : 0;
      const nearest = Object.entries(measuredFonts)
        .map(([key, advance]) => ({ key, advance, off: Math.abs(advance - width) }))
        .sort((a, b) => a.off - b.off)[0];
      report.status[name] = { width, nearest: nearest.key, off: Number(nearest.off.toFixed(1)) };
      check(`the status bar for ${name} reads ${expectedName}`, nearest.key.endsWith(expectedName) && nearest.off < 4, `${width}px of ink, nearest ${nearest.key} at ${nearest.advance}px (off by ${nearest.off.toFixed(1)})`);
    }
  }

  check("the console has no error", errors.length === 0, errors.slice(0, 3).join(" | "));
} finally {
  await browser.close();
}
console.log(JSON.stringify(report, null, 1));
console.log(failures.length === 0 ? "probe-tokens: all checks passed" : `probe-tokens: ${failures.length} failed: ${failures.join("; ")}`);
process.exit(failures.length === 0 ? 0 : 1);
