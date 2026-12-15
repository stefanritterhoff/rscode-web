// Drives the feasibility page in a browser and writes one screenshot per file type, plus a magnified crop
// of the caret's line and of the status bar for each. `probe.mjs` types into the active buffer and
// takes one shot of it; this one switches buffers through the explorer instead.
//
//   node web/tools/probe-syntax.mjs http://127.0.0.1:8083/ /tmp
//
// The explorer's rows are the files of the open folder, 22px apart with the first at y=85, in the
// sidebar at x=88; the editor's first row is y 78..98, under the 22px breadcrumb band, so its centre
// is y=88, and its first column is x=302, with lines 20px apart and a 7px advance at 12px. A click to
// the right of the text stops at x=880: the minimap is drawn from x=894 on, and it reads a press as a
// scroll rather than a caret. The row of each file, and the column of the token to aim
// at, are read from the folder the page published, so the probe follows the folder's contents
// instead of a hard-coded listing.
import { chromium } from "playwright";
import path from "node:path";

const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const out = process.argv[3] ?? "/tmp";

// file in the folder, and the marker whose first occurrence is the character to put the caret in:
// a Rust string, a Markdown backtick span and a TOML string value.
const TARGETS = [
  { kind: "rust", file: "main.rs", marker: '"' },
  { kind: "markdown", file: "README.md", marker: "`" },
  { kind: "toml", file: "Cargo.toml", marker: '"' },
];

const COLUMN_WIDTH = 7;
const TEXT_X = 302;
const LINE0_Y = 88;
const LINE_HEIGHT_PX = 20;
const ROW0_Y = 85;
const ROW_HEIGHT_PX = 22;

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 2 });
// Reading the clipboard back is how the probe learns which row opens which file, so headless
// Chromium needs the permission the app's own copy and paste already assume.
await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: new URL(url).origin });
const page = await context.newPage();
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

const started = Date.now();
await page.goto(url, { waitUntil: "load", timeout: 120000 });
// The page shows a start screen when the browser offers a folder picker; headless Chromium has
// the function but no dialog to show, so pick browser storage. A page with no start screen is
// already booting.
await Promise.race([
  page
    .waitForSelector("#store", { state: "visible", timeout: 8000 })
    .then(() => page.click("#store"))
    .catch(() => {}),
  page.waitForSelector("canvas", { timeout: 8000 }).catch(() => {}),
]);
await page.waitForSelector("canvas", { timeout: 120000 });
const canvasMs = Date.now() - started;
await page.waitForTimeout(1200);

const entries = await page.evaluate(() =>
  (globalThis.__rscodeFs?.entries ?? []).map((entry) => ({ name: entry.name, text: entry.text })),
);

// Which row opens which file: the app is asked, by copying line 0 of each row and matching it
// against the folder's first lines. Assuming the row order here would rot the moment the
// explorer's order changes.
async function rowOf(entry) {
  const first = entry.text.split("\n")[0];
  for (let row = 0; row < entries.length; row += 1) {
    await page.mouse.click(88, ROW0_Y + ROW_HEIGHT_PX * row);
    await page.waitForTimeout(350);
    await page.mouse.click(TEXT_X - 2, LINE0_Y);
    await page.waitForTimeout(150);
    await page.keyboard.down("Shift");
    await page.mouse.click(880, LINE0_Y);
    await page.keyboard.up("Shift");
    await page.keyboard.press("Control+c");
    await page.waitForTimeout(200);
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    const got = (copied ?? "").trim();
    const want = first.trim();
    if (got === want || (want.length > 0 && got.startsWith(want.slice(0, 12)))) return row;
  }
  return -1;
}

function aim(text, marker, row) {
  if (row < 0) return null;
  const lines = text.split("\n");
  for (let line = 0; line < Math.min(lines.length, 30); line += 1) {
    const column = lines[line].indexOf(marker);
    if (column < 0) continue;
    return {
      row,
      line,
      column,
      click: { x: Math.min(TEXT_X + COLUMN_WIDTH * column, 880), y: LINE0_Y + LINE_HEIGHT_PX * line },
      text: lines[line],
    };
  }
  return null;
}

const shots = [];
for (const target of TARGETS) {
  const entry = entries.find((candidate) => candidate.name === target.file);
  const row = entry ? await rowOf(entry) : -1;
  const hit = entry ? aim(entry.text, target.marker, row) : null;
  if (!hit) {
    shots.push({ file: target.file, kind: target.kind, found: false });
    continue;
  }
  // The explorer's row switches the buffer; the click in the editor puts the caret inside the
  // coloured span the marker starts.
  await page.mouse.click(88, ROW0_Y + ROW_HEIGHT_PX * hit.row);
  await page.waitForTimeout(400);
  await page.mouse.click(hit.click.x, hit.click.y);
  await page.waitForTimeout(400);
  const full = path.join(out, `w3-${target.kind}.png`);
  await page.screenshot({ path: full });
  const line = path.join(out, `w3-${target.kind}-line.png`);
  await page.screenshot({ path: line, clip: { x: 238, y: hit.click.y - 12, width: 620, height: 26 } });
  const status = path.join(out, `w3-${target.kind}-status.png`);
  await page.screenshot({ path: status, clip: { x: 0, y: 738, width: 620, height: 22 } });
  shots.push({ file: target.file, kind: target.kind, found: true, row: hit.row, at: hit, full, line, status });
}

const state = await page.evaluate(() => {
  const canvas = document.querySelector("canvas");
  return {
    size: canvas ? `${canvas.width}x${canvas.height}` : null,
    crossOriginIsolated: self.crossOriginIsolated,
  };
});
console.log(JSON.stringify({ canvasMs, state, shots, errors }, null, 2));
await browser.close();
process.exit(errors.length === 0 ? 0 : 1);
