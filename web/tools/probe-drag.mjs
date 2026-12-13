// Checks drag and drop on the page: a tab dragged along the strip, and a folder dropped onto the
// page from the operating system.
//
//   node web/tools/probe-drag.mjs http://127.0.0.1:8083/ /tmp
//
// Two different mechanisms, so two different eyes:
//
// - The tab strip's drag is GPUI's own gesture (`on_drag`/`on_drop` in `gpui::elements::div`,
//   which is pointer handling in core with no platform hook), so what it moved is read from the
//   seam `workbench.rs` publishes as `globalThis.__rscodeTabs` and, separately, from the pixels of
//   the strip: the labels are identified by their own glyph bitmaps, so "the strip drew
//   Cargo.toml second" is a claim about what was drawn and not a repeat of the state.
// - A drop from the operating system cannot reach GPUI at all: a browser never exposes a dropped
//   file's path, so `gpui_web` cannot deliver `ExternalPaths` (its `events.rs` says so). The page
//   reads `DataTransferItem.getAsFileSystemHandle()` instead (`index.html`), so this probe
//   synthesizes a `DragEvent` whose items answer with a real OPFS `FileSystemDirectoryHandle`,
//   which is the same object a real drop of a folder off the desktop hands over. The spike then
//   opens it through the `fs` seam the folder picker already uses.
//
// The overlay under the drag is VS Code's `editorGroup.dropBackground` (`editorDropTarget.ts`):
// #53595D at 50% over the editor group, which over the editor's #1E1E1E is about (56, 59, 61).
import fs from "node:fs";
import path from "node:path";
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const out = process.argv[3] ?? "/tmp";

// The layout, in CSS pixels at deviceScaleFactor 1: the tab strip is the 30px band under the 26px
// title bar, its labels sit in y=34..48, and it starts at x=238 where the activity bar's 48px and
// the explorer's 190px end. The editor starts at y=56, the status bar is the 22px band at y=738.
const STRIP = { x: 238, right: 1000, top: 34, bottom: 48, centre: 41 };
const EDITOR_BODY = { x: 600, y: 400 };
const SIDEBAR_ICON_X = [60, 76];
const FOLDER_ROW_Y = 52;
const FILE_ROW0_Y = 74;
const ROW_HEIGHT = 22;
const BG = [0x1e, 0x1e, 0x1e];
const DROP_OVERLAY = [0x38, 0x3b, 0x3d];

const failures = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${detail}`}`);
    failures.push(what);
  }
}

const near = (pixel, colour, tolerance) =>
  Math.abs(pixel[0] - colour[0]) + Math.abs(pixel[1] - colour[1]) + Math.abs(pixel[2] - colour[2]) <= tolerance;
const luminance = ([r, g, b]) => 0.299 * r + 0.587 * g + 0.114 * b;

function decode(file) {
  const image = readPng(fs.readFileSync(file));
  const at = (x, y) => luminance(image.at(x, y).slice(0, 3));
  return { image, at };
}

/** The strip's ink, as `[columns x rows]` bits at half the band's own peak brightness. */
function glyphs(shot, x0, x1, y0, y1) {
  const background = (x) => shot.at(x, y0 - 2);
  const runs = [];
  let first = -1;
  let last = -1;
  for (let x = x0; x < x1; x += 1) {
    let inked = false;
    for (let y = y0; y < y1; y += 1) {
      if (shot.at(x, y) - background(x) > 20) inked = true;
    }
    if (!inked) continue;
    if (first >= 0 && x - last <= 4) {
      last = x;
      continue;
    }
    if (first >= 0) runs.push([first, last]);
    first = x;
    last = x;
  }
  if (first >= 0) runs.push([first, last]);
  return runs.map(([a, b]) => {
    let peak = 0;
    for (let y = y0; y < y1; y += 1) {
      for (let x = a; x <= b; x += 1) peak = Math.max(peak, shot.at(x, y) - background(x));
    }
    let bits = "";
    for (let y = y0; y < y1; y += 1) {
      for (let x = a; x <= b; x += 1) bits += shot.at(x, y) - background(x) > peak / 2 ? "1" : "0";
    }
    return { x: a, width: b - a + 1, peak: Math.round(peak), bits };
  });
}

/** The tab strip as `{ labels, closes }`, left to right: a tab draws its name and then its X. */
function strip(file) {
  const groups = glyphs(decode(file), STRIP.x, STRIP.right, STRIP.top, STRIP.bottom);
  const labels = [];
  const closes = [];
  for (const group of groups) {
    if (group.width > 12) {
      labels.push(group);
      closes.push(null);
    } else if (labels.length > 0 && closes[closes.length - 1] === null) {
      closes[closes.length - 1] = group;
    }
  }
  return { labels, closes };
}

function similarity(left, right) {
  const height = STRIP.bottom - STRIP.top;
  let best = 0;
  for (let shift = -3; shift <= 3; shift += 1) {
    let same = 0;
    let total = 0;
    for (let y = 0; y < height; y += 1) {
      for (let x = 0; x < left.width; x += 1) {
        const other = x - shift;
        if (other < 0 || other >= right.width) continue;
        total += 1;
        if (left.bits[y * left.width + x] === right.bits[y * right.width + other]) same += 1;
      }
    }
    best = Math.max(best, total === 0 ? 0 : same / total);
  }
  return Number(best.toFixed(3));
}

/** Which reference label each drawn label is, in strip order. */
function names(drawn, references) {
  return drawn.labels.map((label) => {
    const best = Object.entries(references)
      .map(([name, reference]) => ({ name, score: similarity(label, reference) }))
      .sort((a, b) => b.score - a.score)[0];
    return best && best.score >= 0.9 ? best.name : null;
  });
}

/** How many pixels of a box are ink, against the box's own modal colour. */
function inkCount(shot, [x0, x1, y0, y1]) {
  const counts = new Map();
  for (let y = y0; y < y1; y += 1) {
    for (let x = x0; x < x1; x += 1) {
      const key = shot.image.at(x, y).join(",");
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
  }
  const background = [...counts.entries()].sort((a, b) => b[1] - a[1])[0][0].split(",").map(Number);
  let ink = 0;
  for (let y = y0; y < y1; y += 1) {
    for (let x = x0; x < x1; x += 1) {
      const pixel = shot.image.at(x, y).slice(0, 3);
      if (Math.abs(pixel[0] - background[0]) + Math.abs(pixel[1] - background[1]) + Math.abs(pixel[2] - background[2]) > 24) {
        ink += 1;
      }
    }
  }
  return ink;
}

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 1 });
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

const tabs = () => page.evaluate(() => globalThis.__rscodeTabs ?? null);
const workspace = () =>
  page.evaluate(() => {
    const state = globalThis.__rscodeFs;
    return state ? { kind: state.kind, folder: state.folder, entries: state.entries.map((entry) => entry.name) } : null;
  });
const shots = [];
async function shoot(name) {
  const file = path.join(out, `drag-${name}.png`);
  await page.screenshot({ path: file });
  shots.push(file);
  return file;
}

// 1. A tab dragged along the strip. Every file of the folder starts with a tab, so the strip is
// [0, 1, 2, 3]; the fourth is dragged onto the second, where it should stay.
const initial = await tabs();
check("start", initial !== null, "the workbench published no tab state (globalThis.__rscodeTabs)");
const files = initial?.files ?? [];
const beforeShot = await shoot("before");
const before = strip(beforeShot);
check("start", before.labels.length === files.length, `${files.length} files but ${before.labels.length} tabs drawn`);
const references = {};
for (let index = 0; index < Math.min(before.labels.length, files.length); index += 1) {
  references[files[index]] = before.labels[index];
}
check(
  "start",
  JSON.stringify(names(before, references)) === JSON.stringify(files),
  `the strip draws ${JSON.stringify(names(before, references))}, expected ${JSON.stringify(files)}`,
);

const moved = files[3];
const target = files[1];
const from = before.labels[3];
const onto = before.labels[1];
check("start", moved !== undefined && onto !== undefined, `the strip drew no fourth tab to drag`);
if (moved !== undefined && onto !== undefined) {
  await page.mouse.move(from.x + Math.floor(from.width / 2), STRIP.centre);
  await page.mouse.down();
  await page.waitForTimeout(150);
  // The drag threshold is a few pixels, so the first move has to clear it before the strip
  // follows the pointer; the rest walk the tab onto its target.
  const startX = from.x + Math.floor(from.width / 2);
  const endX = onto.x + Math.floor(onto.width / 2);
  for (let step = 1; step <= 10; step += 1) {
    await page.mouse.move(Math.round(startX + ((endX - startX) * step) / 10), STRIP.centre);
    await page.waitForTimeout(40);
  }
  await page.waitForTimeout(120);
  await page.mouse.up();
  await page.waitForTimeout(450);
}
const after = await tabs();
const afterShot = await shoot("after");
const drawn = strip(afterShot);
// A tab dragged to the right of where it was lands after its target; dragged left, before it.
// This one moved left, so it takes the target's slot and the target shifts right.
const expected = [files[0], moved, files[1], files[2]];
check(
  "drag a tab",
  JSON.stringify(after?.open) === JSON.stringify(expected),
  `the strip is ${JSON.stringify(after?.open)}, expected ${JSON.stringify(expected)}`,
);
check(
  "drag a tab",
  after?.active === moved,
  `the active tab is ${after?.active}; a press activates a tab (multiEditorTabsControl.ts), so the moved one should be active`,
);
check(
  "drag a tab",
  JSON.stringify(names(drawn, references)) === JSON.stringify(expected),
  `the strip draws ${JSON.stringify(names(drawn, references))}, expected ${JSON.stringify(expected)}`,
);
check(
  "drag a tab",
  JSON.stringify(after?.files) === JSON.stringify(files),
  `the folder's listing changed with the strip: ${JSON.stringify(after?.files)}`,
);

// 2. A folder dropped from the operating system. The drop's items answer
// `getAsFileSystemHandle()` with a real OPFS directory - every access to `dataTransfer.items`
// returns a fresh DataTransferItem, so the answer is patched on the prototype for as long as the
// page's handler can still ask.
const beforeBody = decode(await shoot("drop-before")).image.at(EDITOR_BODY.x, EDITOR_BODY.y).slice(0, 3);
check("drop", near(beforeBody, BG, 12), `the editor's background is ${JSON.stringify(beforeBody)}, not #1E1E1E`);
const over = await page.evaluate(async () => {
  const root = await navigator.storage.getDirectory();
  const dir = await root.getDirectoryHandle("dropped", { create: true });
  for (const [name, text] of [["alpha.txt", "alpha\n"], ["beta.txt", "beta\n"]]) {
    const handle = await dir.getFileHandle(name, { create: true });
    const writable = await handle.createWritable();
    await writable.write(text);
    await writable.close();
  }
  const transfer = new DataTransfer();
  transfer.items.add(new File(["alpha\n"], "alpha.txt"));
  transfer.items.add(new File(["beta\n"], "beta.txt"));
  window.dispatchEvent(new DragEvent("dragover", { dataTransfer: transfer, bubbles: true, cancelable: true }));
  return { types: Array.from(transfer.types), kind: dir.kind };
});
check("drop", over.types.includes("Files"), `the drag's data transfer carries ${JSON.stringify(over.types)}, not "Files"`);
check("drop", over.kind === "directory", `the handle is a ${over.kind}, not a directory`);
await page.waitForTimeout(400);
const overShot = decode(await shoot("drop-over")).image.at(EDITOR_BODY.x, EDITOR_BODY.y).slice(0, 3);
check(
  "drop",
  near(overShot, DROP_OVERLAY, 10),
  `a drag carrying files drew ${JSON.stringify(overShot)} over the editor, expected editorGroup.dropBackground ~${JSON.stringify(DROP_OVERLAY)}`,
);

const dropped = await page.evaluate(async () => {
  const root = await navigator.storage.getDirectory();
  const dir = await root.getDirectoryHandle("dropped");
  const transfer = new DataTransfer();
  transfer.items.add(new File(["alpha\n"], "alpha.txt"));
  transfer.items.add(new File(["beta\n"], "beta.txt"));
  const original = DataTransferItem.prototype.getAsFileSystemHandle;
  DataTransferItem.prototype.getAsFileSystemHandle = function () {
    return Promise.resolve(dir);
  };
  window.dispatchEvent(new DragEvent("dragover", { dataTransfer: transfer, bubbles: true, cancelable: true }));
  window.dispatchEvent(new DragEvent("drop", { dataTransfer: transfer, bubbles: true, cancelable: true }));
  // The page's own handler is asynchronous, and it asks for the handle of one item per turn.
  await new Promise((resolve) => setTimeout(resolve, 900));
  DataTransferItem.prototype.getAsFileSystemHandle = original;
  const state = globalThis.__rscodeFs;
  return {
    tabs: globalThis.__rscodeTabs,
    fs: { kind: state.kind, folder: state.folder, entries: state.entries.map((entry) => entry.name) },
  };
});
check(
  "drop",
  dropped.fs.kind === "folder" && dropped.fs.folder === "dropped",
  `the page opened a ${dropped.fs.kind} named ${dropped.fs.folder}, expected the folder "dropped"`,
);
check(
  "drop",
  JSON.stringify(dropped.tabs?.files) === JSON.stringify(["alpha.txt", "beta.txt"]),
  `the workbench lists ${JSON.stringify(dropped.tabs?.files)}, expected the dropped folder's files`,
);
check(
  "drop",
  JSON.stringify(dropped.tabs?.open) === JSON.stringify(["alpha.txt", "beta.txt"]),
  `the dropped folder opened ${JSON.stringify(dropped.tabs?.open)} as tabs`,
);
const afterDropShot = await shoot("drop-after");
const afterDropBody = decode(afterDropShot).image.at(EDITOR_BODY.x, EDITOR_BODY.y).slice(0, 3);
check("drop", near(afterDropBody, BG, 12), `the overlay is still up after the drop: ${JSON.stringify(afterDropBody)}`);
const dropDrawn = strip(afterDropShot);
const dropReferences = {};
for (let index = 0; index < dropDrawn.labels.length; index += 1) {
  dropReferences[dropped.tabs.files[index] ?? `tab-${index}`] = dropDrawn.labels[index];
}
check(
  "drop",
  JSON.stringify(names(dropDrawn, dropReferences)) === JSON.stringify(["alpha.txt", "beta.txt"]),
  `the strip draws ${JSON.stringify(names(dropDrawn, dropReferences))}, expected the dropped files`,
);
const rows = [0, 1].map((row) => {
  const top = FILE_ROW0_Y + ROW_HEIGHT * row;
  return inkCount(decode(afterDropShot), [SIDEBAR_ICON_X[0], SIDEBAR_ICON_X[1], top, top + ROW_HEIGHT]);
});
check("drop", rows.every((ink) => ink > 12), `an explorer row lost its icon: ${JSON.stringify(rows)}`);
check(
  "drop",
  inkCount(decode(afterDropShot), [SIDEBAR_ICON_X[0], SIDEBAR_ICON_X[1], FILE_ROW0_Y + ROW_HEIGHT * 2, FILE_ROW0_Y + ROW_HEIGHT * 3]) === 0,
  `a third explorer row is drawn below the two dropped files, so the old listing is still there`,
);

check("errors", errors.length === 0, `console errors: ${errors.join(" | ")}`);

console.log(
  JSON.stringify(
    {
      url,
      canvasMs,
      files,
      dragged: { moved, onto: target, expected, after: after?.open, active: after?.active },
      dropped: dropped.fs,
      pixels: { editor: beforeBody, overlay: overShot, afterDrop: afterDropBody, rows },
      shots,
      errors,
      failures,
    },
    null,
    2,
  ),
);
console.log(failures.length === 0 ? "drag: ok" : `drag: ${failures.length} failed`);
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
