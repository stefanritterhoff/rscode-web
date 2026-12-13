// Checks the caret is VS Code's default 2px line and that it blinks.
//
// `editor.cursorStyle` defaults to "line" (src/vs/editor/common/config/editorOptions.ts),
// `editor.cursorWidth` to 0 - which viewCursors.css draws 2px wide, one pixel left of the
// character's cell, as tall as the line, in `editorCursor.foreground` (Dark+'s #AEAFAD) - and
// `editor.cursorBlinking` to "blink": viewCursors.ts toggles it every 500ms. So the probe puts
// the caret inside a string, takes the row's crop every 250ms, and reads the pixels:
//
//   node web/tools/probe-caret.mjs http://127.0.0.1:8083/
//
// It fails if the bar is always shown (no blink), always hidden, wider than a line (a block
// caret), not the line's height, or if the glyph under it loses its syntax colour.
//
// The layout, in CSS pixels at deviceScaleFactor 1: the editor's third line is y 118..138 (its
// first line starts at 78, under the 22px breadcrumb band, and the rows are 20px), and a click at x
// puts the caret at the column
// the app's own hit test names, so the bar's own x is read from the screenshot instead of
// being assumed.
import fs from "node:fs";
import { readPng } from "./png.mjs";

const CARET = [0xae, 0xaf, 0xad];
const STRING = [0xce, 0x91, 0x78];
const LINE_TOP = 118;
const LINE_HEIGHT = 20;
const ROW_CLIP = { x: 300, y: LINE_TOP, width: 200, height: LINE_HEIGHT };
const SHOTS = 8;
// Rows of the 20 a column must be caret-coloured in to count as part of the bar.
const CARET_ROWS = 18;
const GAP_MS = 250;

const near = (pixel, colour, tolerance) =>
  Math.abs(pixel[0] - colour[0]) + Math.abs(pixel[1] - colour[1]) + Math.abs(pixel[2] - colour[2]) <= tolerance;

/**
 * The caret's columns in one shot. A glyph is antialiased through every grey between the text
 * colour and the background, so the caret's colour alone identifies nothing: what makes the bar
 * the bar is that it is the same colour for the line's whole height. A column of the bar is
 * caret-coloured in at least 18 of the 20 rows; a glyph's stem is a dozen rows at most.
 */
function caretColumns(image) {
  const columns = [];
  for (let x = 0; x < image.width; x += 1) {
    let rows = 0;
    for (let y = 0; y < image.height; y += 1) {
      if (near(image.at(x, y), CARET, 12)) rows += 1;
    }
    if (rows >= CARET_ROWS) columns.push({ x: x + ROW_CLIP.x, rows });
  }
  return columns;
}

/** The syntax-coloured pixels of the character cell right of the bar. */
function glyphPixels(image, from) {
  let count = 0;
  for (let x = Math.max(0, from - ROW_CLIP.x); x < image.width; x += 1) {
    for (let y = 0; y < image.height; y += 1) {
      if (near(image.at(x, y), STRING, 40)) count += 1;
    }
  }
  return count;
}

async function shots(url, out) {
  const { chromium } = await import("playwright");
  const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
  const page = await browser.newPage({ viewport: { width: 1000, height: 760 } });
  const errors = [];
  page.on("console", (message) => {
    if (message.type() === "error") errors.push(message.text().slice(0, 300));
  });
  page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));
  await page.goto(url, { waitUntil: "load", timeout: 120000 });
  // A headless Chromium offers the folder picker but has no dialog, so pick browser storage when
  // the start screen appears; a page that carries none is already booting.
  await Promise.race([
    page
      .waitForSelector("#store", { state: "visible", timeout: 8000 })
      .then(() => page.click("#store"))
      .catch(() => {}),
    page.waitForSelector("canvas", { timeout: 8000 }).catch(() => {}),
  ]);
  await page.waitForSelector("canvas", { timeout: 120000 });
  await page.waitForTimeout(1200);
  // The string on line 3 - `let greeting = "rscode on gpui_web";` - starts at column 19, so a
  // click here names column 20, the first character inside it.
  await page.mouse.click(446, LINE_TOP + LINE_HEIGHT / 2);
  await page.waitForTimeout(350);
  const files = [];
  for (let shot = 0; shot < SHOTS; shot += 1) {
    const path = `${out}-${shot}.png`;
    await page.screenshot({ path, clip: ROW_CLIP });
    files.push(path);
    await page.waitForTimeout(GAP_MS);
  }
  await browser.close();
  return { files, errors };
}

const out = process.argv[3] ?? "/tmp/caret";
const { files, errors } = await shots(process.argv[2] ?? "http://127.0.0.1:8080/", out);
const frames = files.map((file) => {
  const image = readPng(fs.readFileSync(file));
  const columns = caretColumns(image);
  return { file, columns };
});

const shown = frames.filter((frame) => frame.columns.length > 0);
const hidden = frames.filter((frame) => frame.columns.length === 0);
const failures = [];
if (shown.length === 0) failures.push("the caret bar is drawn in no frame at all");
if (hidden.length === 0) failures.push(`the caret bar is drawn in all ${SHOTS} frames: it does not blink`);

// The bar as the frame with the most caret pixels draws it: its columns and its height.
const widest = shown.reduce(
  (best, frame) => (frame.columns.length > (best?.columns.length ?? 0) ? frame : best),
  null,
);
let bar = null;
if (widest) {
  const x0 = widest.columns[0].x;
  const x1 = widest.columns[widest.columns.length - 1].x;
  const image = readPng(fs.readFileSync(widest.file));
  // Coverage, not column count: a 2px box at a fractional x is antialiased over three columns,
  // so sum how much of each column is caret-coloured.
  const coverage = widest.columns.reduce((sum, column) => sum + column.rows / LINE_HEIGHT, 0);
  // The character the caret sits before: the bar's own columns plus one are the cell's edge, so
  // the glyph is counted from two pixels past the bar onwards, in every frame alike.
  const glyphFrom = x1 + 3;
  bar = {
    x: x0,
    columns: widest.columns.length,
    coveragePixels: Math.round(coverage * 100) / 100,
    tallestRows: Math.max(...widest.columns.map((column) => column.rows)),
    glyphFrom,
    glyphColourPixels: glyphPixels(image, glyphFrom),
  };
  if (Math.abs(bar.coveragePixels - 2) > 0.5) {
    failures.push(`the bar covers ${bar.coveragePixels}px of the line: VS Code's default is a 2px line, a block is ~7`);
  }
  if (bar.tallestRows < LINE_HEIGHT - 1) failures.push(`the bar is ${bar.tallestRows}px tall: the line is ${LINE_HEIGHT}px`);
  if (bar.glyphColourPixels === 0) failures.push("the character right of the bar has no syntax colour: the caret painted over it");
}

// The same glyph, in a frame with the bar hidden: the count must not change, which is what "the
// caret does not paint over the character" means for a string character.
let glyphWhenHidden = null;
if (hidden.length > 0 && bar) {
  const image = readPng(fs.readFileSync(hidden[0].file));
  glyphWhenHidden = glyphPixels(image, bar.glyphFrom);
  if (glyphWhenHidden !== bar.glyphColourPixels) {
    failures.push(`the string colour covers ${bar.glyphColourPixels} pixels with the caret shown and ${glyphWhenHidden} with it hidden`);
  }
}

const report = {
  frames: frames.map((frame) => ({ file: frame.file, caretColumns: frame.columns.length })),
  shownFrames: shown.length,
  hiddenFrames: hidden.length,
  bar,
  glyphColourPixelsWithCaretHidden: glyphWhenHidden,
  failures,
  errors,
};
console.log(JSON.stringify(report, null, 2));
process.exit(failures.length === 0 && errors.length === 0 ? 0 : 1);
