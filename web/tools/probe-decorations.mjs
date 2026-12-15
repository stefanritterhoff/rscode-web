// Proves the decorations that make a line read as VS Code's, one assertion per surface, in pixels.
//
//   node web/tools/probe-decorations.mjs http://127.0.0.1:8232/ /tmp/decorations
//
// Six things, each named by the theme key that draws it and each read off a screenshot:
//
//   0. `editor.lineHighlightBorder`: Dark Modern sets no `editor.lineHighlightBackground`, so the
//      line at the caret is a 2px box in #282828 - `currentLineHighlight.ts` - and no other line has
//      one. The box is a border and not a fill, so the caret row's own middle is still #1e1e1e, the
//      gutter is outside it, and a non-empty selection hides it (`_shouldRenderInContent`).
//   1. `editorIndentGuide.background1` #404040 and `editorIndentGuide.activeBackground1` #707070: 1px
//      lines at every tab stop of the line's indentation, `(level - 1) * editor.tabSize` character
//      advances from the text's left edge, the one at the caret's own level brighter.
//   2. the same guides after `editor.tabSize` goes 4 -> 2: twice as many, half as far apart.
//   3. `editorBracketHighlight.foreground1..3` by nesting depth, and
//      `editorBracketHighlight.unexpectedBracket.foreground` on a bracket with no partner.
//   4. `editorBracketMatch.background` #0064001A over #1e1e1e and `.border` #888: the box around
//      both ends of the pair the caret sits on, and nothing when the caret is not on a bracket.
//   5. the folding chevron in `editorGutter.foldingControlForeground` on the line that opens a
//      foldable range and on no other, and `editorOverviewRuler.border` / the caret's mark in
//      `editorCursor.foreground` at 0.7 / the selection's mark in
//      `editorOverviewRuler.selectionHighlightForeground` in the scrollbar's column.
//
// The numbers are the ones `web/feasibility/src/theme.rs` holds, quoted with the key they come from:
// the colours are composited onto `BG` because the canvas paints opaque rows, and the geometry is
// the spike's own chrome - `EDITOR_X` 238, `GUTTER_NUMBER_WIDTH` 52, `LINE_HEIGHT` 20 - which is
// where the first row starts (y 56) and where the character grid starts (x 290). The advance and
// `editor.tabSize` come from the `__rscodeRows` seam, so a guide's expected column is the number the
// layout used and not one read back off a glyph.
import fs from "node:fs";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8232/";
const out = process.argv[3] ?? "/tmp/decorations";

const BG = [0x1e, 0x1e, 0x1e];
/// `editor.lineHighlightBorder` (#282828, `editorColorRegistry.ts`), 2px wide.
const LINE_HIGHLIGHT = [0x28, 0x28, 0x28];
const LINE_HIGHLIGHT_WIDTH = 2;
/// `editorIndentGuide.background1` (Dark's #404040 through Dark+) and `.activeBackground1` (#707070).
const GUIDE = [0x40, 0x40, 0x40];
const GUIDE_ACTIVE = [0x70, 0x70, 0x70];
/// `editorBracketHighlight.foreground1..2`: #FFD700 and #DA70D6.
const BRACKET_1 = [0xff, 0xd7, 0x00];
const BRACKET_2 = [0xda, 0x70, 0xd6];
/// `editorBracketHighlight.unexpectedBracket.foreground`: RGBA(255,18,18,0.8) over #1e1e1e.
const BRACKET_UNEXPECTED = [0xd2, 0x14, 0x14];
/// `editorBracketMatch.background` #0064001A over #1e1e1e, and `.border` #888.
const BRACKET_MATCH_BG = [0x1b, 0x25, 0x1b];
const BRACKET_MATCH_BORDER = [0x88, 0x88, 0x88];
/// `editorGutter.foldingControlForeground`, Dark Modern's `icon.foreground` #CCCCCC.
const FOLDING = [0xcc, 0xcc, 0xcc];
/// `editorOverviewRuler.border` #010409 (dark_modern.json).
const RULER_BORDER = [0x01, 0x04, 0x09];
/// `editorCursor.foreground` #AEAFAD at 0.7 over #1e1e1e, the ruler's mark for the caret's line.
const RULER_CURSOR = [0x83, 0x84, 0x82];
/// `editorOverviewRuler.selectionHighlightForeground` #A0A0A0CC over #1e1e1e.
const RULER_SELECTION = [0x86, 0x86, 0x86];

const EDITOR_X = 238;
const EDITOR_Y = 56;
const GUTTER = 52;
const LINE_HEIGHT = 20;
const ORIGIN_X = EDITOR_X + GUTTER;
/// `editor.scrollbar.verticalScrollbarSize`: the column the scrollbar and the overview ruler share,
/// which is where a line's box stops.
const SCROLLBAR_WIDTH = 14;
const VIEWPORT = { width: 1000, height: 760 };
const RULER_LEFT = VIEWPORT.width - SCROLLBAR_WIDTH;
/// The gutter's folding cell: the line number's own 12px of right padding.
const FOLD_CELL = { left: ORIGIN_X - 12, right: ORIGIN_X };
/// A column of a row belongs to a vertical line when it holds its colour for the row's whole height;
/// a glyph's stem is a dozen rows at most, and antialiasing passes through every grey in between.
const FULL_HEIGHT = LINE_HEIGHT - 2;

const failures = [];
const results = {};
const near = (pixel, colour, tolerance = 12) =>
  Math.abs(pixel[0] - colour[0]) + Math.abs(pixel[1] - colour[1]) + Math.abs(pixel[2] - colour[2]) <= tolerance;
const hex = (pixel) => `#${pixel.map((value) => value.toString(16).padStart(2, "0")).join("")}`;
const check = (where, condition, detail) => {
  if (!condition) failures.push(`${where}: ${detail}`);
};

/** Every pixel of a box that is within `tolerance` of `colour`. */
function ink(image, colour, box, tolerance = 12) {
  const found = [];
  for (let y = box.top; y < box.bottom; y += 1) {
    for (let x = box.left; x < box.right; x += 1) {
      if (near(image.at(x, y), colour, tolerance)) found.push({ x, y });
    }
  }
  return found;
}

/**
 * The columns of a row band that hold `colour` for the whole row: what a vertical line - a guide, a
 * border - covers, and what a glyph does not.
 */
function columns(image, colour, box, tolerance = 12) {
  const found = [];
  for (let x = box.left; x < box.right; x += 1) {
    let rows = 0;
    for (let y = box.top; y < box.bottom; y += 1) {
      if (near(image.at(x, y), colour, tolerance)) rows += 1;
    }
    if (rows >= FULL_HEIGHT) found.push(x);
  }
  return found;
}

/** The row a line is drawn in: row 1 starts at y 56 and a row is 20px tall. */
const band = (line, left = ORIGIN_X, right = RULER_LEFT) => ({
  left,
  right,
  top: EDITOR_Y + (line - 1) * LINE_HEIGHT,
  bottom: EDITOR_Y + line * LINE_HEIGHT,
});

/** Adjacent columns of one line, merged: a guide at a fractional x is antialiased over two. */
function clusters(hits) {
  const runs = [];
  let run = null;
  for (const x of hits) {
    if (run && x - run.end <= 1) run.end = x;
    else runs.push((run = { start: x, end: x }));
  }
  return runs;
}

/** The strongest pixel of a column, `x - 1 .. x + 1` at the row's middle: a guide's own colour. */
function strongest(image, line, column) {
  const y = band(line).top + LINE_HEIGHT / 2;
  // A guide's x is a multiple of the advance, which is not a whole number: the layout rounds it.
  const x = Math.round(column);
  let best = image.at(x, y);
  for (const candidate of [x - 1, x + 1]) {
    const pixel = image.at(candidate, y);
    const distance = (value) => Math.abs(value[0] - BG[0]) + Math.abs(value[1] - BG[1]) + Math.abs(value[2] - BG[2]);
    if (distance(pixel) > distance(best)) best = pixel;
  }
  return best;
}

/**
 * The guides of one line: the columns of its indentation zone - the text's left edge to the first
 * character of the row - that hold a guide for the row's whole height, merged into one entry per
 * guide line. Both guide colours count, because the active one is a guide too, and a 25%-covered
 * column counts because a guide at a fractional x is antialiased: #404040 is 102 away from the
 * background, 72 from the line box's #282828 - which sits on the same column as the first guide of
 * the caret's line - and its own colour at any coverage above a quarter is inside 60.
 */
function guides(image, line, indentColumns, advance) {
  const zone = band(line, ORIGIN_X - 2, ORIGIN_X + indentColumns * advance - 2);
  const hits = [];
  for (let x = zone.left; x < zone.right; x += 1) {
    let rows = 0;
    for (let y = zone.top; y < zone.bottom; y += 1) {
      const pixel = image.at(x, y);
      if (near(pixel, GUIDE, 60) || near(pixel, GUIDE_ACTIVE, 60)) rows += 1;
    }
    if (rows >= FULL_HEIGHT) hits.push(x);
  }
  // The strongest column of each run is where the line actually sits.
  return clusters(hits).map((run) => {
    let best = run.start;
    for (let x = run.start; x <= run.end; x += 1) {
      if (!near(image.at(x, band(line).top + 2), BG, 20)) best = x;
    }
    return best;
  });
}

async function boot(page) {
  await Promise.race([
    page
      .waitForSelector("#store", { state: "visible", timeout: 20000 })
      .then(() => page.click("#store"))
      .catch(() => {}),
    page.waitForSelector("canvas", { timeout: 20000 }).catch(() => {}),
  ]);
  await page.waitForSelector("canvas", { timeout: 120000 });
  await page.waitForTimeout(1200);
}

const browser = await (await import("playwright")).chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: VIEWPORT });
// The tab strip's seam: the folder's listing, so a probe clicks the row of the file it means instead
// of assuming the explorer's order.
await context.addInitScript(() => {
  globalThis.__rscodeTabSink = (state) => {
    globalThis.__rscodeTabs = state;
  };
  // The viewport's own state - the caret's line, the scroll position - arrives through a sink too.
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

await page.goto(url, { waitUntil: "load", timeout: 120000 });
await boot(page);

const read = () =>
  page.evaluate(() => ({
    rows: globalThis.__rscodeRows ?? null,
    tabs: globalThis.__rscodeTabs ?? null,
    scroll: globalThis.__rscodeScroll ?? null,
    config: globalThis.__rscodeConfig ?? null,
  }));

/** One screenshot, decoded. */
async function shot(name) {
  const path = `${out}-${name}.png`;
  await page.screenshot({ path });
  return readPng(fs.readFileSync(path));
}

/**
 * The character cell's advance: the layout's own number from `__rscodeRows`, or the 7.2px Lilex
 * gives at 12px when the seam does not carry it - a build without the seam should fail on the
 * decorations being missing, not on an arithmetic error under the pointer.
 */
async function advance_px() {
  const rows = (await read()).rows;
  return typeof rows?.advance === "number" ? rows.advance : 7.2;
}

/** A press in the editor at a character cell: `column` is one-based, as VS Code counts it. */
async function clickCell(line, column) {
  const advance = await advance_px();
  const x = ORIGIN_X + (column - 1) * advance + advance / 2;
  const y = EDITOR_Y + (line - 1) * LINE_HEIGHT + LINE_HEIGHT / 2;
  await page.mouse.click(x, y);
  await page.waitForTimeout(300);
}

/** A file's row in the explorer, from the listing the tab seam publishes. */
async function openFile(name) {
  const files = (await read()).tabs?.files ?? [];
  const index = files.indexOf(name);
  if (index < 0) return false;
  await page.mouse.click(88, 85 + 22 * index);
  await page.waitForTimeout(400);
  return true;
}

const start = await read();
// The advance is the layout's own number when the seam publishes it - it is what the caret, a click
// and a guide all step by - and the 7.2px Lilex gives at 12px when it does not, so a build without
// the seam fails on the decorations being missing rather than on an arithmetic error.
const advance = await advance_px();
results.boot = { active: start.tabs?.active, rows: start.rows };
check("boot", start.rows !== null, "the editor published no __rscodeRows");
check("boot", start.tabs?.files?.includes("main.rs"), `the folder holds ${JSON.stringify(start.tabs?.files)}`);
check("boot", typeof start.rows?.advance === "number", `the editor published no advance: ${start.rows?.advance}`);
check("boot", start.rows?.tabSize === 4, `editor.tabSize reads ${start.rows?.tabSize}`);
check("boot", start.tabs?.active === "main.rs", `the active tab is ${start.tabs?.active}`);

// ---------------------------------------------------------------------------------------------
// 0. The caret's line is boxed in `editor.lineHighlightBorder` and no other line is
// ---------------------------------------------------------------------------------------------
// Line 1 is indented by nothing, so nothing else is drawn where the box's left edge is.
await clickCell(1, 3);
const boxed = await shot("line-highlight");
const line1 = band(1);
const line2 = band(2);
const middle = line1.top + LINE_HEIGHT / 2;
results.lineHighlight = {
  caretLine: (await read()).scroll?.caretLine,
  top: hex(boxed.at(900, line1.top)),
  bottom: hex(boxed.at(900, line1.top + LINE_HEIGHT - 1)),
  above: hex(boxed.at(900, line1.top - 1)),
  rowAbove: hex(boxed.at(900, line2.top)),
  middle: hex(boxed.at(900, middle)),
  leftEdge: hex(boxed.at(ORIGIN_X, middle + 2)),
  rightEdge: hex(boxed.at(RULER_LEFT - 1, middle + 2)),
  gutter: hex(boxed.at(ORIGIN_X - 4, middle)),
};
check(
  "lineHighlight",
  near(boxed.at(900, line1.top), LINE_HIGHLIGHT, 6) && near(boxed.at(900, line1.top + 1), LINE_HIGHLIGHT, 6),
  `the caret row's top ${LINE_HIGHLIGHT_WIDTH}px are ${hex(boxed.at(900, line1.top))} / ${hex(boxed.at(900, line1.top + 1))}, expected #282828`,
);
check(
  "lineHighlight",
  near(boxed.at(900, line1.top + LINE_HEIGHT - 1), LINE_HIGHLIGHT, 6) &&
    near(boxed.at(900, line1.top + LINE_HEIGHT - 2), LINE_HIGHLIGHT, 6),
  `the caret row's bottom ${LINE_HIGHLIGHT_WIDTH}px are ${hex(boxed.at(900, line1.top + LINE_HEIGHT - 1))} / ${hex(boxed.at(900, line1.top + LINE_HEIGHT - 2))}, expected #282828`,
);
check(
  "lineHighlight",
  near(boxed.at(900, line2.top + LINE_HEIGHT - 1), BG, 6) && near(boxed.at(900, line2.top), BG, 6),
  `the row below carries ${hex(boxed.at(900, line2.top + LINE_HEIGHT - 1))} / ${hex(boxed.at(900, line2.top))} in the same columns, expected the background`,
);
// A border and not a fill: Dark Modern leaves `editor.lineHighlightBackground` unset.
check(
  "lineHighlight",
  near(boxed.at(900, middle), BG, 6),
  `the row's middle is ${hex(boxed.at(900, middle))}, expected the background: the box is a border, not a fill`,
);
// The box spans the content: from the text's left edge to the scrollbar's, and the gutter is outside.
check(
  "lineHighlight",
  near(boxed.at(ORIGIN_X, middle + 2), LINE_HIGHLIGHT, 6) &&
    near(boxed.at(RULER_LEFT - 1, middle + 2), LINE_HIGHLIGHT, 6),
  `the box's left and right edges are ${hex(boxed.at(ORIGIN_X, middle + 2))} / ${hex(boxed.at(RULER_LEFT - 1, middle + 2))}, expected #282828`,
);
check(
  "lineHighlight",
  near(boxed.at(ORIGIN_X - 4, middle), BG, 6),
  `the gutter beside the box is ${hex(boxed.at(ORIGIN_X - 4, middle))}, expected the background: the gutter is not boxed`,
);

// 0b. A selection hides it: `_shouldRenderInContent` requires an empty selection.
await page.keyboard.down("Shift");
await clickCell(2, 3);
await page.keyboard.up("Shift");
const selected = await shot("line-highlight-selected");
const selectedBox = ink(selected, LINE_HIGHLIGHT, { left: 700, right: 960, top: line1.top, bottom: line1.bottom }, 6);
results.lineHighlightWithSelection = {
  selection: (await read()).scroll && (await page.evaluate(() => globalThis.__rscodeScroll?.caretLine)),
  boxPixels: selectedBox.length,
};
check(
  "lineHighlight",
  selectedBox.length === 0,
  `a selection is up and the caret's row still holds ${selectedBox.length} pixels of the box`,
);
await clickCell(1, 3);
const unselected = await shot("line-highlight-again");
check(
  "lineHighlight",
  near(unselected.at(900, line1.top), LINE_HIGHLIGHT, 6),
  `the box did not come back with an empty selection: ${hex(unselected.at(900, line1.top))}`,
);

// ---------------------------------------------------------------------------------------------
// 1. Indent guides at `editor.tabSize` columns, the active one brighter
// ---------------------------------------------------------------------------------------------
// buffer.rs's eighth line is `        self.text.len()`: eight spaces, so two guides at tabSize 4 and
// four at tabSize 2.
check("indentGuides", await openFile("buffer.rs"), "buffer.rs is not in the folder");
const bufferOpened = await read();
check("indentGuides", bufferOpened.tabs?.active === "buffer.rs", `the active tab is ${bufferOpened.tabs?.active}`);

await clickCell(8, 12);
const guideShot = await shot("indent-guides");
// `editor.tabSize` from the same seam, with the registry's default when it is not published.
const tabSize = typeof bufferOpened.rows?.tabSize === "number" ? bufferOpened.rows.tabSize : 4;
const guideRow = guideShot;
const wide = guides(guideRow, 8, 8, advance);
results.indentGuides = {
  tabSize,
  advance,
  columns: wide,
  expected: [0, 1].map((step) => Math.round((ORIGIN_X + step * tabSize * advance) * 100) / 100),
  firstGuide: hex(strongest(guideRow, 8, ORIGIN_X)),
  secondGuide: hex(strongest(guideRow, 8, ORIGIN_X + tabSize * advance)),
};
check(
  "indentGuides",
  wide.length === 2,
  `an eight-space line at tabSize ${tabSize} has ${wide.length} guides at ${JSON.stringify(wide)}, expected 2`,
);
for (let step = 0; step < 2; step += 1) {
  const expected = ORIGIN_X + step * tabSize * advance;
  check(
    "indentGuides",
    wide.some((column) => Math.abs(column - expected) <= 1),
    `no guide ${step} steps of ${tabSize} advances in (${expected}): ${JSON.stringify(wide)}`,
  );
}
// The caret is on that line, indented by two steps, so the second guide is its own level and takes
// `editorIndentGuide.activeBackground1` while the first stays `editorIndentGuide.background1`.
check(
  "indentGuides",
  near(strongest(guideRow, 8, ORIGIN_X), GUIDE, 60),
  `the guide at the text's left edge is ${hex(strongest(guideRow, 8, ORIGIN_X))}, expected #404040`,
);
check(
  "indentGuides",
  near(strongest(guideRow, 8, ORIGIN_X + tabSize * advance), GUIDE_ACTIVE, 70),
  `the guide at the caret's own level is ${hex(strongest(guideRow, 8, ORIGIN_X + tabSize * advance))}, expected #707070`,
);
// Off the caret's line the same guide is the inactive colour.
const activeRows = columns(guideRow, GUIDE_ACTIVE, { left: ORIGIN_X - 2, right: ORIGIN_X + 8 * advance, top: band(3).top, bottom: band(3).bottom }, 70);
results.indentGuides.activeOnLine3 = activeRows.length;
check(
  "indentGuides",
  activeRows.length === 0,
  `line 3 is outside the caret's block and holds ${activeRows.length} columns of #707070`,
);

// ---------------------------------------------------------------------------------------------
// 3. Bracket pair colours by nesting depth, and the unexpected one
// ---------------------------------------------------------------------------------------------
check("brackets", await openFile("main.rs"), "main.rs is not in the folder");
await clickCell(1, 3);
const bracketShot = await shot("brackets");
const row1 = band(1, ORIGIN_X, ORIGIN_X + 200);
const row5 = band(5, ORIGIN_X, ORIGIN_X + 400);
const depth0 = ink(bracketShot, BRACKET_1, row1, 90);
const depth1 = ink(bracketShot, BRACKET_2, row1, 90);
results.brackets = {
  depth0OnLine1: depth0.length,
  depth1OnLine1: depth1.length,
  depth1OnLine5: ink(bracketShot, BRACKET_2, row5, 90).length,
};
check(
  "brackets",
  depth0.length > 0,
  "line 1's parentheses and brace are not in editorBracketHighlight.foreground1",
);
check(
  "brackets",
  depth1.length === 0,
  `line 1 holds ${depth1.length} pixels of foreground2, whose brackets are not on it`,
);
check(
  "brackets",
  results.brackets.depth1OnLine5 > 0,
  "line 5's `println!(` is not in editorBracketHighlight.foreground2, the colour one level inside the body",
);

// An unmatched closer, typed at the end of the buffer:
// `editorBracketHighlight.unexpectedBracket.foreground`.
await page.keyboard.press("Control+End");
await page.waitForTimeout(200);
await page.keyboard.type("}");
await page.waitForTimeout(400);
const unmatched = await shot("brackets-unexpected");
const typedLine = ((await read()).scroll?.caretLine ?? 0) + 1;
const unexpected = ink(unmatched, BRACKET_UNEXPECTED, band(typedLine, ORIGIN_X, ORIGIN_X + 40), 90);
results.brackets.unexpected = {
  line: typedLine,
  pixels: unexpected.length,
  sample: unexpected[0] && hex(unmatched.at(unexpected[0].x, unexpected[0].y)),
};
check(
  "brackets",
  unexpected.length > 0,
  `the unmatched } on line ${typedLine} is not drawn in editorBracketHighlight.unexpectedBracket.foreground`,
);
// The bracket it has no partner for is not boxed either: nothing pairs with it.
await page.keyboard.press("Control+z");
await page.waitForTimeout(400);

// ---------------------------------------------------------------------------------------------
// 4. `editorBracketMatch`: a box on both ends of the pair the caret sits on, and on neither when the
//    caret is not on a bracket
// ---------------------------------------------------------------------------------------------
await clickCell(1, 8); // the `(` of `main(`
const onBracket = await shot("bracket-match");
const borderColumns = columns(onBracket, BRACKET_MATCH_BORDER, row1, 10);
const fillColumns = columns(onBracket, BRACKET_MATCH_BG, row1, 6);
results.bracketMatch = {
  onBracket: { borderColumns, fillColumns },
};
check(
  "bracketMatch",
  borderColumns.length > 0,
  "the caret is on `(` and no editorBracketMatch.border is drawn",
);
check(
  "bracketMatch",
  fillColumns.length > 0,
  "the caret is on `(` and no editorBracketMatch.background is drawn",
);
// Both ends of the pair are boxed: `(` is character 8 of the line and `)` character 9, so the two
// boxes are one cell apart, and each box's right border is a full-height column of #888.
const boxRight = ORIGIN_X + 11 * advance;
const pairBorders = borderColumns.filter((x) => x < boxRight);
results.bracketMatch.pairBorders = pairBorders;
check(
  "bracketMatch",
  pairBorders.length >= 2 && Math.max(...pairBorders) - Math.min(...pairBorders) <= advance + 3,
  `the pair's boxes have borders at ${JSON.stringify(borderColumns)}, expected two one character apart`,
);
await clickCell(1, 4); // inside `main`, which is not a bracket
const offBracket = await shot("bracket-match-off");
const offBorders = columns(offBracket, BRACKET_MATCH_BORDER, row1, 10);
const offFill = columns(offBracket, BRACKET_MATCH_BG, row1, 6);
results.bracketMatch.offBracket = { borders: offBorders.length, fill: offFill.length };
check(
  "bracketMatch",
  offBorders.length === 0 && offFill.length === 0,
  `the caret is not on a bracket and the row still holds ${offBorders.length} border and ${offFill.length} fill columns`,
);

// ---------------------------------------------------------------------------------------------
// 5. The folding chevron, and the overview ruler in the scrollbar's column
// ---------------------------------------------------------------------------------------------
// main.rs line 1 opens the body and is foldable; line 3 is a plain assignment.
await clickCell(1, 3);
const folding = await shot("folding");
const foldable = ink(folding, FOLDING, { left: FOLD_CELL.left, right: FOLD_CELL.right, top: band(1).top, bottom: band(1).bottom }, 60);
results.folding = { foldable: foldable.length };
check(
  "folding",
  foldable.length > 0,
  `line 1 opens a foldable range and the gutter holds ${foldable.length} chevron pixels`,
);
await clickCell(3, 3);
const plain = await shot("folding-plain");
const plainInk = ink(plain, FOLDING, { left: FOLD_CELL.left, right: FOLD_CELL.right, top: band(3).top, bottom: band(3).bottom }, 60);
results.folding.plain = plainInk.length;
check(
  "folding",
  plainInk.length === 0,
  `line 3 opens no range and the gutter still holds ${plainInk.length} chevron pixels`,
);
// `editor.showFoldingControls: "mouseover"`: the pointer over a foldable line's cell reveals its
// chevron even while the caret is elsewhere, which is the half of the rule that is upstream's.
await page.mouse.move(FOLD_CELL.left + FOLD_CELL.right >> 1, band(1).top + LINE_HEIGHT / 2);
await page.waitForTimeout(500);
const hovered = await shot("folding-hover");
const hoverInk = ink(hovered, FOLDING, { left: FOLD_CELL.left, right: FOLD_CELL.right, top: band(1).top, bottom: band(1).bottom }, 60);
results.folding.hovered = hoverInk.length;
check(
  "folding",
  hoverInk.length > 0,
  `the pointer is over line 1's folding cell and it holds ${hoverInk.length} chevron pixels`,
);
await page.mouse.move(600, 400);
await page.waitForTimeout(300);

// The overview ruler: a 1px `editorOverviewRuler.border` down the column's left edge, and the caret's
// line as a two-pixel band in `editorCursor.foreground` at 0.7, one pixel above the line's own top.
const rulerBox = { left: RULER_LEFT, right: VIEWPORT.width, top: EDITOR_Y + 100, bottom: EDITOR_Y + 120 };
const rulerBorder = ink(plain, RULER_BORDER, rulerBox, 4);
const caretMark = ink(plain, RULER_CURSOR, { left: RULER_LEFT + 1, right: VIEWPORT.width, top: EDITOR_Y, bottom: EDITOR_Y + 200 }, 8);
const caretRows = [...new Set(caretMark.map((pixel) => pixel.y))].sort((a, b) => a - b);
results.overviewRuler = {
  borderColumns: [...new Set(rulerBorder.map((pixel) => pixel.x))],
  borderPixels: rulerBorder.length,
  caretRows,
  caretLine: (await read()).scroll?.caretLine,
};
check("overviewRuler", rulerBorder.length > 0, "no editorOverviewRuler.border down the ruler's left edge");
check(
  "overviewRuler",
  rulerBorder.every((pixel) => pixel.x === RULER_LEFT),
  `the ruler's border is drawn at ${JSON.stringify([...new Set(rulerBorder.map((pixel) => pixel.x))])}, expected column ${RULER_LEFT}`,
);
// The buffer fits the viewport, so `scrollHeight` is the editor's height and the ratio is one: the
// mark straddles the caret line's top edge, `yCenter = 56 + 2 * 20`.
const markTop = EDITOR_Y + 2 * LINE_HEIGHT;
check(
  "overviewRuler",
  caretRows.length === 2 && caretRows[0] === markTop - 1 && caretRows[1] === markTop,
  `the caret's mark covers rows ${JSON.stringify(caretRows)}, expected ${markTop - 1} and ${markTop}: two pixels at the caret line's top`,
);
check(
  "overviewRuler",
  caretMark.every((pixel) => pixel.x > RULER_LEFT),
  "the caret's mark starts on the border's own column",
);

// The caret moved: the mark moves with it.
await clickCell(5, 3);
const moved = await shot("overview-ruler-moved");
const movedRows = [
  ...new Set(
    ink(moved, RULER_CURSOR, { left: RULER_LEFT + 1, right: VIEWPORT.width, top: EDITOR_Y, bottom: EDITOR_Y + 400 }, 8).map(
      (pixel) => pixel.y,
    ),
  ),
].sort((a, b) => a - b);
results.overviewRuler.movedRows = movedRows;
check(
  "overviewRuler",
  movedRows[0] === EDITOR_Y + 4 * LINE_HEIGHT - 1,
  `the mark sits at ${JSON.stringify(movedRows)} for line 5, expected ${EDITOR_Y + 4 * LINE_HEIGHT - 1} and the row after it`,
);

// A selection is a band of `editorOverviewRuler.selectionHighlightForeground` in the ruler's left lane
// - the lane `_initLanes` puts a decoration in - and the caret's own mark is painted over it.
await page.keyboard.down("Shift");
await clickCell(6, 3);
await page.keyboard.up("Shift");
const selectionShot = await shot("overview-ruler-selection");
const selectionLane = [...new Set(
  ink(selectionShot, RULER_SELECTION, { left: RULER_LEFT + 1, right: RULER_LEFT + 5, top: EDITOR_Y, bottom: EDITOR_Y + 400 }, 8).map(
    (pixel) => pixel.y,
  ),
)].sort((a, b) => a - b);
results.overviewRuler.selectionRows = { first: selectionLane[0], last: selectionLane[selectionLane.length - 1], count: selectionLane.length };
check(
  "overviewRuler",
  selectionLane.length >= LINE_HEIGHT * 2 - 2,
  `the selection's mark covers ${selectionLane.length} rows of the ruler's left lane, expected its two lines`,
);
check(
  "overviewRuler",
  selectionLane[0] === EDITOR_Y + 4 * LINE_HEIGHT &&
    selectionLane[selectionLane.length - 1] === EDITOR_Y + 6 * LINE_HEIGHT - 1,
  `the selection's band runs ${selectionLane[0]}..${selectionLane[selectionLane.length - 1]}, expected ${EDITOR_Y + 4 * LINE_HEIGHT}..${EDITOR_Y + 6 * LINE_HEIGHT - 1}`,
);
await clickCell(1, 3);

// ---------------------------------------------------------------------------------------------
// 2. `editor.tabSize` 4 -> 2: twice the guides, half as far apart
// ---------------------------------------------------------------------------------------------
await page.evaluate(async () => {
  await globalThis.__rscodeFs.write("settings.json", JSON.stringify({ "editor.tabSize": 2 }, null, 4));
  await globalThis.__rscodeFs.flush();
});
await page.reload({ waitUntil: "load", timeout: 120000 });
await boot(page);
check("tabSize", await openFile("buffer.rs"), "buffer.rs is not in the folder after the reload");
await clickCell(8, 12);
const narrowed = await read();
const narrowShot = await shot("indent-guides-tab2");
const narrowAdvance = narrowed.rows?.advance;
const narrow = guides(narrowShot, 8, 8, narrowAdvance);
results.tabSize = {
  tabSize: narrowed.rows?.tabSize,
  columns: narrow,
  expected: [0, 1, 2, 3].map((step) => Math.round((ORIGIN_X + step * 2 * narrowAdvance) * 100) / 100),
};
check("tabSize", results.tabSize.tabSize === 2, `after the reload editor.tabSize reads ${results.tabSize.tabSize}`);
check(
  "tabSize",
  narrow.length === 4,
  `an eight-space line at tabSize 2 has ${narrow.length} guides at ${JSON.stringify(narrow)}, expected 4`,
);
for (let step = 0; step < 4; step += 1) {
  const expected = ORIGIN_X + step * 2 * narrowAdvance;
  check(
    "tabSize",
    narrow.some((column) => Math.abs(column - expected) <= 1),
    `no guide at ${step} steps of two advances in (${expected}): ${JSON.stringify(narrow)}`,
  );
}

check("console", errors.length === 0, `console errors: ${errors.join(" | ")}`);
await browser.close();
console.log(JSON.stringify({ url, results, failures, errors }, null, 2));
process.exit(failures.length === 0 && errors.length === 0 ? 0 : 1);
