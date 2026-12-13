// Checks the pointer's shape over every surface of the spike: the cursor CSS each part of the
// workbench asks for, read back from the page.
//
//   node web/tools/probe-pointer.mjs http://127.0.0.1:8083/ /tmp
//
// A canvas has no DOM to inspect, but the cursor is not painted on it: `gpui_web` implements
// `Platform::set_cursor_style` by writing the CSS `cursor` of the document's body
// (gpui_web/src/platform.rs), and the canvas inherits it, so `getComputedStyle(canvas).cursor` is
// the shape the browser would show. GPUI resolves the style per hitbox: an element's `.cursor_*`
// builder records a request for its own box, the deepest element under the pointer wins, and a
// pointer with no such element gets `CursorStyle::Arrow` - `default`. So this probe hovers a
// point and reads what the page reports.
//
// Where each shape comes from, in upstream/src/vs:
//   - editor text, `text` (IBeam): base/browser/ui/mouseCursor/mouseCursor.css
//     `.monaco-mouse-cursor-text { cursor: text }`, which viewLines.ts puts on the lines.
//   - gutter, `default`: editor/browser/viewParts/lineNumbers/lineNumbers.css.
//   - tabs and the strip's own background, `pointer`: workbench/browser/parts/editor/media/
//     editortabscontrol.css `.title` and multieditortabscontrol.css `.tab`.
//   - explorer rows, `pointer`: base/browser/ui/list/list.css
//     `.monaco-list.mouse-support .monaco-list-row`.
//   - activity bar and status-bar entries, `pointer`: base/browser/ui/actionbar/actionbar.css
//     `.action-item`; an entry with no action keeps the part's `default` (statusbarpart.css).
//   - quick pick rows, `pointer` and its input, `text`: list.css and an `<input>`'s own default.
//   - context-menu rows, `pointer` when enabled: platform/actionWidget/browser/actionWidget.css.
//   - the scrollbar thumb, `grab`, and `grabbing` while it is dragged: the one place this port
//     does not follow upstream, whose scrollbars.css sets no cursor on the track or the slider,
//     so VS Code's own thumb is an arrow. A bar in a browser that can be dragged is `grab`.
//   - everything else - the empty editor, the status bar, the title bar - `default`: upstream
//     sets no cursor, and GPUI answers `CursorStyle::Arrow`.
import fs from "node:fs";
import path from "node:path";
import { chromium } from "playwright";

const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const out = process.argv[3] ?? "/tmp";

// The layout, in CSS pixels at deviceScaleFactor 1: a 26px title bar, the 48px activity bar and
// the 190px explorer put the tab strip at x=238 in the 30px band under the title; the editor
// starts at y=56 with 20px rows; the status bar is the 22px band at y=738.
const TITLE_BAR = { x: 500, y: 12 };
const TAB = { x: 250, y: 40 };
const TAB_CLOSE_X = 318;
const STRIP_BACKGROUND = { x: 900, y: 40 };
const ACTIVITY = { x: 24, y: 46 };
const ACTIVITY_IDLE = { x: 24, y: 134 };
const FILE_ROW0 = { x: 120, y: 85 };
const EDITOR = { x: 500, y: 300 };
const GUTTER = { x: 244, y: 66 };
const STATUS = { x: 300, y: 746 };
// The quick pick: a 559px panel centred over the editor, its input 28px tall and its rows 22px.
const PALETTE_INPUT = { x: 300, y: 63 };
const PALETTE_ROW0 = { x: 300, y: 88 };
// A context menu opens at the pointer, with a 4px pad and 22px rows.
const MENU_ROW0_X = 272;
const MENU_ROW0_Y = 55;
const SCROLLBAR_X = 993;
const WIDTH = 1000;

/// A 200-line buffer, pasted in: the scrollbar only exists once the buffer is taller than the
/// viewport, which is how probe-scroll gets one too.
const TALL = Array.from({ length: 200 }, (_, line) => `line ${String(line + 1).padStart(3, "0")} of the tall buffer`).join("\n") + "\n";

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
const context = await browser.newContext({ viewport: { width: WIDTH, height: 760 }, deviceScaleFactor: 1 });
await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: new URL(url).origin });
const page = await context.newPage();
// The scrollbar's geometry comes from the seam `editor.rs` publishes: the thumb's top and length
// are drawn from it, and a probe should hover what the spike drew rather than a guess.
await page.addInitScript(() => {
  globalThis.__rscodeScrollSink = (state) => {
    globalThis.__rscodeScroll = state;
  };
  globalThis.__rscodeTabSink = (state) => {
    globalThis.__rscodeTabs = state;
  };
});
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

const started = Date.now();
await page.goto(url, { waitUntil: "load", timeout: 120000 });
// The start screen is an overlay the page shows when the browser has a folder picker; a headless
// Chromium has the function but no dialog, so pick browser storage.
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

const shots = [];
async function shoot(name) {
  const file = path.join(out, `pointer-${name}.png`);
  await page.screenshot({ path: file });
  shots.push(file);
  return file;
}

/// The cursor the page reports with the pointer at `point`, after the frame a move needs. The
/// canvas is what is under the pointer, so its computed cursor is the shape on screen.
async function cursorAt(point, name) {
  await page.mouse.move(point.x, point.y);
  await page.waitForTimeout(260);
  const style = await page.evaluate(() => {
    const canvas = document.querySelector("canvas");
    return {
      canvas: canvas ? getComputedStyle(canvas).cursor : null,
      body: document.body.style.cursor,
    };
  });
  if (name) await shoot(name);
  return style;
}
const is = (name, point, expected, label) =>
  cursorAt(point, name).then((style) => {
    check(label, style.canvas === expected, `the pointer is "${style.canvas}", expected "${expected}"`);
    check(`${label} (body)`, style.body === expected, `the body carries "${style.body}", expected "${expected}"`);
    return style.canvas;
  });

const press = async (key, wait = 350) => {
  await page.keyboard.press(key);
  await page.waitForTimeout(wait);
};
const scrollState = () => page.evaluate(() => globalThis.__rscodeScroll ?? null);

// The editor's own surfaces.
await is("editor", EDITOR, "text", "an IBeam over the editor's text");
await is("gutter", GUTTER, "default", "the gutter keeps the arrow");
await is("strip", STRIP_BACKGROUND, "pointer", "a pointing hand over the tab strip's background");
await is("tab", TAB, "pointer", "a pointing hand over a tab");
await is("tab-close", { x: TAB_CLOSE_X, y: TAB.y }, "pointer", "a pointing hand over a tab's close button");

// The explorer and the activity bar.
await is("explorer-row", FILE_ROW0, "pointer", "a pointing hand over an explorer row");
await is("activity", ACTIVITY, "pointer", "a pointing hand over an activity-bar icon");
await is(
  "activity-idle",
  ACTIVITY_IDLE,
  "default",
  "an activity-bar cell with no command keeps the arrow (actionbar.css `.action-item.disabled`)",
);

// The chrome that is not a control.
await is("title-bar", TITLE_BAR, "default", "the arrow over the title bar");
await is("status-bar", STATUS, "default", "the arrow over the status bar");

// The quick pick, and the menu bar's own popup.
await press("Control+Shift+KeyP");
await is("palette-row", PALETTE_ROW0, "pointer", "a pointing hand over a quick-pick row");
await is("palette-input", { x: PALETTE_INPUT.x, y: PALETTE_INPUT.y }, "text", "an IBeam over the quick input's field");
await press("Escape");

await page.mouse.click(TAB.x, TAB.y, { button: "right" });
await page.waitForTimeout(350);
await is("menu-row", { x: MENU_ROW0_X, y: MENU_ROW0_Y }, "pointer", "a pointing hand over a context menu's row");
await shoot("menu");
await press("Escape");

// The scrollbar. A tall buffer arrives by paste, which is how a user gets one into the spike,
// and a press on the track puts the thumb in the middle of the track: the paste leaves the view
// at the bottom of the buffer, where the thumb can only be dragged up.
await page.mouse.click(EDITOR.x, EDITOR.y);
await page.waitForTimeout(250);
await page.keyboard.press("Control+KeyA");
await page.evaluate((text) => navigator.clipboard.writeText(text), TALL);
await page.waitForTimeout(150);
await press("Control+KeyV", 500);
await page.mouse.click(SCROLLBAR_X, 556);
await page.waitForTimeout(400);
const scroll = await scrollState();
const bar = scroll?.scrollbar;
check("scrollbar", bar?.needed === true, `the pasted buffer draws no scrollbar: ${JSON.stringify(bar)}`);
const thumbY = bar ? Math.round(56 + bar.thumbTop + bar.thumb / 2) : 0;
check(
  "scrollbar thumb",
  bar !== undefined && thumbY > 100 && thumbY < 700,
  `the thumb is at y=${thumbY}, outside the editor`,
);
if (!bar) {
  await browser.close();
  process.exit(1);
}
// A press on the track jumped to the pointer, so the thumb is where it was pressed: the track is
// the arrow above and below it, the thumb is the open hand.
await is("scrollbar-track", { x: SCROLLBAR_X, y: 100 }, "default", "the arrow over the scrollbar's track");
await is("scrollbar-thumb", { x: SCROLLBAR_X, y: thumbY }, "grab", "an open hand over the scrollbar's thumb");

// Hold the thumb and drag it down: `grabbing` while it is held, `grab` again once it is let go.
// The thumb follows the pointer, so the pointer stays over it, and the view scrolls the lines the
// distance is worth. A press re-renders the thumb in its active colour and the cursor follows the
// frame after it, so the last move is a small one that only asks for the frame the drag drew.
await page.mouse.move(SCROLLBAR_X, thumbY);
await page.waitForTimeout(200);
await page.mouse.down();
await page.mouse.move(SCROLLBAR_X, thumbY + 40, { steps: 10 });
await page.waitForTimeout(300);
await page.mouse.move(SCROLLBAR_X, thumbY + 42);
const held = await cursorAt({ x: SCROLLBAR_X, y: thumbY + 42 }, "scrollbar-dragging");
const dragged = await scrollState();
check("scrollbar drag", held.canvas === "grabbing", `the pointer is "${held.canvas}" while the thumb is dragged, expected "grabbing"`);
check(
  "scrollbar drag",
  (dragged?.scrollTop ?? 0) > (scroll?.scrollTop ?? 0),
  `the thumb did not scroll: ${scroll?.scrollTop} then ${dragged?.scrollTop}`,
);
await page.mouse.up();
await page.waitForTimeout(250);
const released = await cursorAt({ x: SCROLLBAR_X, y: thumbY + 42 });
check("scrollbar drag", released.canvas === "grab", `the pointer is "${released.canvas}" after the release, expected "grab"`);

// The empty editor: closing every tab leaves an editor with no text, and the arrow.
for (let close = 0; close < 8; close += 1) {
  const tabs = await page.evaluate(() => globalThis.__rscodeTabs ?? null);
  if (!tabs || tabs.open.length === 0) break;
  await press("Control+KeyW", 200);
}
const tabs = await page.evaluate(() => globalThis.__rscodeTabs ?? null);
check("empty editor", tabs?.open.length === 0, `closing every tab left ${tabs?.open.length} open`);
await is("empty-editor", EDITOR, "default", "the arrow over the empty editor");

check("errors", errors.length === 0, `console errors: ${errors.join(" | ")}`);

console.log(
  JSON.stringify(
    {
      url,
      canvasMs,
      scroll: { top: scroll?.scrollTop, thumbTop: bar?.thumbTop, thumb: bar?.thumb, after: dragged?.scrollTop },
      shots,
      errors,
      failures,
    },
    null,
    2,
  ),
);
console.log(failures.length === 0 ? "pointer: ok" : `pointer: ${failures.length} failed`);
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
