// The five editor behaviours `README-web.md` claims and no probe covered: folding, multi-cursor, the minimap,
// the breadcrumbs and sticky scroll. Six modes, not five: `toggles` is the edge they sit on and it is broken, so
// it is recorded here as a gap rather than as a behaviour - see that mode's comment.
//
//   node web/tools/probe-editor.mjs [url] [outdir] [mode]
//   node web/tools/probe-editor.mjs http://127.0.0.1:8080/ /tmp/editor
//   node web/tools/probe-editor.mjs http://127.0.0.1:8080/ /tmp/editor fold
//
// Each mode seeds its own folder, so the explorer's rows are fixed by the seed rather than by what an earlier
// mode left open, and each mode asserts what the page *draws* - a pixel fact or a file the page wrote - never
// what a DOM node says, because the workbench draws on a canvas and the page carries no accessibility mirror:
// `readState()` answers `buffer: null` here, and the only text a probe can read back is a file the page saved
// (`globalThis.rscode.fs.pick()`, the tree `web/app/index.html` publishes).
//
// Geometry, measured on the served page rather than carried over from the feasibility page, for the 1200x800
// viewport `openPage` opens: the explorer's first row is at y=105 and each row is 25 px lower; the tab strip ends
// at y=68; the breadcrumb band is y=72..84; the editor's text starts at y=88 and a line is 16 px; the gutter is
// x=226..276 and the text x=290..1000. The minimap is not assumed - it is the run of columns in x=960..1175 whose
// content is taller than fifty rows, which on this build is x=1073..1102, right of the text and left of the
// scrollbar at x=1181. Every assertion that depends on one of these says so.
import { readFileSync } from "node:fs";
import fs from "node:fs";
import { readPng } from "./png.mjs";
import { launch, openPage, seedFolder, waitForWorkbench } from "./probe-page.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8080/";
const outdir = process.argv[3] ?? "/tmp/editor";
const wanted = process.argv[4] ?? null;

fs.mkdirSync(outdir, { recursive: true });

// The editor's own background, sampled from a corner of the text area rather than assumed, so a theme change
// moves one number instead of failing five assertions.
const empty = [960, 720];

const pngCache = new Map();
function shot(file) {
  return readPng(readFileSync(file));
}
function pixels(file) {
  if (!pngCache.has(file)) pngCache.set(file, shot(file));
  return pngCache.get(file);
}
function distance(a, b) {
  return Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]);
}

// Runs of rows that carry text: at least `hits` pixels away from the background in the given column window, so
// a one-pixel indent guide or a highlight edge is not a row.
function rows(file, { x0, x1, y0, y1, hits = 6, min = 30, bg }) {
  const png = pixels(file);
  const found = [];
  for (let y = y0; y <= y1; y += 1) {
    let count = 0;
    let first = null;
    for (let x = x0; x <= x1; x += 1) {
      if (distance(png.at(x, y), bg) > min) {
        count += 1;
        if (first === null) first = x;
      }
    }
    if (count >= hits) found.push({ y, first, count });
  }
  const bands = [];
  for (const row of found) {
    const last = bands[bands.length - 1];
    if (last && row.y - last.end <= 2) {
      last.end = row.y;
      last.first = Math.min(last.first, row.first);
    } else {
      bands.push({ start: row.y, end: row.y, first: row.first });
    }
  }
  return bands;
}

// Rows that carry anything at all, counted one by one: the minimap is a solid block of them, so its height is
// a count of rows, not of runs.
function filled(file, { x0, x1, y0, y1, min = 10, bg }) {
  const png = pixels(file);
  let count = 0;
  let first = null;
  for (let y = y0; y <= y1; y += 1) {
    for (let x = x0; x <= x1; x += 1) {
      if (distance(png.at(x, y), bg) > min) {
        count += 1;
        if (first === null) first = y;
        break;
      }
    }
  }
  return { count, first };
}

// Runs of columns that carry pixels: the breadcrumb band's segments, and the minimap's place in the margin.
function columns(file, { x0, x1, y0, y1, gap = 6, min = 30, bg }) {
  const png = pixels(file);
  const found = [];
  for (let x = x0; x <= x1; x += 1) {
    let count = 0;
    for (let y = y0; y <= y1; y += 1) if (distance(png.at(x, y), bg) > min) count += 1;
    if (count > 0) found.push(x);
  }
  const bands = [];
  for (const x of found) {
    const last = bands[bands.length - 1];
    if (last && x - last.end <= gap) last.end = x;
    else bands.push({ start: x, end: x });
  }
  return bands;
}

// How many pixels of `file` differ from `other` inside a rectangle: the measurement behind "this stayed put".
function differences(file, other, { x0, x1, y0, y1 }) {
  const a = pixels(file);
  const b = pixels(other);
  let total = 0;
  for (let y = y0; y <= y1; y += 1) {
    for (let x = x0; x <= x1; x += 1) {
      const left = a.at(x, y);
      const right = b.at(x, y);
      total += Math.abs(left[0] - right[0]) + Math.abs(left[1] - right[1]) + Math.abs(left[2] - right[2]);
    }
  }
  return total;
}

function background(file) {
  return pixels(file).at(empty[0], empty[1]);
}

function check(what, condition, detail) {
  if (!condition) throw new Error(`${what} - ${detail}`);
}

// A page of its own per mode: `seedFolder` reloads, so a shared page would have to re-index the open editors.
async function pageWith(browser, files) {
  const { page, errors } = await openPage(browser, url);
  await seedFolder(page, files);
  await waitForWorkbench(page);
  return { page, errors };
}

async function openFile(page, row) {
  await page.mouse.click(95, 105 + 25 * row);
  await page.waitForTimeout(900);
}

const FILE = ["fn main() {", "    let a = 1;", "    let b = 2;", '    println!("{a}{b}");', "}", "", "fn second() {", "    let c = 3;", "    let d = 4;", "    let e = 5;", "}"].join("\n") + "\n";
const NEST = ["fn outer() {", ...Array.from({ length: 40 }, (_, i) => `    let row_${i} = ${i};`), "    if flag {", ...Array.from({ length: 40 }, (_, i) => `        let inner_${i} = ${i};`), "    }", "}"].join("\n") + "\n";
const LONG = Array.from({ length: 150 }, (_, i) => `fn line_${i}() { let a = ${i}; }`).join("\n") + "\n";

// 1. Folding: `Ctrl+Shift+[` closes the block the caret is in, `Ctrl+Shift+]` opens it again.
//    The assertion is in the text rows: main.rs draws eight of them (its empty lines draw none), closing the
//    block on lines 2-4 from a caret on line 3 takes exactly three away, and the file's last line moves up by
//    exactly three lines - 3 x 19 px, the line height measured on this page. Unfolding restores both.
async function fold(page) {
  await openFile(page, 0);
  const first = `${outdir}/fold-open.png`;
  await page.screenshot({ path: first });
  const bg = background(first);
  const window = { x0: 290, x1: 1000, y0: 86, y1: 700, bg };
  const before = rows(first, window);
  check("folding", before.length >= 8, `main.rs should draw its text before a fold, drew ${before.length} rows`);
  await page.mouse.click(320, 133); // line 3, "    let b = 2;"
  await page.waitForTimeout(250);
  await page.keyboard.press("Control+Shift+BracketLeft");
  await page.waitForTimeout(700);
  const foldedFile = `${outdir}/fold-closed.png`;
  await page.screenshot({ path: foldedFile });
  const folded = rows(foldedFile, window);
  check(
    "folding",
    folded.length === before.length - 3,
    `closing lines 2-4 should take three text rows away: ${before.length} before, ${folded.length} after`,
  );
  const movedBy = before[before.length - 1].start - folded[folded.length - 1].start;
  check("folding", Math.abs(movedBy - 48) <= 4, `the last line should move up three lines - 48 px at this page's 16 px line pitch - it moved ${movedBy}`);
  await page.keyboard.press("Control+Shift+BracketRight");
  await page.waitForTimeout(700);
  const openAgain = `${outdir}/fold-open-again.png`;
  await page.screenshot({ path: openAgain });
  const after = rows(openAgain, window);
  check(
    "folding",
    after.length === before.length && after[after.length - 1].start === before[before.length - 1].start,
    `unfolding should restore every row where it was: ${after.length} rows ending at ${after[after.length - 1].start} against ${before.length} ending at ${before[before.length - 1].start}`,
  );
  return { before: before.length, folded: folded.length, after: after.length, movedBy, shots: [first, foldedFile, openAgain] };
}

// 2. Multi-cursor: `Ctrl+Shift+Down` adds a cursor below, and typing goes into all of them. The page has no
//    mirror to read the buffer from, so the assertion is the file after `Ctrl+S`: the same two characters at
//    the same column on three lines, and nothing else changed. The screenshot is where the three carets and the
//    status bar's "3 selections" are visible, which no pixel assertion can name.
async function multicursor(page) {
  await openFile(page, 0);
  await page.mouse.click(320, 115); // line 2, after its four-space indent
  await page.waitForTimeout(250);
  await page.keyboard.press("Control+Shift+ArrowDown");
  await page.waitForTimeout(250);
  await page.keyboard.press("Control+Shift+ArrowDown");
  await page.waitForTimeout(400);
  const cursors = `${outdir}/multicursor-cursors.png`;
  await page.screenshot({ path: cursors });
  await page.keyboard.type("ZZ");
  await page.waitForTimeout(400);
  const typed = `${outdir}/multicursor-typed.png`;
  await page.screenshot({ path: typed });
  await page.keyboard.press("Control+s");
  await page.waitForTimeout(1000);
  const savedFile = await page.evaluate(() => {
    const tree = JSON.parse(globalThis.rscode.fs.pick());
    return tree.entries.find((entry) => entry.path === "main.rs")?.text ?? null;
  });
  const saved = `${outdir}/multicursor-saved.png`;
  await page.screenshot({ path: saved });
  check("multi-cursor", savedFile !== null, "the page never published main.rs");
  const before = FILE.split("\n");
  const after = savedFile.split("\n");
  const changed = [];
  for (let index = 0; index < Math.max(before.length, after.length); index += 1) {
    if (before[index] !== after[index]) changed.push({ line: index + 1, text: after[index] });
  }
  check(
    "multi-cursor",
    changed.length === 3,
    `two extra cursors should edit three lines, ${changed.length} changed: ${JSON.stringify(changed)}`,
  );
  for (const line of changed) {
    check("multi-cursor", line.text.includes("ZZ"), `line ${line.line} should carry the typed text: ${JSON.stringify(line.text)}`);
  }
  const offsets = changed.map((line) => line.text.indexOf("ZZ"));
  check("multi-cursor", new Set(offsets).size === 1, `the three cursors should insert at one column, got ${JSON.stringify(offsets)}`);
  return { changed, offsets, savedFile, shots: [cursors, typed, saved] };
}

// 3. The minimap: the buffer drawn a few pixels per line in the editor's right margin, so its height tracks the
//    file. A one-line file draws a thumb of two rows and a 150-line file three hundred, in the same column band
//    and from the same top - which is what makes it a map of the text rather than a decoration.
//    The band is derived rather than assumed: a column belongs to the minimap when its content runs down more
//    than fifty rows of the editor, which no text column does (a line of text is twelve pixels tall and the
//    current-line highlight is nineteen), and no scrollbar does either at this height.
async function minimap(page) {
  // Rows: long.rs first, then short.rs, alphabetically.
  await openFile(page, 0);
  const longFile = `${outdir}/minimap-long.png`;
  await page.screenshot({ path: longFile });
  const bg = background(longFile);
  const tall = (() => {
    const png = pixels(longFile);
    const found = [];
    for (let x = 960; x <= 1175; x += 1) {
      let count = 0;
      for (let y = 86; y <= 760; y += 1) if (distance(png.at(x, y), bg) > 10) count += 1;
      if (count > 50) found.push(x);
    }
    return found;
  })();
  check("minimap", tall.length > 4, `no column of the editor is taller than fifty rows, so no minimap: ${tall.length} columns`);
  const left = tall[0];
  const right = tall[tall.length - 1];
  check("minimap", left > 1000, `the minimap should be in the right margin, its columns start at x=${left}`);
  check("minimap", right < 1170, `the minimap should stay left of the scrollbar, its columns end at x=${right}`);
  const manyLines = filled(longFile, { x0: left, x1: right, y0: 86, y1: 760, bg });
  await openFile(page, 1);
  const shortFile = `${outdir}/minimap-short.png`;
  await page.screenshot({ path: shortFile });
  const oneLine = filled(shortFile, { x0: left, x1: right, y0: 86, y1: 760, bg });
  check(
    "minimap",
    manyLines.count >= 100 && oneLine.count <= 4,
    `a one-line file should draw a thumb of a map and 150 lines the map: ${oneLine.count} rows against ${manyLines.count}`,
  );
  check(
    "minimap",
    manyLines.count > 20 * Math.max(oneLine.count, 1),
    `the map should grow with the buffer: ${oneLine.count} rows for one line, ${manyLines.count} for 150`,
  );
  check(
    "minimap",
    oneLine.first === manyLines.first,
    `both maps should start at the editor's first row: ${oneLine.first} against ${manyLines.first}`,
  );
  return { columns: { left, right }, rows: { oneLine: oneLine.count, manyLines: manyLines.count, first: manyLines.first }, shots: [shortFile, longFile] };
}

// 4. Breadcrumbs: the band under the tab strip names the open file's path, one segment per folder. A file at the
//    folder's root draws one segment; `src/lib/deep.rs` draws `src`, `lib` and `deep.rs` with a chevron between
//    them, which is three more runs of pixels in the same band.
async function breadcrumbs(page) {
  // Rows: the directory `src/lib` first, then `main.rs`.
  await openFile(page, 1);
  const rootFile = `${outdir}/breadcrumbs-root.png`;
  await page.screenshot({ path: rootFile });
  const bg = background(rootFile);
  const root = columns(rootFile, { x0: 228, x1: 900, y0: 72, y1: 84, gap: 6, bg });
  check("breadcrumbs", root.length >= 1, "the band under the tab strip drew nothing for a file at the folder's root");
  await openFile(page, 0); // expands src/lib
  await openFile(page, 1); // and its child, deep.rs
  const nestedFile = `${outdir}/breadcrumbs-nested.png`;
  await page.screenshot({ path: nestedFile });
  const nested = columns(nestedFile, { x0: 228, x1: 900, y0: 72, y1: 84, gap: 6, bg });
  check(
    "breadcrumbs",
    nested.length >= root.length + 2,
    `src/lib/deep.rs should draw its path as segments, ${root.length} runs for main.rs and ${nested.length} for the nested file`,
  );
  return { root, nested, shots: [rootFile, nestedFile] };
}

// 5. Sticky scroll: the scopes around the caret stay at the top of the editor while the body scrolls under them.
//    `editor.stickyScroll.enabled` defaults to true in this tree (`crates/config/core-settings.json`), so the
//    assertion is the widget's own edge: the two pinned rows sit on the editor's background and end in a
//    separator row of a lighter colour, and that band is pixel-identical across a one-line scroll while the body
//    below it moves. At the top of the file there is no separator at all, which is the control.
async function sticky(page) {
  await openFile(page, 0);
  await page.mouse.click(600, 300);
  await page.waitForTimeout(300);
  const topFile = `${outdir}/sticky-top.png`;
  await page.screenshot({ path: topFile });
  const bg = background(topFile);
  // The widget's bottom edge, a row of a lighter colour right across the text area.
  const separator = (file) => {
    const png = pixels(file);
    for (let y = 86; y <= 220; y += 1) {
      const pixel = png.at(700, y);
      if (pixel[0] >= 38 && pixel[0] <= 60 && Math.abs(pixel[0] - bg[0]) > 15) return y;
    }
    return null;
  };
  check("sticky scroll", separator(topFile) === null, `the top of the file should draw no pinned band, found one at y=${separator(topFile)}`);
  await page.keyboard.press("Control+End");
  await page.waitForTimeout(800);
  const bottomFile = `${outdir}/sticky-scrolled.png`;
  await page.screenshot({ path: bottomFile });
  const edge = separator(bottomFile);
  check("sticky scroll", edge !== null, "scrolled into the nested block, no pinned band was drawn");
  const pinned = rows(bottomFile, { x0: 290, x1: 1000, y0: 86, y1: edge - 1, bg });
  check("sticky scroll", pinned.length === 2, `the block has two enclosing scopes, so two rows should be pinned, drew ${pinned.length}`);
  await page.mouse.move(600, 400);
  await page.mouse.wheel(0, -19); // one line
  await page.waitForTimeout(700);
  const scrolledAgain = `${outdir}/sticky-scrolled-again.png`;
  await page.screenshot({ path: scrolledAgain });
  const heldStill = differences(bottomFile, scrolledAgain, { x0: 290, x1: 1000, y0: 86, y1: edge - 1 });
  const moved = differences(bottomFile, scrolledAgain, { x0: 290, x1: 1000, y0: edge + 4, y1: 400 });
  check("sticky scroll", heldStill === 0, `the pinned band should not move with the body, it changed by ${heldStill}`);
  check("sticky scroll", moved > 10000, `the body should move by a line, it changed by ${moved}`);
  return { edge, pinned: pinned.length, heldStill, moved, shots: [topFile, bottomFile, scrolledAgain] };
}

// 6. The edge the five above sit on, and the one thing here that does not work: a setting the user changes does
//    not reach the editor. Two halves, both measured:
//
//    - a folder's `.vscode/settings.json` asking for `editor.minimap.enabled: false` is not read, and the minimap
//      is drawn anyway;
//    - the view toggles that write that setting - `editor.action.toggleMinimap`, `breadcrumbs.toggle` and
//      `editor.action.toggleStickyScroll` - run and change nothing, while `View: Toggle Primary Side Bar
//      Visibility` next to them in the same palette redraws the window, so the palette and the keys are fine and
//      what fails is the setting.
//
//    The shape is `Workbench::update_setting` (`workbench/explorer_actions.rs`): it hands the change to the
//    extension host with `Host::send_configuration_change` and applies it when a host echoes it back, and a page
//    has no host; a folder's settings files are read through the same seam, so a page opens with the defaults
//    whatever the folder says. This mode asserts the broken behaviour, so it goes red the day the gap closes -
//    which is what its messages tell the next reader to do about it.
async function toggles(page) {
  // Rows: `.vscode` first, then nest.rs.
  await openFile(page, 1);
  const folderSettings = `${outdir}/toggles-folder-settings.png`;
  await page.screenshot({ path: folderSettings });
  const bg = background(folderSettings);
  const map = filled(folderSettings, { x0: 1066, x1: 1110, y0: 86, y1: 760, bg });
  check(
    "a folder's settings.json",
    map.count > 100,
    `the folder's .vscode/settings.json now reaches the editor: editor.minimap.enabled false took the map away (${map.count} rows drawn). The gap is closed - update web/plan.md's row and this probe`,
  );
  await page.mouse.click(600, 300);
  await page.waitForTimeout(300);
  const whole = { x0: 0, x1: 1199, y0: 0, y1: 799 };
  const palette = async (query) => {
    await page.keyboard.press("Control+Shift+p");
    await page.waitForTimeout(500);
    await page.keyboard.type(query);
    await page.waitForTimeout(900);
    await page.keyboard.press("Enter");
    await page.waitForTimeout(1200);
  };
  const before = `${outdir}/toggles-before.png`;
  await page.screenshot({ path: before });
  // The control: the same palette, a command that redraws the window without writing a setting.
  await palette("view: toggle primary side bar visibility");
  const sidebarOff = `${outdir}/toggles-sidebar.png`;
  await page.screenshot({ path: sidebarOff });
  const sidebar = differences(before, sidebarOff, whole);
  check("the palette", sidebar > 100000, `the control - View: Toggle Primary Side Bar Visibility - should redraw the window, it changed ${sidebar} pixels`);
  await palette("view: toggle primary side bar visibility");
  const restored = `${outdir}/toggles-restored.png`;
  await page.screenshot({ path: restored });
  const noise = differences(before, restored, whole);
  const quiet = Math.max(noise, 2000);
  await palette("view: toggle minimap");
  const minimapOff = `${outdir}/toggles-minimap.png`;
  await page.screenshot({ path: minimapOff });
  const minimap = differences(restored, minimapOff, whole);
  check("editor.action.toggleMinimap", minimap <= quiet, `the minimap toggle now hides the minimap (${minimap} pixels of change against ${noise} of noise). The gap is closed - update web/plan.md's row and this probe`);
  await palette("view: toggle breadcrumbs");
  const crumbsOff = `${outdir}/toggles-breadcrumbs.png`;
  await page.screenshot({ path: crumbsOff });
  const crumbs = differences(minimapOff, crumbsOff, { x0: 228, x1: 900, y0: 70, y1: 86 });
  check("breadcrumbs.toggle", crumbs <= 200, `the breadcrumbs toggle now hides the band (${crumbs} pixels of change). The gap is closed - update web/plan.md's row and this probe`);
  // Sticky scroll shows nothing at the top of a file, so the toggle is judged where it would show something.
  await page.mouse.move(600, 400);
  await page.mouse.wheel(0, 700);
  await page.waitForTimeout(700);
  const scrolled = `${outdir}/toggles-scrolled.png`;
  await page.screenshot({ path: scrolled });
  const pinned = (() => {
    const png = pixels(scrolled);
    for (let y = 86; y <= 220; y += 1) {
      const pixel = png.at(700, y);
      if (pixel[0] >= 38 && pixel[0] <= 60 && Math.abs(pixel[0] - bg[0]) > 15) return y;
    }
    return null;
  })();
  check("sticky scroll", pinned !== null, "the pinned band is gone before the toggle ran - the sticky mode above says it is drawn");
  await palette("view: toggle editor sticky scroll");
  const afterToggle = `${outdir}/toggles-sticky.png`;
  await page.screenshot({ path: afterToggle });
  const stillPinned = differences(scrolled, afterToggle, { x0: 290, x1: 1000, y0: 86, y1: pinned - 1 });
  check("editor.action.toggleStickyScroll", stillPinned === 0, `the sticky-scroll toggle now unpins the band (${stillPinned} pixels of change). The gap is closed - update web/plan.md's row and this probe`);
  return { minimapRowsWithFolderSettings: map.count, sidebar, noise, minimap, crumbs, stillPinned, shots: [folderSettings, sidebarOff, minimapOff, crumbsOff, afterToggle] };
}

const modes = {
  fold: { files: { "main.rs": FILE }, run: fold },
  multicursor: { files: { "main.rs": FILE }, run: multicursor },
  minimap: { files: { "short.rs": "fn only() {}\n", "long.rs": LONG }, run: minimap },
  breadcrumbs: { files: { "main.rs": FILE, "src/lib/deep.rs": "pub fn deep() {\n    1\n}\n" }, run: breadcrumbs },
  sticky: { files: { "nest.rs": NEST }, run: sticky },
  // Recorded as broken on purpose: this mode's assertions hold while the gap is there.
  toggles: { files: { "nest.rs": NEST, ".vscode/settings.json": '{\n  "editor.minimap.enabled": false,\n  "editor.stickyScroll.enabled": false\n}\n' }, run: toggles, expected: "broken" },
};

const chosen = wanted ? [wanted] : Object.keys(modes);
for (const mode of chosen) {
  if (!modes[mode]) throw new Error(`unknown mode ${mode}, expected one of ${Object.keys(modes).join(", ")}`);
}

const browser = await launch();
const results = {};
let failure = null;
try {
  for (const mode of chosen) {
    const { files, run, expected = "works" } = modes[mode];
    const { page, errors } = await pageWith(browser, files);
    const started = Date.now();
    try {
      const result = await run(page);
      await page.waitForTimeout(200);
      if (errors.length > 0) throw new Error(`the console logged: ${errors.join(" | ")}`);
      results[mode] = { expected, holds: true, ms: Date.now() - started, ...result };
      const detail = JSON.stringify(Object.fromEntries(Object.entries(result).filter(([key]) => key !== "shots")));
      // A mode that records a gap holds when the gap is still there; the line says which of the two it is.
      console.log(`${mode}: ${expected === "broken" ? "does not work, as recorded" : "works"} - ${detail}`);
    } catch (error) {
      results[mode] = { expected, holds: false, ms: Date.now() - started, why: error.message };
      console.log(`${mode}: ${expected === "broken" ? "the recorded gap is closed" : "does not work"} - ${error.message}`);
      failure = failure ?? `${mode}: ${error.message}`;
    } finally {
      await page.context().close();
    }
  }
} finally {
  await browser.close();
}
console.log(JSON.stringify({ url, outdir, results }, null, 2));
process.exit(failure ? 1 : 0);
