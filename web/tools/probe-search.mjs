// Checks project-wide search: the sidebar's Search view, the query and its two toggles, the result
// tree it draws, the count it reports, what a click on a hit does to the editor, and Ctrl/Cmd+Shift+F.
//
//   node web/tools/probe-search.mjs http://127.0.0.1:8199/ /tmp/search
//
// The fixture is written into the origin private file system before the page boots, so the counts
// below are known before a query is typed:
//
//   alpha.rs     `zebrafish zebrafishs Zebrafish` on line 1, `let x = zebrafish;` on line 3
//   beta.md      `zebrafish here.` on line 3
//   secret.txt   four `zebrafish`, ignored by the `.gitignore` beside it
//
// Eight things, each through the surface a user would use:
//
//   0. the page boots with the explorer's drawer and no search state;
//   1. the activity bar's search icon switches the sidebar to the Search view, and the explorer's
//      icon brings the explorer back with the rows it had;
//   2. typing a query searches as it goes: five hits in two files, the count message reads
//      "5 results in 2 files", and the tree draws a file header with its count badge and one row per
//      hit with its line number and the matched run in the find-match colour;
//   3. the Aa toggle makes the search case sensitive, which drops the capitalised hit, and the ab|
//      toggle makes it whole word, which drops the suffixed one - each moves the count down;
//   4. a click on a hit opens that file, puts the caret at the end of the match and selects it, the
//      way a find hit is selected, and the query box gives up the keyboard;
//   5. Ctrl/Cmd+Shift+F (`workbench.action.findInFiles`) opens the view and puts the keyboard in the
//      query box, from the editor and from the explorer alike;
//   6. an ignored file contributes no hits, though the folder holds it;
//   7. Escape in the query box hands the keyboard back to the editor, which types.
//
// The state comes from the seam the spike publishes for a canvas with no DOM - `__rscodeSearch` (the
// view), `__rscodeTabs` (the open file), `__rscodeFind` (the caret and the selection) and
// `__rscodeScroll` (the caret's line and column) - and "draws" is pixels: the query box is
// `input.background`, its focused border the accent, the matched run `editor.findMatchHighlightBackground`
// over the sidebar, and the file's count `badge.background`.
//
// The layout, in CSS pixels at deviceScaleFactor 1: the 26px title bar, then the activity bar's 48px
// cells from y=26 (the explorer's the first, the search view's the second, 44px each) beside the 190px
// sidebar, which is `web/feasibility/src/search_view.rs`'s own geometry: a 26px "SEARCH" band, a 26px band
// holding the 22px query box at x 56..230, a 22px count message, and then 22px rows from y=100.
import fs from "node:fs";
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8199/";
const out = process.argv[3] ?? "/tmp/search";

const VIEWPORT = { width: 1000, height: 760 };
/// The sidebar's drawer, and the editor's column beside it.
const SIDEBAR = { left: 48, right: 238 };
const EDITOR = { left: 238, top: 78, lineHeight: 20 };
/// The activity bar's two switching cells, at their centres: a cell is 44px tall from y=26.
const EXPLORER_CELL = { x: 24, y: 26 + 22 };
const SEARCH_CELL = { x: 24, y: 26 + 44 + 22 };
/// The query box: 8px in from the drawer's edges (x 56..230), 22px tall in a 26px band (y 54..76).
const QUERY = { left: 56, right: 230, top: 54, bottom: 76 };
/// The two toggles inside it: 22px boxes at the box's right edge with 8px between them.
const CASE_TOGGLE = { x: 183, y: 65, left: 172, right: 194, top: 54, bottom: 76 };
const WORD_TOGGLE = { x: 213, y: 65, left: 202, right: 224, top: 54, bottom: 76 };
/// The count message under the box, and the rows under that.
const MESSAGE = { top: 78, bottom: 100 };
const ROWS_TOP = 100;
const ROW = 22;
/// Where a hit row puts its line number and its preview: 12px of padding, one 12px tree step, a 16px
/// number box and a 4px gap, so the text's own left edge is x=92.
const HIT_NUMBER = { left: 72, right: 88 };
const HIT_TEXT = 92;
/// The sidebar font's advance: 12px Lilex is 0.6em per character.
const ADVANCE = 7.2;

const BG = [0x1e, 0x1e, 0x1e];
const BG_SIDE = [0x25, 0x25, 0x26];
const BG_INPUT = [0x3c, 0x3c, 0x3c];
const BADGE = [0x4d, 0x4d, 0x4d];
const MATCH = [0x4c, 0x30, 0x1e];
const ACCENT = [0x00, 0x7a, 0xcc];
const SELECTION = [0x09, 0x47, 0x71];
const CARET = [0xae, 0xaf, 0xad];

const failures = [];
const results = {};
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

/** Pixels of one colour inside a box. */
function ink(image, colour, box, tolerance = 12) {
  let count = 0;
  for (let y = box.top; y < box.bottom; y += 1) {
    for (let x = box.left; x < box.right; x += 1) {
      if (near(image.at(x, y), colour, tolerance)) count += 1;
    }
  }
  return count;
}

/** The query box's background, at a tolerance tight enough that antialiased text is not counted. */
const INPUT_TOLERANCE = 4;

/**
 * Pixels of a box whose blue runs ahead of its red: a glyph drawn in the accent colour, which is
 * antialiased between the accent and the box's own grey, so no pixel is the accent itself.
 */
function bluish(image, box) {
  let count = 0;
  for (let y = box.top; y < box.bottom; y += 1) {
    for (let x = box.left; x < box.right; x += 1) {
      const pixel = image.at(x, y);
      if (pixel[2] - pixel[0] > 30 && pixel[2] > 80) count += 1;
    }
  }
  return count;
}

/** Pixels of a box that are not the sidebar's own background: a row's ink, or nothing. */
function rowInk(image, box) {
  let count = 0;
  for (let y = box.top; y < box.bottom; y += 1) {
    for (let x = box.left; x < box.right; x += 1) {
      if (!near(image.at(x, y), BG_SIDE, 10)) count += 1;
    }
  }
  return count;
}

/** The widest run of one colour on a row of the screenshot: the matched run's own span. */
function span(image, colour, y, box) {
  let widest = null;
  let run = null;
  for (let x = box.left; x < box.right; x += 1) {
    if (near(image.at(x, y), colour, 8)) {
      run = run === null ? { left: x, right: x } : { left: run.left, right: x };
    } else if (run) {
      if (widest === null || run.right - run.left > widest.right - widest.left) widest = { ...run };
      run = null;
    }
  }
  if (run && (widest === null || run.right - run.left > widest.right - widest.left)) widest = run;
  return widest;
}

/** A seeded file, in the origin private file system; the page lists it on the next load. */
async function seed(page, files) {
  await page.evaluate(async (files) => {
    const root = await navigator.storage.getDirectory();
    for (const [name, text] of Object.entries(files)) {
      const handle = await root.getFileHandle(name, { create: true });
      const writable = await handle.createWritable();
      await writable.write(text);
      await writable.close();
    }
  }, files);
}

async function gate(page) {
  return Promise.race([
    page
      .waitForSelector("#store", { state: "visible", timeout: 20000 })
      .then(() => "start")
      .catch(() => "none"),
    page.waitForSelector("canvas", { timeout: 20000 }).then(() => "canvas").catch(() => "none"),
  ]);
}

async function boot(page) {
  if ((await gate(page)) === "start") await page.click("#store");
  await page.waitForSelector("canvas", { timeout: 120000 });
  await page.waitForTimeout(1200);
}

const FILES = {
  "alpha.rs": "zebrafish zebrafishs Zebrafish\nfn a() {}\nlet x = zebrafish;\n",
  "beta.md": "# notes\n\nzebrafish here.\n",
  "secret.txt": "zebrafish zebrafish zebrafish zebrafish\n",
  ".gitignore": "secret.txt\n",
};

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: VIEWPORT, deviceScaleFactor: 1 });
// The three seams a canvas does not have: the tab strip, the editor's caret and selection, and the
// viewport's line and column.
await context.addInitScript(() => {
  globalThis.__rscodeTabSink = (state) => {
    globalThis.__rscodeTabs = state;
  };
  globalThis.__rscodeScrollSink = (state) => {
    globalThis.__rscodeScroll = state;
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
await boot(page);
// The folder is written through its own handles and the page reads it again from disk, so what the
// search lists is what the folder holds rather than the four buffers the first boot compiled in.
await seed(page, FILES);
await page.reload({ waitUntil: "load", timeout: 120000 });
await boot(page);

const search = () => page.evaluate(() => globalThis.__rscodeSearch ?? null);
const editor = () => page.evaluate(() => ({ tabs: globalThis.__rscodeTabs ?? null, find: globalThis.__rscodeFind ?? null, scroll: globalThis.__rscodeScroll ?? null }));
const shot = async (path) => readPng(await page.screenshot(path === undefined ? {} : { path }));
const click = async (x, y, wait = 300) => {
  await page.mouse.click(x, y);
  await page.waitForTimeout(wait);
};
const press = async (key, wait = 300) => {
  await page.keyboard.press(key);
  await page.waitForTimeout(wait);
};
const type = async (text, wait = 400) => {
  await page.keyboard.type(text);
  await page.waitForTimeout(wait);
};

const folder = await page.evaluate(() => globalThis.__rscodeFs.entries.map((entry) => entry.name));

// ------------------------------------------------------------ 0. the sidebar as the page opens
const opened = await search();
const opening = await shot(`${out}-explorer.png`);
/// The explorer's second and third rows: the files `Cargo.toml` and `README.md`, which are never the
/// active tab here, so their pixels are the rows' own ink and not a selection band.
const EXPLORER_ROW = { left: SIDEBAR.left, right: SIDEBAR.right, top: 96, bottom: 118 };
const EXPLORER_ROW_BELOW = { left: SIDEBAR.left, right: SIDEBAR.right, top: 118, bottom: 140 };
const explorerInk = rowInk(opening, EXPLORER_ROW);
const queryBoxInk = (image) => ink(image, BG_INPUT, { left: QUERY.left + 1, right: QUERY.right - 1, top: QUERY.top + 1, bottom: QUERY.bottom - 1 }, INPUT_TOLERANCE);
results.boot = { sidebar: opened?.sidebar, queryBox: queryBoxInk(opening), explorerInk, folder };
check("the page publishes the search view's state", opened !== null, opened);
check("the sidebar opens on the explorer", opened?.sidebar === "explorer", opened?.sidebar);
check("the folder holds the seeded files", FILES["alpha.rs"] !== undefined && folder.includes("alpha.rs") && folder.includes("secret.txt"), folder);
check("the explorer draws its rows and no query box", explorerInk > 20 && results.boot.queryBox < 40, results.boot);

// ------------------------------------- 1. the search icon switches the drawer, and back again
await click(SEARCH_CELL.x, SEARCH_CELL.y);
const switched = await search();
const searchShot = await shot(`${out}-search.png`);
const box = queryBoxInk(searchShot);
const ring = ink(searchShot, ACCENT, { left: QUERY.left, right: QUERY.right, top: QUERY.top, bottom: QUERY.top + 1 });
results.switched = { sidebar: switched?.sidebar, focused: switched?.focused, queryBox: box, focusRing: ring, explorerInk: rowInk(searchShot, EXPLORER_ROW_BELOW) };
check("the search icon switches the sidebar to the Search view", switched?.sidebar === "search", switched?.sidebar);
check("the view's query box has the keyboard when it opens", switched?.focused === true, switched?.focused);
check(`the query box is drawn: ${box} pixels of input.background`, box > 2500, box);
check("its focused border is drawn in the accent colour", ring > 100, ring);
check("the explorer's rows are not under it", results.switched.explorerInk === 0, results.switched.explorerInk);

// -------------------------------------- 2. typing searches: five hits in two files, drawn as a tree
await type("zebrafish");
const typed = await search();
const tree = await shot(`${out}-query.png`);
const fileRow = { left: SIDEBAR.left, right: SIDEBAR.right, top: ROWS_TOP, bottom: ROWS_TOP + ROW };
const firstHit = { left: SIDEBAR.left, right: SIDEBAR.right, top: ROWS_TOP + ROW, bottom: ROWS_TOP + 2 * ROW };
const span1 = span(tree, MATCH, ROWS_TOP + ROW + 4, { left: SIDEBAR.left, right: SIDEBAR.right });
const span2 = span(tree, MATCH, ROWS_TOP + 2 * ROW + 4, { left: SIDEBAR.left, right: SIDEBAR.right });
const badge = ink(tree, BADGE, { left: 200, right: SIDEBAR.right, top: fileRow.top + 2, bottom: fileRow.bottom - 2 });
const hitNumbers = rowInk(tree, { ...HIT_NUMBER, top: firstHit.top + 2, bottom: firstHit.bottom - 2 });
results.query = {
  count: typed?.count,
  files: typed?.files,
  message: typed?.message,
  results: typed?.results,
  span1,
  span2: span2,
  badge,
  hitNumbers,
  messageInk: rowInk(tree, { left: SIDEBAR.left, right: SIDEBAR.right, top: MESSAGE.top, bottom: MESSAGE.bottom }),
  explorerInk: rowInk(tree, EXPLORER_ROW_BELOW),
};
check("typing into the box reaches the query", typed?.query === "zebrafish", typed?.query);
check("it finds the five hits the folder holds", typed?.count === 5, typed);
check("in two files", typed?.files === 2, typed?.files);
check('the count message reads "5 results in 2 files"', typed?.message === "5 results in 2 files", typed?.message);
check(
  "the tree is a row per file with its hits under it",
  JSON.stringify(typed?.results?.map((file) => [file.name, file.count])) === JSON.stringify([["alpha.rs", 4], ["beta.md", 1]]),
  typed?.results?.map((file) => [file.name, file.count]),
);
check(
  "the first hit is line 1 column 1 of alpha.rs",
  typed?.results?.[0]?.hits?.[0]?.line === 1 && typed?.results?.[0]?.hits?.[0]?.column === 1,
  typed?.results?.[0]?.hits?.[0],
);
check("the message is drawn under the box", results.query.messageInk > 40, results.query.messageInk);
check(`the file row draws its count badge (${badge} pixels)`, badge > 150, badge);
check(`the first hit row draws its line number`, hitNumbers > 4, hitNumbers);
// The first hit starts the line, so its run starts at the preview's own left edge and is as wide as
// the query is long.
check(
  `the matched run is drawn in the find-match colour at x ${HIT_TEXT}..${Math.round(HIT_TEXT + 9 * ADVANCE)}`,
  span1 !== null && Math.abs(span1.left - HIT_TEXT) <= 2 && Math.abs(span1.right - (HIT_TEXT + 9 * ADVANCE)) <= 3,
  span1,
);
check(
  "the second hit's run starts after the ten characters before it",
  span2 !== null && Math.abs(span2.left - (HIT_TEXT + 10 * ADVANCE)) <= 3,
  span2,
);
const outside = span1 === null ? -1 : ink(tree, MATCH, { left: firstHit.left, right: span1.left - 1, top: firstHit.top, bottom: firstHit.bottom }, 8) + ink(tree, MATCH, { left: span1.right + 2, right: firstHit.right, top: firstHit.top, bottom: firstHit.bottom }, 8);
check(`the match colour is only under the run: ${outside} pixels beside it`, outside === 0, { span1, outside });

// ------------------------------- 3. the two toggles move the count in the direction they must
const toggleBox = (box) => ({ left: box.left, right: box.right, top: box.top + 1, bottom: box.bottom - 1 });
const before = { left: bluish(tree, toggleBox(CASE_TOGGLE)), right: bluish(tree, toggleBox(WORD_TOGGLE)) };
await click(CASE_TOGGLE.x, CASE_TOGGLE.y);
const cased = await search();
const casedShot = await shot(`${out}-case.png`);
results.case = {
  matchCase: cased?.matchCase,
  count: cased?.count,
  inside: cased?.results?.flatMap((file) => file.hits.map((hit) => hit.inside)),
  toggleInk: bluish(casedShot, toggleBox(CASE_TOGGLE)),
  before: before.left,
  badge: ink(casedShot, BADGE, { left: 200, right: SIDEBAR.right, top: ROWS_TOP + 2, bottom: ROWS_TOP + ROW - 2 }),
};
check("Aa turns matchCase on", cased?.matchCase === true, cased?.matchCase);
check(`Aa drops the capitalised hit: 5 -> ${cased?.count}`, cased?.count === 4, results.case.inside);
check("no hit is the capitalised one any more", !results.case.inside?.includes("Zebrafish"), results.case.inside);
check("the toggle is drawn in the accent colour while it is on", results.case.toggleInk > 20 && before.left === 0, { on: results.case.toggleInk, off: before.left });

await click(WORD_TOGGLE.x, WORD_TOGGLE.y);
const worded = await search();
const wordedShot = await shot(`${out}-word.png`);
results.word = {
  wholeWord: worded?.wholeWord,
  count: worded?.count,
  inside: worded?.results?.flatMap((file) => file.hits.map((hit) => hit.inside)),
  toggleInk: bluish(wordedShot, toggleBox(WORD_TOGGLE)),
  before: before.right,
};
check("ab| turns wholeWord on", worded?.wholeWord === true, worded?.wholeWord);
check(`ab| drops the suffixed hit: 4 -> ${worded?.count}`, worded?.count === 3, results.word.inside);
check("no hit is the suffixed one any more", !results.word.inside?.includes("zebrafishs"), results.word.inside);
check("the second toggle is drawn in the accent colour too", results.word.toggleInk > 20 && before.right === 0, { on: results.word.toggleInk, off: before.right });

// Both back off: the five hits are the fixture the rest of the probe clicks on.
await click(CASE_TOGGLE.x, CASE_TOGGLE.y);
await click(WORD_TOGGLE.x, WORD_TOGGLE.y);
const restored = await search();
check("turning both off brings the five hits back", restored?.count === 5 && restored?.matchCase === false && restored?.wholeWord === false, restored);

// ---------------------------- 4. a click on a hit opens the file with the match selected
const secondHit = { y: ROWS_TOP + 2 * ROW + ROW / 2 };
await click(HIT_TEXT + 20, secondHit.y, 500);
const openedFile = await editor();
const hit = restored?.results?.[0]?.hits?.[1];
const line = "zebrafish zebrafishs Zebrafish";
results.open = {
  hit,
  active: openedFile.tabs?.active,
  open: openedFile.tabs?.open,
  caretLine: openedFile.scroll?.caretLine,
  caretColumn: openedFile.scroll?.caretColumn,
  selection: openedFile.find?.selection,
  caret: openedFile.find?.caret,
  offset: openedFile.scroll?.text === FILES["alpha.rs"] ? line.indexOf("zebrafish", 1) : null,
  focused: (await search())?.focused,
};
check("the click opens alpha.rs in the editor", openedFile.tabs?.active === "alpha.rs", openedFile.tabs?.active);
check(
  "the caret is on the hit's line and at its first column",
  openedFile.scroll?.caretLine === hit?.line - 1 && openedFile.scroll?.caretColumn === hit?.column - 1 + 9,
  { caret: [openedFile.scroll?.caretLine, openedFile.scroll?.caretColumn], hit },
);
const expected = [line.indexOf("zebrafish", 1), line.indexOf("zebrafish", 1) + 9];
check(
  `the match is the selection, ${JSON.stringify(expected)}, with the caret at its end`,
  Array.isArray(openedFile.find?.selection) && openedFile.find.selection[0] === expected[0] && openedFile.find.selection[1] === expected[1] && openedFile.find?.caret === expected[1],
  { selection: openedFile.find?.selection, caret: openedFile.find?.caret, expected },
);
check("the editor holds the file the search opened", openedFile.scroll?.text === FILES["alpha.rs"], openedFile.scroll?.text?.slice(0, 40));
const selected = await shot(`${out}-open.png`);
const selectionBand = { left: EDITOR.left + 60, right: VIEWPORT.width, top: EDITOR.top, bottom: EDITOR.top + EDITOR.lineHeight };
results.open.selectionInk = ink(selected, SELECTION, selectionBand, 20);
check(`the selection is drawn in the editor (${results.open.selectionInk} pixels)`, results.open.selectionInk > 20, results.open.selectionInk);
check("the query box gives the keyboard up to the file it opened", results.open.focused === false, results.open.focused);
const blurred = ink(selected, ACCENT, { left: QUERY.left, right: QUERY.right, top: QUERY.top, bottom: QUERY.top + 1 });
check("so its border is no longer the focused one", blurred === 0, blurred);

// --------------------- 5. Ctrl/Cmd+Shift+F focuses the query box, from the editor and the explorer
await press("Control+Shift+f");
const focused = await search();
const focusedShot = await shot(`${out}-findInFiles.png`);
results.findInFiles = {
  sidebar: focused?.sidebar,
  focused: focused?.focused,
  query: focused?.query,
  count: focused?.count,
  ring: ink(focusedShot, ACCENT, { left: QUERY.left, right: QUERY.right, top: QUERY.top, bottom: QUERY.top + 1 }),
};
check("Ctrl+Shift+F opens the Search view", focused?.sidebar === "search", focused?.sidebar);
check("and puts the keyboard in its query box", focused?.focused === true, focused?.focused);
check("its border is the focused one again", results.findInFiles.ring > 100, results.findInFiles.ring);
check("the query it held is still there, with its results", focused?.query === "zebrafish" && focused?.count === 5, { query: focused?.query, count: focused?.count });
await type("s");
const appended = await search();
check("a keystroke now goes to the query", appended?.query === "zebrafishs", appended?.query);
await press("Backspace");

// 6. the explorer comes back with the rows it had, and Ctrl+Shift+F works from there too
await click(EXPLORER_CELL.x, EXPLORER_CELL.y);
const back = await search();
const backShot = await shot(`${out}-back.png`);
results.explorer = { sidebar: back?.sidebar, ink: rowInk(backShot, EXPLORER_ROW), before: explorerInk, files: (await editor()).tabs?.files };
check("the explorer's icon brings the explorer back", back?.sidebar === "explorer", back?.sidebar);
check(
  `with the rows it had (${results.explorer.ink} pixels, ${explorerInk} before)`,
  Math.abs(results.explorer.ink - explorerInk) <= 4,
  { after: results.explorer.ink, before: explorerInk },
);
check("and the same files it listed", JSON.stringify(results.explorer.files) === JSON.stringify(folder), results.explorer.files);
check("the search view's query is kept while the explorer is up", back?.query === "zebrafish" && back?.count === 5, { query: back?.query, count: back?.count });
await press("Control+Shift+f");
const fromExplorer = await search();
check("Ctrl+Shift+F opens it from the explorer too", fromExplorer?.sidebar === "search" && fromExplorer?.focused === true, fromExplorer);

// ------------------------------------------ 6b. the ignored file contributes no hits
results.ignored = { ignored: restored?.ignored, searched: restored?.searched, listed: folder, count: restored?.count };
check("the folder holds the ignored file", folder.includes("secret.txt"), folder);
check("the search reports it as ignored", JSON.stringify(restored?.ignored) === JSON.stringify(["secret.txt"]), restored?.ignored);
check(
  "it has no row in the tree, so its four hits are not counted",
  !restored?.results?.some((file) => file.name === "secret.txt") && restored?.count === 5,
  { names: restored?.results?.map((file) => file.name), count: restored?.count },
);

// ------------------- 7. Escape hands the keyboard back to the editor, which types again
await press("Escape");
const escaped = await search();
const beforeTyping = (await editor()).scroll?.text ?? "";
await type("Q");
const afterTyping = await editor();
// The caret sits at the end of the selection the hit left behind, so a character replaces it - which
// is also how a find hit behaves, and proves the buffer took the key rather than the query box.
const typedOver = `${beforeTyping.slice(0, expected[0])}Q${beforeTyping.slice(expected[1])}`;
results.escape = {
  focused: escaped?.focused,
  typedOver: afterTyping.scroll?.text === typedOver,
  grew: (afterTyping.scroll?.text?.length ?? 0) - beforeTyping.length,
  caret: afterTyping.find?.caret,
};
check("Escape leaves the query box", escaped?.focused === false, escaped?.focused);
check("and the next keystroke is the editor's, typing over the match it had selected", results.escape.typedOver, results.escape);
check("no console errors", errors.length === 0, errors);

await page.screenshot({ path: `${out}-final.png` });
await browser.close();
results.canvasMs = Date.now() - started;
results.failures = failures;
results.errors = errors;
console.log(JSON.stringify(results, null, 2));
process.exit(failures.length === 0 && errors.length === 0 ? 0 : 1);
