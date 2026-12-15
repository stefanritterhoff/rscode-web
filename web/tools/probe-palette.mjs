// The command palette: the quick input Ctrl/Cmd+Shift+P and Ctrl/Cmd+P open, its three prefix
// modes, VS Code's fuzzy filter and ordering, the keybinding column, the recently used ranking,
// the keys that drive it, and that it never fights the menu or the find widget.
//
//   node web/tools/probe-palette.mjs http://127.0.0.1:8090/
//
// A canvas has no DOM to read, so the spike mirrors the open palette into
// `globalThis.__rscodePalette` (web/feasibility/src/palette.rs, `publish`): the mode, the input's whole
// value, the filter, the selected index and the rows with their keybinding. The rows and their
// order are asserted as text from there; that the panel is *drawn* - the ">" the command mode opens
// with, the selection colour behind the active row, the dim right-aligned accelerator - is asserted
// on pixels through web/tools/png.mjs, and the effect of a row is asserted the way the other probes
// assert theirs: the tab strip, the caret the goto-line jump leaves, the selection Select All makes.
//
// The layout, in CSS pixels at deviceScaleFactor 1, is `palette.rs`'s own arithmetic: the panel is
// 560px wide and centred, so its 1px border runs down x=220 and x=779; its top edge is y=48, the
// input row is the 28px below it and the rows are 22px each from y=77.
//
// What it cannot check: `@` (symbols) and `#` (text search) are providers this spike has no
// surface for, so they are not prefixes here and stay in the file query - typed, not asserted.
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8090/";
const out = process.argv[3] ?? "/tmp/palette.png";

const PANEL_LEFT = 220;
const PANEL_RIGHT = 779;
const PANEL_TOP = 48;
const INPUT_TOP = PANEL_TOP + 1;
const INPUT_HEIGHT = 28;
const ROWS_TOP = INPUT_TOP + INPUT_HEIGHT;
const ROW = 22;
const TEXT_LEFT = PANEL_LEFT + 1 + 12;

const BG_PALETTE = [0x25, 0x25, 0x26];
const BORDER = [0x45, 0x45, 0x45];
const SELECTED = [0x09, 0x47, 0x71];
const ACCENT = [0x00, 0x7a, 0xcc];
const FG = [0xd4, 0xd4, 0xd4];
const FG_DIM = [0x85, 0x85, 0x85];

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

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 1 });
// Copy is how the probe reads the buffer back, the way probe-menu and probe-find do.
await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: new URL(url).origin });
// The sink the workbench hands its tab strip to, installed before the page boots so the first
// render's state is kept too.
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
// The start screen appears when the browser has a folder picker; a headless Chromium has the
// function but no dialog, so pick browser storage. A page without one is already booting.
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

const palette = () => page.evaluate(() => globalThis.__rscodePalette ?? null);
const tabs = () => page.evaluate(() => globalThis.__rscodeTabs ?? null);
const find = () => page.evaluate(() => globalThis.__rscodeFind ?? null);
const menu = () => page.evaluate(() => globalThis.__rscodeMenu ?? null);
const labels = (state) => (state ? state.rows.map((row) => row.label) : []);
const press = async (key, wait = 300) => {
  await page.keyboard.press(key);
  await page.waitForTimeout(wait);
};
const type = async (text, wait = 350) => {
  await page.keyboard.type(text);
  await page.waitForTimeout(wait);
};
const erase = async (count) => {
  for (let index = 0; index < count; index += 1) await press("Backspace", 40);
  await page.waitForTimeout(200);
};
const shot = async () => readPng(await page.screenshot());
const pixel = async (x, y) => (await shot()).at(x, y);

/** The middle of row `index`'s band, far enough right to be inside the panel whatever the content. */
const rowPoint = (index, x = 700) => [x, ROWS_TOP + ROW * index + ROW / 2];

/**
 * The ink of one glyph-shaped band, as the rows and columns it covers: an antialiased glyph is
 * every grey between the ink and the background, so a pixel counts as ink when it is far enough
 * from the panel's colour to have been painted.
 */
function inkMap(image, box) {
  const rows = [];
  let columns = [];
  for (let y = box.top; y < box.bottom; y += 1) {
    let inkInRow = 0;
    for (let x = box.left; x < box.right; x += 1) {
      if (!near(image.at(x, y), BG_PALETTE, 24) && !near(image.at(x, y), SELECTED, 24)) {
        inkInRow += 1;
        if (!columns.includes(x)) columns.push(x);
      }
    }
    rows.push(inkInRow);
  }
  columns = columns.sort((a, b) => a - b);
  return { rows, columns };
}

/** How many pixels of the editor's body are not its background: text, numbering and the caret. */
function editorInk(image) {
  let count = 0;
  for (let y = 56; y < 400; y += 1) {
    for (let x = 238; x < 1000; x += 1) {
      if (!near(image.at(x, y), [0x1e, 0x1e, 0x1e], 10)) count += 1;
    }
  }
  return count;
}

/** The rows of `rows` that hold ink, as indices, and the runs they fall into. */
function bands(rows, minimum = 1) {
  const runs = [];
  let run = null;
  rows.forEach((count, index) => {
    if (count >= minimum) {
      if (run) run.end = index;
      else run = { start: index, end: index };
    } else if (run) {
      runs.push(run);
      run = null;
    }
  });
  if (run) runs.push(run);
  return runs.map((band) => ({ start: band.start, end: band.end, height: band.end - band.start + 1 }));
}

// ----------------------------------------------------------------------------------------------
// 1. Ctrl+Shift+P: the command mode, the ">" in the box, the panel drawn, the rows and their
//    keybindings.
// ----------------------------------------------------------------------------------------------
check("no palette before a shortcut", (await palette()) === null, await palette());
const beforeOpening = await shot();
check(
  "a closed palette draws nothing over the editor",
  near(beforeOpening.at(PANEL_LEFT, PANEL_TOP + 20), [0x1e, 0x1e, 0x1e], 24),
  beforeOpening.at(PANEL_LEFT, PANEL_TOP + 20).join(","),
);

await press("Control+Shift+P");
let state = await palette();
check("Ctrl+Shift+P opens a palette", state !== null, state);
check("it opens in the command mode", state?.mode === "commands", state?.mode);
check('the input box holds the ">" prefix', state?.value === ">" && state?.filter === "", JSON.stringify([state?.value, state?.filter]));
check(
  "the command mode lists the commands the workbench can run",
  JSON.stringify(labels(state)) ===
    JSON.stringify([
      "Copy",
      "Cut",
      "File: Compare Active File with Saved",
      "File: Save",
      "Find",
      "Paste",
      "Replace",
      "Select All",
      "Undo",
      "View: Close All Editors in Group",
      "View: Close Editor",
      "View: Close Other Editors in Group",
    ]),
  JSON.stringify(labels(state)),
);
check("the first row is selected", state?.index === 0 && state?.selected === "Copy", JSON.stringify([state?.index, state?.selected]));

// The rows carry the accelerator `keys.rs` answers to, and none where VS Code ships none.
const keybindingOf = (rows, label) => rows.find((row) => row.label === label)?.keybinding ?? undefined;
const rows = state?.rows ?? [];
check(
  "each row carries its keybinding where one exists",
  keybindingOf(rows, "File: Save") === "Ctrl+S" &&
    keybindingOf(rows, "Find") === "Ctrl+F" &&
    keybindingOf(rows, "Replace") === "Ctrl+H" &&
    keybindingOf(rows, "View: Close Editor") === "Ctrl+W" &&
    keybindingOf(rows, "File: Compare Active File with Saved") === "Ctrl+Shift+D",
  JSON.stringify(rows.map((row) => [row.label, row.keybinding])),
);
check(
  "Close Others and Close All carry none, as in VS Code",
  rows.filter((row) => row.label.startsWith("View: Close")).every((row) =>
    row.label === "View: Close Editor" ? row.keybinding === "Ctrl+W" : row.keybinding === null,
  ),
  JSON.stringify(rows.map((row) => [row.label, row.keybinding])),
);

// Drawn: the panel's 1px border, the selection colour behind the active row - not the accent - and
// the value in the input row: a ">" chevron, one glyph, at the input's left edge.
const drawn = await shot();
const borderTop = (() => {
  for (let y = 0; y < 200; y += 1) if (near(drawn.at(500, y), BORDER, 6)) return y;
  return null;
})();
check("the panel is drawn, its top border above the input row", borderTop === PANEL_TOP, borderTop);
check(
  "the panel has a 1px border on both sides and floats 560px wide",
  near(drawn.at(PANEL_LEFT, borderTop + 40), BORDER, 8) && near(drawn.at(PANEL_RIGHT, borderTop + 40), BORDER, 8),
  `${drawn.at(PANEL_LEFT, borderTop + 40).join(",")} / ${drawn.at(PANEL_RIGHT, borderTop + 40).join(",")}`,
);
const selectedPixel = drawn.at(...rowPoint(0));
check(
  "the selected row is painted in the list's selection colour",
  near(selectedPixel, SELECTED, 8) ,
  selectedPixel.join(","),
);
check(
  "the selection is not the accent colour",
  !near(selectedPixel, ACCENT, 40),
  selectedPixel.join(","),
);
const idleRow = drawn.at(...rowPoint(5));
check("an unselected row is the panel's own background", near(idleRow, BG_PALETTE, 8), idleRow.join(","));
// Kept for step 2: it is a row while the list has twelve, and the scrim once it has one.
const twoRowsBefore = drawn.at(...rowPoint(1));

// The ">" itself: ink at the input's left edge, in more than two of the row's lines, with the
// chevron's point right of where it starts - a colon is two short bands, a placeholder is a whole
// word. The input's text starts 12px inside the panel's 1px border.
const commandInk = inkMap(drawn, { left: TEXT_LEFT, right: TEXT_LEFT + 24, top: INPUT_TOP, bottom: INPUT_TOP + INPUT_HEIGHT });
const commandBands = bands(commandInk.rows);
check(
  'the ">" prefix is drawn in the input row',
  commandBands.length === 1 && commandBands[0].height >= 6 && commandInk.columns.length >= 3,
  { bands: commandBands, columns: commandInk.columns },
);
const tipRow = commandBands[0] ? commandBands[0].start + Math.floor(commandInk.rows.length / 2) : 0;
check(
  'the drawn glyph is a chevron, not a placeholder string',
  commandInk.columns.length <= 8 && commandInk.columns[commandInk.columns.length - 1] > TEXT_LEFT + 2,
  commandInk.columns,
);
await page.screenshot({ path: out });

// ----------------------------------------------------------------------------------------------
// 2. Filtering is a subsequence, and the score orders it: "fca" has no substring in any title, and
//    only "File: Compare Active File with Saved" holds the three letters in order.
// ----------------------------------------------------------------------------------------------
await type("fca");
state = await palette();
check(
  "a scattered subsequence filters to the one command that holds it",
  JSON.stringify(labels(state)) === JSON.stringify(["File: Compare Active File with Saved"]),
  JSON.stringify(labels(state)),
);
check("the query is the input's value behind the prefix", state?.value === ">fca" && state?.filter === "fca", state?.value);
const oneRowInk = (await shot()).at(...rowPoint(1));
check(
  "the panel shrank with the list: the second row's band is the scrim again",
  near(twoRowsBefore, BG_PALETTE, 8) && near(oneRowInk, [0x13, 0x13, 0x13], 10),
  `${twoRowsBefore.join(",")} -> ${oneRowInk.join(",")}`,
);
await erase(3);

// Word boundaries: "ed" is contiguous at the start of the word "Editors" in three titles and
// scattered from "Active" to "Saved" in the fourth, and contiguity at a word start wins.
await type("ed");
state = await palette();
check(
  "a word-start match ranks above a scattered one",
  labels(state).length === 4 &&
    labels(state)[3] === "File: Compare Active File with Saved" &&
    labels(state)
      .slice(0, 3)
      .every((label) => label.startsWith("View: Close") && label.includes("Ed")),
  JSON.stringify(labels(state)),
);
await erase(2);

// The start of the label and of a word: "sa" puts Select All - "S" at the very start, "A" at the
// start of "All" - above File: Save, whose "S" only starts a word.
await type("sa");
state = await palette();
check(
  "the intuitive command comes first",
  labels(state)[0] === "Select All" && labels(state).includes("File: Save"),
  JSON.stringify(labels(state)),
);
await erase(2);

// ----------------------------------------------------------------------------------------------
// 3. Up and Down move one row, PageUp and PageDown a page; the pointer resting on a row selects it.
// ----------------------------------------------------------------------------------------------
state = await palette();
const total = labels(state).length;
await press("ArrowDown");
check("Down moves one row", (await palette())?.index === 1, (await palette())?.index);
await press("ArrowUp");
check("Up moves back", (await palette())?.index === 0, (await palette())?.index);
await press("ArrowUp");
check("Up on the first row stays there rather than wrapping", (await palette())?.index === 0, (await palette())?.index);
await press("PageDown");
check(
  "PageDown moves by a page, to the end of a list shorter than one",
  (await palette())?.index === total - 1,
  `${(await palette())?.index} of ${total}`,
);
await press("PageUp");
check("PageUp comes back to the top", (await palette())?.index === 0, (await palette())?.index);

// The pointer moves the selection and the row under it paints in the selection colour; the row it
// left goes back to the panel's background.
await page.mouse.move(...rowPoint(3));
await page.waitForTimeout(350);
state = await palette();
check("hovering a row selects it", state?.index === 3 && state?.selected === "File: Save", JSON.stringify([state?.index, state?.selected]));
const hovered = await shot();
check("the hovered row is painted in the selection colour", near(hovered.at(...rowPoint(3)), SELECTED, 8), hovered.at(...rowPoint(3)).join(","));
check("the row it left is not", near(hovered.at(...rowPoint(0)), BG_PALETTE, 8), hovered.at(...rowPoint(0)).join(","));

// The accelerator of the selected row is drawn at its right edge and dim, its label at its left.
const leftOf = [];
const rightOf = [];
for (let x = TEXT_LEFT; x < PANEL_RIGHT - 1; x += 1) {
  for (let y = ROWS_TOP + ROW * 3; y < ROWS_TOP + ROW * 4; y += 1) {
    const pixel = hovered.at(x, y);
    if (near(pixel, FG, 30)) leftOf.push(x);
    if (near(pixel, FG_DIM, 30)) rightOf.push(x);
  }
}
check(
  "the label is drawn bright on the left and the keybinding dim on the right",
  leftOf.length > 10 &&
    rightOf.length > 10 &&
    Math.min(...leftOf) < TEXT_LEFT + 40 &&
    Math.max(...leftOf) < PANEL_LEFT + 280 &&
    Math.min(...rightOf) > PANEL_LEFT + 300 &&
    Math.max(...rightOf) < PANEL_RIGHT - 8,
  `label ${Math.min(...leftOf)}..${Math.max(...leftOf)}, keybinding ${Math.min(...rightOf)}..${Math.max(...rightOf)} of ${PANEL_LEFT}..${PANEL_RIGHT}`,
);
await page.mouse.move(500, 700);
await page.waitForTimeout(200);

// ----------------------------------------------------------------------------------------------
// 4. Escape closes it and the keyboard is the editor's again on the very next keystroke.
// ----------------------------------------------------------------------------------------------
const caretBefore = (await find())?.caret;
await press("Escape");
check("Escape closes the palette", (await palette()) === null, await palette());
await type("Z");
const caretAfter = (await find())?.caret;
check(
  "the palette does not swallow the next keystroke",
  caretAfter === caretBefore + 1,
  `${caretBefore} -> ${caretAfter}`,
);
await press("Control+z");
check("the keystroke was an ordinary edit", (await find())?.caret === caretBefore, (await find())?.caret);

// ----------------------------------------------------------------------------------------------
// 5. Ctrl+P lists the folder's files, and Enter opens one.
// ----------------------------------------------------------------------------------------------
await press("Control+p");
state = await palette();
check("Ctrl+P opens the palette in the file mode", state?.mode === "files" && state?.value === "", JSON.stringify([state?.mode, state?.value]));
check(
  "the file mode lists the open folder's files",
  JSON.stringify(labels(state)) === JSON.stringify(["Cargo.toml", "README.md", "buffer.rs", "main.rs"]),
  JSON.stringify(labels(state)),
);
check(
  "a file row carries no keybinding",
  (state?.rows ?? []).every((row) => row.keybinding === null),
  JSON.stringify(state?.rows),
);
const activeBefore = (await tabs())?.active;
check("the workbench starts on main.rs", activeBefore === "main.rs", activeBefore);
await press("Enter");
state = await palette();
check("Enter closes the palette", state === null, state);
const opened = (await tabs())?.active;
check("Enter opened the first file", opened === "Cargo.toml", opened);

await press("Control+p");
await type("main");
state = await palette();
check(
  "a file query filters the folder",
  JSON.stringify(labels(state)) === JSON.stringify(["main.rs"]),
  JSON.stringify(labels(state)),
);
await press("Enter");
check("Enter opened it", (await tabs())?.active === "main.rs", (await tabs())?.active);

// ----------------------------------------------------------------------------------------------
// 6. ":" goes to a line: the caret lands on the line the query names.
// ----------------------------------------------------------------------------------------------
await press("Control+p");
await type(":");
state = await palette();
check('typing ":" switches the input to the go-to-line mode', state?.mode === "goto" && state?.value === ":", JSON.stringify([state?.mode, state?.value]));
await type("3");
state = await palette();
check(
  "the row is the prompt for the position, as VS Code draws it",
  labels(state).length === 1 && labels(state)[0].startsWith("Press 'Enter' to go to line 3"),
  JSON.stringify(labels(state)),
);
await press("Enter");
check("Enter closes the palette", (await palette()) === null, await palette());
const text = await page.evaluate(() => globalThis.__rscodeFs.entries.find((entry) => entry.name === "main.rs")?.text ?? "");
const lineThree = text.split("\n").slice(0, 2).join("\n").length + 1;
check(
  "the caret jumped to the start of line 3",
  (await find())?.caret === lineThree,
  `${(await find())?.caret} want ${lineThree}`,
);
check("the jump selected nothing", (await find())?.selection === null, (await find())?.selection);

// A line and a column, the `line:column` shape `parsePosition` accepts.
await press("Control+p");
await type(":3:5");
await press("Enter");
check("a column is taken too", (await find())?.caret === lineThree + 4, `${(await find())?.caret} want ${lineThree + 4}`);

// ----------------------------------------------------------------------------------------------
// 7. A command runs through its own entry point, and running it ranks it up within equal scores.
// ----------------------------------------------------------------------------------------------
await press("Control+Shift+P");
state = await palette();
check("with no history the rows are in label order", labels(state)[0] === "Copy", labels(state)[0]);
await type("select all");
state = await palette();
check("the query selects the one command", labels(state)[0] === "Select All", JSON.stringify(labels(state)));
await press("Enter");
check("Enter closes the palette", (await palette()) === null, await palette());
const selection = (await find())?.selection;
check(
  "Select All selected the whole buffer, which is the editor's own entry point",
  Array.isArray(selection) && selection[0] === 0 && selection[1] === text.length,
  JSON.stringify(selection),
);
await press("Control+Shift+P");
state = await palette();
check(
  "the command that ran is ranked first, ahead of the label order",
  labels(state)[0] === "Select All" && labels(state)[1] === "Copy",
  JSON.stringify(labels(state).slice(0, 3)),
);
check("its index starts on it, so Enter repeats it", state?.index === 0 && state?.selected === "Select All", JSON.stringify([state?.index, state?.selected]));

// ----------------------------------------------------------------------------------------------
// 8. Only one overlay is ever open: the palette, the menu and the find widget take turns.
// ----------------------------------------------------------------------------------------------
check("the palette is the only overlay open", (await menu()) === null && (await find())?.widget === null, JSON.stringify([await menu(), (await find())?.widget]));
// Ctrl+F is not the palette's: the palette keeps the keyboard and the find widget stays shut.
await press("Control+f");
check("a modified key the palette does not use leaves it open", (await palette()) !== null, await palette());
check("and does not open the find widget behind it", (await find())?.widget === null, (await find())?.widget);
// A right click somewhere else closes the palette and opens the menu it asked for.
await page.mouse.click(120, 85, { button: "right" });
await page.waitForTimeout(350);
check("a right click replaces the palette with the menu it asked for", (await palette()) === null && (await menu()) !== null, JSON.stringify([await palette(), await menu()]));
await press("Escape");
check("Escape closes the menu", (await menu()) === null, await menu());
await press("Control+f");
check("Ctrl+F then opens the find widget", (await find())?.widget !== null, (await find())?.widget);
await press("Escape");
await press("Control+Shift+P");
check(
  "Ctrl+Shift+P closes the find widget and opens the palette",
  (await find())?.widget === null && (await palette()) !== null,
  JSON.stringify([(await find())?.widget, (await palette())?.mode]),
);

// ----------------------------------------------------------------------------------------------
// 9. The preconditions VS Code hides a command by, and Close All - the brief's example: the
//    palette runs it and the editor is left empty.
// ----------------------------------------------------------------------------------------------
await type("close others");
state = await palette();
check("the query narrows to Close Others", labels(state)[0] === "View: Close Other Editors in Group", JSON.stringify(labels(state)));
await press("Enter");
check("Enter closes the palette", (await palette()) === null, await palette());
check("Close Others left one tab", (await tabs())?.open.length === 1, JSON.stringify((await tabs())?.open));
const inkBefore = editorInk(await shot());
// One editor is left, so Close Others cannot run and is not listed - `EditorGroupEditorsCountContext
// .notEqualsTo('1')` is how VS Code hides it.
await press("Control+Shift+P");
state = await palette();
check(
  "with one editor open the Close Others command is gone",
  !labels(state).includes("View: Close Other Editors in Group") &&
    labels(state).includes("View: Close Editor") &&
    labels(state).includes("View: Close All Editors in Group"),
  JSON.stringify(labels(state)),
);
await type("close all");
state = await palette();
check("the query narrows to Close All", labels(state)[0] === "View: Close All Editors in Group", JSON.stringify(labels(state)));
await press("Enter");
check("Enter closes the palette", (await palette()) === null, await palette());
const closed = await tabs();
check("Close All left no tab open", JSON.stringify(closed?.open) === JSON.stringify([]), JSON.stringify(closed?.open));
const inkAfter = editorInk(await shot());
check(
  "and the editor is empty: no text, no line numbers, no caret left drawn",
  inkBefore > 200 && inkAfter < 20,
  `${inkBefore} pixels of editor before, ${inkAfter} after`,
);

// ----------------------------------------------------------------------------------------------
// 10. An empty workbench still opens the palette, which is how a file comes back and what VS Code
//     does - the editor has no buffer to type into, but the quick input is not the editor.
// ----------------------------------------------------------------------------------------------
await press("Control+Shift+P");
state = await palette();
check("the palette opens with no editor open", state !== null && state?.mode === "commands", JSON.stringify(state?.mode));
check(
  "and lists only the command that does not need one",
  JSON.stringify(labels(state)) === JSON.stringify(["File: Save"]),
  JSON.stringify(labels(state)),
);
await press("Escape");
await press("Control+p");
state = await palette();
check(
  "Ctrl+P lists the folder from an empty workbench too",
  state !== null && labels(state).length === 4,
  JSON.stringify(labels(state)),
);
await press("Enter");
check("Enter opens the file the palette ran", (await tabs())?.active === "Cargo.toml", (await tabs())?.active);
check("so the editor is back", editorInk(await shot()) > 200, editorInk(await shot()));

check("the page logged no errors", errors.length === 0, JSON.stringify(errors));
console.log(JSON.stringify({ canvasMs, out, failures, errors }, null, 2));
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
