// Checks the menu bar: that it draws, that a menu opens under its title with exactly the rows the menu
// model names, that the pointer and the keyboard walk it, that a disabled row is drawn disabled and
// cannot run, that a live row runs the command the model gives it, and that the right-click context
// menus are the same model's rows.
//
//   node web/tools/probe-menubar.mjs http://127.0.0.1:8083/ /tmp/menubar.png
//
// A canvas has no DOM to read, so the spike publishes two seams: `globalThis.__rscodeMenubar`
// (web/feasibility/src/menubar.rs) with the bar's titles, its keyboard state and - per `MenuId` - the rows
// the model answers with, and `globalThis.__rscodeMenu` (menu.rs) with the popup that is open. A menu's
// rows in the first are the same JSON the second publishes for the open popup, so comparing them says
// the popup draws the model's rows rather than a list of its own. The rows are also compared with the
// literal titles this probe expects, so the comparison cannot pass on two copies of the same mistake.
//
// The geometry, in CSS pixels at deviceScaleFactor 1: the bar is the 26px band at the top (the row the
// spike's title used to fill), a bar menu hangs at y=26 under its title's left edge, a row is 22px and a
// separator 9px, both inside the popup's 4px padding and 1px border - the same arithmetic menu.rs lays
// the popup out with.
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const out = process.argv[3] ?? "/tmp/menubar.png";

/** The bar's band, the popup's metrics, and the theme's colours as the page paints them. */
const BAR = { height: 26, y: 13 };
const ROW = 22;
const SEPARATOR = 9;
const PAD = 4;
const BAR_BG = [0x3c, 0x3c, 0x3c];
const BAR_SELECTED = [0x46, 0x46, 0x47];
const MENU_BG = [0x25, 0x25, 0x26];
const MENU_BORDER = [0x45, 0x45, 0x45];
const MENU_SELECTED = [0x09, 0x47, 0x71];
const DISABLED = [0x6e, 0x76, 0x81];
const EDITOR = { x: 500, y: 300 };
const FILE_ROW_0 = { x: 120, y: 85 };
const TAB_0 = { x: 250, y: 40 };

/** The rows of each menu, as `native/crates/app/src/menus.rs` and `menus.rs` register them. */
const FILE = ["Save", "Save All", "-", "Preferences", "-", "Close Editor"];
const EDIT = ["Undo", "Redo", "-", "Cut", "Copy", "Paste", "-", "Find", "Replace", "-", "Find in Files"];
const VIEW = ["Command Palette...", "-", "Explorer", "Search", "-", "Word Wrap"];
const TAB = ["Close", "-", "Close Others", "Close All"];

const failures = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${detail}`}`);
    failures.push(what);
  }
}

/** Whether two colours are within `tolerance` on every channel. */
function near(a, b, tolerance) {
  return Math.abs(a[0] - b[0]) < tolerance && Math.abs(a[1] - b[1]) < tolerance && Math.abs(a[2] - b[2]) < tolerance;
}

/** How far below a popup's top a labelled row starts. */
function rowTop(rows, label) {
  let top = PAD;
  for (const row of rows) {
    if (!row.separator && row.label === label) return top;
    top += row.separator ? SEPARATOR : ROW;
  }
  return null;
}

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 1 });
// The probe reads the buffer back through Select All and Copy, so the page needs the clipboard.
await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: new URL(url).origin });
// The tab strip's seam only publishes when a sink is installed (`workbench.rs`), so the probe installs
// one before the page boots.
await context.addInitScript(() => {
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

const started = Date.now();
await page.goto(url, { waitUntil: "load", timeout: 120000 });
// The start screen appears when the browser has a folder picker; a headless Chromium has the function
// but no dialog, so pick browser storage. A page without one is already booting.
await Promise.race([
  page.waitForSelector("#store", { state: "visible", timeout: 8000 }).then(() => page.click("#store")).catch(() => {}),
  page.waitForSelector("canvas", { timeout: 8000 }).catch(() => {}),
]);
await page.waitForSelector("canvas", { timeout: 120000 });
const canvasMs = Date.now() - started;
await page.waitForTimeout(1200);

const bar = () => page.evaluate(() => globalThis.__rscodeMenubar ?? null);
const menu = () => page.evaluate(() => globalThis.__rscodeMenu ?? null);
const tabs = () => page.evaluate(() => globalThis.__rscodeTabs ?? null);
const config = () => page.evaluate(() => globalThis.__rscodeConfig?.values ?? null);
const labels = (state) => (state ? state.rows.map((row) => (row.separator ? "-" : row.label)) : []);
const title = (state, label) => state.titles.find((candidate) => candidate.label === label);
const clipboard = () => page.evaluate(() => navigator.clipboard.readText());

/** The pixel at a point of a fresh screenshot. */
async function pixel(x, y) {
  const image = readPng(await page.screenshot());
  return image.at(x, y);
}

/** The x of every pixel of `colour` in one row of a popup, which is where a label or a tick is drawn. */
async function rowInk(left, top, colour, tolerance = 14) {
  const image = readPng(await page.screenshot());
  const found = [];
  for (let y = top; y < top + ROW; y += 1) {
    for (let x = left; x < left + 360; x += 1) {
      if (near(image.at(x, y), colour, tolerance)) found.push(x);
    }
  }
  return found;
}

// 1. The bar draws, across the top, with VS Code's titles.
let state = await bar();
check("the menu bar publishes its state", state !== null, state);
check(
  "the bar carries the six menus the model fills",
  JSON.stringify((state?.titles ?? []).map((candidate) => candidate.label)) === JSON.stringify(["File", "Edit", "Selection", "View", "Go", "Help"]),
  JSON.stringify(state?.titles?.map((candidate) => candidate.label)),
);
check(
  "each title carries the letter Alt takes for it",
  JSON.stringify(state?.titles?.map((candidate) => candidate.mnemonic)) === JSON.stringify(["f", "e", "s", "v", "g", "h"]),
  JSON.stringify(state?.titles?.map((candidate) => candidate.mnemonic)),
);
check("no menu is open before a press", (await menu()) === null, await menu());
// The band is drawn the title bar's grey, with every title to the right of the activity bar's column.
const band = await pixel(700, BAR.y);
check("the bar paints the title bar's background across the top", near(band, BAR_BG, 6), band.join(","));
const ink = await rowInk(0, 0, [0xcc, 0xcc, 0xcc], 10);
check("the titles are drawn in the bar's foreground", ink.length > 40 && Math.max(...ink) < 340, `${ink.length} px up to ${Math.max(...ink)}`);
// Nothing below can be checked without the seam, and a build from before the bar has none: say so once
// and stop, rather than throwing through the rest of the checks.
if (state === null) {
  console.log(JSON.stringify({ canvasMs, out, failures, errors }, null, 2));
  await browser.close();
  process.exit(1);
}

const first = title(state, "File");
check(
  "each title is placed where the bar painted it",
  (state?.titles ?? []).every((candidate) => candidate.x >= 0 && candidate.width > 16) && first.x < title(state, "Edit").x,
  JSON.stringify(state?.titles?.map((candidate) => [candidate.label, candidate.x, candidate.width])),
);

// The model holds each menu's rows, which the popups below are compared with.
check("the model holds the File menu", JSON.stringify(state.menus.File.map((row) => (row.separator ? "-" : row.label))) === JSON.stringify(FILE), JSON.stringify(state.menus.File));
check("the model holds the Edit menu", JSON.stringify(state.menus.Edit.map((row) => (row.separator ? "-" : row.label))) === JSON.stringify(EDIT), JSON.stringify(state.menus.Edit));
check("the model holds the View menu", JSON.stringify(state.menus.View.map((row) => (row.separator ? "-" : row.label))) === JSON.stringify(VIEW), JSON.stringify(state.menus.View));

// 2. A press on File opens its menu under the title, with the model's rows.
await page.mouse.click(first.x + first.width / 2, BAR.y);
await page.waitForTimeout(300);
state = await bar();
let popup = await menu();
check("a press on a title opens a menu", popup !== null, popup);
check("the menu is the bar's and names its title", state?.open === "File" && popup?.surface === "menubar", `${state?.open} / ${popup?.surface}`);
check(
  "the File menu lists exactly the model's rows",
  JSON.stringify(labels(popup)) === JSON.stringify(FILE),
  JSON.stringify(labels(popup)),
);
check(
  "the open popup draws the model's own rows",
  JSON.stringify(labels(popup)) === JSON.stringify(state.menus.File.map((row) => (row.separator ? "-" : row.label))),
  `${JSON.stringify(labels(popup))} vs ${JSON.stringify(state.menus.File)}`,
);
check("the accelerators come from the keybinding registry", popup?.rows?.[0]?.accelerator === "Ctrl+S", JSON.stringify(popup?.rows?.[0]));
// Drawn: the popup's background, its 1px border and its first row highlighted, under the title.
const backdrop = await pixel(first.x + 8, BAR.height + 3);
const border = await pixel(first.x, BAR.height + 3);
check("the popup is drawn under its title, on the menu background", near(backdrop, MENU_BG, 6), backdrop.join(","));
check("the popup has a 1px border", near(border, MENU_BORDER, 6), border.join(","));
const highlight = await pixel(first.x + 8, BAR.height + 10);
check("the highlighted row is drawn in the selection colour", near(highlight, MENU_SELECTED, 12), highlight.join(","));

// 3. The pointer moving along the bar switches the open menu, as VS Code's does.
const edit = title(state, "Edit");
await page.mouse.move(edit.x + edit.width / 2, BAR.y);
await page.waitForTimeout(350);
state = await bar();
popup = await menu();
check("moving to Edit switches the open menu", state?.open === "Edit", state?.open);
check(
  "the Edit menu lists exactly the model's rows",
  JSON.stringify(labels(popup)) === JSON.stringify(EDIT),
  JSON.stringify(labels(popup)),
);
check("the File menu's rows are gone", !labels(popup).includes("Save"), JSON.stringify(labels(popup)));

// 4. The pointer walking on to View switches again; the popup's contents follow the title.
const view = title(await bar(), "View");
await page.mouse.move(view.x + view.width / 2, BAR.y);
await page.waitForTimeout(350);
popup = await menu();
check("moving on to View switches to the View menu", (await bar())?.open === "View", (await bar())?.open);
check("the View menu's rows are the model's", JSON.stringify(labels(popup)) === JSON.stringify(VIEW), JSON.stringify(labels(popup)));
// Escape closes it, and the next press on a title opens that title from scratch.
await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// A submenu row opens the submenu the model names: File > Preferences is the one the port has.
await page.mouse.click(first.x + first.width / 2, BAR.y);
await page.waitForTimeout(300);
popup = await menu();
const preferences = popup.rows.find((row) => row.label === "Preferences");
check("Preferences is a submenu row", preferences?.submenu === true && Array.isArray(preferences.rows), JSON.stringify(preferences));
check(
  "the submenu's rows are the model's",
  JSON.stringify(preferences?.rows?.map((row) => row.label)) === JSON.stringify(["Settings", "Keyboard Shortcuts"]),
  JSON.stringify(preferences?.rows),
);
const openPreferences = rowTop(popup.rows, "Preferences");
await page.mouse.click(first.x + 40, BAR.height + openPreferences + 11);
await page.waitForTimeout(300);
popup = await menu();
check("a press on a submenu row opens its popup", popup?.open === 3, popup?.open);
check(
  "the submenu's popup lists the model's rows",
  JSON.stringify((popup?.submenu ?? []).map((row) => (row.separator ? "-" : row.label))) === JSON.stringify(["Settings", "Keyboard Shortcuts"]),
  JSON.stringify(popup?.submenu),
);
// Drawn beside the row that opened it: its first row sits level with Preferences, one popup width over.
const childX = Math.round(popup.at[0] + popup.width - 6);
const childY = Math.round(popup.at[1] + openPreferences + 2);
const child = await pixel(childX, childY);
check("the submenu's popup is drawn beside its row", near(child, MENU_BG, 8), `${childX},${childY}: ${child.join(",")}`);

// 5. Escape closes both popups, and the keyboard is the editor's again: a character typed before the
// menu opened and one typed after it land next to each other.
await page.keyboard.press("Escape");
await page.waitForTimeout(250);
check("Escape closes the popup", (await menu()) === null, await menu());
check("Escape leaves no menu open in the bar", (await bar())?.open === null, (await bar())?.open);
await page.mouse.click(EDITOR.x, EDITOR.y);
await page.waitForTimeout(150);
await page.keyboard.type("X");
await page.waitForTimeout(200);
const file = title(await bar(), "File");
await page.mouse.click(file.x + file.width / 2, BAR.y);
await page.waitForTimeout(250);
await page.keyboard.press("Escape");
await page.waitForTimeout(200);
await page.keyboard.type("Y");
await page.waitForTimeout(250);
await page.keyboard.press("Control+a");
await page.waitForTimeout(150);
await page.keyboard.press("Control+c");
await page.waitForTimeout(300);
const typed = await clipboard();
check("Escape handed the caret back to the editor", typed.includes("XY"), JSON.stringify(typed.slice(typed.indexOf("X") - 4, typed.indexOf("X") + 4)));

// 6. The keyboard walks the bar: F10 focuses it, Right moves to the next title, Enter opens it.
await page.keyboard.press("F10");
await page.waitForTimeout(250);
state = await bar();
check("F10 puts the keyboard on the bar", state?.focused === true && state?.highlighted === 0, `${state?.focused} / ${state?.highlighted}`);
const focusedTitle = [await pixel(title(state, "File").x + 4, 4), await pixel(title(state, "Edit").x + 4, 4)];
check(
  "the focused title is painted in the menubar's selection colour",
  near(focusedTitle[0], BAR_SELECTED, 10) && !near(focusedTitle[1], BAR_SELECTED, 10),
  `${focusedTitle[0].join(",")} / ${focusedTitle[1].join(",")}`,
);
await page.keyboard.press("ArrowRight");
await page.waitForTimeout(200);
check("Right moves to the next title", (await bar())?.highlighted === 1, (await bar())?.highlighted);
await page.keyboard.press("Enter");
await page.waitForTimeout(300);
check("Enter opens the focused title's menu", (await bar())?.open === "Edit", (await bar())?.open);
await page.keyboard.press("Escape");
await page.waitForTimeout(200);
state = await bar();
check("Escape closes the menu and leaves the bar", state?.focused === false && (await menu()) === null, state?.focused);

// 7. Alt plus a title's mnemonic opens it from anywhere, which is `MenuBar`'s own key handling.
await page.mouse.click(EDITOR.x, EDITOR.y);
await page.waitForTimeout(150);
await page.keyboard.press("Alt+e");
await page.waitForTimeout(350);
check("Alt+E opens the Edit menu", (await bar())?.open === "Edit", (await bar())?.open);
check("Alt+E's menu carries the Edit rows", JSON.stringify(labels(await menu())) === JSON.stringify(EDIT), JSON.stringify(labels(await menu())));
await page.keyboard.press("Escape");
await page.waitForTimeout(200);
// Alt+F10 is the registry's own binding, `workbench.actions.menubar.focus`, so the keyboard path is the
// same one a keybinding file could rebind.
await page.keyboard.press("Alt+F10");
await page.waitForTimeout(250);
check("Alt+F10 focuses the bar through the registry", (await bar())?.focused === true, JSON.stringify(await bar()));
await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// 8. A live row runs: the View menu's Word Wrap is a setting, and closing a tab from the File menu
// shortens the tab strip.
const viewTitle = title(await bar(), "View");
await page.mouse.click(viewTitle.x + viewTitle.width / 2, BAR.y);
await page.waitForTimeout(300);
popup = await menu();
check("Word Wrap starts unchecked", popup.rows.find((row) => row.label === "Word Wrap")?.checked === false, JSON.stringify(popup.rows.at(-1)));
check("the setting starts off", (await config())?.["editor.wordWrap"] === "off", (await config())?.["editor.wordWrap"]);
await page.mouse.click(viewTitle.x + 40, BAR.height + rowTop(popup.rows, "Word Wrap") + 11);
await page.waitForTimeout(400);
check("toggling Word Wrap wrote the setting", (await config())?.["editor.wordWrap"] === "on", (await config())?.["editor.wordWrap"]);
check("the model now reports Word Wrap checked", (await bar())?.menus?.View?.find((row) => row.label === "Word Wrap")?.checked === true, JSON.stringify((await bar())?.menus?.View?.at(-1)));
await page.mouse.click(viewTitle.x + viewTitle.width / 2, BAR.y);
await page.waitForTimeout(300);
// The tick lives in the row's 2em check column, the one `.menu-item-check` reserves before the label.
const checkedTop = BAR.height + rowTop((await menu()).rows, "Word Wrap");
const checkColumn = async (top) => {
  const image = readPng(await page.screenshot());
  let ink = 0;
  for (let y = top; y < top + ROW; y += 1) {
    for (let x = viewTitle.x + 5; x < viewTitle.x + 28; x += 1) {
      const pixel = image.at(x, y);
      if (pixel[0] > MENU_BG[0] + 60 && pixel[1] > MENU_BG[1] + 60) ink += 1;
    }
  }
  return ink;
};
const tick = await checkColumn(checkedTop);
check("the checked row draws its tick in the check column", tick > 8, `${tick} px in ${viewTitle.x + 5}..${viewTitle.x + 28}`);
await page.keyboard.press("Escape");
await page.waitForTimeout(200);

const opened = await tabs();
const fileTitle = title(await bar(), "File");
await page.mouse.click(fileTitle.x + fileTitle.width / 2, BAR.y);
await page.waitForTimeout(300);
popup = await menu();
await page.mouse.click(fileTitle.x + 40, BAR.height + rowTop(popup.rows, "Close Editor") + 11);
await page.waitForTimeout(400);
const closed = await tabs();
check(
  "Close Editor in the File menu closed a tab",
  closed.open.length === opened.open.length - 1 && closed.active !== "",
  `${opened.open.length} -> ${closed.open.length}`,
);
check("running a row closes the popup", (await menu()) === null, await menu());

// 9. The right-click context menus are the same model's rows, drawn by the same popup.
await page.mouse.click(TAB_0.x, TAB_0.y, { button: "right" });
await page.waitForTimeout(300);
popup = await menu();
check("a right click on a tab opens the tab's menu", popup?.surface === "tab", popup?.surface);
check("the tab menu lists the model's rows", JSON.stringify(labels(popup)) === JSON.stringify(TAB), JSON.stringify(labels(popup)));
check(
  "the tab menu's rows are the model's TabContext rows",
  JSON.stringify(labels(popup)) === JSON.stringify((await bar()).menus.TabContext.map((row) => (row.separator ? "-" : row.label))),
  `${JSON.stringify(labels(popup))} vs ${JSON.stringify((await bar()).menus.TabContext)}`,
);
check(
  "each of its rows names a registered command id",
  popup?.rows?.filter((row) => !row.separator).every((row) => typeof row.id === "string" && row.id.length > 0),
  JSON.stringify(popup?.rows),
);
await page.keyboard.press("Escape");
await page.waitForTimeout(200);
await page.mouse.click(FILE_ROW_0.x, FILE_ROW_0.y, { button: "right" });
await page.waitForTimeout(300);
popup = await menu();
check("an explorer row's menu is the model's ExplorerContext rows too", JSON.stringify(labels(popup)) === JSON.stringify(["Open", "-", "Close"]), JSON.stringify(labels(popup)));
await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// 10. A row whose `when` clause is false is drawn disabled, and nothing runs it. With every tab closed
// there is no editor, so File's Save and Close Editor - gated on `activeEditor || foldersViewVisible &&
// sideBarFocus` - are both disabled; the keyboard's highlight steps over them (`focusOnlyEnabledItems`
// in base/browser/ui/actionbar/actionbar.ts), so Enter never lands on one, and Enter with nothing
// enabled closes the menu and runs nothing.
for (let index = 0; index < 6; index += 1) {
  await page.mouse.click(EDITOR.x, EDITOR.y);
  await page.keyboard.press("Control+w");
  await page.waitForTimeout(150);
}
check("every tab is closed", (await tabs()).open.length === 0, JSON.stringify(await tabs()));
await page.mouse.click(fileTitle.x + fileTitle.width / 2, BAR.y);
await page.waitForTimeout(300);
popup = await menu();
const saveRow = popup.rows.find((row) => row.label === "Save");
const closeRow = popup.rows.find((row) => row.label === "Close Editor");
check("Save is disabled with no editor open", saveRow?.enabled === false, JSON.stringify(saveRow));
check("Close Editor is disabled with no editor open", closeRow?.enabled === false, JSON.stringify(closeRow));
check("Save All is disabled while nothing is unsaved", popup.rows.find((row) => row.label === "Save All")?.enabled === false, JSON.stringify(popup.rows));
check(
  "the highlight sits on the one row left, never on a disabled one",
  popup.selected === "Preferences" && popup.rows.find((row) => row.label === "Preferences")?.enabled === true,
  `${popup.selected} of ${JSON.stringify(popup.rows.map((row) => [row.label, row.enabled]))}`,
);
// `focusOnlyEnabledItems` (base/browser/ui/actionbar/actionbar.ts): Down cannot walk onto a disabled row,
// so it wraps from the last enabled row back to the first, which is the same row here.
for (let step = 0; step < 4; step += 1) {
  await page.keyboard.press("ArrowDown");
  await page.waitForTimeout(90);
}
check("Down cannot walk onto a disabled row", (await menu())?.selected === "Preferences", (await menu())?.selected);
const saveTop = BAR.height + rowTop(popup.rows, "Save");
const disabledInk = await rowInk(fileTitle.x, saveTop, DISABLED, 24);
check("a disabled row is drawn in the disabled grey", disabledInk.length > 20, `${disabledInk.length} px`);
await page.screenshot({ path: out });
await page.keyboard.press("Escape");
await page.waitForTimeout(200);

// A press on a disabled row runs nothing: Edit > Find is gated on `editorFocus || editorIsOpen`, and
// running it would open the find widget, which the page publishes.
await page.mouse.click(fileTitle.x + fileTitle.width / 2, BAR.y);
await page.waitForTimeout(250);
await page.mouse.move(fileTitle.x + fileTitle.width / 2, BAR.y);
popup = await menu();
const editTitle = title(await bar(), "Edit");
await page.mouse.move(editTitle.x + editTitle.width / 2, BAR.y);
await page.waitForTimeout(300);
popup = await menu();
const findRow = popup.rows.find((row) => row.label === "Find");
check("Find is disabled with no editor open", findRow?.enabled === false, JSON.stringify(findRow));
const findTop = BAR.height + rowTop(popup.rows, "Find");
await page.mouse.click(editTitle.x + 40, findTop + 11);
await page.waitForTimeout(400);
const find = await page.evaluate(() => globalThis.__rscodeFind?.open ?? null);
check("a press on a disabled row runs nothing", find !== true && (await tabs()).open.length === 0, `find open: ${find}`);
// A disabled row takes the press and leaves the menu where it was, which is what upstream's
// `MenuActionViewItem` does with an action that is not enabled.
check("a disabled row leaves the menu open", (await menu())?.surface === "menubar" && (await bar())?.open === "Edit", `${(await menu())?.surface} / ${(await bar())?.open}`);

check("the page logged no errors", errors.length === 0, JSON.stringify(errors));
console.log(JSON.stringify({ canvasMs, out, failures, errors }, null, 2));
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
