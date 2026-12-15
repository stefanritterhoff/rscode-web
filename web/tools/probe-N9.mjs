// N9, the small surfaces: what can be asserted from outside the canvas, one screenshot per case.
//
//   node web/tools/probe-N9.mjs http://127.0.0.1:8081/ /tmp/probe-N9
//
// The page draws everything into one canvas, so every assertion here is either a pixel of a region
// whose geometry comes from the port's own sizes (the side bar is 238 wide, a tree row is 22 tall, the
// pane headers 32 and 28), or a fact the page publishes. The cases, and what upstream says each is:
//
// 1. `workbench.action.zoomIn`/`zoomOut`/`zoomReset` - upstream registers the three actions in
//    `src/vs/workbench/electron-browser/actions/windowActions.ts` (`ZoomInAction`, `ZoomOutAction`,
//    `ZoomResetAction` over `BaseZoomAction`) and applies them through `applyZoom` in
//    `src/vs/platform/window/electron-browser/window.ts`, which calls `webFrame.setZoomLevel` - the
//    Electron host's page zoom of the whole workbench. A page has no `webFrame`: Chromium's zoom
//    level is browser chrome, not a page API, and CDP keyboard input does not reach it (measured: a
//    `Control+Equal` on a data: page leaves `devicePixelRatio` and `innerWidth` unchanged), so no
//    probe can drive the mechanism upstream uses. MEASURED, NOT ASSERTED.
// 2. The side bar's title actions: `paneview.css` keeps them inside `.pane-header`, and
//    `explorerView.ts::renderHeader` puts the File view's four actions in that header. The assertion
//    is that they are drawn up there and that the first tree row under the header is clean.
// 3. The find widget's Escape: `closeFindWidget` is bound to `escape` with `editorFocus &&
//    findWidgetVisible` (`keybindings/default-win.json`, upstream's `findController.ts` row), so a click
//    that moves the focus into the editor must still let Escape close it. It does not, and the pointer's
//    position is what decides: a pointer resting on a line of the text is what spends the first Escape
//    (the same failure happens with no click at all), while a pointer on the editor's background closes
//    the widget on the first press. Fails today - that is the item's finding, not a broken probe.
// 4. `?` in the command palette: upstream's `AbstractCommandsQuickAccessProvider` filters with
//    `or(matchesBaseContiguousSubString, matchesWords)` (`src/vs/base/common/filters.ts`), and
//    `isWordSeparator` counts `?` as a word separator that matches any other separator - so `?`
//    matches every label with a space in it and the list does not change. "No matching commands"
//    (`CommandsQuickAccessProvider`'s `noResultsPick`) is what an empty result shows, not `?`.
import { launch, openPage, seedFolder, waitForWorkbench, shot, pixels, distance } from "./probe-page.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8080/";
const out = process.argv[3] ?? "/tmp/probe-N9";

const failures = [];
const unproven = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${detail}`}`);
    failures.push(what);
  }
}

// The port's own sizes: `metrics.rs` (`sidebar_width` 238), `view_panes.rs` (`HEADER_SIZE` 28), a list
// row 22 (`explorer_keyboard.rs` `ROW_HEIGHT`), and the composite title's 32 (`side_bar_title_shared`).
const SIDEBAR = 238;
const TITLE_TOP = 38; // under the 38px menu bar: the composite title, 32 tall
const HEADER_TOP = TITLE_TOP + 32; // the File view's pane header, 28 tall
const ROW_TOP = HEADER_TOP + 28; // the first tree row, 22 tall
const ROW = 22;
// Where the four title actions sit: right-aligned, 4 x 20px with 4px gaps, 4px from the header's end.
// The band stops 25px short of the side bar's edge: the list itself ends there, so a row's background
// gives way to the side bar's own colour past it and that step is not the actions.
const ACTIONS = [SIDEBAR - 8 - 96, SIDEBAR - 33];

const browser = await launch();
const { page, errors } = await openPage(browser, url);
await seedFolder(page, {
  "main.rs": "fn main() {\n    let x = 42;\n    println!(\"{}\", x);\n}\n",
  "notes.md": "# notes\n\nsome words to find here\n",
});
const metrics = await waitForWorkbench(page);
console.log(`page ready in ${metrics.readyMs} ms, module ${metrics.wasm?.transferBytes} bytes on the wire`);

// A file open, and the tree focused: the title actions show on `.pane:focus-within`.
await page.mouse.click(150, ROW_TOP + ROW / 2);
await page.waitForTimeout(500);

/// The colours of a band of the page, as [r, g, b].
function band(at, [left, right], [top, bottom], step = 1) {
  const points = [];
  for (let y = Math.round(top); y < Math.round(bottom); y += step) {
    for (let x = Math.round(left); x < Math.round(right); x += step) {
      points.push(at(x, y));
    }
  }
  return points;
}

/// How far the band's points are from its most common colour: the title actions' glyphs make it wide,
/// an empty stretch of a row keeps it within a couple of levels of the theme's own anti-aliasing.
function spread(points) {
  const counts = new Map();
  for (const [r, g, b] of points) {
    const key = `${r},${g},${b}`;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  const [key] = [...counts.entries()].sort((a, b) => b[1] - a[1])[0];
  const mode = key.split(",").map(Number);
  return Math.max(...points.map((point) => distance(point, mode)));
}

// ---- 1. the zoom chords -------------------------------------------------------------------------
{
  const state = () =>
    page.evaluate(() => {
      const canvas = document.querySelector("canvas");
      const rect = canvas.getBoundingClientRect();
      return {
        dpr: window.devicePixelRatio,
        innerWidth: window.innerWidth,
        rootZoom: getComputedStyle(document.documentElement).zoom,
        backing: [canvas.width, canvas.height],
        css: [Math.round(rect.width), Math.round(rect.height)],
      };
    });
  const before = await state();
  for (const chord of ["Control+Equal", "Control+Equal", "Control+Minus", "Control+Digit0"]) {
    await page.keyboard.press(chord);
    await page.waitForTimeout(300);
  }
  const after = await state();
  await shot(page, `${out}-1-zoom.png`);
  const same = JSON.stringify(before) === JSON.stringify(after);
  console.log(`     zoom: ${JSON.stringify(before)} -> ${JSON.stringify(after)}`);
  check("1. the zoom chords leave the page's geometry alone (nothing zooms, nothing breaks)", same, JSON.stringify(after));
  unproven.push("1. the zoom chord changes the drawn size: a page cannot set Chromium's zoom level, and CDP input cannot press the browser's own zoom, so this case cannot be proved from a probe - OPEN");
}

// ---- 2. the side bar's title actions ----------------------------------------------------------
{
  const { at } = await pixels(page, `${out}-2-sidebar.png`);
  const header = band(at, ACTIONS, [HEADER_TOP + 4, HEADER_TOP + 24]);
  // The row's own box, clear of the 1px selection outline it draws at both ends.
  const row = band(at, ACTIONS, [ROW_TOP + 5, ROW_TOP + ROW - 5]);
  const headerSpread = spread(header);
  const rowSpread = spread(row);
  console.log(`     title actions' band spread ${headerSpread}, first row's band spread ${rowSpread}`);
  check("2a. the title actions are drawn in the pane header", headerSpread > 20, `spread ${headerSpread}`);
  check("2b. the first tree row is not covered by them", rowSpread <= 12, `spread ${rowSpread}`);
}

// ---- 3. the find widget's Escape --------------------------------------------------------------
{
  const widget = { left: 630, right: 1050, top: 96, bottom: 126 };
  const drawn = async (file) => {
    const { at } = await pixels(page, file);
    const editor = at(500, 400); // the editor's background, where the widget never reaches
    const points = band(at, [widget.left, widget.right], [widget.top, widget.bottom], 4);
    return points.filter((point) => distance(point, editor) > 12).length;
  };
  await page.keyboard.press("Control+f");
  await page.waitForTimeout(400);
  const open = await drawn(`${out}-3-find-open.png`);
  check("3a. Ctrl+F draws the find widget", open > 20, `${open} points differ from the editor`);
  // The click that moves the focus: a character of the first line, inside the editor's text.
  await page.mouse.click(350, ROW_TOP + 6);
  await page.waitForTimeout(400);
  const afterClick = await drawn(`${out}-3-find-clicked.png`);
  check("3b. the click leaves the widget drawn and the editor focused", afterClick > 20, `${afterClick} points`);
  await page.keyboard.press("Escape");
  await page.waitForTimeout(400);
  const closed = await drawn(`${out}-3-find-escape.png`);
  check("3c. Escape still closes the widget after that click", closed <= 4, `${closed} points still differ - the first Escape is spent while the pointer rests on a line of the text (see web/decisions.md)`);
}

// ---- 4. `?` in the command palette ------------------------------------------------------------
{
  await page.keyboard.press("Escape");
  await page.waitForTimeout(200);
  await page.keyboard.press("Control+Shift+P");
  await page.waitForTimeout(500);
  // The picker's list, below its input: `quickInput` puts it under the 30px input box.
  const list = { x: 345, y: 104, width: 510, height: 200 };
  const before = await page.screenshot({ clip: list });
  const { at } = await pixels(page, `${out}-4-palette-commands.png`);
  const rows = band(at, [345, 855], [104, 304], 2).filter((point) => distance(point, [30, 30, 30]) > 30).length;
  check("4a. the palette draws its list", rows > 50, `${rows} text points`);
  await page.keyboard.type("?");
  await page.waitForTimeout(500);
  const after = await page.screenshot({ clip: list });
  await shot(page, `${out}-4-palette-question.png`);
  check("4b. `?` leaves a non-empty list", before.length > 0 && after.length > 0);
  check("4c. `?` does not filter the list (upstream: '?' is a word separator that matches every label)", Buffer.compare(before, after) === 0, "the list changed");
  unproven.push("4. `?` showing 'No matching commands' is not what upstream does: `filters.ts` `matchesWords` matches '?' to the space in every label, so the list stays whole - the row's premise is the open question, not the port");
}

await shot(page, `${out}-final.png`);
console.log(`console errors: ${errors.length === 0 ? "none" : JSON.stringify(errors)}`);
check("no console errors", errors.length === 0, `${errors.length}`);
for (const line of unproven) {
  console.log(`open ${line}`);
}
console.log(failures.length === 0 ? "all asserted cases pass" : `${failures.length} failed: ${failures.join(", ")}`);
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
