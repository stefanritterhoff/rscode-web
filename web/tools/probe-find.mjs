// Checks the find widget: Ctrl/Cmd F opens it at the editor's top right, Ctrl/Cmd H opens it in
// replace mode, typing goes to the widget's inputs and not to the buffer, Enter and Shift+Enter
// step through the matches and wrap at either end, the count reads "n of m", every match is
// highlighted in the find colours, the match the search lands on is selected with the caret at its
// end and scrolled into view, Escape closes the widget and gives the keyboard back to the editor,
// and both replace actions go through the editor's own edit path, so one Ctrl+Z undoes a Replace
// All completely.
//
//   node web/tools/probe-find.mjs http://127.0.0.1:8091/ /tmp/find.png
//
// A canvas has no DOM to read, so the spike mirrors the search state into `globalThis.__rscodeFind`
// (web/feasibility/src/find.rs, `publish`): whether the widget is open, where the caret and the
// selection are, and the widget's own mode, field, query, replace text, case flag, match count,
// current index and match ranges. The buffer's text is read the way probe-menu.mjs reads it - Select
// All and Copy through the shortcuts - so what a replace and an undo actually did to the file is
// asserted as text, and the widget itself is asserted on pixels.
//
// The layout, in CSS pixels at deviceScaleFactor 1: the editor's text starts at x=238, y=56 (48px
// activity bar, 190px sidebar, 26px title bar, 30px tab strip), the rows are 20px, and the widget is
// 320px wide, 6px below the editor's top and 12px in from its right edge - the geometry
// web/feasibility/src/find.rs lays out, so a region here is the region the code draws.
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8091/";
const out = process.argv[3] ?? "/tmp/find.png";

const VIEWPORT = { width: 1000, height: 760 };
const EDITOR_X = 238;
/// The editor's first row, under the 22px breadcrumb band (`BreadcrumbsControl.HEIGHT`).
const EDITOR_Y = 78;
const LINE_HEIGHT = 20;
const STATUS_TOP = 738;
const WIDGET = { left: VIEWPORT.width - 12 - 320, top: EDITOR_Y + 6, width: 320, row: 22, pad: 6 };
/** The count's ink sits right of the query text, left of the Aa toggle. */
const COUNT = { left: WIDGET.left + 200, right: WIDGET.left + 320 - WIDGET.pad - 20, top: WIDGET.top + 8, bottom: WIDGET.top + 30 };

const BG = [0x1e, 0x1e, 0x1e];
const WIDGET_BG = [0x25, 0x25, 0x26];
const BORDER = [0x45, 0x45, 0x45];
const SELECTION = [0x09, 0x47, 0x71];
const MATCH = [0x61, 0x32, 0x14];
const MATCH_CURRENT = [0x9e, 0x6a, 0x03];

// The buffer the probe types, line for line: two matches on lines 2 and 4, which are on screen
// together, and a third on line 39, which is below the fold - so landing on it can only be seen
// on pixels if the editor scrolled. No filler line contains the query.
const lines = ["fn demo() {", "    // needle one", "    let a1 = 1;", "    let b = needle + a1;"];
for (let i = 2; i <= 35; i += 1) lines.push(`    let a${i} = ${i};`);
lines.push("    let needle = 7;");
lines.push("}");
const TYPED = lines.join("\n");
const THIRD_LINE = lines.indexOf("    let needle = 7;") + 1;
// The spike's own main.rs, which follows what the probe types: the workbench writes its four
// default buffers into browser storage on the first run, and this one holds no "needle".
const DEFAULT_MAIN = [
  "fn main() {",
  "    // one canvas, one text system",
  '    let greeting = "rscode on gpui_web";',
  "    let answer = 42;",
  '    println!("{greeting} {answer}");',
  "}",
  "",
].join("\n");
const ORIGINAL = `${TYPED}\n${DEFAULT_MAIN}`;

const failures = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${typeof detail === "string" ? detail : JSON.stringify(detail)}`}`);
    failures.push(what);
  }
}

const near = (pixel, colour, tolerance) =>
  Math.abs(pixel[0] - colour[0]) + Math.abs(pixel[1] - colour[1]) + Math.abs(pixel[2] - colour[2]) <= tolerance;

/** How many pixels of one colour a band of the last screenshot holds. */
function ink(image, colour, box, tolerance = 12) {
  let count = 0;
  for (let y = box.top; y < box.bottom; y += 1) {
    for (let x = box.left; x < box.right; x += 1) {
      if (near(image.at(x, y), colour, tolerance)) count += 1;
    }
  }
  return count;
}

/** The pixels of a band that are not the widget's background and not its border: its text ink. */
function glyphs(image, box) {
  const at = [];
  for (let y = box.top; y < box.bottom; y += 1) {
    for (let x = box.left; x < box.right; x += 1) {
      const pixel = image.at(x, y);
      if (!near(pixel, WIDGET_BG, 24) && !near(pixel, BORDER, 24)) at.push(`${x},${y}`);
    }
  }
  return at;
}

/** The band the editor draws one buffer line in, while the buffer is not scrolled. */
const lineBand = (line) => ({
  left: EDITOR_X + 60,
  right: VIEWPORT.width,
  top: EDITOR_Y + (line - 1) * LINE_HEIGHT,
  bottom: EDITOR_Y + line * LINE_HEIGHT,
});
const VISIBLE = { left: EDITOR_X + 60, right: VIEWPORT.width, top: EDITOR_Y, bottom: STATUS_TOP };
const BUTTON_BG = [0x37, 0x37, 0x3d];

/**
 * The two action buttons of the replace row, as the span their fill covers: `BUTTON_BG` runs across
 * the row, joined where the gaps are the glyphs inside a label rather than the space between the two
 * boxes. The span is read from the pixels, so the clicks below land on the boxes the code drew
 * instead of on assumed coordinates.
 */
function buttonSpan(image) {
  const y = WIDGET.top + 46;
  const runs = [];
  let run = null;
  for (let x = WIDGET.left + 1; x < WIDGET.left + WIDGET.width - 1; x += 1) {
    if (near(image.at(x, y), BUTTON_BG, 6)) {
      run = run === null ? { left: x, right: x } : { left: run.left, right: x };
    } else if (run) {
      runs.push(run);
      run = null;
    }
  }
  if (run) runs.push(run);
  const merged = [];
  for (const candidate of runs) {
    const last = merged[merged.length - 1];
    if (last && candidate.left - last.right <= 12) last.right = candidate.right;
    else merged.push({ ...candidate });
  }
  const widest = merged.sort((a, b) => b.right - b.left - (a.right - a.left))[0];
  return widest ? { y, left: widest.left, right: widest.right, width: widest.right - widest.left } : null;
}
/** Where the widget's own box is: a border row above and below its rows. */
const WIDGET_BOX = { left: WIDGET.left, right: WIDGET.left + WIDGET.width, top: WIDGET.top, bottom: WIDGET.top + WIDGET.pad * 2 + WIDGET.row };

/**
 * The rows of a screenshot that carry a border across the widget's whole width - the widget's top
 * and bottom edges, and nothing else. Two rows mean the box is drawn; their distance is its height,
 * 36px in find mode (two borders, 12px of padding and one 22px row) and 62px once the replace row is
 * added. Reading the edges from the pixels keeps the probe from assuming where the layout put them.
 */
function boxRows(image) {
  const rows = [];
  for (let y = WIDGET.top - 4; y < WIDGET.top + 100; y += 1) {
    let border = 0;
    for (let x = WIDGET.left; x < WIDGET.left + WIDGET.width; x += 1) {
      if (near(image.at(x, y), BORDER, 8)) border += 1;
    }
    if (border >= WIDGET.width - 2) rows.push(y);
  }
  return rows;
}

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: VIEWPORT, deviceScaleFactor: 1 });
// The buffer is read back through Select All and Copy, the shortcuts the spike already has.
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
// function but no dialog to show, so pick browser storage. A page without one is already booting.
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

/** The search state the page mirrors: null while nothing has published one. */
const find = () => page.evaluate(() => globalThis.__rscodeFind ?? null);
const widget = (state) => (state ? state.widget : null);
/** The whole active buffer, through Ctrl+A and Ctrl+C. It leaves Select All behind. */
const bufferText = async () => {
  await page.keyboard.press("Control+a");
  await page.waitForTimeout(150);
  await page.keyboard.press("Control+c");
  await page.waitForTimeout(300);
  return page.evaluate(() => navigator.clipboard.readText());
};
const shot = async (path) => readPng(await page.screenshot({ path }));
const undo = async () => {
  await page.keyboard.press("Control+z");
  await page.waitForTimeout(250);
};
const type = async (text) => {
  await page.keyboard.type(text);
  await page.waitForTimeout(250);
};
const press = async (key, wait = 300) => {
  await page.keyboard.press(key);
  await page.waitForTimeout(wait);
};

// The buffer. The caret of a fresh workbench is at offset 0, so this lands in front of main.rs's
// own text; a click would name the line under the pointer instead, so none is made.
for (const line of lines) {
  await page.keyboard.type(line);
  await page.keyboard.press("Enter");
}
await page.waitForTimeout(500);
const original = await bufferText();
check("the typed buffer is the buffer the editor holds", original === ORIGINAL, {
  expected: ORIGINAL.length,
  actual: original.length,
  head: original.slice(0, 80),
});
const matches = [];
for (let at = original.indexOf("needle"); at >= 0; at = original.indexOf("needle", at + 1)) matches.push(at);
check("the buffer holds three matches of the query", matches.length === 3, matches);
const needlesLine = (offset) => original.slice(0, offset).split("\n").length;
check(
  `the third match is on line ${THIRD_LINE}, below the editor's 34 visible rows`,
  needlesLine(matches[2]) === THIRD_LINE && needlesLine(matches[2]) > 34,
  needlesLine(matches[2]),
);

// 1. Ctrl+F opens the widget, with nothing typed into it yet.
const shutdown = await find();
check("no widget before Ctrl+F", shutdown === null || shutdown.open === false, shutdown);
const beforeOpening = await shot();
check(
  "a closed widget draws no box and no highlight",
  boxRows(beforeOpening).length === 0 && ink(beforeOpening, MATCH_CURRENT, VISIBLE) === 0,
  boxRows(beforeOpening),
);
await press("Control+f");
const opened = await find();
check("Ctrl+F opens the widget", opened?.open === true, opened);
check("it opens in find mode, on the query input", widget(opened)?.mode === "find" && widget(opened)?.field === "query", widget(opened));
const drawn = await shot(out);
const rowsBefore = boxRows(drawn);
check("the widget is drawn: a bordered box at the editor's top right", rowsBefore.length === 2, rowsBefore);
check(
  `find mode's box is 36px tall (edges at ${WIDGET.top} and ${WIDGET.top + 35})`,
  rowsBefore.length === 2 && rowsBefore[0] === WIDGET.top && rowsBefore[1] === WIDGET.top + 35,
  rowsBefore,
);
check(
  "the widget is drawn: its background fills the box",
  ink(drawn, WIDGET_BG, WIDGET_BOX) > 3000,
  ink(drawn, WIDGET_BG, WIDGET_BOX),
);

// 2. Typing goes to the query, and the matches, the count and the highlights follow it.
await type("needle");
const typed = await find();
check("typing reaches the query", widget(typed)?.query === "needle", widget(typed));
check("the query finds every match", widget(typed)?.count === 3, widget(typed)?.matches);
check("the search lands on the first match", widget(typed)?.index === 0, widget(typed));
check(
  "the count reads 1 of 3",
  widget(typed) !== null && `${widget(typed).index + 1} of ${widget(typed).count}` === "1 of 3",
  widget(typed),
);
const withCount = await shot();
const countInk = glyphs(withCount, COUNT);
check("the count is drawn in the widget", countInk.length > 10, countInk.length);
const selection = typed?.selection;
check(
  "the landed match is the selection, with the caret at its end",
  Array.isArray(selection) &&
    selection[0] === matches[0] &&
    selection[1] === matches[0] + 6 &&
    typed?.caret === matches[0] + 6,
  { selection, caret: typed?.caret, match: matches[0] },
);
const currentRow = ink(withCount, MATCH_CURRENT, lineBand(needlesLine(matches[0])));
const otherRow = ink(withCount, MATCH, lineBand(needlesLine(matches[1])));
const blue = ink(withCount, SELECTION, VISIBLE);
check("the current match is drawn in the find's current-match colour", currentRow > 20, currentRow);
check("the other match is drawn in the find's match colour", otherRow > 20, otherRow);
check(
  "the match colours are not the selection's blue",
  blue === 0 && !near(MATCH, SELECTION, 40) && !near(MATCH_CURRENT, SELECTION, 40),
  { selectionPixels: blue },
);

// 3. Enter steps on, Shift+Enter back, both wrapping.
await press("Enter");
const second = await find();
check("Enter moves to the second match", widget(second)?.index === 1 && widget(second)?.count === 3, widget(second)?.index);
check(
  "the caret agrees with the second match",
  second?.caret === matches[1] + 6 && second.selection?.[0] === matches[1],
  { caret: second?.caret, selection: second?.selection },
);
check(
  "the current match is drawn on the second match's row",
  ink(await shot(), MATCH_CURRENT, lineBand(needlesLine(matches[1]))) > 20,
);

await press("Enter");
const third = await find();
check("Enter reaches the third match", widget(third)?.index === 2, widget(third)?.index);
check(
  "the third match is below the fold, so its row can only be on screen if the editor scrolled",
  EDITOR_Y + (needlesLine(matches[2]) - 1) * LINE_HEIGHT > STATUS_TOP,
  EDITOR_Y + (needlesLine(matches[2]) - 1) * LINE_HEIGHT,
);
const scrolled = await shot();
check(
  "landing on it scrolled it into view",
  ink(scrolled, MATCH_CURRENT, VISIBLE) > 20,
  ink(scrolled, MATCH_CURRENT, VISIBLE),
);
check("the caret agrees with the third match", third?.caret === matches[2] + 6, { caret: third?.caret, match: matches[2] });

await press("Enter");
const wrapped = await find();
check("Enter wraps to the first match", widget(wrapped)?.index === 0, widget(wrapped)?.index);
await press("Shift+Enter");
const backwards = await find();
check("Shift+Enter wraps back to the last match", widget(backwards)?.index === 2, widget(backwards)?.index);

// 4. Escape closes the widget and the keyboard is the editor's again. Typing one character into a
//    buffer that is otherwise exactly the original text proves both that the query never reached
//    the buffer and that the caret came back: it edits the match the search left selected.
await press("Escape");
const afterEscape = await find();
check("Escape closes the widget", afterEscape?.open === false && widget(afterEscape) === null, afterEscape);
check(
  "the caret is still on the match the search landed on",
  afterEscape?.caret === matches[2] + 6 && afterEscape.selection?.[0] === matches[2],
  { caret: afterEscape?.caret, selection: afterEscape?.selection },
);
const noBox = await shot();
check("the widget is gone from the page", ink(noBox, WIDGET_BG, WIDGET_BOX) === 0 && ink(noBox, MATCH_CURRENT, VISIBLE) === 0);

await type("Z");
const edited = await bufferText();
check(
  "a keystroke after Escape reaches the buffer, at the caret the search left",
  edited === `${ORIGINAL.slice(0, matches[2])}Z${ORIGINAL.slice(matches[2] + 6)}`,
  { length: edited.length, expected: ORIGINAL.length - 5 },
);
await undo();
const restored = await bufferText();
check("one Ctrl+Z restores the buffer exactly, so the query typed nothing into it", restored === ORIGINAL, {
  length: restored.length,
  expected: ORIGINAL.length,
});

// 5. Ctrl+H opens the widget in replace mode; Tab moves to the replace input; Replace All goes
//    through the editor's own edit path and is undone by a single Ctrl+Z.
await press("Control+h");
const replacing = await find();
check("Ctrl+H opens the widget in replace mode", widget(replacing)?.mode === "replace", widget(replacing)?.mode);
check("the query the widget already had is kept", widget(replacing)?.query === "needle" && widget(replacing)?.count === 3, widget(replacing)?.query);
const twoRows = boxRows(await shot());
check(
  "replace mode draws a second row: the box is 62px tall, not 36",
  twoRows.length === 2 && twoRows[1] - twoRows[0] === 61,
  twoRows,
);

await press("Tab");
const onReplace = await find();
check("Tab moves to the replace input", widget(onReplace)?.field === "replace", widget(onReplace)?.field);
await type("pin");
const withReplace = await find();
check(
  "typing goes to the replace input, and the query still finds three matches",
  widget(withReplace)?.replace === "pin" && widget(withReplace)?.query === "needle" && widget(withReplace)?.count === 3,
  widget(withReplace),
);

// The current match alone, through Ctrl/Cmd Shift 1 - VS Code's accelerator for the Replace button.
await press("Control+Shift+1");
const replacedOne = await find();
check(
  "Replace changes the one current match and the count follows",
  widget(replacedOne)?.count === 2 && !(widget(replacedOne)?.matches ?? []).some((range) => range[0] === matches[0]),
  widget(replacedOne),
);
await press("Escape");
const oneReplaced = await bufferText();
check(
  "the buffer holds exactly the first match replaced, and the second and third untouched",
  oneReplaced === `${ORIGINAL.slice(0, matches[0])}pin${ORIGINAL.slice(matches[0] + 6)}`,
  { length: oneReplaced.length, expected: ORIGINAL.length - 3 },
);
await undo();
const afterOneUndo = await bufferText();
check("one Ctrl+Z undoes that replace completely", afterOneUndo === ORIGINAL, afterOneUndo.length);

await press("Control+h");
await press("Tab");
const allReady = await find();
check("the widget kept the replace text too", widget(allReady)?.replace === "pin" && widget(allReady)?.count === 3, widget(allReady)?.replace);
// Ctrl/Cmd Alt Enter is VS Code's Replace All accelerator.
await press("Control+Alt+Enter", 400);
const all = await find();
check("Replace All leaves no match behind", widget(all)?.count === 0 && widget(all)?.matches?.length === 0, widget(all));
const noResults = await shot();
const noResultsInk = glyphs(noResults, COUNT);
check("the widget now draws a different count", noResultsInk.length > 0 && noResultsInk.join(" ") !== countInk.join(" "), {
  before: countInk.length,
  after: noResultsInk.length,
});
check("no match is highlighted any more", ink(noResults, MATCH_CURRENT, VISIBLE) === 0 && ink(noResults, MATCH, VISIBLE) === 0);
await press("Escape");
const replaced = await bufferText();
const expectedAll = original.split("needle").join("pin");
check("Replace All rewrote every match", replaced === expectedAll, {
  found: (replaced.match(/pin/g) ?? []).length,
  needles: (replaced.match(/needle/g) ?? []).length,
});
check("exactly three replacements, and no needle left", !replaced.includes("needle") && (replaced.match(/pin/g) ?? []).length === 3, {
  pins: (replaced.match(/pin/g) ?? []).length,
});
await undo();
const afterUndo = await bufferText();
check("one Ctrl+Z restores the original exactly", afterUndo === ORIGINAL, {
  length: afterUndo.length,
  expected: ORIGINAL.length,
});

// 6. Case sensitivity: Aa and Alt+C. "NEEDLE" finds nothing while the search is case sensitive and
//    everything once it is not.
await press("Control+f");
await press("Alt+c");
const cased = await find();
check("Alt+C turns case sensitivity on", widget(cased)?.case === true, widget(cased)?.case);
check("a case-sensitive search of the widget's own query still finds all three", widget(cased)?.count === 3, widget(cased)?.count);
for (let i = 0; i < "needle".length; i += 1) await press("Backspace", 80);
const emptied = await find();
check(
  "an emptied query matches nothing and highlights nothing",
  widget(emptied)?.count === 0 && widget(emptied)?.matches?.length === 0 && widget(emptied)?.query === "",
  widget(emptied),
);
const emptyShot = await shot();
check(
  "an empty query is not 'match everything': no highlight is drawn",
  ink(emptyShot, MATCH, VISIBLE) === 0 && ink(emptyShot, MATCH_CURRENT, VISIBLE) === 0,
);
await type("NEEDLE");
const upper = await find();
check("with case sensitivity on, an upper-case query finds nothing", widget(upper)?.count === 0, widget(upper)?.count);
await press("Alt+c");
const unfolded = await find();
check("Alt+C turns it off again and the matches come back", widget(unfolded)?.case === false && widget(unfolded)?.count === 3, widget(unfolded));

// 7. The actions are mouse targets too, not only accelerators: the Aa toggle and the Replace All
//    button are clicked where they are drawn.
// Ctrl+H, because the widget was closed in find mode at the end of the last section: the replace
// row, and with it the two buttons, only exists in replace mode.
await press("Control+h");
const backInReplace = await find();
check("Ctrl+H reopens the find-mode widget in replace mode, on the same search", widget(backInReplace)?.mode === "replace" && widget(backInReplace)?.query === "NEEDLE", widget(backInReplace));
const toggleAt = { x: WIDGET.left + WIDGET.width - WIDGET.pad - 10, y: WIDGET.top + 18 };
await page.mouse.click(toggleAt.x, toggleAt.y);
await page.waitForTimeout(250);
const clickedCase = await find();
check("a click on the Aa toggle turns case sensitivity on", widget(clickedCase)?.case === true, widget(clickedCase)?.case);
await page.mouse.click(toggleAt.x, toggleAt.y);
await page.waitForTimeout(250);
for (let i = 0; i < "NEEDLE".length; i += 1) await press("Backspace", 80);
await type("needle");
const beforeClick = await find();
check("the widget is in replace mode with a query and a replace text", widget(beforeClick)?.mode === "replace" && widget(beforeClick)?.count === 3, widget(beforeClick));
await press("Tab");
const span = buttonSpan(await shot());
check(
  "the replace row draws its two action buttons: a filled row more than 150px wide",
  span !== null && span.width > 150,
  span,
);
// The left edge is inside Replace, the right edge inside Replace All. Two clicks, two different
// amounts of text rewritten, is what proves the row has two targets and not one.
if (span) {
  await page.mouse.click(span.left + 12, span.y);
  await page.waitForTimeout(300);
}
const clickedOne = await find();
check("a click at the row's left button replaces the one current match", widget(clickedOne)?.count === 2, widget(clickedOne)?.count);
if (span) {
  await page.mouse.click(span.right - 12, span.y);
  await page.waitForTimeout(300);
}
const clickedAll = await find();
check("a click at the row's right button runs Replace All", widget(clickedAll)?.count === 0, widget(clickedAll));
await press("Escape");
const clickedText = await bufferText();
check("the two clicks rewrote every match", clickedText === expectedAll, {
  pins: (clickedText.match(/pin/g) ?? []).length,
  needles: (clickedText.match(/needle/g) ?? []).length,
});
await undo();
const oneEditBack = await bufferText();
check(
  "each action is its own undo step: one Ctrl+Z puts back the one the Replace button changed",
  oneEditBack === `${ORIGINAL.slice(0, matches[0])}pin${ORIGINAL.slice(matches[0] + 6)}`,
  oneEditBack.length,
);
await undo();
const clickedUndone = await bufferText();
check("and a second Ctrl+Z restores the original", clickedUndone === ORIGINAL, clickedUndone.length);

// 8. Escape leaves the editor with the keyboard, and the widget with nothing on it.
await press("Escape");
const done = await find();
check("Escape closes it again", done?.open === false, done);
const finalShot = await shot();
check("nothing of the widget is left on the canvas", ink(finalShot, WIDGET_BG, WIDGET_BOX) === 0);
check("no console errors", errors.length === 0, errors);

await browser.close();
console.log(
  JSON.stringify(
    {
      canvasMs,
      matches,
      thirdLine: needlesLine(matches[2]),
      currentMatchPixels: currentRow,
      otherMatchPixels: otherRow,
      countInk: countInk.length,
      failures,
      errors,
    },
    null,
    2,
  ),
);
process.exit(failures.length === 0 && errors.length === 0 ? 0 : 1);
