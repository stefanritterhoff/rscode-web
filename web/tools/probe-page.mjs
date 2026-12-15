// The pieces every probe of the port's page needs, in one file, so a probe is its assertion and nothing else.
//
// The page (`web/app/index.html`) publishes what a probe reads: `globalThis.rscode.fs` is the folder it walked,
// `globalThis.rscode.metrics` exists once the first frame is drawn, and `#error` is the overlay a failed boot
// writes into. The folder a headless browser gets is the origin private file system, so a probe seeds files
// there and reloads - that is the gesture-free path the page boots with.
//
//   import { launch, openPage, seedFolder, waitForWorkbench, readState, shot, pixels } from "./probe-page.mjs";
//
//   const browser = await launch();
//   const { page, errors } = await openPage(browser, "http://127.0.0.1:8080/");
//   await seedFolder(page, { "main.rs": "fn main() {}\n", "notes.md": "# notes\n" });
//   const metrics = await waitForWorkbench(page);
import { readPng } from "./png.mjs";

// Playwright is not a dependency of this repo: it resolves from the directory above it, where the probes were first
// written. Chromium needs `--enable-unsafe-swiftshader` because the machine has no GPU, which is the same flag the
// feasibility probes used (`web/env.md`, "Browser checks").
export async function launch({ headless = true, args = ["--enable-unsafe-swiftshader"] } = {}) {
  const { chromium } = await import("playwright");
  return chromium.launch({ headless, args });
}

// A page that records what it logged, so a probe can assert the console was quiet rather than hope so.
export async function openPage(browser, url, { width = 1200, height = 800, initScript } = {}) {
  const context = await browser.newContext({ viewport: { width, height } });
  const page = await context.newPage();
  const errors = [];
  page.on("console", (message) => {
    if (message.type() === "error") errors.push(message.text().slice(0, 400));
  });
  page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));
  if (initScript) {
    await page.addInitScript(initScript);
  }
  await page.goto(url, { waitUntil: "load", timeout: 120000 });
  return { page, errors };
}

// Writes files into the folder the page boots with - the origin private file system - and reloads, because the page
// walks the tree once and Rust keeps a cache of it: a live re-read is a `files::browser` change, not a probe's.
export async function seedFolder(page, files) {
  await page.evaluate(async (entries) => {
    const root = await navigator.storage.getDirectory();
    const dir = async (path) => {
      let handle = root;
      for (const part of path.split("/").filter(Boolean)) {
        handle = await handle.getDirectoryHandle(part, { create: true });
      }
      return handle;
    };
    for (const [name, text] of Object.entries(entries)) {
      const names = name.split("/").filter(Boolean);
      const leaf = names.pop();
      const parent = await dir(names.join("/"));
      const file = await parent.getFileHandle(leaf, { create: true });
      const writable = await file.createWritable();
      await writable.write(text);
      await writable.close();
    }
  }, files);
  await page.reload({ waitUntil: "load", timeout: 120000 });
}

// The workbench has drawn when the page has its metrics: `index.html` writes them two frames after `init()` returns,
// which is after `main` has built the window and handed it to the platform's frame loop. A boot that panicked never
// gets here - it writes to `#error` instead, which is why the failure path reads the overlay.
export async function waitForWorkbench(page, { timeout = 180000 } = {}) {
  try {
    await page.waitForFunction(() => globalThis.rscode?.metrics != null, null, { timeout, polling: 100 });
  } catch (error) {
    const overlay = await page.evaluate(() => {
      const element = document.getElementById("error");
      return element && !element.hidden ? element.textContent.slice(0, 2000) : null;
    });
    throw new Error(`the workbench did not draw: ${overlay ?? "no overlay, no metrics"}`);
  }
  return page.evaluate(() => globalThis.rscode.metrics);
}

// What the page published: its startup numbers, the folder it walked, and the document the accessibility mirror
// holds (`a11y` mirrors the active buffer's text and selection as real DOM state - the honest way to read a buffer
// from outside the canvas).
export async function readState(page) {
  return page.evaluate(() => {
    const mirror = document.querySelector('textarea[aria-roledescription="editor"], textarea[role="textbox"]');
    return {
      metrics: globalThis.rscode?.metrics ?? null,
      folder: globalThis.rscode?.fs?.tree ?? globalThis.rscode?.fs ?? null,
      buffer: mirror
        ? {
            text: mirror.value,
            label: mirror.getAttribute("aria-label"),
            describedBy: mirror.getAttribute("aria-describedby"),
            selectionStart: mirror.selectionStart,
            selectionEnd: mirror.selectionEnd,
          }
        : null,
    };
  });
}

// The canvas' size, which is how a probe knows the window is the size it asked for rather than a default.
export async function canvasOf(page) {
  return page.evaluate(() => {
    const canvas = document.querySelector("canvas");
    return canvas ? { width: canvas.width, height: canvas.height } : null;
  });
}

export async function shot(page, file) {
  await page.screenshot({ path: file });
  return file;
}

// A screenshot's pixels, for the assertions no DOM node can answer: what colour a token was drawn in.
//   const { at } = await pixels(page, "/tmp/x.png");
//   const [r, g, b] = at(340, 88);
export async function pixels(page, file) {
  await page.screenshot({ path: file });
  const { readFileSync } = await import("node:fs");
  return readPng(readFileSync(file));
}

// The distance between two sampled colours, so a probe asserts "a different colour" without pinning a theme value.
export function distance(a, b) {
  return Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]);
}
