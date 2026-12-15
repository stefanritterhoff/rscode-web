// Checks the viewport: the wheel, the vertical scrollbar, the scrolling keys, and the redo half of
// undo.
//
//   node web/tools/probe-scroll.mjs http://127.0.0.1:8083/
//
// A canvas has no DOM to read, so the spike mirrors the viewport into `globalThis.__rscodeScroll`
// (web/feasibility/src/editor.rs, `publish_scroll`): the first visible line, how many rows the viewport
// draws, the buffer's line count, the caret, the two undo stack sizes and the scrollbar's geometry.
// The rows and the thumb are asserted on pixels, because a scroll position that no pixel moved for
// is not a scroll.
//
// What the tree says, so the numbers here are not guesses:
//
//   * `editor.scrollbar.verticalScrollbarSize` and `verticalSliderSize` default to 14, so the bar is
//     14px wide and the thumb fills it (editor/common/config/editorOptions.ts).
//   * The thumb's length is the viewport's share of the content and its position is the scroll
//     position's share, `MINIMUM_SLIDER_SIZE` 20px high (base/browser/ui/scrollbar/scrollbarState.ts).
//   * `editor.scrollbar.scrollByPage` defaults to false, so a press on the track jumps to the pointer
//     - the thumb centred on it - instead of paging; a press on the thumb drags it
//     (`getDesiredScrollPositionFromOffset`, `getDesiredScrollPositionFromDelta`).
//   * A wheel notch scrolls 50px (`SCROLL_WHEEL_SENSITIVITY`, `StandardWheelEvent` dividing the
//     browser's 120 by 120), which is 50/120 of the delta the page reports.
//   * PageUp/PageDown move the caret a page, `pageSize` = the viewport's rows - 2
//     (editor/common/cursorCommon.ts), Ctrl+Home/Ctrl+End go to the first and last line, and
//     Ctrl+Up/Ctrl+Down scroll a line and leave the caret (`editor/browser/coreCommands.ts`).
//
// The layout, in CSS pixels at deviceScaleFactor 1: the tab strip is the 30px band under the 26px
// title bar, so the editor starts at y=56 and x=238, its rows are 20px, and its right edge is at
// x=1000 where the 14px scrollbar sits (986..1000). The status bar is the 22px band at y=738.
import fs from "node:fs";
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const EDITOR_X = 238;
/// The editor's first row, under the 22px breadcrumb band (`BreadcrumbsControl.HEIGHT`).
const EDITOR_Y = 78;
const LINE_HEIGHT = 20;
const WIDTH = 1000;
const HEIGHT = 760;
/// The scrollbar: `verticalScrollbarSize`, its column, and the x whose pixels are all thumb.
const SCROLLBAR = 14;
const SCROLLBAR_LEFT = WIDTH - SCROLLBAR;
const SCROLLBAR_COLUMN = WIDTH - SCROLLBAR / 2;
/// The gutter's line numbers: left-aligned at the editor's own left edge, inside
/// `GUTTER_NUMBER_WIDTH` 52.
const GUTTER = { left: EDITOR_X + 2, width: 44 };
/// The status bar's `Ln x, Col y` cell, right of the file name and its unsaved marker.
const STATUS = { left: 300, top: 738, width: 240, height: 22 };
/// The base and hover colours of the thumb, composited onto the editor's background
/// (`scrollbarSlider.background` #797979 at 0.4 and `.hoverBackground` #646464 at 0.7).
const THUMB = [0x42, 0x42, 0x42];
const THUMB_HOVER = [0x4f, 0x4f, 0x4f];
/// A wheel notch as the page reports it, and what VS Code scrolls for one: 50px out of 120.
const WHEEL = 100;
const WHEEL_LINES = Math.trunc((Math.trunc((50 * WHEEL) / 120) / LINE_HEIGHT));

const failures = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${detail}`}`);
    failures.push(what);
  }
}

const near = (pixel, colour, tolerance) =>
  Math.abs(pixel[0] - colour[0]) + Math.abs(pixel[1] - colour[1]) + Math.abs(pixel[2] - colour[2]) <= tolerance;

/** A 200-line buffer: long enough that the viewport is a small share of it. */
const TALL = Array.from({ length: 200 }, (_, line) => `line ${String(line + 1).padStart(3, "0")} of the tall buffer`).join("\n") + "\n";

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: WIDTH, height: HEIGHT }, deviceScaleFactor: 1 });
// The tall buffer arrives by paste, which is how a user would get one into the spike.
await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: new URL(url).origin });
const page = await context.newPage();
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));
// The seams, installed before the page boots so the first frame is published into them.
await page.addInitScript(() => {
  globalThis.__rscodeScrollSink = (state) => {
    globalThis.__rscodeScroll = state;
  };
});

await page.goto(url, { waitUntil: "load", timeout: 120000 });
// A headless Chromium has the folder picker's function but no dialog, so pick browser storage; a
// page that carries none is already booting.
await Promise.race([
  page
    .waitForSelector("#store", { state: "visible", timeout: 8000 })
    .then(() => page.click("#store"))
    .catch(() => {}),
  page.waitForSelector("canvas", { timeout: 8000 }).catch(() => {}),
]);
await page.waitForSelector("canvas", { timeout: 120000 });
await page.waitForTimeout(1200);

const state = async () => {
  const published = await page.evaluate(() => globalThis.__rscodeScroll ?? null);
  return published && {
    scrollTop: published.scrollTop,
    visibleLines: published.visibleLines,
    lines: published.lines,
    caretLine: published.caretLine,
    caretColumn: published.caretColumn,
    undo: published.undo,
    redo: published.redo,
    bar: published.scrollbar,
    text: published.text,
  };
};
const menu = async () => page.evaluate(() => globalThis.__rscodeMenu ?? null);
const text = async () => (await state())?.text ?? null;

/** A screenshot, read once. */
async function shot() {
  const file = `/tmp/probe-scroll-${Math.random().toString(36).slice(2)}.png`;
  await page.screenshot({ path: file });
  return { file, image: readPng(fs.readFileSync(file)) };
}

/**
 * Where the thumb is drawn, in page pixels: the rows of the scrollbar's middle column that are
 * thumb-coloured at all - the base colour or the hover one - which is the thumb's height and top.
 */
function thumbOn(image) {
  let top = null;
  let bottom = null;
  for (let y = EDITOR_Y; y < EDITOR_Y + HEIGHT; y += 1) {
    const pixel = image.at(SCROLLBAR_COLUMN, y);
    const thumb = near(pixel, THUMB, 18) || near(pixel, THUMB_HOVER, 18);
    if (thumb) {
      if (top === null) top = y;
      bottom = y;
    } else if (top !== null) {
      break;
    }
  }
  return top === null ? null : { top: top - EDITOR_Y, size: bottom - top + 1 };
}

/** The gutter's ink, one row per viewport row: which line numbers are drawn where. */
function gutterInk(image, rows) {
  const mask = [];
  for (let row = 0; row < rows; row += 1) {
    const line = [];
    for (let x = GUTTER.left; x < GUTTER.left + GUTTER.width; x += 1) {
      const [r, g, b] = image.at(x, EDITOR_Y + row * LINE_HEIGHT + LINE_HEIGHT / 2);
      line.push(r + g + b > 220 ? 1 : 0);
    }
    mask.push(line.join(""));
  }
  return mask;
}

/** The status bar's pixels, as one string, so two frames can be compared. */
function statusBand(image) {
  const pixels = [];
  for (let y = STATUS.top; y < STATUS.top + STATUS.height; y += 1) {
    for (let x = STATUS.left; x < STATUS.left + STATUS.width; x += 1) {
      pixels.push(image.at(x, y).join(","));
    }
  }
  return pixels.join(" ");
}

/** The taller of the gutter's two colours per row - the caret's line is `FG_DIM` (0x858585), the
 * rest `FG_GUTTER` (0x6e7681) - counted as "neutral and bright" so antialiasing cannot decide it. */
function emphasizedRows(image, rows) {
  const emphasized = [];
  for (let row = 0; row < rows; row += 1) {
    let neutral = 0;
    for (let x = GUTTER.left; x < GUTTER.left + GUTTER.width; x += 1) {
      for (let y = EDITOR_Y + row * LINE_HEIGHT; y < EDITOR_Y + (row + 1) * LINE_HEIGHT; y += 1) {
        const [r, g, b] = image.at(x, y);
        if (r >= 120 && Math.abs(r - b) <= 4 && Math.abs(r - g) <= 4) neutral += 1;
      }
    }
    emphasized.push(neutral);
  }
  return emphasized;
}

// The nine-line default file has nothing to scroll, so the first check is that the bar is absent -
// a scrollbar over a file that fits is not what VS Code draws - and then the tall buffer arrives.
const empty = await state();
check("the page publishes the viewport's state", empty !== null, "globalThis.__rscodeScroll is unset");
if (empty === null) {
  console.log(JSON.stringify({ failures, errors }, null, 2));
  await browser.close();
  process.exit(1);
}
const original = empty.text;
check(
  "no scrollbar over a file that fits the viewport",
  empty.bar.needed === false && empty.lines <= empty.visibleLines,
  `${empty.lines} lines in ${empty.visibleLines} rows, needed ${empty.bar.needed}`,
);
const beforePaste = await shot();
check("nothing thumb-shaped is drawn while it fits", thumbOn(beforePaste.image) === null, JSON.stringify(thumbOn(beforePaste.image)));

await page.evaluate((pasted) => navigator.clipboard.writeText(pasted), TALL);
await page.mouse.click(400, 100);
await page.waitForTimeout(200);
await page.keyboard.press("Control+a");
await page.waitForTimeout(150);
await page.keyboard.press("Control+v");
await page.waitForTimeout(700);
let current = await state();
check(
  "the 200-line paste replaced the buffer as one edit",
  current.text === TALL && current.lines === 201 && current.undo === 1 && current.redo === 0,
  `${current.lines} lines, undo ${current.undo}, redo ${current.redo}`,
);
const visible = current.visibleLines;
const maxScroll = current.lines - visible;
check("the caret's line was revealed at the bottom", current.scrollTop === maxScroll, `${current.scrollTop} of ${maxScroll}`);

// A pixel of the editor at rest, for the checks that the pointer never leaves the view alone.
const atBottom = await state();
check(
  "the thumb ends where the track ends at the last line",
  (() => {
    const bar = atBottom.bar;
    return Math.abs(bar.thumbTop + bar.thumb - bar.track) <= 1;
  })(),
  JSON.stringify(atBottom.bar),
);

// 1. The wheel scrolls by lines and the rows move with it.
await page.mouse.move(500, 300);
const beforeWheel = await shot();
await page.mouse.wheel(0, -WHEEL);
await page.waitForTimeout(350);
const afterWheel = await state();
check(
  `the wheel up ${WHEEL}px scrolls ${WHEEL_LINES} lines back`,
  afterWheel.scrollTop === atBottom.scrollTop - WHEEL_LINES,
  `${atBottom.scrollTop} -> ${afterWheel.scrollTop}, expected ${atBottom.scrollTop - WHEEL_LINES}`,
);
check(
  "the wheel leaves the caret where it was",
  afterWheel.caretLine === atBottom.caretLine && afterWheel.text === TALL,
  `${atBottom.caretLine} -> ${afterWheel.caretLine}`,
);
const afterWheelShot = await shot();
const rowsBefore = gutterInk(beforeWheel.image, visible);
const rowsAfter = gutterInk(afterWheelShot.image, visible);
// Scrolling back by two lines moves the text down by two rows, so every row now shows the line
// that was two rows further down before the wheel.
const moved = rowsAfter.slice(WHEEL_LINES);
const unmoved = moved.filter((line, row) => line !== rowsBefore[row]);
check(
  "the rows moved up with the wheel: every row shows the line that was under it",
  unmoved.length === 0 && moved.length === visible - WHEEL_LINES,
  `${unmoved.length} of ${moved.length} rows differ from the row ${WHEEL_LINES} further down`,
);
const statusBefore = statusBand(beforeWheel.image);
const statusAfter = statusBand(afterWheelShot.image);
check(
  "the status bar is unchanged by a scroll: the caret did not move",
  statusBefore === statusAfter,
  "the position cell changed while only the view moved",
);

// 2. The thumb's length is the viewport's share of the buffer and its position is the scroll
// position's share, in the seam and in pixels alike.
const thumb = thumbOn(afterWheelShot.image);
const bar = afterWheel.bar;
const expectedThumb = Math.max(20, Math.floor((bar.track * bar.track) / (afterWheel.lines * LINE_HEIGHT)));
check(
  "the thumb is the viewport's share of the buffer",
  Math.abs(bar.thumb - expectedThumb) <= 1 && Math.abs(thumb.size - expectedThumb) <= 2,
  `seam ${bar.thumb}, pixels ${thumb?.size}, expected ${expectedThumb}`,
);
const expectedTop = Math.round((bar.track - bar.thumb) * (afterWheel.scrollTop / maxScroll));
check(
  "the thumb's position is the scroll position's share of the track",
  Math.abs(bar.thumbTop - expectedTop) <= 1 && Math.abs(thumb.top - expectedTop) <= 2,
  `seam ${bar.thumbTop}, pixels ${thumb?.top}, expected ${expectedTop}`,
);
check(
  "the thumb is 14px wide, at the editor's right edge, with no gaps in its column",
  near(afterWheelShot.image.at(SCROLLBAR_LEFT + 2, EDITOR_Y + expectedTop + 4), THUMB, 18) &&
    near(afterWheelShot.image.at(WIDTH - 2, EDITOR_Y + expectedTop + 4), THUMB, 18) &&
    near(afterWheelShot.image.at(WIDTH - 2, EDITOR_Y + expectedTop + bar.thumb - 6), THUMB, 18),
  JSON.stringify(afterWheelShot.image.at(WIDTH - 2, EDITOR_Y + expectedTop + 4)),
);

// 3. PageUp and PageDown move the caret a page, and the view reveals it there.
await page.keyboard.press("Control+Home");
await page.waitForTimeout(300);
current = await state();
check("Ctrl+Home puts the caret on the first line and the view at the top", current.caretLine === 0 && current.scrollTop === 0, `${current.caretLine}, ${current.scrollTop}`);
const statusAtTop = statusBand((await shot()).image);
const pageSize = visible - 2;
await page.keyboard.press("PageDown");
await page.waitForTimeout(300);
const onePage = await state();
check(
  `PageDown moves the caret ${pageSize} lines, two short of the viewport`,
  onePage.caretLine === pageSize,
  `${onePage.caretLine}, expected ${pageSize}`,
);
await page.keyboard.press("PageDown");
await page.waitForTimeout(300);
const twoPages = await state();
check(
  "the second PageDown lands the caret a page on, with its row at the bottom of the view",
  twoPages.caretLine === 2 * pageSize && twoPages.scrollTop === 2 * pageSize + 1 - visible,
  `caret ${twoPages.caretLine}, scrollTop ${twoPages.scrollTop}, expected ${2 * pageSize + 1 - visible}`,
);
await page.keyboard.press("Control+End");
await page.waitForTimeout(300);
const bottom = await state();
check(
  "Ctrl+End puts the caret on the last line and the view at the bottom",
  bottom.caretLine === bottom.lines - 1 && bottom.scrollTop === maxScroll,
  `caret ${bottom.caretLine} of ${bottom.lines - 1}, scrollTop ${bottom.scrollTop} of ${maxScroll}`,
);
const bottomShot = await shot();
const statusAtEnd = statusBand(bottomShot.image);
check(
  "the status bar moved with the caret",
  statusAtEnd !== statusAtTop,
  `the position cell is unchanged from \"Ln 1\" to \"Ln ${bottom.lines}\"`
);
const emphasized = emphasizedRows(bottomShot.image, visible);
const caretRow = bottom.caretLine - bottom.scrollTop;
check(
  "the gutter emphasizes the caret's own row after the view moved",
  emphasized[caretRow] > Math.max(...emphasized.filter((_, row) => row !== caretRow)) + 20,
  `row ${caretRow}: ${emphasized[caretRow]} px of the bright colour, the rest ${Math.max(...emphasized.filter((_, row) => row !== caretRow))}`,
);

// 4. Ctrl or Cmd with Up and Down scroll a line and leave the caret alone.
const beforeLine = await state();
await page.keyboard.press("Control+ArrowUp");
await page.waitForTimeout(300);
const lineUp = await state();
check(
  "Ctrl+Up scrolls one line and leaves the caret where it was",
  lineUp.scrollTop === beforeLine.scrollTop - 1 && lineUp.caretLine === beforeLine.caretLine,
  `scrollTop ${beforeLine.scrollTop} -> ${lineUp.scrollTop}, caret ${beforeLine.caretLine} -> ${lineUp.caretLine}`,
);

// 5. A scroll stays inside the buffer at both ends.
await page.mouse.move(500, 300);
await page.mouse.wheel(0, 6 * WHEEL);
await page.waitForTimeout(400);
const stayedLow = await state();
check(
  "the wheel at the last line stops there: the last line ends at the bottom",
  stayedLow.scrollTop === maxScroll,
  `${stayedLow.scrollTop} of ${maxScroll}`,
);
const lowShot = await shot();
const lowThumb = thumbOn(lowShot.image);
check(
  "at the last line the thumb's bottom edge is the track's bottom edge",
  Math.abs(lowThumb.top + lowThumb.size - visible * LINE_HEIGHT) <= 2,
  `${lowThumb.top}+${lowThumb.size} of ${visible * LINE_HEIGHT}`,
);
await page.mouse.wheel(0, -600 * WHEEL);
await page.waitForTimeout(400);
const stayedHigh = await state();
check("the wheel at the first line stops there", stayedHigh.scrollTop === 0, `${stayedHigh.scrollTop}`);
const highShot = await shot();
const highThumb = thumbOn(highShot.image);
check("at the first line the thumb's top edge is above the track's first row", highThumb.top <= 1, `${highThumb?.top}`);

// 6. A press on the track jumps to the pointer, the way `scrollByPage: false` does, and the press
// does not put the caret under the pointer.
const beforePress = await state();
const pressY = EDITOR_Y + 500;
await page.mouse.click(SCROLLBAR_COLUMN, pressY);
await page.waitForTimeout(400);
const pressed = await state();
const ratio = (pressed.bar.track - pressed.bar.thumb) / ((pressed.lines * LINE_HEIGHT) - visible * LINE_HEIGHT);
const expectedJump = Math.round((pressY - EDITOR_Y - pressed.bar.thumb / 2) / ratio / LINE_HEIGHT);
check(
  "a press on the track jumps so the thumb is centred on the pointer",
  Math.abs(pressed.scrollTop - expectedJump) <= 2,
  `${pressed.scrollTop}, expected ${expectedJump}`,
);
check(
  "the press on the scrollbar left the caret alone",
  pressed.caretLine === beforePress.caretLine && pressed.text === TALL,
  `${beforePress.caretLine} -> ${pressed.caretLine}`,
);
const pressShot = await shot();
const pressThumb = thumbOn(pressShot.image);
check(
  "the thumb is drawn centred on the press",
  Math.abs(pressThumb.top + pressThumb.size / 2 - (pressY - EDITOR_Y)) <= 3,
  `thumb ${pressThumb.top}..${pressThumb.top + pressThumb.size}, press at ${pressY - EDITOR_Y}`,
);

// 7. Dragging the thumb scrolls, by the distance the pointer travels over the thumb's ratio.
const thumbMid = EDITOR_Y + pressed.bar.thumbTop + pressed.bar.thumb / 2;
await page.mouse.move(SCROLLBAR_COLUMN, thumbMid);
await page.mouse.down();
await page.waitForTimeout(150);
const grabbed = await shot();
check(
  "holding the thumb paints it in the active colour",
  near(grabbed.image.at(SCROLLBAR_COLUMN, Math.round(thumbMid)), [0x5e, 0x5e, 0x5e], 18),
  JSON.stringify(grabbed.image.at(SCROLLBAR_COLUMN, Math.round(thumbMid))),
);
await page.mouse.move(SCROLLBAR_COLUMN, thumbMid + 100, { steps: 10 });
await page.waitForTimeout(250);
await page.mouse.up();
await page.waitForTimeout(300);
const dragged = await state();
const expectedDrag = pressed.scrollTop + Math.round(100 / ratio / LINE_HEIGHT);
check(
  "dragging the thumb 100px scrolls the lines that distance is worth",
  Math.abs(dragged.scrollTop - expectedDrag) <= 2,
  `${pressed.scrollTop} -> ${dragged.scrollTop}, expected ${expectedDrag}`,
);
await page.mouse.move(500, 300);
await page.waitForTimeout(250);
const draggedShot = await shot();
const draggedThumb = thumbOn(draggedShot.image);
check(
  "the thumb followed the pointer down",
  Math.abs(draggedThumb.top - (thumbOn(pressShot.image).top + 100)) <= 3,
  `${thumbOn(pressShot.image).top} -> ${draggedThumb.top}`,
);
check(
  "the thumb is back to its idle colour after the release",
  near(draggedShot.image.at(SCROLLBAR_COLUMN, EDITOR_Y + draggedThumb.top + dragged.bar.thumb - 8), THUMB, 18),
  JSON.stringify(draggedShot.image.at(SCROLLBAR_COLUMN, EDITOR_Y + draggedThumb.top + dragged.bar.thumb - 8)),
);

// 8. The redo half of undo. The buffer is walked back to the file the tall paste replaced first,
// so the paste this section undoes puts *different* text back and "exactly the text undo removed"
// is an equality rather than a shape.
await page.mouse.move(500, 300);
let walked = 0;
while ((await state()).text !== original && walked < 24) {
  await page.keyboard.press("Control+z");
  await page.waitForTimeout(200);
  walked += 1;
}
const back = await state();
check(
  "undo walks the buffer back to the file the tall paste replaced",
  back.text === original,
  `${walked} undos, ${back.text?.slice(0, 30)}…`,
);
check("the run of undos left a redo branch to drop", back.redo > 0, `redo ${back.redo}`);
await page.keyboard.press("Control+a");
await page.waitForTimeout(150);
await page.keyboard.press("Control+v");
await page.waitForTimeout(700);
const pasted = await state();
check(
  "a select-all-and-replace is one undo step and drops the redo branch",
  pasted.text === TALL && pasted.undo === back.undo + 1 && pasted.redo === 0,
  `${pasted.lines} lines, undo ${back.undo} -> ${pasted.undo}, redo ${pasted.redo}`,
);
await page.keyboard.press("Control+z");
await page.waitForTimeout(300);
const undone = await state();
check(
  "undo restores the buffer the paste replaced",
  undone.text === original,
  `${undone.text?.slice(0, 40)}…`,
);
check(
  "the undone edit is on the redo side and off the undo side",
  undone.redo === 1 && undone.undo === back.undo,
  `undo ${undone.undo}, redo ${undone.redo}`,
);
await page.keyboard.press("Control+Shift+z");
await page.waitForTimeout(300);
const redone = await state();
check("Ctrl+Shift+Z re-applies exactly the text undo removed", redone.text === TALL, `${redone.text?.slice(0, 40)}…`);
check(
  "the redo emptied the redo side and put the step back on undo",
  redone.redo === 0 && redone.undo === pasted.undo,
  `undo ${redone.undo}, redo ${redone.redo}`,
);
await page.keyboard.press("Control+z");
await page.waitForTimeout(300);
check("a second undo takes the same text away again", (await state()).text === original);
await page.keyboard.press("Control+y");
await page.waitForTimeout(300);
const redoneAgain = await state();
check("Ctrl+Y redoes as well as Ctrl+Shift+Z", redoneAgain.text === TALL, `${redoneAgain.text?.slice(0, 40)}…`);

// An edit after an undo drops the redo branch, and the menu's Redo row follows it.
await page.keyboard.press("Control+z");
await page.waitForTimeout(300);
check("undo after a redo goes back again", (await state()).text === original);
await page.mouse.click(400, 300, { button: "right" });
await page.waitForTimeout(400);
const menuWithRedo = await menu();
const redoRow = (state) => (state?.rows ?? []).find((row) => row.label === "Redo");
check(
  "the editor menu's Redo row is enabled while an undo can be given back",
  redoRow(menuWithRedo)?.enabled === true,
  JSON.stringify(redoRow(menuWithRedo)),
);
await page.keyboard.press("Escape");
await page.waitForTimeout(250);
await page.keyboard.type("X");
await page.waitForTimeout(300);
const typed = await state();
check("typing after an undo appends to the restored text", typed.text === original + "X", `${typed.text?.slice(-6)}`);
check("a fresh edit clears the redo side", typed.redo === 0, `redo ${typed.redo}`);
await page.mouse.click(400, 300, { button: "right" });
await page.waitForTimeout(400);
check(
  "the editor menu's Redo row is greyed once the redo side is empty",
  redoRow(await menu())?.enabled === false,
  JSON.stringify(redoRow(await menu())),
);
await page.keyboard.press("Escape");
await page.waitForTimeout(250);
await page.keyboard.press("Control+Shift+z");
await page.waitForTimeout(300);
check("a redo with nothing to redo changes nothing", (await state()).text === original + "X");

// Undo, and redo through the menu's row, which is the entry point the row claims to be.
await page.keyboard.press("Control+z");
await page.waitForTimeout(300);
check("undo takes the typed character away", (await state()).text === original);
await page.mouse.click(400, 300, { button: "right" });
await page.waitForTimeout(400);
const rows = (await menu())?.rows ?? [];
const redoAt = rows.findIndex((row) => row.label === "Redo");
for (let step = 0; step < 20; step += 1) {
  const selected = (await menu())?.selected;
  if (selected === "Redo") break;
  await page.keyboard.press("ArrowDown");
  await page.waitForTimeout(120);
}
check("Up/Down reach the Redo row once it can run", (await menu())?.selected === "Redo", `selected ${(await menu())?.selected} of ${JSON.stringify(rows.map((row) => row.label ?? "-"))}`);
await page.keyboard.press("Enter");
await page.waitForTimeout(350);
check("the menu's Redo row runs the same redo the keys do", (await state()).text === original + "X", `${(await state()).text?.slice(-6)}`);

// 9. A Replace All is one undo step, and now one redo step too: probe-find's case.
await page.keyboard.press("Control+z");
await page.waitForTimeout(250);
await page.keyboard.press("Control+a");
await page.waitForTimeout(150);
await page.keyboard.press("Control+v");
await page.waitForTimeout(700);
const beforeReplace = await state();
check("the tall buffer is back for the replace test", beforeReplace.text === TALL, `${beforeReplace.lines} lines`);
await page.keyboard.press("Control+h");
await page.waitForTimeout(400);
await page.keyboard.type("of the tall");
await page.waitForTimeout(300);
await page.keyboard.press("Tab");
await page.waitForTimeout(200);
await page.keyboard.type("OF THE TALL");
await page.waitForTimeout(300);
const undoBeforeReplace = (await state()).undo;
await page.keyboard.press("Control+Alt+Enter");
await page.waitForTimeout(600);
const replaced = await state();
check(
  "Replace All replaced every line and added one undo step",
  replaced.text === TALL.replaceAll("of the tall", "OF THE TALL") && replaced.undo === undoBeforeReplace + 1,
  `${replaced.undo - undoBeforeReplace} undo steps, ${replaced.text?.split("OF THE TALL").length - 1} replacements`,
);
await page.keyboard.press("Escape");
await page.waitForTimeout(250);
await page.keyboard.press("Control+z");
await page.waitForTimeout(350);
check("one Ctrl+Z after Replace All restores the whole buffer", (await state()).text === beforeReplace.text);
await page.keyboard.press("Control+Shift+z");
await page.waitForTimeout(350);
check("and one redo puts every replacement back", (await state()).text === replaced.text);

check("the page logged no errors", errors.length === 0, JSON.stringify(errors));
console.log(
  JSON.stringify(
    {
      wheelLines: WHEEL_LINES,
      visibleLines: visible,
      lines: (await state()).lines,
      thumb,
      failures,
      errors,
    },
    null,
    2,
  ),
);
await browser.close();
process.exit(failures.length === 0 && errors.length === 0 ? 0 : 1);
