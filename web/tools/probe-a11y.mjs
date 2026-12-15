// Checks the accessible layer: the mirrored document a screen reader reads, the announcements that
// go with it, and that neither costs the canvas a keystroke or a click.
//
//   node web/tools/probe-a11y.mjs http://127.0.0.1:8091/
//
// This probe reads the DOM, not pixels, which is the whole point of the change: a canvas has no
// document tree, so `web/feasibility/src/a11y.rs` keeps a second, invisible copy of the buffer in the
// page - a `<textarea>` over the editor's text area with the attributes upstream's editor input
// element carries (`editor/browser/controller/editContext/textArea/textAreaEditContext.ts`:
// `role="textbox"`, `aria-multiline`, `aria-roledescription="editor"`, an `aria-label` naming the
// editor) - and its `value`, `selectionStart` and `selectionEnd` are the text, the caret and the
// selection rather than painted pixels. Two `aria.ts` containers carry the announcements:
// `role="alert"` (find results, the mode change) and `aria-live="polite"` (a caret that moved, a
// file that came forward).
//
// What it proves, in the order it does it:
//   0. the surface exists with its role, its name and the position `aria-describedby` reads out;
//   1. `value` is the buffer, character for character, and the DOM selection is the caret at the
//      offset the buffer's own line and column name;
//   2. moving the caret with the keyboard moves the DOM selection, rewrites the described position
//      and announces "Line x, Column y" - the wording of upstream's `AnnounceCursorPosition`;
//   3. switching files changes both the label and the value, and announces the new file;
//   4. with screen reader optimised mode off - the default, `editor.accessibilitySupport` "auto" -
//      the surface is not in the tab order;
//   5. typing still reaches the buffer, the mirror follows it, and the mirror never holds the DOM
//      focus, so nothing was taken from the canvas;
//   6. a find announces its result the way `findWidget.ts` words it;
//   7. with the mode on the surface becomes a tab stop, focusing it and typing still types into the
//      buffer through the forwarded keystroke, and toggling the mode back leaves the tab order;
//   8. the layer is invisible and takes no pointer event: the element under the pointer in the
//      editor is still the canvas.
//
// State comes through the seams the spike already publishes - `globalThis.__rscodeScroll` (the
// buffer's text, the caret and its line and column), `globalThis.__rscodeTabs` (which file is
// active) and `globalThis.__rscodeConfig` (the settings in force) - so the DOM is checked against
// the editor rather than against a second opinion inside the probe.
import { chromium } from "playwright";

const url = process.argv[2] ?? "http://127.0.0.1:8091/";

/// The editor's own column, in CSS pixels at deviceScaleFactor 1: the 26px title bar, the 30px tab
/// strip, the 22px breadcrumb band, the 48px activity bar and the 190px explorer put the editor's
/// text area at x=238, y=78, and the 22px status bar closes it at the bottom. The mirror sits over
/// exactly that.
const VIEWPORT = { width: 1000, height: 760 };
const EDITOR = { left: 238, top: 78, bottom: 22 };
/// Where the probe clicks to put the caret in the buffer: the fourth row of the editor's grid, which
/// is line 3 of a six-line file - inside the text, so the caret lands on the line the geometry names
/// rather than being clamped to the end of a buffer shorter than the click.
const POINT = { x: 400, y: 78 + 3 * 20 + 10 };
/// The explorer's file rows: the 190px explorer sits right of the 48px activity bar, its folder row
/// starts at y=52, and the rows are 22px, so row n's middle is at 74 + 22n (the same numbers
/// `probe-tabs` clicks).
const FILE_ROW = (index) => ({ x: 88, y: 74 + 22 * index + 11 });

const failures = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${detail}`}`);
    failures.push(what);
  }
}

/** Everything the accessible layer says, plus the seams it is checked against. */
const read = (page) =>
  page.evaluate(() => {
    const text = document.getElementById("rscode-a11y-text");
    const described = document.getElementById("rscode-a11y-position");
    const regions = (kind) =>
      Array.from(document.querySelectorAll(`.rscode-a11y-region.${kind}`))
        .map((node) => node.textContent)
        .filter((message) => message.length > 0)
        .join(" | ");
    const rect = text ? text.getBoundingClientRect() : null;
    const under = document.elementFromPoint(400, 126);
    return {
      present: Boolean(text),
      tag: text ? text.tagName : null,
      role: text ? text.getAttribute("role") : null,
      multiline: text ? text.getAttribute("aria-multiline") : null,
      roledescription: text ? text.getAttribute("aria-roledescription") : null,
      label: text ? text.getAttribute("aria-label") : null,
      describedby: text ? text.getAttribute("aria-describedby") : null,
      described: described ? described.textContent : null,
      value: text ? text.value : null,
      start: text ? text.selectionStart : null,
      end: text ? text.selectionEnd : null,
      readonly: text ? text.readOnly : null,
      tabIndex: text ? text.tabIndex : null,
      hidden: text ? text.getAttribute("aria-hidden") : null,
      opacity: text ? getComputedStyle(text).opacity : null,
      pointerEvents: text ? getComputedStyle(text).pointerEvents : null,
      rect: rect
        ? {
            left: Math.round(rect.left),
            top: Math.round(rect.top),
            width: Math.round(rect.width),
            height: Math.round(rect.height),
          }
        : null,
      under: under ? under.tagName : null,
      focused: document.activeElement
        ? document.activeElement.id || document.activeElement.tagName
        : null,
      alert: regions("alert"),
      status: regions("status"),
      scroll: globalThis.__rscodeScroll ?? null,
      tabs: globalThis.__rscodeTabs ?? null,
      config: globalThis.__rscodeConfig ?? null,
    };
  });

/** The UTF-16 offset a line and character column name: JS string offsets, as the DOM counts them. */
function offsetOf(text, line, column) {
  const lines = text.split("\n");
  let offset = 0;
  for (let index = 0; index < line && index < lines.length; index += 1) {
    offset += lines[index].length + 1;
  }
  return offset + column;
}

/** The position upstream's `AnnounceCursorPosition` speaks, 1-based. */
const position = (line, column) => `Line ${line + 1}, Column ${column + 1}`;

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: VIEWPORT });
// The seams the page keeps only when a test asked for them.
await context.addInitScript(() => {
  globalThis.__rscodeScrollSink = (state) => {
    globalThis.__rscodeScroll = state;
  };
  globalThis.__rscodeTabSink = (state) => {
    globalThis.__rscodeTabs = state;
  };
});
const page = await context.newPage();
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

await page.goto(url, { waitUntil: "load", timeout: 120000 });
// The spike opens through a start screen when the browser has a folder picker and a headless one
// has no dialog to show, so the browser's own storage is the folder. A page with no start screen is
// already booting.
await Promise.race([
  page
    .waitForSelector("#store", { state: "visible", timeout: 8000 })
    .then(() => page.click("#store"))
    .catch(() => {}),
  page.waitForSelector("canvas", { timeout: 8000 }).catch(() => {}),
]);
await page.waitForSelector("canvas", { timeout: 120000 });
await page.waitForTimeout(1200);
// The caret into the buffer, through a click the canvas has to receive.
await page.mouse.click(POINT.x, POINT.y);
await page.waitForTimeout(300);

// --------------------------------------------------- 0. the surface, its role and its name
const boot = await read(page);
const file = boot.tabs?.active;
check("boot", boot.present, "no #rscode-a11y-text in the document");
check("boot", boot.tag === "TEXTAREA", `the surface is a ${boot.tag}`);
check("boot", boot.role === "textbox", `role is ${boot.role}`);
check("boot", boot.multiline === "true", `aria-multiline is ${boot.multiline}`);
check("boot", boot.roledescription === "editor", `aria-roledescription is ${boot.roledescription}`);
check("boot", file, "no active tab was published");
check(
  "boot",
  typeof boot.label === "string" && file !== undefined && boot.label.includes(file),
  `aria-label ${JSON.stringify(boot.label)} does not name ${JSON.stringify(file)}`,
);
check(
  "boot",
  boot.describedby === "rscode-a11y-position" && /^Line \d+, Column \d+$/.test(boot.described ?? ""),
  `aria-describedby is ${JSON.stringify(boot.describedby)} -> ${JSON.stringify(boot.described)}`,
);
check(
  "boot",
  boot.described === position(boot.scroll?.caretLine ?? 0, boot.scroll?.caretColumn ?? 0),
  `the described position is ${JSON.stringify(boot.described)}, the caret is at ${boot.scroll?.caretLine},${boot.scroll?.caretColumn}`,
);
check("boot", boot.readonly === true, "the mirror is editable, so the browser can drift it from the buffer");

// ------------------------------------- 1. the value is the buffer, the selection is the caret
check(
  "boot",
  boot.value === boot.scroll?.text,
  `value ${JSON.stringify(boot.value?.slice(0, 40))} is not the buffer ${JSON.stringify(boot.scroll?.text?.slice(0, 40))}`,
);
check(
  "boot",
  boot.start === boot.end &&
    boot.start === offsetOf(boot.scroll.text, boot.scroll.caretLine, boot.scroll.caretColumn),
  `selection ${boot.start}..${boot.end}, the caret is at ${offsetOf(boot.scroll.text, boot.scroll.caretLine, boot.scroll.caretColumn)}`,
);

// ------------------------------- 2. a caret that moves is a selection that moves and is announced
await page.keyboard.press("ArrowDown");
await page.keyboard.press("ArrowDown");
await page.keyboard.press("ArrowRight");
await page.keyboard.press("ArrowRight");
await page.keyboard.press("ArrowRight");
await page.waitForTimeout(350);
const moved = await read(page);
const caret = offsetOf(moved.scroll.text, moved.scroll.caretLine, moved.scroll.caretColumn);
check(
  "caret",
  moved.scroll.caretLine > boot.scroll.caretLine,
  `the caret is still on line ${moved.scroll.caretLine}, the keys did not reach the buffer`,
);
check(
  "caret",
  moved.start === caret && moved.end === caret,
  `selection ${moved.start}..${moved.end}, the buffer's caret is at ${caret}`,
);
check(
  "caret",
  moved.described === position(moved.scroll.caretLine, moved.scroll.caretColumn),
  `the described position is ${JSON.stringify(moved.described)}, the caret is at Line ${moved.scroll.caretLine + 1}, Column ${moved.scroll.caretColumn + 1}`,
);
check(
  "caret",
  moved.status.includes(position(moved.scroll.caretLine, moved.scroll.caretColumn)),
  `the polite region reads ${JSON.stringify(moved.status)}`,
);
check("caret", moved.focused !== "rscode-a11y-text", `the mirror took the DOM focus: ${moved.focused}`);

// ------------------------------------------------------ 3. a file switch relabels and retexts
await page.mouse.click(FILE_ROW(1).x, FILE_ROW(1).y);
await page.waitForTimeout(400);
const switched = await read(page);
check("switch", switched.tabs?.active !== file, `the active file is still ${file}`);
check(
  "switch",
  switched.label?.includes(switched.tabs?.active ?? ""),
  `aria-label ${JSON.stringify(switched.label)} does not name ${JSON.stringify(switched.tabs?.active)}`,
);
check(
  "switch",
  switched.value === switched.scroll?.text,
  `value ${JSON.stringify(switched.value?.slice(0, 30))} is not the buffer ${JSON.stringify(switched.scroll?.text?.slice(0, 30))}`,
);
check(
  "switch",
  switched.status.includes(switched.tabs?.active ?? "\u0000"),
  `the switch announced ${JSON.stringify(switched.status)}, expected the file name ${JSON.stringify(switched.tabs?.active)}`,
);
check("switch", switched.value !== boot.value, "the two files' texts are the same, so nothing was compared");

// --------------------------------------- 4. with the mode off the surface is not a tab stop
check("mode off", switched.tabIndex === -1, `tabIndex is ${switched.tabIndex}`);
check(
  "mode off",
  switched.config?.values?.["editor.accessibilitySupport"] === "auto",
  `editor.accessibilitySupport is ${JSON.stringify(switched.config?.values?.["editor.accessibilitySupport"])}`,
);

// ------------------------------- 5. typing still types, and the mirror follows without focus
await page.mouse.click(POINT.x, POINT.y);
await page.waitForTimeout(200);
const before = await read(page);
await page.keyboard.type("Z");
await page.waitForTimeout(400);
const typed = await read(page);
check(
  "typing",
  typed.scroll.text === before.scroll.text.slice(0, before.start) + "Z" + before.scroll.text.slice(before.start),
  `the buffer reads ${JSON.stringify(typed.scroll.text.slice(Math.max(0, before.start - 8), before.start + 8))} around the caret`,
);
check("typing", typed.value === typed.scroll.text, "the mirror did not follow the edit");
check("typing", typed.focused !== "rscode-a11y-text", `the mirror took the DOM focus: ${typed.focused}`);

// ------------------------------------------------------------ 6. a find announces its result
await page.keyboard.press("Control+f");
await page.waitForTimeout(400);
await page.keyboard.type("fn");
await page.waitForTimeout(500);
const found = await read(page);
const count = (found.scroll?.text ?? "").split("fn").length - 1;
check(
  "find",
  found.alert.includes(`found for 'fn'`),
  `the alert region reads ${JSON.stringify(found.alert)} with ${count} matches in the buffer`,
);
check(
  "find",
  /^(No results|\d+ of \d+) found for 'fn'/.test(found.alert),
  `the alert region reads ${JSON.stringify(found.alert)}`,
);
await page.keyboard.press("Escape");
await page.waitForTimeout(300);

// ------------------------ 7. screen reader optimised mode: a tab stop that keeps the keyboard
await page.keyboard.press("Alt+Shift+F1");
await page.waitForTimeout(500);
const on = await read(page);
check(
  "mode on",
  on.config?.values?.["editor.accessibilitySupport"] === "on",
  `Alt+Shift+F1 left editor.accessibilitySupport at ${JSON.stringify(on.config?.values?.["editor.accessibilitySupport"])}`,
);
check("mode on", on.tabIndex === 0, `tabIndex is ${on.tabIndex}`);
check(
  "mode on",
  on.alert.includes("Screen Reader Optimized Mode enabled."),
  `the alert region reads ${JSON.stringify(on.alert)}`,
);
// The user tabs into the mirror to read the document; the keystrokes must still reach the editor.
const beforeQ = await read(page);
const focused = await page.evaluate(() => {
  const text = document.getElementById("rscode-a11y-text");
  if (!text) return false;
  text.focus({ preventScroll: true });
  return document.activeElement === text;
});
check("mode on", focused, "the mirror could not take the DOM focus");
await page.keyboard.type("Q");
await page.waitForTimeout(500);
const forwarded = await read(page);
// The find left the match selected, so the mirror's selection covers it and a typed Q replaces it -
// the selection is real DOM state, not a painted block.
check(
  "mode on",
  beforeQ.start !== null && beforeQ.end > beforeQ.start,
  `the mirror's selection is ${beforeQ.start}..${beforeQ.end}, expected the find's match`,
);
check(
  "mode on",
  beforeQ.end !== null &&
    forwarded.scroll.text ===
      beforeQ.scroll.text.slice(0, beforeQ.start) + "Q" + beforeQ.scroll.text.slice(beforeQ.end),
  `a keystroke in the mirror put ${JSON.stringify(forwarded.scroll.text.slice(Math.max(0, beforeQ.start - 6), (beforeQ.end ?? 0) + 6))} around the selection at ${beforeQ.start}..${beforeQ.end}, expected that text with a Q typed into it`,
);
check("mode on", forwarded.value === forwarded.scroll.text, "the mirror did not follow a forwarded keystroke");
await page.keyboard.press("Alt+Shift+F1");
await page.waitForTimeout(500);
const off = await read(page);
check(
  "mode off again",
  off.config?.values?.["editor.accessibilitySupport"] === "off" &&
    off.tabIndex === -1,
  `editor.accessibilitySupport is ${JSON.stringify(off.config?.values?.["editor.accessibilitySupport"])} and tabIndex is ${off.tabIndex}`,
);
check(
  "mode off again",
  off.alert.includes("Screen Reader Optimized Mode disabled."),
  `the alert region reads ${JSON.stringify(off.alert)}`,
);

// ---------------------------------- 8. invisible, out of the pointer's way, still in the tree
check("layer", off.opacity === "0", `opacity is ${off.opacity}`);
check("layer", off.pointerEvents === "none", `pointer-events is ${off.pointerEvents}`);
check("layer", off.under === "CANVAS", `the element under the editor's pointer is ${off.under}`);
check(
  "layer",
  off.rect?.left === EDITOR.left && off.rect?.top === EDITOR.top,
  `the mirror is at ${JSON.stringify(off.rect)}, expected ${EDITOR.left},${EDITOR.top}`,
);
check(
  "layer",
  off.rect?.width === VIEWPORT.width - EDITOR.left &&
    off.rect?.height === VIEWPORT.height - EDITOR.top - EDITOR.bottom,
  `the mirror is ${JSON.stringify(off.rect)}, expected the editor's column`,
);
check("layer", off.hidden === null, `the mirror is aria-hidden=${off.hidden} while an editor is open`);
// A click in the editor's column still reaches the canvas and still places the caret, which is what
// a layer over it would take away: the row under the pointer is the fourth line of a 20px grid that
// starts at y=78.
await page.mouse.click(POINT.x, POINT.y);
await page.waitForTimeout(300);
const placed = await read(page);
check(
  "layer",
  placed.scroll?.caretLine === Math.floor((POINT.y - EDITOR.top) / 20),
  `a click at ${POINT.x},${POINT.y} left the caret on line ${placed.scroll?.caretLine}`,
);
check(
  "layer",
  placed.start === placed.end,
  `a click left the mirror's selection at ${placed.start}..${placed.end}, expected a caret`,
);
check("the page logged no errors", errors.length === 0, JSON.stringify(errors));

console.log(
  JSON.stringify(
    {
      file,
      switched: switched.tabs?.active,
      caret: { boot: [boot.scroll?.caretLine, boot.scroll?.caretColumn], moved: [moved.scroll?.caretLine, moved.scroll?.caretColumn] },
      announced: { caret: moved.status, switch: switched.status, find: found.alert, mode: on.alert },
      described: moved.described,
      tabIndex: { off: switched.tabIndex, on: on.tabIndex, again: off.tabIndex },
      rect: off.rect,
      valueLength: off.value?.length,
      failures,
      errors,
    },
    null,
    2,
  ),
);
await browser.close();
process.exit(failures.length === 0 && errors.length === 0 ? 0 : 1);
