// Right-clicks the three surfaces that have a context menu in VS Code - a tab, an explorer row
// and the editor body - and checks the popup: its rows, the keyboard that drives it, that
// Escape and a click elsewhere close it, and that the commands it runs are the shortcuts'
// own code path.
//
//   node web/tools/probe-menu.mjs http://127.0.0.1:8083/ /tmp/menu.png
//
// A canvas has no DOM to read, so the spike mirrors the open menu into `globalThis.__rscodeMenu`
// (web/feasibility/src/menu.rs, `publish`): the surface, the buffer, the rows in drawing order and
// the label Enter would run. The rows are asserted as text from there; that the popup is also
// *drawn* is asserted on pixels, and the effect of a row - the tab strip losing three tabs, the
// clipboard holding the buffer - is asserted the way the other probes assert theirs.
//
// The layout, in CSS pixels at deviceScaleFactor 1: the tab strip is the 30px band under the
// 26px title bar, its tabs start at x=238 where the 48px activity bar and the 190px sidebar end,
// and the first explorer row is at y=85, 22px apart, in the sidebar.
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const out = process.argv[3] ?? "/tmp/menu.png";

const TAB0 = { x: 250, y: 40 };
const FILE0 = { x: 120, y: 85 };
const EDITOR = { x: 500, y: 300 };
const TAB_BAND = { left: 238, right: 1000, top: 32, bottom: 50 };

const failures = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${detail}`}`);
    failures.push(what);
  }
}

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 1 });
// Select All + Copy through the menu is how the probe reads the buffer back, so the page needs
// the clipboard permission the spike's own copy and paste already assume.
await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: new URL(url).origin });
const page = await context.newPage();
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

const started = Date.now();
await page.goto(url, { waitUntil: "load", timeout: 120000 });
// The start screen appears when the browser has a folder picker; a headless Chromium has the
// function but no dialog, so pick browser storage. A page without one is already booting.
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

const menu = () => page.evaluate(() => globalThis.__rscodeMenu ?? null);
const labels = (state) => (state ? state.rows.map((row) => (row.separator ? "-" : row.label)) : []);
const selected = (state) => (state ? state.selected : null);
const clipboard = () => page.evaluate(() => navigator.clipboard.readText());
/** The whole buffer, through the shortcuts: Ctrl/Cmd with A and C. */
const copyAll = async () => {
  await page.keyboard.press("Control+a");
  await page.waitForTimeout(150);
  await page.keyboard.press("Control+c");
  await page.waitForTimeout(300);
  return clipboard();
};

/** The pixel at a point of a fresh screenshot. */
async function pixel(x, y) {
  const shot = await page.screenshot();
  const image = readPng(shot);
  return image.at(x, y);
}

/** Whether two colours are within `tolerance` on every channel. */
function near(a, b, tolerance) {
  return Math.abs(a[0] - b[0]) < tolerance && Math.abs(a[1] - b[1]) < tolerance && Math.abs(a[2] - b[2]) < tolerance;
}

/** How far below the popup's top a labelled row starts: 4px of padding, 22px a row, 9px a
 * separator, which is the same arithmetic `menu.rs` lays the popup out with. */
function rowOffset(rows, label) {
  let top = 4;
  for (const row of rows) {
    if (!row.separator && row.label === label) return top;
    top += row.separator ? 9 : 22;
  }
  return null;
}

/**
 * The popup's edges and the ink of one of its rows, from a fresh screenshot: `dim` is the
 * accelerator's grey, `label` the enabled label's. `top` is the row's offset inside the popup.
 */
async function popupRow(at, top) {
  const image = readPng(await page.screenshot());
  const border = [0x45, 0x45, 0x45];
  let left = null;
  let right = null;
  for (let x = at.x - 4; x < at.x + 400; x += 1) {
    if (near(image.at(x, at.y + 2), border, 6)) {
      left ??= x;
      right = x;
    }
  }
  const dim = [];
  const label = [];
  for (let y = at.y + top; y < at.y + top + 22; y += 1) {
    for (let x = left + 1; x < right; x += 1) {
      const pixel = image.at(x, y);
      if (near(pixel, [0x85, 0x85, 0x85], 12)) dim.push(x);
      if (near(pixel, [0xd4, 0xd4, 0xd4], 12)) label.push(x);
    }
  }
  return { left, right, middle: (left + right) / 2, dim, label };
}

/** Where the tab strip's non-background band ends: the right edge of its last tab. */
async function tabBandEnd() {
  const image = readPng(await page.screenshot());
  const background = [0x25, 0x25, 0x26];
  let end = 0;
  for (let y = TAB_BAND.top; y < TAB_BAND.bottom; y += 1) {
    for (let x = TAB_BAND.left; x < TAB_BAND.right; x += 1) {
      const pixel = image.at(x, y);
      const distance =
        Math.abs(pixel[0] - background[0]) + Math.abs(pixel[1] - background[1]) + Math.abs(pixel[2] - background[2]);
      // Text ink and the idle tabs' own grey count as tab; the strip's background does not.
      if (distance > 12) end = Math.max(end, x);
    }
  }
  return end;
}

// 1. A tab: Close, a separator, Close Others and Close All.
check("no menu before a right click", (await menu()) === null, await menu());
await page.mouse.click(TAB0.x, TAB0.y, { button: "right" });
await page.waitForTimeout(300);
let state = await menu();
check("a right click on a tab opens a menu", state !== null, state);
check("the tab menu is the tab's", state?.surface === "tab" && state?.buffer === 0, JSON.stringify(state));
check(
  "the tab menu lists Close, Close Others and Close All",
  JSON.stringify(labels(state)) === JSON.stringify(["Close", "-", "Close Others", "Close All"]),
  JSON.stringify(labels(state)),
);
check("the first enabled row is highlighted", selected(state) === "Close", selected(state));

// It is drawn, not only modelled: the popup sits at the pointer over the tab strip, with the
// theme's own menu background inside a 1px border, and the highlighted first row behind it.
const backdrop = await pixel(TAB0.x + 8, TAB0.y + 3);
check("the popup is drawn at the pointer, on the menu background", backdrop.join(",") === "37,37,38", backdrop.join(","));
const border = await pixel(TAB0.x, TAB0.y + 3);
const inside = await pixel(TAB0.x + 1, TAB0.y + 3);
check(
  "the popup has a 1px border",
  border.join(",") === "69,69,69" && inside.join(",") === "37,37,38",
  `border ${border.join(",")}, inside ${inside.join(",")}`,
);
const highlight = await pixel(TAB0.x + 8, TAB0.y + 10);
check("the highlighted row is drawn", highlight.join(",") === "9,71,113", highlight.join(","));

await page.screenshot({ path: out });

// 2. Escape closes it.
await page.keyboard.press("Escape");
await page.waitForTimeout(250);
check("Escape closes the menu", (await menu()) === null, await menu());

// 3. An explorer row: Open, a separator, Close - and the pointer runs a row as well.
await page.mouse.click(FILE0.x, FILE0.y, { button: "right" });
await page.waitForTimeout(300);
state = await menu();
check("a right click on an explorer row opens a menu", state !== null, state);
check("the explorer menu is the row's", state?.surface === "file" && state?.buffer === 0, JSON.stringify(state));
check(
  "the explorer menu lists Open and Close",
  JSON.stringify(labels(state)) === JSON.stringify(["Open", "-", "Close"]),
  JSON.stringify(labels(state)),
);
await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// The pointer runs a row too: a left click on "Open" in the second explorer row's menu switches
// the buffer, which the clipboard tells apart from the first row's Rust.
const SECOND_FILE = { x: 120, y: 85 + 22 };
await page.mouse.click(SECOND_FILE.x, SECOND_FILE.y, { button: "right" });
await page.waitForTimeout(300);
state = await menu();
check("the second explorer row's menu is that row's", state?.buffer === 1, JSON.stringify(state));
// The popup is placed at the pointer, so its first row is 4px of padding plus half a 22px row on.
await page.mouse.click(SECOND_FILE.x + 40, SECOND_FILE.y + 15);
await page.waitForTimeout(400);
check("a click on a row closes the menu", (await menu()) === null, await menu());
const opened = await copyAll();
check(
  "Open switched the editor to that buffer",
  opened.startsWith("pub struct Buffer {") && opened.length > 50,
  JSON.stringify(opened.slice(0, 30)),
);
await page.mouse.click(TAB0.x, TAB0.y);
await page.waitForTimeout(300);

// 4. Down moves the highlight, Enter runs the row: Close Others leaves one tab standing.
const before = await tabBandEnd();
await page.mouse.click(TAB0.x, TAB0.y, { button: "right" });
await page.waitForTimeout(250);
await page.keyboard.press("ArrowDown");
await page.waitForTimeout(150);
check("Down moves to Close Others", selected(await menu()) === "Close Others", selected(await menu()));
await page.keyboard.press("Enter");
await page.waitForTimeout(400);
check("Enter closes the menu", (await menu()) === null, await menu());
const after = await tabBandEnd();
check(
  "Close Others left one tab",
  before > 400 && after < 380 && before - after > 150,
  `tab band ended at ${before}, now ${after}`,
);

// A click anywhere else closes a menu too, and the row behind it does not act.
await page.mouse.click(TAB0.x, TAB0.y, { button: "right" });
await page.waitForTimeout(250);
await page.mouse.click(700, 600);
await page.waitForTimeout(250);
check("a click elsewhere closes the menu", (await menu()) === null, await menu());

// 5. The editor body: the clipboard rows, Select All and the undo pair.
await page.waitForTimeout(200);
await page.mouse.click(EDITOR.x, EDITOR.y);
await page.keyboard.type("hello");
await page.waitForTimeout(300);
await page.mouse.click(EDITOR.x, EDITOR.y, { button: "right" });
await page.waitForTimeout(300);
state = await menu();
check("a right click in the editor opens a menu", state !== null, state);
check("the editor menu is the editor's", state?.surface === "editor", JSON.stringify(state));
check(
  "the editor menu lists the commands VS Code does",
  JSON.stringify(labels(state)) ===
    JSON.stringify(["Cut", "Copy", "Paste", "-", "Select All", "-", "Undo", "Redo"]),
  JSON.stringify(labels(state)),
);
const rows = state?.rows ?? [];
check(
  "the accelerators are drawn, right-aligned and dim",
  rows[1]?.accelerator === "Ctrl+C" && rows[4]?.accelerator === "Ctrl+A",
  JSON.stringify(rows.map((row) => row.accelerator ?? null)),
);
check(
  "Cut and Copy are greyed out with nothing selected",
  rows[0]?.enabled === false && rows[1]?.enabled === false,
  JSON.stringify(rows.map((row) => row.enabled ?? null)),
);
check("Redo is listed and greyed out, the spike has no redo stack", rows[7]?.enabled === false);
check("the first enabled row is Paste", selected(state) === "Paste", selected(state));

// Drawn: the Paste row keeps its label on the left and its accelerator dim against the right
// edge of the 1px border; hovering it paints the row.
const paste = await popupRow(EDITOR, rowOffset(state.rows, "Paste"));
check(
  "the popup is as wide as its widest row, inside a border",
  paste.right - paste.left > 100 && paste.right - paste.left < 360,
  `${paste.left}..${paste.right}`,
);
check(
  "the accelerator is right-aligned and dim",
  paste.dim.length > 20 && Math.min(...paste.dim) > paste.middle && Math.max(...paste.dim) < paste.right - 8,
  `dim ${Math.min(...paste.dim)}..${Math.max(...paste.dim)} of ${paste.left}..${paste.right}`,
);
check(
  "an enabled label is drawn in the menu's own colour, left of the accelerator",
  paste.label.length > 10 && Math.max(...paste.label) < paste.middle,
  `label ${Math.min(...paste.label)}..${Math.max(...paste.label)} of ${paste.left}..${paste.right}`,
);
// The highlighted row keeps its own colour, so the hover is read off another row: Undo, the
// last one, whose label is short enough to leave the middle of the row empty.
const undo = await popupRow(EDITOR, rowOffset(state.rows, "Undo"));
const rowMiddle = { x: Math.round((undo.left + undo.right) / 2), y: EDITOR.y + rowOffset(state.rows, "Undo") + 11 };
await page.mouse.move(rowMiddle.x, rowMiddle.y);
await page.waitForTimeout(250);
const hovered = await pixel(rowMiddle.x, rowMiddle.y);
check("hovering a row paints the hover background", hovered.join(",") === "55,55,61", hovered.join(","));
await page.mouse.move(EDITOR.x, EDITOR.y);
await page.waitForTimeout(150);

// Select All, then Copy, and the clipboard holds the whole buffer.
await page.keyboard.press("ArrowDown");
await page.waitForTimeout(150);
check("Down moves to Select All", selected(await menu()) === "Select All", selected(await menu()));
await page.keyboard.press("Enter");
await page.waitForTimeout(300);
check("Select All closes the menu", (await menu()) === null, await menu());

await page.mouse.click(EDITOR.x, EDITOR.y, { button: "right" });
await page.waitForTimeout(300);
state = await menu();
check("Select All leaves Cut and Copy enabled", (state?.rows ?? [])[1]?.enabled === true, JSON.stringify(state?.rows));
check("the highlight starts on Cut once it can run", selected(state) === "Cut", selected(state));
await page.keyboard.press("ArrowDown");
await page.waitForTimeout(150);
check("Down moves to Copy", selected(await menu()) === "Copy", selected(await menu()));
await page.keyboard.press("Enter");
await page.waitForTimeout(400);
const copied = await clipboard();
check(
  "Copy put the whole buffer on the clipboard",
  copied.startsWith("fn main() {") && copied.includes("\nhello") && copied.length > 100,
  JSON.stringify(copied.slice(0, 40)),
);

// 6. A right click with no menu open leaves the caret alone. It is placed somewhere of its own,
// two characters are typed around a right click that lands elsewhere, and the two must end up
// next to each other: a right click that had moved the caret would separate them.
await page.mouse.click(400, 200);
await page.waitForTimeout(200);
await page.keyboard.type("Z");
await page.waitForTimeout(200);
await page.mouse.click(600, 150, { button: "right" });
await page.waitForTimeout(300);
check("a right click somewhere else opens a menu too", (await menu()) !== null);
await page.keyboard.press("Escape");
await page.waitForTimeout(200);
await page.keyboard.type("Y");
await page.waitForTimeout(250);
const final = await copyAll();
check(
  "a right click left the caret where typing had put it",
  final.includes("ZY") && final.length === copied.length + 2,
  JSON.stringify(final.slice(-20)),
);

check("the page logged no errors", errors.length === 0, JSON.stringify(errors));
console.log(JSON.stringify({ canvasMs, out, failures, errors }, null, 2));
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
