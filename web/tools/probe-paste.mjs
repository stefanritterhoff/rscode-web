// A page can paste: Ctrl+V and the editor context menu's Paste row each put the clipboard in the active buffer,
// multi-line and with its indentation, and one undo takes a paste back out whole.
//
//   node web/tools/probe-paste.mjs http://127.0.0.1:8080/ /tmp/paste.png
//
// What it checks is one browser fact (`web/plan.md`, N7). `ctrl+v` is `editor.action.clipboardPasteAction`, and the
// read behind it was `cx.read_from_clipboard()`, which `gpui_web`'s `Platform` answers with `None` because
// `navigator.clipboard` is a promise - while the consumed keydown stops the browser's own `paste` from firing. The
// fix is upstream's shape (`clipboard.ts`, `PasteAction`'s code-editor implementation): the action awaits
// `clipboardService.readText()` and inserts through the same edit path a typed paste takes. So the probe drives both
// ways into the action - the key and the menu - and reads the buffer back character for character.
//
// Headless Chromium's clipboard is a real clipboard behind a permission gate, and the gate is why this grants
// `clipboard-read` and `clipboard-write` to the context before it starts: `navigator.clipboard.read()` rejects without
// the read permission, the paste would insert nothing, and a probe that asserted on an empty buffer would pass for the
// wrong reason. The grant is proved rather than assumed - the permission states are printed, `clipboard-read` must
// read `granted`, and every clipboard write is read back before a key is pressed.
import { launch, openPage, seedFolder, waitForWorkbench, readState, shot } from "./probe-page.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8080/";
const out = process.argv[3] ?? "/tmp/paste.png";

// The file the page boots with and the probe pastes into. One line, so the buffer before any paste is a string the
// probe can recognise: a paste must add text at the caret and replace nothing.
const FILE = "notes.txt";
const SEEDED = "// paste target\n";

// What the clipboard holds: multi-line and indented to a second level, which is the half a one-line paste would not
// prove. The indentation of every line has to survive, and it has to arrive as one edit, so one undo takes it back.
const PASTED = [
  "fn main() {",
  "    let answer = 42;",
  "",
  "    if answer > 40 {",
  '        println!("forty two");',
  "    }",
  "}",
].join("\n");

// The context menu's geometry, from `context_menu.rs`: a 1px border and `BAR_PADDING` above the rows, a 24px row per
// command and an 11px row per separator, and the panel's top two pixels below the pointer (`layout2d` over
// `anchor_rect`'s 2px point anchor).
const PANEL_BORDER = 1;
const BAR_PADDING = 4;
const ITEM_HEIGHT = 24;
const SEPARATOR_HEIGHT = 11;
// The editor context menu of a plain-text document, top to bottom, as `menus.rs` filters it for a writable file with no
// language providers: the go-to entries are shown but disabled and a disabled row still takes its 24px, Peek is a
// submenu, and the clipboard group comes before the palette. `Copy As` and `Share` are absent because their submenus
// contribute no item here. The rows are named rather than indexed, so moving one is one edit here.
const MENU_ROWS = [
  ["Go to Definition", ITEM_HEIGHT],
  ["Go to Declaration", ITEM_HEIGHT],
  ["Go to Type Definition", ITEM_HEIGHT],
  ["Go to Implementations", ITEM_HEIGHT],
  ["Go to References", ITEM_HEIGHT],
  ["Peek", ITEM_HEIGHT],
  ["separator", SEPARATOR_HEIGHT],
  ["Change All Occurrences", ITEM_HEIGHT],
  ["Refactor...", ITEM_HEIGHT],
  ["separator", SEPARATOR_HEIGHT],
  ["Cut", ITEM_HEIGHT],
  ["Copy", ITEM_HEIGHT],
  ["Paste", ITEM_HEIGHT],
  ["separator", SEPARATOR_HEIGHT],
  ["Command Palette...", ITEM_HEIGHT],
];

// What the probe aims at, measured on a screenshot of this build at 1200x800: the 48px activity bar, the 170px side bar
// with its first row 22px tall at y=85, and the editor column right of x=222. A right click needs a point well inside
// the text; the paste lands where the caret is, not where the pointer is.
const EXPLORER_ROW = { x: 100, y: 108 };
const EDITOR_POINT = { x: 500, y: 300 };

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/// The centre of the Paste row, from the point the menu opens at.
function pasteRow(point) {
  let top = point.y + 2 + PANEL_BORDER + BAR_PADDING;
  for (const [label, height] of MENU_ROWS) {
    if (label === "Paste") {
      return { x: point.x + 60, y: top + height / 2 };
    }
    top += height;
  }
  throw new Error("the menu has no Paste row");
}

/// The clipboard as the page sees it, so the permission is exercised rather than assumed.
async function clipboard(page) {
  return page.evaluate(() => navigator.clipboard.readText());
}

async function writeClipboard(page, text) {
  const written = await page.evaluate(async (text) => {
    await navigator.clipboard.writeText(text);
    return navigator.clipboard.readText();
  }, text);
  assert(written === text, `the clipboard did not take the write: read back ${show(written)}`);
}

/// The active buffer, character for character.
///
/// `readState` reads an accessible mirror when the build has one - real DOM state, the honest way to read a canvas.
/// This build has none: the page's one `<textarea>` is `gpui_web`'s IME mirror, a 512-unit window with no role, and an
/// AccessKit-to-DOM bridge is unbuilt (`web/decisions.md`, "Visuals outrank accessibility"), so `readState().buffer` is
/// `null` here and the fallback is the page's own copy. Ctrl+A then Ctrl+C
/// is `cx.write_to_clipboard`, which `gpui_web` implements as `navigator.clipboard.writeText`; the clipboard is blanked
/// first, so a copy that never happened cannot read back as the previous value.
async function bufferText(page) {
  const state = await readState(page);
  if (state.buffer?.text != null) {
    return { source: "readState", text: state.buffer.text };
  }
  await page.evaluate(() => navigator.clipboard.writeText(""));
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+c");
  await sleep(300);
  return { source: "copy", text: await clipboard(page) };
}

/// The caret at the very start of the document: `cursorTop`, which also drops the selection a read leaves behind, so the
/// next paste inserts at the top of the file instead of replacing everything.
async function caretToStart(page) {
  await page.keyboard.press("Control+Home");
  await sleep(150);
}

/// Opens the file the page booted with. The click is the route in: the explorer's row, then the text itself, because a
/// copy or a paste is an editor command and the row's click leaves the focus in the tree. Quick open is no use - the
/// file picker answers "No matching results" for a name while searching a folder does not exist yet (`web/plan.md`, N6).
async function openFile(page) {
  await page.mouse.click(EXPLORER_ROW.x, EXPLORER_ROW.y);
  await sleep(700);
  await page.mouse.click(EDITOR_POINT.x, EDITOR_POINT.y);
  await sleep(300);
}

function assert(condition, message) {
  if (!condition) {
    throw new Error(message);
  }
}

function show(text) {
  return JSON.stringify(text);
}

const browser = await launch();
try {
  const { page, errors } = await openPage(browser, url);
  const origin = new URL(url).origin;
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"], { origin });
  const permissions = await page.evaluate(async () => {
    const states = {};
    for (const name of ["clipboard-read", "clipboard-write"]) {
      states[name] = await navigator.permissions
        .query({ name })
        .then((status) => status.state)
        .catch((error) => `unqueryable: ${error.message}`);
    }
    states.focused = document.hasFocus();
    return states;
  });
  console.log(`clipboard permissions: ${JSON.stringify(permissions)}`);
  assert(
    permissions["clipboard-read"] === "granted",
    `clipboard-read reads ${permissions["clipboard-read"]}, not granted: a paste would insert nothing and this probe would pass for the wrong reason`,
  );

  await seedFolder(page, { [FILE]: SEEDED });
  const metrics = await waitForWorkbench(page);
  console.log(`workbench up in ${metrics.readyMs} ms, ${metrics.wasm?.transferBytes ?? "?"} bytes of wasm on the wire`);

  await openFile(page);
  const opened = await bufferText(page);
  assert(opened.text === SEEDED, `the editor is not showing ${FILE}: the buffer reads ${show(opened.text)}`);
  console.log(`buffer before the paste (read by ${opened.source}): ${show(opened.text)}`);

  // 1. Ctrl+V.
  await caretToStart(page);
  await writeClipboard(page, PASTED);
  await page.keyboard.press("Control+v");
  await sleep(700);
  const pasted = await bufferText(page);
  assert(pasted.text === PASTED + SEEDED, `Ctrl+V left ${show(pasted.text)}, not the clipboard ${show(PASTED)} in front of the file`);
  console.log(`Ctrl+V pasted ${PASTED.length} characters over ${PASTED.split("\n").length} lines, indentation and all`);
  await shot(page, out.replace(/\.png$/, "-ctrl-v.png"));

  await page.keyboard.press("Control+z");
  await sleep(400);
  const undone = await bufferText(page);
  assert(undone.text === SEEDED, `one undo left ${show(undone.text)}, not ${show(SEEDED)}: the paste was not one edit`);
  console.log("one undo removed the whole paste");

  // 2. The editor context menu's Paste row. The clipboard is written again because the read above replaced it, and the
  // menu is opened by a right click in the editor's text - the gesture a user makes.
  await caretToStart(page);
  await writeClipboard(page, PASTED);
  await page.mouse.click(EDITOR_POINT.x, EDITOR_POINT.y, { button: "right" });
  await sleep(500);
  await shot(page, out.replace(/\.png$/, "-menu.png"));
  const row = pasteRow(EDITOR_POINT);
  await page.mouse.click(row.x, row.y);
  await sleep(700);
  // The right click moved the caret to the line under the pointer (`editor.ts`'s `_mouseDown`), which is the empty second
  // line of the seeded file, so the paste lands at the end of the file rather than in front of it.
  const fromMenu = await bufferText(page);
  assert(fromMenu.text === SEEDED + PASTED, `the context menu's Paste row left ${show(fromMenu.text)}, not the clipboard ${show(PASTED)} after the file's first line`);
  console.log(`the caret the right click placed is at ${JSON.stringify(SEEDED.length)} characters in, and the paste went there`);
  console.log("the context menu's Paste row pasted the same text");
  await shot(page, out);

  await page.keyboard.press("Control+z");
  await sleep(400);
  const undoneFromMenu = await bufferText(page);
  assert(undoneFromMenu.text === SEEDED, `one undo left ${show(undoneFromMenu.text)}, not ${show(SEEDED)}`);
  console.log("one undo removed that one too");

  assert(errors.length === 0, `the page logged errors:\n${errors.join("\n")}`);
  console.log("probe-paste: ok");
} finally {
  await browser.close();
}
