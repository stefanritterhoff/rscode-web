// Drives the feasibility page's tab strip: opens files from the explorer, closes one with the tab's X,
// closes the active one with Ctrl+W, and closes everything to see the empty workbench.
//
//   node web/tools/probe-tabs.mjs http://127.0.0.1:8083/ /tmp
//
// What it proves, in the order it does it:
//   - every file of the folder starts with a tab, as before the change;
//   - Ctrl+W closes the active tab, one after another, until no tab is left; the empty state
//     draws no line at all in the editor area and logs no error, and the workbench does not
//     panic on `files[active]`;
//   - three files opened from the explorer give three tabs, in explorer order;
//   - the X of the middle tab closes that tab and only that tab: the click must not reach the
//     row's own handler, which would re-open it (the tab count would go back up) - so the tab
//     count, the labels and the active tab are all checked;
//   - the closed file is still a row of the explorer and still a file of the folder, and
//     nothing was written to any file;
//   - a click on that row re-opens the tab; Ctrl+W then closes the active tab and its right
//     neighbour takes over, and the last tab hands over to its left one.
//
// How it reads the workbench. The spike draws on one canvas, so there is no DOM tree to read a
// label from, and it uses two different eyes:
//   - the tab strip is measured in pixels, through the screenshot `png.mjs` decodes. The tabs
//     start at x=238, the strip is y=26..56 and a label's glyphs sit in y=34..48, so a vertical
//     ink scan of that band gives one group per label and one per X, left to right. A label is
//     identified by its 14-row bitmap at half its own peak brightness (so an active tab's
//     brighter text matches the same label while it was inactive), compared across the whole
//     strip with a +/-3 px shift: a label matches itself at 1.0 and any other at 0.82 or less.
//   - the model (which files, which of them are open, which one is active) comes from the seam
//     `workbench.rs` publishes as `globalThis.__rscodeTabs`, because a canvas has no other way
//     to say what a label is. The probe installs the sink before the page loads.
import fs from "node:fs";
import path from "node:path";
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const out = process.argv[3] ?? "/tmp";

// The layout, in CSS pixels at deviceScaleFactor 1: the activity bar and the 190px explorer put
// the tab strip at x=238 behind a 26px title bar; a tab is 30px tall with its text centred; the
// explorer's folder row starts at y=52 and each row is 22px, so the first file row is at y=74.
const STRIP_X = 238;
const BAND_Y = [34, 48];
const TAB_CENTRE_Y = 41;
const SIDEBAR_ICON_X = [60, 76];
const FOLDER_ROW_Y = 52;
const FILE_ROW0_Y = 74;
const ROW_HEIGHT = 22;
const EDITOR_AREA = [240, 1000, 58, 735];

const failures = [];

function check(where, condition, detail) {
  if (!condition) failures.push(`${where}: ${detail}`);
}

const luminance = ([r, g, b]) => 0.299 * r + 0.587 * g + 0.114 * b;

function decode(file) {
  const image = readPng(fs.readFileSync(file));
  const at = (x, y) => luminance(image.at(x, y).slice(0, 3));
  return { image, at };
}

/** The ink of one band, as `[columns x rows]` bits at half the band's own peak brightness. */
function glyphs(shot, x0, x1, y0, y1) {
  const background = (x) => shot.at(x, y0 - 2);
  const runs = [];
  let first = -1;
  let last = -1;
  for (let x = x0; x < x1; x += 1) {
    let inked = false;
    for (let y = y0; y < y1; y += 1) {
      if (shot.at(x, y) - background(x) > 20) inked = true;
    }
    if (!inked) continue;
    if (first >= 0 && x - last <= 4) {
      last = x;
      continue;
    }
    if (first >= 0) runs.push([first, last]);
    first = x;
    last = x;
  }
  if (first >= 0) runs.push([first, last]);
  return runs.map(([a, b]) => {
    let peak = 0;
    for (let y = y0; y < y1; y += 1) {
      for (let x = a; x <= b; x += 1) peak = Math.max(peak, shot.at(x, y) - background(x));
    }
    let bits = "";
    for (let y = y0; y < y1; y += 1) {
      for (let x = a; x <= b; x += 1) bits += shot.at(x, y) - background(x) > peak / 2 ? "1" : "0";
    }
    return { x: a, width: b - a + 1, peak: Math.round(peak), bits };
  });
}

/** The tab strip as `{ labels, closes }`, left to right: a tab draws its name and then its X. */
function strip(file) {
  const groups = glyphs(decode(file), STRIP_X, 1000, BAND_Y[0], BAND_Y[1]);
  // The X of every tab is a 10px glyph; a filename is wider. A label is everything wider than
  // that, and the X that follows it, so a stray 10px group cannot pass for a tab.
  const labels = [];
  const closes = [];
  for (const group of groups) {
    if (group.width > 12) {
      labels.push(group);
      closes.push(null);
    } else if (labels.length > 0 && closes[closes.length - 1] === null) {
      closes[closes.length - 1] = group;
    }
  }
  return { labels, closes };
}

function similarity(left, right) {
  const height = BAND_Y[1] - BAND_Y[0];
  let best = 0;
  for (let shift = -3; shift <= 3; shift += 1) {
    let same = 0;
    let total = 0;
    for (let y = 0; y < height; y += 1) {
      for (let x = 0; x < left.width; x += 1) {
        const other = x - shift;
        if (other < 0 || other >= right.width) continue;
        total += 1;
        if (left.bits[y * left.width + x] === right.bits[y * right.width + other]) same += 1;
      }
    }
    best = Math.max(best, total === 0 ? 0 : same / total);
  }
  return Number(best.toFixed(3));
}

/** Which reference label each drawn label is: `{ index, score }` against every name. */
function identify(label, references) {
  return Object.entries(references)
    .map(([name, reference]) => ({ name, score: similarity(label, reference) }))
    .sort((a, b) => b.score - a.score);
}

/** How many pixels of a box are ink, against the box's own modal colour. */
function inkCount(shot, [x0, x1, y0, y1]) {
  const counts = new Map();
  for (let y = y0; y < y1; y += 1) {
    for (let x = x0; x < x1; x += 1) {
      const key = shot.image.at(x, y).join(",");
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
  }
  const background = [...counts.entries()].sort((a, b) => b[1] - a[1])[0][0].split(",").map(Number);
  let ink = 0;
  for (let y = y0; y < y1; y += 1) {
    for (let x = x0; x < x1; x += 1) {
      const pixel = shot.image.at(x, y).slice(0, 3);
      if (Math.abs(pixel[0] - background[0]) + Math.abs(pixel[1] - background[1]) + Math.abs(pixel[2] - background[2]) > 24) {
        ink += 1;
      }
    }
  }
  return ink;
}

/** The explorer's rows that carry an icon: the folder first, then one per file. */
function explorerRows(shot, files) {
  const rows = [];
  for (let row = 0; row < files + 1; row += 1) {
    const top = FOLDER_ROW_Y + ROW_HEIGHT * row;
    const [x0, x1] = SIDEBAR_ICON_X;
    rows.push(inkCount(shot, [x0, x1, top, top + ROW_HEIGHT]));
  }
  return rows;
}

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 1 });
// The sink the workbench hands its tab strip to; installed before the page boots so the first
// render's state is kept too.
await context.addInitScript(() => {
  globalThis.__rscodeTabSink = (state) => {
    globalThis.__rscodeTabs = state;
  };
});
const page = await context.newPage();
const errors = [];
const shots = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

const started = Date.now();
await page.goto(url, { waitUntil: "load", timeout: 120000 });
// The start screen is an overlay the page shows when the browser has a folder picker; a
// headless Chromium has the function but no dialog, so pick browser storage. A page that
// carries no start screen is already booting.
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

const state = () => page.evaluate(() => globalThis.__rscodeTabs ?? null);
const onDisk = () =>
  page.evaluate(() =>
    Object.fromEntries((globalThis.__rscodeFs?.entries ?? []).map((entry) => [entry.name, entry.text])),
  );
async function shoot(name) {
  const file = path.join(out, `tabs-${name}.png`);
  await page.screenshot({ path: file });
  shots.push(file);
  return file;
}
async function clickRow(row) {
  await page.mouse.click(88, FILE_ROW0_Y + ROW_HEIGHT / 2 + ROW_HEIGHT * row);
  await page.waitForTimeout(350);
}
async function press(key) {
  await page.keyboard.press(key);
  await page.waitForTimeout(350);
}

/** Which reference label each drawn label is, in strip order: `null` when nothing matched. */
function tabNames(drawn, references) {
  return drawn.labels.map((label) => identify(label, references)[0]?.name ?? null);
}

const initial = await state();
check("start", initial !== null, "the workbench published no tab state (globalThis.__rscodeTabs)");
const files = initial?.files ?? [];
// Three of the folder's files are opened from the explorer, the middle one closed and reopened.
const targets = files.slice(0, 3);
const references = {};
let start = strip(await shoot("start"));
check("start", start.labels.length === files.length, `${files.length} files but ${start.labels.length} tabs drawn`);
check(
  "start",
  JSON.stringify(initial?.open) === JSON.stringify(files),
  `the folder's files do not all start open: ${JSON.stringify(initial?.open)}`,
);
for (let index = 0; index < Math.min(start.labels.length, files.length); index += 1) {
  references[files[index]] = start.labels[index];
}
check(
  "start",
  Object.keys(references).length === files.length,
  `only ${Object.keys(references).length} of ${files.length} labels were found in the strip, so nothing can be identified`,
);
const closes = start.closes.filter((close) => close !== null);
check("start", closes.length === start.labels.length, `${start.labels.length} tabs carry ${closes.length} close buttons`);
check("start", closes.every((close) => close.width >= 6), "a close button drew no glyph");
const diskBefore = await onDisk();

// The X must be dimmed and light up under the pointer: same glyph, brighter ink.
const firstClose = start.closes[0];
if (firstClose) {
  await page.mouse.move(firstClose.x + Math.floor(firstClose.width / 2), TAB_CENTRE_Y);
  await page.waitForTimeout(300);
  const hovered = strip(await shoot("hover"));
  const hoveredClose = hovered.closes[0];
  check("hover", hoveredClose !== null, "the close button vanished when the pointer reached it");
  check(
    "hover",
    hoveredClose !== null && hoveredClose.peak > firstClose.peak + 20,
    `the close button did not light up: peak ${firstClose.peak} idle, ${hoveredClose?.peak} hovered`,
  );
  await page.mouse.move(600, 300);
  await page.waitForTimeout(200);
}

// Every tab closes with Ctrl+W, the active one first, so the last close leaves no tab at all.
const closedOneByOne = [];
for (let left = files.length; left > 0; left -= 1) {
  await press("Control+w");
  const now = await state();
  closedOneByOne.push(now?.open.length ?? -1);
  check("close all", now !== null && now.open.length === left - 1, `Ctrl+W left ${now?.open.length} tabs, expected ${left - 1}`);
}
const emptyState = await state();
check("empty", emptyState?.open.length === 0, `the empty workbench still has ${emptyState?.open.length} tabs`);
check("empty", emptyState?.active === "", `the empty workbench reports "${emptyState?.active}" as active`);
const emptyFile = await shoot("empty");
const emptyShot = decode(emptyFile);
const emptyStrip = strip(emptyFile);
check("empty", emptyStrip.labels.length === 0, `the empty strip still draws ${emptyStrip.labels.length} labels`);
const emptyInk = inkCount(emptyShot, EDITOR_AREA);
check("empty", emptyInk === 0, `the empty editor still draws ${emptyInk} pixels of text`);
check("empty", errors.length === 0, `console errors: ${errors.join(" | ")}`);

// Three files, opened from the explorer's rows: the tab strip follows the explorer's order.
for (let row = 0; row < targets.length; row += 1) {
  await clickRow(row);
}
const three = await state();
const threeStrip = strip(await shoot("three"));
check(
  "open three",
  JSON.stringify(three?.open) === JSON.stringify(targets),
  `tabs are ${JSON.stringify(three?.open)}, expected ${JSON.stringify(targets)}`,
);
check("open three", three?.active === files[2], `the active tab is ${three?.active}, expected ${files[2]}`);
check("open three", threeStrip.labels.length === 3, `${threeStrip.labels.length} tabs drawn, expected 3`);
check(
  "open three",
  JSON.stringify(tabNames(threeStrip, references)) === JSON.stringify(targets),
  `the strip draws ${JSON.stringify(tabNames(threeStrip, references))}, expected ${JSON.stringify(targets)}`,
);

// The middle tab's X, and only the middle tab: a click that also reached the row would re-open
// the tab it just closed, so the count would stay at three.
const middle = threeStrip.closes[1];
check("close middle", middle !== null, "the middle tab drew no close button");
await page.mouse.click(middle.x + Math.floor(middle.width / 2), TAB_CENTRE_Y);
await page.waitForTimeout(400);
const afterClose = await state();
const afterCloseStrip = strip(await shoot("middle-closed"));
const expectedTabs = [files[0], files[2]];
check(
  "close middle",
  JSON.stringify(afterClose?.open) === JSON.stringify(expectedTabs),
  `after closing the middle tab the tabs are ${JSON.stringify(afterClose?.open)}, expected ${JSON.stringify(expectedTabs)}`,
);
check("close middle", afterClose?.active === files[2], `the active tab is ${afterClose?.active}, expected ${files[2]}`);
check("close middle", afterCloseStrip.labels.length === 2, `${afterCloseStrip.labels.length} tabs drawn, expected 2`);
check(
  "close middle",
  JSON.stringify(tabNames(afterCloseStrip, references)) === JSON.stringify(expectedTabs),
  `the strip draws ${JSON.stringify(tabNames(afterCloseStrip, references))}, expected ${JSON.stringify(expectedTabs)}`,
);
const closedLabel = references[files[1]];
check(
  "close middle",
  afterCloseStrip.labels.every((label) => similarity(label, closedLabel) < 0.9),
  `the closed label ${files[1]} is still drawn`,
);

// Still a file of the folder, still a row of the explorer, and nothing was written.
check("close middle", JSON.stringify(afterClose?.files) === JSON.stringify(files), "the folder's listing changed when a tab closed");
const explorer = explorerRows(decode(shots[shots.length - 1]), files.length);
check(
  "close middle",
  explorer.every((ink) => ink > 12),
  `an explorer row lost its icon after a tab closed: ${JSON.stringify(explorer)}`,
);
const diskAfter = await onDisk();
check("close middle", JSON.stringify(diskAfter) === JSON.stringify(diskBefore), "closing a tab wrote to the folder");

// A click on that row brings the tab back.
await clickRow(1);
const reopened = await state();
const reopenedStrip = strip(await shoot("reopened"));
check(
  "reopen",
  JSON.stringify(reopened?.open) === JSON.stringify(targets),
  `the reopened tabs are ${JSON.stringify(reopened?.open)}, expected ${JSON.stringify(targets)}`,
);
check("reopen", reopened?.active === files[1], `the active tab is ${reopened?.active}, expected ${files[1]}`);
check(
  "reopen",
  JSON.stringify(tabNames(reopenedStrip, references)) === JSON.stringify(targets),
  `the strip draws ${JSON.stringify(tabNames(reopenedStrip, references))}, expected ${JSON.stringify(targets)}`,
);

// Ctrl+W closes the active tab; its right neighbour takes over, and its left one when it is the
// last tab of the strip.
await press("Control+w");
const rightNeighbour = await state();
check(
  "Ctrl+W",
  JSON.stringify(rightNeighbour?.open) === JSON.stringify([files[0], files[2]]),
  `after Ctrl+W the tabs are ${JSON.stringify(rightNeighbour?.open)}`,
);
check(
  "Ctrl+W",
  rightNeighbour?.active === files[2],
  `the active tab is ${rightNeighbour?.active}, expected the right neighbour ${files[2]}`,
);
const rightStrip = strip(await shoot("right-neighbour"));
check(
  "Ctrl+W",
  JSON.stringify(tabNames(rightStrip, references)) === JSON.stringify([files[0], files[2]]),
  `the strip draws ${JSON.stringify(tabNames(rightStrip, references))}`,
);

await press("Control+w");
const leftNeighbour = await state();
check(
  "Ctrl+W",
  JSON.stringify(leftNeighbour?.open) === JSON.stringify([files[0]]),
  `after the second Ctrl+W the tabs are ${JSON.stringify(leftNeighbour?.open)}`,
);
check(
  "Ctrl+W",
  leftNeighbour?.active === files[0],
  `the active tab is ${leftNeighbour?.active}, expected the left neighbour ${files[0]}`,
);

await press("Control+w");
const final = await state();
const finalFile = await shoot("final-empty");
const finalStrip = strip(finalFile);
const finalInk = inkCount(decode(finalFile), EDITOR_AREA);
check("final", final?.open.length === 0, `the last Ctrl+W left ${final?.open.length} tabs`);
check("final", final?.active === "", `the empty workbench reports "${final?.active}" as active`);
check("final", finalStrip.labels.length === 0, `the empty strip still draws ${finalStrip.labels.length} labels`);
check("final", finalInk === 0, `the empty editor still draws ${finalInk} pixels of text`);

// Reopening after the empty state recovers: the empty workbench is a state, not an end.
await clickRow(0);
const recovered = await state();
check(
  "recover",
  JSON.stringify(recovered?.open) === JSON.stringify([files[0]]),
  `reopening from the explorer left ${JSON.stringify(recovered?.open)}`,
);

const canvas = await page.evaluate(() => {
  const element = document.querySelector("canvas");
  return element ? `${element.width}x${element.height}` : null;
});
check("canvas", canvas === "1000x760", `canvas is ${canvas}`);
check("console", errors.length === 0, errors.join(" | "));

console.log(
  JSON.stringify(
    {
      url,
      canvasMs,
      files,
      closedOneByOne,
      explorerRows: explorer,
      drawn: {
        start: start.labels.map((label) => ({ x: label.x, width: label.width })),
        empty: emptyStrip.labels.length,
        three: tabNames(threeStrip, references),
        middleClosed: tabNames(afterCloseStrip, references),
        reopened: tabNames(reopenedStrip, references),
        rightNeighbour: tabNames(rightStrip, references),
        final: finalStrip.labels.length,
      },
      state: { empty: emptyState, middle: afterClose, reopened, rightNeighbour, leftNeighbour, final: final, recovered },
      ink: { emptyEditor: emptyInk, finalEditor: finalInk },
      shots,
      errors,
      failures,
    },
    null,
    2,
  ),
);
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
