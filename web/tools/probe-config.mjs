// Proves the two configuration rows end to end: `settings.json` and `keybindings.json` in the open
// folder, the two editors that list them, and the effect each one has on what the editor draws.
//
//   node web/tools/probe-config.mjs http://127.0.0.1:8177/ /tmp/config
//
// Seven things, each through the surface a user would use:
//
//   0. the registry as it boots: `editor.tabSize` 4, `editor.fontSize` 12, `editor.wordWrap` off,
//      a 20px row, no line wrapped, and a settings file with nothing in it;
//   1. a Tab inserts four spaces, which is the default `editor.tabSize`;
//   2. `editor.tabSize` set to 2 in the settings editor makes the same Tab insert two;
//   3. `editor.wordWrap` set to "on" splits the long line the probe typed over several rows;
//   4. `editor.fontSize` set to 24 makes a row twice as tall and its ink bigger;
//   5. all three survive a reload, read back through the seam and off the disk;
//   6. a `keybindings.json` that binds save to Ctrl+Shift+U and removes it from Ctrl+S is obeyed:
//      the new key saves and the old one does not;
//   7. Ctrl+, and Ctrl+K Ctrl+S open the settings and keybindings editors, which draw;
//   8. the registry's Ctrl/Cmd+Shift+P and Ctrl/Cmd+P open `palette.rs`'s quick input, and the
//      palette owns the keyboard while it is open.
//
// The state comes from the seams the spike publishes for a canvas with no DOM - `__rscodeConfig`
// (the settings and their file), `__rscodeRows` (the editor's layout), `__rscodeKeymap` (the
// resolved bindings) and `__rscodeTabs` (the open files) - and "draws" is pixels: the selected row
// of each editor is a band of `list.activeSelectionBackground` across the editor's column, and the
// ink of the gutter's line number is how the row's geometry is read.
import fs from "node:fs";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8177/";
const out = process.argv[3] ?? "/tmp/config";

const BG = [0x1e, 0x1e, 0x1e];
const SELECTED = [0x09, 0x47, 0x71];
const CARET = [0xae, 0xaf, 0xad];
/// The editor's own column, left of the status bar and below the tab strip.
const COLUMN = { x: 240, y: 78, width: 750, height: 500 };
/// The line-number gutter of the first rows: one number, no caret, nothing else. Its ink is how
/// tall a row's text is.
const GUTTER = { x: 240, y: 78, width: 46, height: 100 };
/// Where the first line of the buffer is: the text's left edge, and the middle of row 0.
const LINE_0 = { x: 292, y: 88 };
/// The first row, as tall as `editor.fontSize` 24 makes it, from just left of the text's edge so
/// the caret's own bar is inside whatever column it sits in.
const CARET_CLIP = { x: 286, y: 78, width: 200, height: 40 };

const failures = [];
const results = {};

function check(where, condition, detail) {
  if (!condition) failures.push(`${where}: ${detail}`);
}

const near = (pixel, colour, tolerance) =>
  Math.abs(pixel[0] - colour[0]) + Math.abs(pixel[1] - colour[1]) + Math.abs(pixel[2] - colour[2]) <= tolerance;

/** Pixels of one colour in a shot: the selection band of an editor, or the ink of a glyph. */
function count(image, colour) {
  let pixels = 0;
  for (let x = 0; x < image.width; x += 1) {
    for (let y = 0; y < image.height; y += 1) {
      if (near(image.at(x, y), colour, 12)) pixels += 1;
    }
  }
  return pixels;
}

/**
 * The ink of the first thing in a shot: how tall one glyph of it is. The gutter holds a number per
 * row, so a clip tall enough to see the first row at either font size holds several at the smaller
 * one - what is measured is the first contiguous band of ink rows, which is one number's own
 * height, and the row's line height is the gap after it.
 */
function firstBand(image) {
  let pixels = 0;
  let top = null;
  let height = 0;
  let gap = 0;
  for (let y = 0; y < image.height; y += 1) {
    let row = 0;
    for (let x = 0; x < image.width; x += 1) {
      if (!near(image.at(x, y), BG, 24)) row += 1;
    }
    if (row > 0) {
      if (top === null) top = y;
      if (gap > 0 && height > 0) break;
      height += 1;
      pixels += row;
    } else if (top !== null) {
      gap += 1;
    }
  }
  return { pixels, height };
}

/**
 * The columns of a shot that are caret-coloured for the whole row: a glyph is antialiased through
 * every grey between the text and the background, so what makes the bar the bar is that it is the
 * same colour for the row's entire height (`probe-caret` reads it the same way).
 */
function caretColumns(image) {
  let columns = 0;
  for (let x = 0; x < image.width; x += 1) {
    let rows = 0;
    for (let y = 0; y < image.height; y += 1) {
      if (near(image.at(x, y), CARET, 12)) rows += 1;
    }
    if (rows >= image.height - 2) columns += 1;
  }
  return columns;
}

/** How many caret columns each of `count` frames holds, a quarter second apart. */
async function caretFrames(page, name, count = 6) {
  const frames = [];
  for (let frame = 0; frame < count; frame += 1) {
    const path = `${out}-${name}-${frame}.png`;
    await page.screenshot({ path, clip: CARET_CLIP });
    frames.push(caretColumns(readPng(fs.readFileSync(path))));
    await page.waitForTimeout(250);
  }
  return frames;
}

async function read(page) {
  return page.evaluate(() => ({
    config: globalThis.__rscodeConfig ?? null,
    rows: globalThis.__rscodeRows ?? null,
    keymap: globalThis.__rscodeKeymap ?? null,
    tabs: globalThis.__rscodeTabs ?? null,
  }));
}

/** A file straight off the origin private file system, not out of the page's copy of it. */
async function onDisk(page, name) {
  return page.evaluate(async (file) => {
    try {
      const root = await navigator.storage.getDirectory();
      const handle = await root.getFileHandle(file);
      return await (await handle.getFile()).text();
    } catch {
      return null;
    }
  }, name);
}

async function gate(page) {
  return Promise.race([
    page
      .waitForSelector("#store", { state: "visible", timeout: 20000 })
      .then(() => "start")
      .catch(() => "none"),
    page
      .waitForSelector("canvas", { timeout: 20000 })
      .then(() => "canvas")
      .catch(() => "none"),
  ]);
}

async function boot(page) {
  if ((await gate(page)) === "start") await page.click("#store");
  await page.waitForSelector("canvas", { timeout: 120000 });
  await page.waitForTimeout(1200);
}

/**
 * One setting, through the settings editor's own keyboard: Ctrl+, opens it, the query filters it
 * to one row, Tab moves the keys from the filter to the row, Enter opens a number (or flips a
 * boolean, or cycles a string - both of which take that single Enter), the digits are typed, and
 * Enter commits. `value` is empty for the kinds that need no digits.
 */
async function setSetting(page, query, value) {
  await page.keyboard.press("Control+,");
  await page.waitForTimeout(250);
  const opened = await read(page);
  await page.keyboard.type(query);
  await page.waitForTimeout(150);
  const filtered = await read(page);
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  await page.waitForTimeout(150);
  const editing = await read(page);
  if (value !== "") {
    await page.keyboard.type(value);
    await page.waitForTimeout(150);
    await page.keyboard.press("Enter");
    await page.waitForTimeout(200);
  }
  const applied = await read(page);
  await page.keyboard.press("Escape");
  await page.waitForTimeout(250);
  const closed = await read(page);
  return { opened: opened.config, filtered: filtered.config, editing: editing.config, applied: applied.config, closed: closed.config };
}

const browser = await (await import("playwright")).chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 1000, height: 760 } });
// The tab strip's seam: which file is the active tab, so the probe edits and reads the file the
// app is actually showing rather than a name it guessed at.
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

await page.goto(url, { waitUntil: "load", timeout: 120000 });
await boot(page);

// ---------------------------------------------------------------- 0. the registry as it stands
const start = await read(page);
const file = start.tabs?.active;
results.boot = { active: file, values: start.config?.values, written: start.config?.text, rows: start.rows };
check("boot", file, "no active tab was published");
check("boot", start.config !== null, "the page published no __rscodeConfig");
check(
  "boot",
  start.config?.values?.["editor.tabSize"] === 4 && start.config?.values?.["editor.fontSize"] === 12,
  `the defaults are ${JSON.stringify(start.config?.values)}, expected tabSize 4 and fontSize 12`,
);
check(
  "boot",
  start.config?.values?.["editor.wordWrap"] === "off" && start.config?.values?.["editor.cursorBlinking"] === "blink",
  `wordWrap and cursorBlinking default to ${start.config?.values?.["editor.wordWrap"]} / ${start.config?.values?.["editor.cursorBlinking"]}`,
);
check("boot", start.rows?.lineHeight === 20, `a row is ${start.rows?.lineHeight}px tall, expected 20`);
check("boot", start.rows?.rows?.every((wrapped) => wrapped === 1), "a line wraps with wordWrap off");
// Only what the user changed goes into the file, so an untouched one holds nothing at all.
check("boot", start.config?.text?.trim() === "{}", `an untouched settings.json reads ${JSON.stringify(start.config?.text)}`);

const before = await onDisk(page, file);

// --------------------------------------------- 1. the default tab size: four spaces for a Tab
await page.mouse.click(LINE_0.x, LINE_0.y);
await page.waitForTimeout(250);
await page.keyboard.press("Tab");
await page.keyboard.press("Control+s");
await page.waitForTimeout(250);
await page.evaluate(() => globalThis.__rscodeFs.flush());
const four = await onDisk(page, file);
results.tabDefault = { before: before?.slice(0, 12), after: four?.slice(0, 16) };
check("tab default", four === `    ${before}`, `a Tab at the default tabSize put ${JSON.stringify(four?.slice(0, 16))} in ${file}`);

// ------------------------------------- 2. editor.tabSize = 2 through the settings editor
const tabSize = await setSetting(page, "tabSize", "2");
results.tabSize = {
  opened: tabSize.opened?.open,
  query: tabSize.filtered?.query,
  editing: tabSize.editing?.editing,
  value: tabSize.applied?.values?.["editor.tabSize"],
  written: tabSize.applied?.text,
  closed: tabSize.closed?.open,
};
check("tabSize", tabSize.opened?.open === true, "Ctrl+, did not open the settings editor");
check("tabSize", tabSize.filtered?.query === "tabSize", `the filter holds ${JSON.stringify(tabSize.filtered?.query)}`);
check("tabSize", tabSize.editing?.editing === "", `Enter on a number opened ${JSON.stringify(tabSize.editing?.editing)}`);
check("tabSize", tabSize.applied?.values?.["editor.tabSize"] === 2, `the value is ${tabSize.applied?.values?.["editor.tabSize"]}`);
check("tabSize", tabSize.applied?.text?.includes('"editor.tabSize": 2'), `settings.json reads ${JSON.stringify(tabSize.applied?.text)}`);
check("tabSize", tabSize.closed?.open === false, "Escape did not close the settings editor");

await page.mouse.click(LINE_0.x, LINE_0.y);
await page.waitForTimeout(250);
await page.keyboard.press("Tab");
await page.keyboard.press("Control+s");
await page.waitForTimeout(250);
await page.evaluate(() => globalThis.__rscodeFs.flush());
const two = await onDisk(page, file);
results.tabTwo = { after: two?.slice(0, 18), inserted: two === null ? null : two.length - four.length };
check("tab 2", two === `  ${four}`, `a Tab at tabSize 2 put ${JSON.stringify(two?.slice(0, 18))} in ${file}`);

// ------------------------------------------------ 3. editor.wordWrap: a long line takes rows
await page.mouse.click(LINE_0.x, LINE_0.y);
await page.waitForTimeout(200);
await page.keyboard.press("End");
await page.keyboard.type(Array.from({ length: 24 }, (_, index) => `word${index}`).join(" "));
await page.waitForTimeout(400);
const wrappedOff = await read(page);
results.wrapOff = { rows: wrappedOff.rows?.rows?.[0], wrap: wrappedOff.rows?.wrap, longest: (await onDisk(page, file))?.length };

const wordWrap = await setSetting(page, "wordWrap", "");
await page.waitForTimeout(400);
const wrappedOn = await read(page);
results.wrapOn = {
  value: wordWrap.applied?.values?.["editor.wordWrap"],
  filtered: wordWrap.filtered?.query,
  rows: wrappedOn.rows?.rows,
  wrap: wrappedOn.rows?.wrap,
};
check("wordWrap", wordWrap.filtered?.query === "wordWrap", `the filter holds ${JSON.stringify(wordWrap.filtered?.query)}`);
check("wordWrap", wordWrap.applied?.values?.["editor.wordWrap"] === "on", `the value is ${wordWrap.applied?.values?.["editor.wordWrap"]}`);
check("wordWrap", wrappedOff.rows?.rows?.[0] === 1, `the long line took ${wrappedOff.rows?.rows?.[0]} rows with wordWrap off`);
check("wordWrap", (wrappedOn.rows?.rows?.[0] ?? 0) >= 2, `the long line took ${wrappedOn.rows?.rows?.[0]} rows with wordWrap on`);

// ----------------------------------- 4. editor.fontSize: a taller row, bigger ink
await page.screenshot({ path: `${out}-font-12.png`, clip: GUTTER });
const small = firstBand(readPng(fs.readFileSync(`${out}-font-12.png`)));
const fontBefore = (await read(page)).rows;

const fontSize = await setSetting(page, "fontSize", "24");
await page.waitForTimeout(400);
const bigger = await read(page);
await page.screenshot({ path: `${out}-font-24.png`, clip: GUTTER });
const large = firstBand(readPng(fs.readFileSync(`${out}-font-24.png`)));
results.fontSize = {
  value: fontSize.applied?.values?.["editor.fontSize"],
  filtered: fontSize.filtered?.query,
  lineHeight: { before: fontBefore?.lineHeight, after: bigger.rows?.lineHeight },
  gutterInk: { before: small, after: large },
};
check("fontSize", fontSize.filtered?.query === "fontSize", `the filter holds ${JSON.stringify(fontSize.filtered?.query)}`);
check("fontSize", fontSize.applied?.values?.["editor.fontSize"] === 24, `the value is ${fontSize.applied?.values?.["editor.fontSize"]}`);
check("fontSize", fontBefore?.lineHeight === 20 && bigger.rows?.lineHeight === 40, `the row height went ${fontBefore?.lineHeight} -> ${bigger.rows?.lineHeight}`);
check(
  "fontSize",
  large.height > small.height * 1.4,
  `the gutter's number is ${small.height}px of ink at 12px and ${large.height}px at 24px`,
);

// ------------------- 4b. editor.cursorBlinking: "blink" toggles, "solid" stays drawn
await page.mouse.click(LINE_0.x, LINE_0.y);
await page.waitForTimeout(250);
const blinking = await caretFrames(page, "blink");
const blink = await setSetting(page, "cursorBlinking", "");
await page.waitForTimeout(200);
await page.mouse.click(LINE_0.x, LINE_0.y);
await page.waitForTimeout(250);
const solid = await caretFrames(page, "solid");
results.cursorBlinking = {
  value: blink.applied?.values?.["editor.cursorBlinking"],
  filtered: blink.filtered?.query,
  blinking,
  solid,
};
check("cursorBlinking", blink.filtered?.query === "cursorBlinking", `the filter holds ${JSON.stringify(blink.filtered?.query)}`);
check("cursorBlinking", blink.applied?.values?.["editor.cursorBlinking"] === "solid", `the value is ${blink.applied?.values?.["editor.cursorBlinking"]}`);
check(
  "cursorBlinking",
  blinking.some((columns) => columns === 0) && blinking.some((columns) => columns > 0),
  `the caret is drawn in ${JSON.stringify(blinking)} columns per frame with "blink"`,
);
check(
  "cursorBlinking",
  solid.every((columns) => columns > 0),
  `the caret is drawn in ${JSON.stringify(solid)} columns per frame with "solid"`,
);

// ------------------------------------------------------- 5. the settings survive a reload
const written = await onDisk(page, "settings.json");
const parsed = JSON.parse(written ?? "{}");
results.settingsFile = { text: written, parsed };
check("settings.json", parsed["editor.tabSize"] === 2, `the file holds tabSize ${parsed["editor.tabSize"]}`);
check("settings.json", parsed["editor.wordWrap"] === "on", `the file holds wordWrap ${parsed["editor.wordWrap"]}`);
check("settings.json", parsed["editor.fontSize"] === 24, `the file holds fontSize ${parsed["editor.fontSize"]}`);

await page.reload({ waitUntil: "load", timeout: 120000 });
await boot(page);
const reloaded = await read(page);
results.reloaded = {
  active: reloaded.tabs?.active,
  files: reloaded.tabs?.files,
  values: reloaded.config?.values,
  lineHeight: reloaded.rows?.lineHeight,
  wrap: reloaded.rows?.wrap,
};
check("reload", reloaded.config?.values?.["editor.tabSize"] === 2, `after the reload tabSize is ${reloaded.config?.values?.["editor.tabSize"]}`);
check("reload", reloaded.config?.values?.["editor.wordWrap"] === "on", `after the reload wordWrap is ${reloaded.config?.values?.["editor.wordWrap"]}`);
check("reload", reloaded.config?.values?.["editor.fontSize"] === 24, `after the reload fontSize is ${reloaded.config?.values?.["editor.fontSize"]}`);
check("reload", reloaded.rows?.lineHeight === 40 && reloaded.rows?.wrap === true, "the editor did not come back at the settings' metrics");
check("reload", reloaded.tabs?.files?.includes("settings.json"), "the settings file is not in the folder after the reload");

// --------------------------------- 6. keybindings.json: save moves to Ctrl+Shift+U
const overrides = [
  { key: "ctrl+shift+u", command: "workbench.action.files.save" },
  { key: "ctrl+s", command: "-workbench.action.files.save" },
];
await page.evaluate(async (rules) => {
  await globalThis.__rscodeFs.write("keybindings.json", JSON.stringify(rules, null, 4));
  await globalThis.__rscodeFs.flush();
}, overrides);
await page.waitForTimeout(300);

// The registry is re-read when the keybindings editor opens, which is where a user checks a
// binding they just wrote.
await page.keyboard.press("Control+k");
await page.waitForTimeout(100);
await page.keyboard.press("Control+s");
await page.waitForTimeout(400);
const shortcuts = await read(page);
await page.screenshot({ path: `${out}-shortcuts.png`, clip: COLUMN });
const shortcutsBand = count(readPng(fs.readFileSync(`${out}-shortcuts.png`)), SELECTED);
const savedBy = (shortcuts.keymap?.bindings ?? []).filter((binding) => binding.command === "workbench.action.files.save");
results.keybindings = { file: shortcuts.keymap?.file, open: shortcuts.keymap?.open, save: savedBy, band: shortcutsBand };
check("keybindings", shortcuts.keymap?.open === true, "Ctrl+K Ctrl+S did not open the keybindings editor");
check("keybindings", shortcuts.keymap?.file === "keybindings.json", `the view reads ${shortcuts.keymap?.file}`);
check("keybindings", shortcutsBand > 5000, `the keybindings editor drew ${shortcutsBand} pixels of selected row`);
check(
  "keybindings",
  savedBy.length === 1 && savedBy[0].keys === "ctrl-shift-u" && savedBy[0].user === true,
  `save is bound to ${JSON.stringify(savedBy)}`,
);
await page.keyboard.press("Escape");
await page.waitForTimeout(250);

const target = (await read(page)).tabs?.active;
await page.mouse.click(LINE_0.x, LINE_0.y);
await page.waitForTimeout(200);
await page.keyboard.press("End");
const marker = "// rebound save";
await page.keyboard.type(marker);
await page.waitForTimeout(250);
await page.keyboard.press("Control+s");
await page.waitForTimeout(300);
await page.evaluate(() => globalThis.__rscodeFs.flush());
const oldKey = await onDisk(page, target);
results.oldKey = { file: target, saved: oldKey?.includes(marker) ?? false };
check("ctrl+s", oldKey !== null && !oldKey.includes(marker), `Ctrl+S still saved after the default was removed from it`);

await page.keyboard.press("Control+Shift+u");
await page.waitForTimeout(300);
await page.evaluate(() => globalThis.__rscodeFs.flush());
const newKey = await onDisk(page, target);
results.newKey = { saved: newKey?.includes(marker) ?? false };
check("ctrl+shift+u", newKey?.includes(marker) ?? false, "the rebound key did not save");

// --------------------------------- 7. the settings editor, opened from the keyboard, draws
await page.keyboard.press("Control+,");
await page.waitForTimeout(400);
await page.screenshot({ path: `${out}-settings.png`, clip: COLUMN });
const settingsBand = count(readPng(fs.readFileSync(`${out}-settings.png`)), SELECTED);
const settingsView = await read(page);
results.settingsEditor = { open: settingsView.config?.open, query: settingsView.config?.query, band: settingsBand };
check("settings editor", settingsView.config?.open === true, "Ctrl+, did not open the settings editor");
check("settings editor", settingsBand > 5000, `the settings editor drew ${settingsBand} pixels of selected row`);

// The filter works, which is what makes the editor usable with a file that has dozens of entries.
await page.keyboard.type("wrap");
await page.waitForTimeout(200);
results.settingsEditor.filtered = (await read(page)).config?.query;
check("settings editor", results.settingsEditor.filtered === "wrap", `typing into the filter holds ${JSON.stringify(results.settingsEditor.filtered)}`);

await page.keyboard.press("Escape");
await page.waitForTimeout(250);
const closed = await read(page);
results.settingsEditor.closed = closed.config?.open;
check("settings editor", closed.config?.open === false, "Escape did not close the settings editor");
// The editor is back: the tab seam reports a drawn row layout again.
check("settings editor", closed.rows !== null, "the editor did not come back after the settings editor closed");

// ------------------- 8. the registry's palette commands open the one quick input, not a second
// The quick input is `palette.rs`'s (`probe-palette` is its own check); what is proved here is
// that Ctrl/Cmd+Shift+P and Ctrl/Cmd+P reach it *through the registry*, so the command and the
// key cannot drift apart, and that neither opens a preferences editor instead.
const palette = () => page.evaluate(() => globalThis.__rscodePalette ?? null);

await page.keyboard.press("Control+Shift+p");
await page.waitForTimeout(300);
const commands = await palette();
results.palette = { mode: commands?.mode, value: commands?.value, save: commands?.rows?.some((row) => row.label === "File: Save") };
check("palette", commands?.mode === "commands" && commands?.value === ">", `Ctrl+Shift+P left the quick input at ${JSON.stringify(commands?.value)} in ${commands?.mode}`);
check("palette", results.palette.save === true, "the command mode does not list File: Save");
// The palette owns the keyboard while it is open: Ctrl+, is not the settings editor's here.
await page.keyboard.press("Control+,");
await page.waitForTimeout(250);
const during = await read(page);
results.palette.settingsDuring = during.config?.open;
check("palette", during.config?.open === false, "Ctrl+, reached the settings editor through an open palette");
check("palette", (await palette())?.mode === "commands", "Ctrl+, closed the palette");
await page.keyboard.press("Escape");
await page.waitForTimeout(250);
check("palette", (await palette()) === null, "Escape did not close the palette");

await page.keyboard.press("Control+p");
await page.waitForTimeout(300);
const files = await palette();
results.palette.files = { mode: files?.mode, value: files?.value, rows: files?.rows?.length };
check("palette", files?.mode === "files" && files?.value === "", `Ctrl+P left the quick input at ${JSON.stringify(files?.value)} in ${files?.mode}`);
check("palette", (files?.rows?.length ?? 0) >= 4, `the file mode lists ${files?.rows?.length} rows`);
await page.keyboard.press("Escape");
await page.waitForTimeout(250);

await page.screenshot({ path: `${out}-editor.png` });
results.errors = errors;
check("console", errors.length === 0, `console errors: ${errors.join(" | ")}`);

await browser.close();
console.log(JSON.stringify({ url, results, failures }, null, 2));
process.exit(failures.length === 0 ? 0 : 1);
