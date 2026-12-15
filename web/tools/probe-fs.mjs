// Proves the feasibility page's file access end to end, on the storage a headless browser has.
//
// Two passes, because the two entry points into `web/feasibility/index.html` differ:
//   picker: the browser exposes showDirectoryPicker() (as this Chromium does) and cannot
//           show a real dialog, so "Open Folder" aborts and the page falls through to the
//           "Use Browser Storage" button. This pass also records that abort as evidence.
//   opfs:   the picker is taken away before the page loads, which is the path Firefox and
//           Safari take: navigator.storage.getDirectory() with no start screen at all.
//
// Each pass then edits the file behind the first explorer row, saves with Ctrl+S, reads the
// file back through its own OPFS handle (not the page's), reloads, and checks that the edit
// came back from the folder. It also checks that nothing was written to local storage,
// which is what the row this replaces used to do.
import { chromium } from "playwright";

const url = process.argv[2] ?? "http://127.0.0.1:8081/";
const out = process.argv[3] ?? "probe-fs.png";
const marker = process.argv[4] ?? "// w1 disk round trip";
const reloadOut = out.replace(/\.png$/, "") + "-reload.png";

const failures = [];
const results = [];

function check(where, condition, detail) {
  if (!condition) {
    failures.push(`${where}: ${detail}`);
  }
}

// The start screen is an overlay in the page and the canvas is what it is replaced by, so
// whichever appears first says which entry point the page took.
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

async function listing(page) {
  return page.evaluate(() => {
    const workspace = globalThis.__rscodeFs;
    if (!workspace) {
      return null;
    }
    return {
      kind: workspace.kind,
      folder: workspace.folder,
      entries: workspace.entries.map((entry) => ({ name: entry.name, text: entry.text })),
    };
  });
}

// Read straight from the origin private file system, so the check does not trust the page's
// own copy of the text.
async function onDisk(page, names) {
  return page.evaluate(async (files) => {
    const root = await navigator.storage.getDirectory();
    const texts = {};
    for (const name of files) {
      const handle = await root.getFileHandle(name);
      texts[name] = await (await handle.getFile()).text();
    }
    return texts;
  }, names);
}

async function run(browser, label, removePicker) {
  const context = await browser.newContext({ viewport: { width: 1000, height: 760 } });
  if (removePicker) {
    await context.addInitScript(() => {
      Object.defineProperty(window, "showDirectoryPicker", { value: undefined, configurable: true });
    });
  }
  const page = await context.newPage();
  const errors = [];
  page.on("console", (message) => {
    if (message.type() === "error") {
      errors.push(message.text().slice(0, 300));
    }
  });
  page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

  const started = Date.now();
  await page.goto(url, { waitUntil: "load", timeout: 120000 });
  const pass = { label, picker: await page.evaluate(() => typeof window.showDirectoryPicker) };

  let entered = await gate(page);
  pass.entered = entered;
  if (entered === "start" && pass.picker === "function") {
    // What a picker looks like where it cannot be driven: the page must survive it.
    await page.click("#pick");
    await page
      .waitForFunction(() => document.getElementById("note")?.textContent?.includes("No folder chosen"), null, {
        timeout: 20000,
      })
      .catch(() => {});
    pass.pickerNote = await page.evaluate(() => document.getElementById("note")?.textContent ?? null);
    pass.pickerBooted = await page.evaluate(() => document.querySelectorAll("canvas").length > 0);
  }
  if (entered === "start") {
    await page.click("#store");
  }
  await page.waitForSelector("canvas", { timeout: 120000 });
  pass.canvasMs = Date.now() - started;
  await page.waitForTimeout(1200);

  const opened = await listing(page);
  check(label, opened !== null, "the page did not publish __rscodeFs");
  check(label, opened?.kind === "opfs", `kind is ${opened?.kind}, expected opfs`);
  check(label, (opened?.entries.length ?? 0) > 0, "the folder listed no files");
  pass.folder = opened ? { kind: opened.kind, folder: opened.folder, files: opened.entries.map((e) => e.name) } : null;

  // Row 0 of the explorer: 26 title + 26 EXPLORER + 22 folder name puts the first row at
  // y=74, and a row is 22 high, so its centre is 85.
  await page.mouse.click(100, 85);
  await page.mouse.click(400, 300);
  await page.keyboard.type(marker);
  await page.keyboard.press("Control+s");
  await page.waitForTimeout(200);
  await page.evaluate(() => globalThis.__rscodeFs.flush());

  const names = (opened?.entries ?? []).map((entry) => entry.name);
  const texts = await onDisk(page, names);
  const before = new Map((opened?.entries ?? []).map((entry) => [entry.name, entry.text]));
  const changed = names.filter((name) => texts[name] !== before.get(name));
  check(label, changed.length === 1, `${changed.length} files changed on disk: ${changed.join(", ")}`);
  pass.saved = { changed };

  const target = changed[0] ?? names[0];
  check(label, texts[target]?.includes(marker), `${target} on disk does not hold the typed text`);
  check(
    label,
    texts[target]?.replace(marker, "") === before.get(target),
    `${target} on disk differs by more than the typed text`,
  );

  const browserStorage = await page.evaluate(() => ({
    local: Object.keys(localStorage),
    session: Object.keys(sessionStorage),
  }));
  pass.browserStorage = browserStorage;
  check(
    label,
    browserStorage.local.length === 0 && browserStorage.session.length === 0,
    `the page wrote ${JSON.stringify(browserStorage)} instead of using the folder`,
  );
  await page.screenshot({ path: out });

  // A reload has to read the folder again, not a browser-side cache of the edit.
  await page.reload({ waitUntil: "load", timeout: 120000 });
  entered = await gate(page);
  if (entered === "start") {
    await page.click("#store");
  }
  await page.waitForSelector("canvas", { timeout: 120000 });
  await page.waitForTimeout(1200);
  const reloaded = await page.evaluate((name) => {
    const workspace = globalThis.__rscodeFs;
    if (!workspace) {
      return null;
    }
    const entry = workspace.entries.find((candidate) => candidate.name === name);
    return { files: workspace.entries.map((other) => other.name), text: entry ? entry.text : null };
  }, target);
  pass.reloaded = { files: reloaded?.files ?? null, holdsTypedText: reloaded?.text?.includes(marker) ?? false };
  check(label, pass.reloaded.holdsTypedText, `${target} did not come back from the folder holding the typed text`);
  const afterReload = await page.evaluate(() => ({ local: Object.keys(localStorage) }));
  check(label, afterReload.local.length === 0, "the reload read local storage");
  await page.screenshot({ path: reloadOut });

  pass.canvas = await page.evaluate(() => {
    const canvas = document.querySelector("canvas");
    return canvas ? `${canvas.width}x${canvas.height}` : null;
  });
  check(label, pass.canvas === "1000x760", `canvas is ${pass.canvas}`);
  pass.errors = errors;
  check(label, errors.length === 0, `console errors: ${errors.join(" | ")}`);

  results.push(pass);
  await context.close();
}

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
await run(browser, "picker", false);
await run(browser, "opfs", true);
await browser.close();

console.log(JSON.stringify({ url, marker, results, failures }, null, 2));
process.exit(failures.length === 0 ? 0 : 1);
