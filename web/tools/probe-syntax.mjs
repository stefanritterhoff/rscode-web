// Drives the p0 spike in a browser and writes one screenshot per file type, plus a magnified crop
// of the caret's line and of the status bar for each. `probe.mjs` types into the active buffer and
// takes one shot of it; this one switches buffers through the explorer instead, so it can show the
// Rust, Markdown and TOML buffers the spike holds.
//
//   node web/tools/probe-syntax.mjs http://127.0.0.1:8083/ /tmp
//
// The explorer's file rows are 22px apart, the first at y=85, in the sidebar at x=88; the editor's
// first line is at y=66 and its first column at x=302, with lines 20px apart. The clicks below aim
// inside a coloured span of each file: the string of a Rust `let`, a Markdown HTML comment and the
// string of a TOML key, so a screenshot shows both the colours and where the caret landed.
import { chromium } from "playwright";
import path from "node:path";

const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const out = process.argv[3] ?? "/tmp";

const FILES = [
  { name: "rust", row: 0, click: { x: 482, y: 106 } },
  { name: "markdown", row: 2, click: { x: 384, y: 146 } },
  { name: "toml", row: 3, click: { x: 388, y: 86 } },
];

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const page = await browser.newPage({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 2 });
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

const started = Date.now();
await page.goto(url, { waitUntil: "load", timeout: 120000 });
await page.waitForSelector("canvas", { timeout: 120000 });
const canvasMs = Date.now() - started;
await page.waitForTimeout(1200);

const shots = [];
for (const file of FILES) {
  // The explorer's row switches the buffer; the click in the editor puts the caret inside a
  // coloured span.
  await page.mouse.click(88, 85 + 22 * file.row);
  await page.waitForTimeout(400);
  await page.mouse.click(file.click.x, file.click.y);
  await page.waitForTimeout(400);
  const full = path.join(out, `w3-${file.name}.png`);
  await page.screenshot({ path: full });
  const line = path.join(out, `w3-${file.name}-line.png`);
  await page.screenshot({
    path: line,
    clip: { x: 238, y: file.click.y - 12, width: 620, height: 26 },
  });
  const status = path.join(out, `w3-${file.name}-status.png`);
  await page.screenshot({
    path: status,
    clip: { x: 0, y: 738, width: 620, height: 22 },
  });
  shots.push({ file: file.name, clicked: file.click, full, line, status });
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
