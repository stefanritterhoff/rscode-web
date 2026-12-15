// Checks the diff view: "Compare Active File with Saved" on a buffer that was edited without
// being saved, drawn side by side out of the port's own diff engine.
//
//   node web/tools/probe-diff.mjs http://127.0.0.1:8137/ /tmp/diff.png
//
// The spike draws on one canvas, so the view mirrors itself into `globalThis.__rscodeDiff`
// (web/feasibility/src/diff_view.rs, `publish`): the crate's hunks, the two line counts, the rows
// both panes are aligned to and the geometry they are drawn with. This probe reads that and a
// screenshot, and asserts four things the seam alone cannot:
//
//   - both panes are drawn, on one shared row grid, with the pane split between them;
//   - the rows tinted removed/added are exactly the lines the crate's hunks named - the probe
//     re-derives the alignment from `changes` and compares row for row;
//   - the text typed into the buffer is on the right and not on the left, in the state and in
//     the pixels;
//   - Escape goes back to the single editor, and the buffer kept the edits.
//
// The layout, in CSS pixels at deviceScaleFactor 1: the editor's column starts at x=238 where
// the 48px activity bar and the 190px sidebar end, and its rows start at y=78 under the 26px
// title bar, the 30px tab strip and the 22px breadcrumb band. The diff view puts a 22px header
// band above its panes, so its first row is at y=100 - the geometry the seam reports, not a copy
// of that arithmetic.
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8137/";
const out = process.argv[3] ?? "/tmp/diff.png";

// theme.rs: BG, BG_SIDE, BORDER, FG, FG_GUTTER, DIFF_REMOVED, DIFF_ADDED.
const BG = [0x1e, 0x1e, 0x1e];
const BG_SIDE = [0x25, 0x25, 0x26];
const BORDER = [0x45, 0x45, 0x45];
const FG = [0xd4, 0xd4, 0xd4];
const FG_GUTTER = [0x6e, 0x76, 0x81];
const REMOVED = [0x4b, 0x18, 0x18];
const ADDED = [0x37, 0x3d, 0x29];

// A line the buffer never had: it can only appear on the right, and it carries a quote and a
// backslash so the seam's own JSON escaping is exercised.
const INSERTED = 'let added = "right\\\\side";';
const EDITED = " // edited";

const EDITOR_LINE_1 = { x: 500, y: 88 };

const failures = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${typeof detail === "string" ? detail : JSON.stringify(detail)}`}`);
    failures.push(what);
  }
}

const near = (pixel, colour, tolerance = 12) =>
  Math.abs(pixel[0] - colour[0]) + Math.abs(pixel[1] - colour[1]) + Math.abs(pixel[2] - colour[2]) <= tolerance;

/**
 * The rows the two panes should hold, re-derived from the crate's hunks: unchanged lines pair
 * up one for one, and each hunk pairs its lines in order, the shorter side padded with an empty
 * cell. This is the `align` function of diff_view.rs written a second time, in the place where
 * agreeing with it proves something.
 */
function expectedRows(changes, savedLines, bufferLines) {
  const rows = [];
  let saved = 1;
  let buffer = 1;
  const pair = (left, right, removed, added) => rows.push({ left, right, removed, added });
  for (const [originalStart, originalEnd, modifiedStart, modifiedEnd] of changes) {
    while (saved < Math.min(originalStart, savedLines + 1) && buffer < Math.min(modifiedStart, bufferLines + 1)) {
      pair(saved, buffer, false, false);
      saved += 1;
      buffer += 1;
    }
    const count = Math.max(originalEnd - originalStart, modifiedEnd - modifiedStart);
    for (let step = 0; step < count; step += 1) {
      const left = step < originalEnd - originalStart && saved + step <= savedLines ? saved + step : null;
      const right = step < modifiedEnd - modifiedStart && buffer + step <= bufferLines ? buffer + step : null;
      pair(left, right, left !== null, right !== null);
    }
    saved = Math.max(saved, originalEnd);
    buffer = Math.max(buffer, modifiedEnd);
  }
  while (saved <= savedLines && buffer <= bufferLines) {
    pair(saved, buffer, false, false);
    saved += 1;
    buffer += 1;
  }
  while (saved <= savedLines) {
    pair(saved, null, false, false);
    saved += 1;
  }
  while (buffer <= bufferLines) {
    pair(null, buffer, false, false);
    buffer += 1;
  }
  return rows;
}

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 1 });
// Selecting all and copying is how the probe reads the buffer back, as probe-menu.mjs does.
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
// The buffers are written to browser storage fire-and-forget when the workbench is created;
// the diff compares against what the page holds, so wait for those writes to land.
await page.evaluate(() => globalThis.__rscodeFs?.flush?.());
await page.waitForTimeout(200);

const diff = () => page.evaluate(() => globalThis.__rscodeDiff ?? null);
async function image() {
  return readPng(await page.screenshot());
}
const clipboard = () => page.evaluate(() => navigator.clipboard.readText());
/** The whole buffer, through the shortcuts: Ctrl/Cmd with A and C. */
async function copyAll() {
  await page.keyboard.press("Control+a");
  await page.waitForTimeout(150);
  await page.keyboard.press("Control+c");
  await page.waitForTimeout(300);
  return clipboard();
}
/**
 * How many pixels of a row's band are text-coloured: is anything drawn there at all? A glyph is
 * antialiased through every grey between its colour and the row's, so the tolerance is wide and
 * a pale tint is not text.
 */
function ink(source, left, right, y, colour = FG) {
  let count = 0;
  for (let x = Math.round(left); x < Math.round(right); x += 1) {
    for (let row = 0; row < 18; row += 1) {
      if (near(source.at(x, y + 1 + row), colour, 120)) count += 1;
    }
  }
  return count;
}

check("no diff view before a command", (await diff()) === null, await diff());

// 1. Edit the buffer without saving: a new line 2, typed at the end of line 1.
await page.mouse.click(EDITOR_LINE_1.x, EDITOR_LINE_1.y);
await page.waitForTimeout(200);
await page.keyboard.press("End");
await page.keyboard.press("Enter");
await page.waitForTimeout(150);
await page.keyboard.type(INSERTED);
await page.waitForTimeout(300);
const edited = await copyAll();
check("the edit is in the buffer", edited.includes(INSERTED), JSON.stringify(edited.slice(0, 120)));

// 2. "Compare Active File with Saved", through the palette: Ctrl+Shift+P, the query, Enter.
await page.keyboard.press("Control+Shift+P");
await page.waitForTimeout(300);
await page.keyboard.type("compare");
await page.waitForTimeout(300);
await page.keyboard.press("Enter");
await page.waitForTimeout(600);
let state = await diff();
check("the palette's Compare command opens the diff view", state !== null, state);
if (state === null) {
  check("the page logged no errors", errors.length === 0, JSON.stringify(errors));
  console.log(JSON.stringify({ canvasMs, out, failures, errors }, null, 2));
  await browser.close();
  process.exit(1);
}
check("it names the active file", state.file === "main.rs", state.file);
check("it found the saved text to compare against", state.saved === true, state.saved);
check("the window reported the whole comparison", state.timedOut === false, state.timedOut);

// 3. The crate said exactly one hunk: the line typed at line 2, and nothing else.
check(
  "the crate's hunk is the inserted line, at original [2,2) and modified [2,3)",
  JSON.stringify(state.changes) === JSON.stringify([[2, 2, 2, 3]]),
  JSON.stringify(state.changes),
);
check(
  "the two texts are the file's and the buffer's",
  state.savedLines === 7 && state.bufferLines === 8,
  `${state.savedLines} saved, ${state.bufferLines} buffer lines`,
);

// 4. The rows are the ones those hunks imply - derived here, compared row for row.
const expected = expectedRows(state.changes, state.savedLines, state.bufferLines);
check("the view aligned as many rows as the hunks imply", state.total === expected.length, `${state.total} drawn, ${expected.length} implied`);
const byId = new Map(state.rows.map((row) => [row.id, row]));
let aligned = true;
let firstBad = null;
for (let id = 0; id < expected.length; id += 1) {
  const row = byId.get(id);
  const want = expected[id];
  if (
    !row ||
    row.left !== want.left ||
    row.right !== want.right ||
    row.removed !== want.removed ||
    row.added !== want.added
  ) {
    aligned = false;
    firstBad ??= { id, drawn: row ?? null, implied: want };
  }
}
check("every row is the one the crate's hunks imply", aligned, firstBad);
const tinted = state.rows.filter((row) => row.removed || row.added);
check(
  "the tinted rows are the ids the crate's hunks named",
  JSON.stringify(tinted.map((row) => row.id)) === JSON.stringify([1]) && tinted[0].added && !tinted[0].removed,
  JSON.stringify(tinted),
);
check(
  "the changed row is the inserted line, on the right only",
  tinted[0]?.left === null && tinted[0]?.right === 2 && tinted[0].rightText === INSERTED && tinted[0].leftText === "",
  JSON.stringify(tinted[0]),
);
check(
  "the typed line is in no left-hand row",
  state.rows.every((row) => !row.leftText.includes("right")),
  JSON.stringify(state.rows.map((row) => row.leftText)),
);
check(
  "the rows above and below it are unchanged and pair up",
  state.rows[0].left === 1 && state.rows[0].right === 1 && !state.rows[0].removed && !state.rows[0].added && state.rows[2].left === 2 && state.rows[2].right === 3,
  JSON.stringify(state.rows.slice(0, 3)),
);

// 5. The pixels: two panes on one row grid, the split between them, the inserted row tinted
// on the right and empty on the left.
const shot = await image();
const { layout } = state;
const rowTop = (id) => Math.round(layout.y + (id - state.first) * layout.row);
const textLeft = Math.round(layout.x + layout.gutter) + 2;
const textRight = Math.round(layout.right.x + layout.gutter) + 2;

check(
  "the diff view's header band is drawn over the file's column",
  near(shot.at(500, 88), BG_SIDE, 6),
  shot.at(500, 88).join(","),
);
check(
  "the split between the panes is drawn",
  near(shot.at(Math.round(layout.split), rowTop(1) + 10), BORDER, 24),
  `${layout.split}: ${shot.at(Math.round(layout.split), rowTop(1) + 10).join(",")}`,
);
const leftInk = ink(shot, textLeft, textLeft + 200, rowTop(0));
const rightInk = ink(shot, textRight, textRight + 200, rowTop(0));
check(
  "both panes draw the unchanged first line at the same y",
  leftInk > 10 && rightInk > 10,
  `left ${leftInk} pixels of ink, right ${rightInk}`,
);
const leftEdge = Math.round(layout.left.x + layout.left.width) - 16;
const rightEdge = Math.round(layout.right.x + layout.right.width) - 16;
check(
  "the inserted row is tinted added on the right",
  near(shot.at(rightEdge, rowTop(1) + 10), ADDED, 6),
  shot.at(rightEdge, rowTop(1) + 10).join(","),
);
check(
  "and its left-hand cell is the pane's own background",
  near(shot.at(leftEdge, rowTop(1) + 10), BG, 6),
  shot.at(leftEdge, rowTop(1) + 10).join(","),
);
check(
  "both panes number their lines, in the gutter's own grey",
  ink(shot, layout.left.x, layout.left.x + layout.gutter - 14, rowTop(2), FG_GUTTER) > 6 &&
    ink(shot, layout.right.x, layout.right.x + layout.gutter - 14, rowTop(2), FG_GUTTER) > 6,
  `left ${ink(shot, layout.left.x, layout.left.x + layout.gutter - 14, rowTop(2), FG_GUTTER)} pixels, right ${ink(shot, layout.right.x, layout.right.x + layout.gutter - 14, rowTop(2), FG_GUTTER)}`,
);
check(
  "the inserted text is drawn on the right",
  ink(shot, textRight, textRight + 240, rowTop(1)) > 10,
  `${ink(shot, textRight, textRight + 240, rowTop(1))} pixels of ink`,
);
check(
  "and nothing is drawn in the left pane's text on that row",
  ink(shot, textLeft, textLeft + 300, rowTop(1)) === 0,
  `${ink(shot, textLeft, textLeft + 300, rowTop(1))} pixels of ink`,
);
await page.screenshot({ path: out });

// 6. Escape goes back to the single editor, with the buffer as it was.
await page.keyboard.press("Escape");
await page.waitForTimeout(400);
check("Escape closes the diff view", (await diff()) === null, await diff());
const back = await image();
check(
  "the header band is gone: the editor is drawn again",
  near(back.at(500, 66), BG, 6),
  back.at(500, 66).join(","),
);
check(
  "the inserted row is no longer tinted",
  !near(back.at(rightEdge, rowTop(1) + 10), ADDED, 12),
  back.at(rightEdge, rowTop(1) + 10).join(","),
);
await page.mouse.click(EDITOR_LINE_1.x, 200);
await page.waitForTimeout(200);
await page.keyboard.type("Z");
await page.waitForTimeout(250);
const afterEscape = await copyAll();
check(
  "typing after Escape edits the buffer again",
  afterEscape.includes("Z") && afterEscape.length === edited.length + 1,
  JSON.stringify(afterEscape.slice(0, 120)),
);

// 7. The keybinding, on a line changed in place: Ctrl+Shift+D. That is a hunk with the same
// number of lines on both sides, so the row is tinted removed on the left and added on the
// right at the same y - the pair this row of the tracker is about.
await page.mouse.click(EDITOR_LINE_1.x, EDITOR_LINE_1.y);
await page.waitForTimeout(200);
await page.keyboard.press("End");
await page.keyboard.type(EDITED);
await page.waitForTimeout(300);
await page.keyboard.press("Control+Shift+D");
await page.waitForTimeout(600);
state = await diff();
check("Ctrl+Shift+D opens the diff view", state !== null, state);
if (state !== null) {
  const changed = state.rows.find((row) => row.removed && row.added);
  check(
    "the changed line is in both panes, one row",
    changed?.left === 1 && changed?.right === 1 && changed.leftText.startsWith("fn main() {") && changed.rightText.endsWith(EDITED),
    JSON.stringify(changed),
  );
  const second = await image();
  const y = Math.round(layout.y + (changed.id - state.first) * layout.row) + 10;
  check(
    "its left cell is tinted removed",
    near(second.at(leftEdge, y), REMOVED, 6),
    second.at(leftEdge, y).join(","),
  );
  check(
    "and its right cell is tinted added at the same y",
    near(second.at(rightEdge, y), ADDED, 6),
    second.at(rightEdge, y).join(","),
  );
  await page.screenshot({ path: `${out.replace(/\.png$/, "")}-changed.png` });
  await page.keyboard.press("Escape");
  await page.waitForTimeout(300);
  check("Escape closes it the second time too", (await diff()) === null, await diff());
}

check("the page logged no errors", errors.length === 0, JSON.stringify(errors));
console.log(JSON.stringify({ canvasMs, out, failures, errors }, null, 2));
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
