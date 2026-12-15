// Checks that the workbench's icons are glyphs of VS Code's codicon font and not .notdef boxes.
//
// The spike used to draw the activity bar's four icons as literal characters ("▤" "⌕" "⑂" "▷")
// in Lilex, which has no glyph for any of them, so all four rendered as the same empty rectangle -
// the tofu in the sidebar. They are codicons now (web/feasibility/src/icons.rs), so what is left to
// check is pixels: every cell has ink, the four are distinct, none is a hollow rectangle, and the
// explorer's rows carry a file icon that the folder row does not share.
//
//   node web/tools/probe-icons.mjs http://127.0.0.1:8083/ /tmp/sidebar.png
//   node web/tools/probe-icons.mjs --image /tmp/before.png     (the same checks on a saved shot)
//
// The layout it reads, in CSS pixels at deviceScaleFactor 1: the title bar is 26px; the activity
// bar's cells are 48 wide and 44 tall from y=26, so x 8..40 is a cell without the active tab's 2px
// left border; the explorer's rows are 22px from y=52, with 12px of padding and a 14px icon.
import fs from "node:fs";
import { readPng } from "./png.mjs";

const CELL_TOP = 26;
const CELL_HEIGHT = 44;
const CELL_ICON_X = [8, 40];
const ROW0_Y = 52;
const ROW_HEIGHT = 22;
const ROW_ICON_X = [48, 80];

/** The ink inside a box, as one "1"/"0" per pixel, against the box's own modal colour. */
function inkPattern(image, [x0, x1], [y0, y1]) {
  const counts = new Map();
  for (let y = y0; y < y1; y += 1) {
    for (let x = x0; x < x1; x += 1) {
      const key = image.at(x, y).join(",");
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
  }
  const background = [...counts.entries()].sort((a, b) => b[1] - a[1])[0][0].split(",").map(Number);
  const pixels = [];
  for (let y = y0; y < y1; y += 1) {
    for (let x = x0; x < x1; x += 1) {
      const pixel = image.at(x, y);
      // Antialiasing fades a glyph's edges towards the background, so ink is anything a visible
      // step away from it.
      const distance =
        Math.abs(pixel[0] - background[0]) + Math.abs(pixel[1] - background[1]) + Math.abs(pixel[2] - background[2]);
      pixels.push(distance > 24 ? 1 : 0);
    }
  }
  return { pattern: pixels.join(""), width: x1 - x0, height: y1 - y0, pixels };
}

/**
 * A .notdef box: every inked pixel sits on the edge of the ink's bounding box, and the box is four
 * lines with nothing inside. A real icon has ink in its interior - a magnifier's lens, a folder's
 * tab, a bug's body.
 */
function isHollowBox({ pixels, width, height }) {
  const inked = [];
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      if (pixels[y * width + x]) inked.push([x, y]);
    }
  }
  if (inked.length === 0) return false;
  const xs = inked.map(([x]) => x);
  const ys = inked.map(([, y]) => y);
  const [left, right] = [Math.min(...xs), Math.max(...xs)];
  const [top, bottom] = [Math.min(...ys), Math.max(...ys)];
  return inked.every(([x, y]) => x <= left + 1 || x >= right - 1 || y <= top + 1 || y >= bottom - 1);
}

function analyse(image) {
  const paneIcons = [];
  for (let cell = 0; cell < 4; cell += 1) {
    const y0 = CELL_TOP + CELL_HEIGHT * cell;
    const ink = inkPattern(image, CELL_ICON_X, [y0, y0 + CELL_HEIGHT]);
    paneIcons.push({
      cell,
      ink: ink.pixels.reduce((sum, pixel) => sum + pixel, 0),
      hollow: isHollowBox(ink),
      pattern: ink.pattern,
    });
  }
  // Row 0 is the open folder, rows 1..4 its files.
  const rows = [];
  for (let row = 0; row < 5; row += 1) {
    const y0 = ROW0_Y + ROW_HEIGHT * row;
    const ink = inkPattern(image, ROW_ICON_X, [y0, y0 + ROW_HEIGHT]);
    rows.push({
      row,
      what: row === 0 ? "folder" : "file",
      ink: ink.pixels.reduce((sum, pixel) => sum + pixel, 0),
      hollow: isHollowBox(ink),
      pattern: ink.pattern,
    });
  }
  return { paneIcons, rows };
}

function verdict({ paneIcons, rows }) {
  const failures = [];
  for (const icon of paneIcons) {
    if (icon.ink < 20) failures.push(`activity bar cell ${icon.cell}: no ink (${icon.ink} pixels)`);
    if (icon.hollow) failures.push(`activity bar cell ${icon.cell}: a hollow .notdef box`);
  }
  const distinct = new Set(paneIcons.map((icon) => icon.pattern)).size;
  if (distinct !== paneIcons.length) {
    failures.push(`activity bar: ${distinct} distinct glyphs in ${paneIcons.length} cells (the tofu drew one shape four times)`);
  }
  const files = rows.filter((row) => row.what === "file");
  const folder = rows.find((row) => row.what === "folder");
  for (const row of rows) {
    if (row.ink < 12) failures.push(`explorer row ${row.row} (${row.what}): no icon (${row.ink} pixels)`);
    if (row.hollow) failures.push(`explorer row ${row.row} (${row.what}): a hollow .notdef box`);
  }
  // The rows are `main.rs`, `buffer.rs`, `README.md` and `Cargo.toml`: two Rust files that must
  // share the Rust icon, and two other files that must not, since the theme gives Markdown and
  // TOML their own (`file_icons.rs`). One glyph for all four would be the generic file icon this
  // replaced; four glyphs would mean the two `.rs` files do not agree.
  const filePatterns = files.map((row) => row.pattern);
  const distinctFiles = new Set(filePatterns).size;
  const folderIconDiffers = folder.pattern !== files[0].pattern;
  if (distinctFiles !== 3) {
    failures.push(`explorer: ${distinctFiles} distinct file icons in ${files.length} rows, expected 3 (two .rs, one .md, one .toml)`);
  }
  // The two Rust rows cannot be compared to each other this way: the active row is the first one,
  // and its background (#37373d, not #252526) changes which antialiased edge pixels clear the ink
  // threshold, so one glyph reads as two patterns. Three distinct icons across four rows is the
  // signal that survives - one generic icon would give 1, tofu would give 1 - and `file_icons.rs`
  // owns the question of which glyph each name resolves to, in its own tests.
  if (!folderIconDiffers) failures.push("explorer: the folder row draws a file icon");
  return {
    paneIcons: paneIcons.map(({ cell, ink, hollow }) => ({ cell, ink, hollow })),
    distinctGlyphs: distinct,
    explorerRows: rows.map(({ row, what, ink, hollow }) => ({ row, what, ink, hollow })),
    distinctFileIcons: distinctFiles,
    folderIconDiffers,
    failures,
  };
}

async function shootSidebar(url, out) {
  const { chromium } = await import("playwright");
  const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
  const page = await browser.newPage({ viewport: { width: 1000, height: 760 } });
  const errors = [];
  page.on("console", (message) => {
    if (message.type() === "error") errors.push(message.text().slice(0, 300));
  });
  page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));
  await page.goto(url, { waitUntil: "load", timeout: 120000 });
  // A headless Chromium offers the folder picker but has no dialog to show, so pick browser
  // storage when the start screen appears; a page that carries none is already booting.
  await Promise.race([
    page
      .waitForSelector("#store", { state: "visible", timeout: 8000 })
      .then(() => page.click("#store"))
      .catch(() => {}),
    page.waitForSelector("canvas", { timeout: 8000 }).catch(() => {}),
  ]);
  await page.waitForSelector("canvas", { timeout: 120000 });
  await page.waitForTimeout(1200);
  await page.screenshot({ path: out, clip: { x: 0, y: 0, width: 238, height: 260 } });
  await browser.close();
  return errors;
}

const saved = process.argv[2] === "--image";
const imagePath = saved ? process.argv[3] : (process.argv[3] ?? "/tmp/sidebar.png");
const errors = saved
  ? []
  : await shootSidebar(process.argv[2] ?? "http://127.0.0.1:8080/", imagePath);
const report = { image: imagePath, ...verdict(analyse(readPng(fs.readFileSync(imagePath)))), errors };
console.log(JSON.stringify(report, null, 2));
process.exit(report.failures.length === 0 && errors.length === 0 ? 0 : 1);
