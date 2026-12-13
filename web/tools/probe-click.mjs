// Checks that a click puts the caret where the pointer is.
//
// The editor's hit test divides by the same character advance the caret multiplies by, so a
// click and the bar it produces must agree to within half a cell. They did not: the hit test
// subtracted a gutter width of 64 while the line-number column is 52 (gpui lays out with
// `border-box`, so `.w(px(52.)).pr_3()` is 52px in total and the text starts at EDITOR_X + 52),
// which named a column 12px - about 1.7 cells - left of the pointer. web/status.md claims "a
// click puts it where the pointer is", so this is the check that claim needs.
//
//   node web/tools/probe-click.mjs http://127.0.0.1:8083/
//
// It clicks four places on known lines and one place left of the text, and finds the caret the
// way web/tools/probe-caret.mjs does - a column is the caret's when it is caret-coloured for
// nearly the line's whole height, which glyph antialiasing never is. The bar sits one pixel left
// of the character's cell, hence the +1 in the tolerance.
//
// The layout, in CSS pixels at deviceScaleFactor 1: the editor's text begins at x = 290 (EDITOR_X
// 238 plus the 52px line-number column), the character advance is 7.2px at 12px in Lilex, the
// first line is y 78..98, under the 22px breadcrumb band, and rows are 20px apart. The buffers are the spike's defaults, whose
// first line is "fn main() {" - 11 characters - and whose third is
// `    let greeting = "rscode on gpui_web";`.
import fs from "node:fs";
import { readPng } from "./png.mjs";

const CELL0_X = 290;
const ADVANCE = 7.2;
const CARET = [0xae, 0xaf, 0xad];
const LINE_HEIGHT = 20;
// Rows of the 20 a column must be caret-coloured in to count as part of the bar.
const CARET_ROWS = 18;
// Wide enough to see a bar that is several cells off, so the failure reports an offset instead
// of "no caret".
const CROP_WIDTH = 140;

const cellLeft = (column) => CELL0_X + column * ADVANCE;
const lineTop = (line) => 78 + LINE_HEIGHT * (line - 1);

// The cases, in the order the brief named them. `expect` is the bar's x when the click names a
// column other than the one under the pointer (the clamps); the others are checked against the
// click itself.
const CASES = [
  { name: "mid-word", line: 3, clickX: Math.round(cellLeft(9) + 1), check: "click" },
  { name: "one pixel right of a glyph edge", line: 3, clickX: Math.round(cellLeft(5) + 1), check: "click" },
  { name: "one pixel before a cell boundary", line: 3, clickX: Math.round(cellLeft(12)) - 1, check: "click" },
  // "fn main() {" is 11 characters: a click far past it clamps to the line's end.
  { name: "past the end of a short line", line: 1, clickX: Math.round(cellLeft(20)), check: "end", expected: cellLeft(11) - 1 },
  // Left of the text, inside the gutter: column 0, not a panic.
  { name: "left of the text", line: 3, clickX: 250, check: "start", expected: cellLeft(0) - 1 },
];

const near = (pixel, colour, tolerance) =>
  Math.abs(pixel[0] - colour[0]) + Math.abs(pixel[1] - colour[1]) + Math.abs(pixel[2] - colour[2]) <= tolerance;

/** The bar's leftmost column in one crop, or null when no column is caret-coloured for the line. */
function barX(image, clipX) {
  const columns = [];
  for (let x = 0; x < image.width; x += 1) {
    let rows = 0;
    for (let y = 0; y < image.height; y += 1) {
      if (near(image.at(x, y), CARET, 12)) rows += 1;
    }
    if (rows >= CARET_ROWS) columns.push(x + clipX);
  }
  return columns.length > 0 ? columns[0] : null;
}

const out = process.argv[3] ?? "/tmp/click";
const { chromium } = await import("playwright");
const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const page = await browser.newPage({ viewport: { width: 1000, height: 760 } });
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));
await page.goto(process.argv[2] ?? "http://127.0.0.1:8080/", { waitUntil: "load", timeout: 120000 });
// A headless Chromium offers the folder picker but has no dialog, so pick browser storage when
// the start screen appears; a page that carries none is already booting.
await Promise.race([
  page.waitForSelector("#store", { state: "visible", timeout: 8000 }).then(() => page.click("#store")).catch(() => {}),
  page.waitForSelector("canvas", { timeout: 8000 }).catch(() => {}),
]);
await page.waitForSelector("canvas", { timeout: 120000 });
await page.waitForTimeout(1200);

const tolerance = ADVANCE / 2 + 1;
const results = [];
for (const [index, test] of CASES.entries()) {
  const y = lineTop(test.line) + LINE_HEIGHT / 2;
  await page.mouse.click(test.clickX, y);
  // A click restarts the blink shown, so a frame this soon after holds the bar.
  await page.waitForTimeout(200);
  const expected = test.check === "click" ? test.clickX : test.expected;
  const clip = { x: Math.round(expected - CROP_WIDTH / 2), y: lineTop(test.line), width: CROP_WIDTH, height: LINE_HEIGHT };
  const path = `${out}-${index}.png`;
  await page.screenshot({ path, clip });
  const bar = barX(readPng(fs.readFileSync(path)), clip.x);
  const offset = bar === null ? null : bar - expected;
  const ok = bar !== null && Math.abs(offset) <= tolerance;
  results.push({ name: test.name, line: test.line, clickX: test.clickX, expected, bar, offset, ok, file: path });
}

const failures = [];
for (const result of results) {
  if (result.bar === null) {
    failures.push(`${result.name}: no caret bar in the crop at x ${result.expected}`);
  } else if (!result.ok) {
    failures.push(
      `${result.name}: the caret is at x ${result.bar} but the click named x ${result.expected} (${result.offset > 0 ? "+" : ""}${result.offset}px, tolerance ${tolerance.toFixed(1)})`,
    );
  }
}

const report = { tolerance, advance: ADVANCE, cell0X: CELL0_X, results, failures, errors };
console.log(JSON.stringify(report, null, 2));
await browser.close();
process.exit(failures.length === 0 && errors.length === 0 ? 0 : 1);
