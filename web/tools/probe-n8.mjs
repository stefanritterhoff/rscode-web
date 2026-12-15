// N8's proof, with the number the proof is about: every boot of a reload loop, not three of them.
//
// `web/tools/probe-boot.mjs` is the smoke - it asserts a boot drew, and reports the first, the last and the
// slowest of the reloads it ran. N8 was a race between `KeybindingsEditor::new`'s `Instant::now() - 200ms` and
// the document's age at the moment the workbench is built, so what decides whether it is fixed is *how many*
// boots finished inside those 200 ms, which is a distribution and not three samples. This file runs the same
// reload loop and keeps all of them.
//
//   node web/tools/probe-n8.mjs [url] [reloads] [outdir]
//   node web/tools/probe-n8.mjs http://127.0.0.1:8080/ 50 /tmp/n8
//
// A boot is measured by the page itself: `web/app/index.html` stamps `performance.now()` when it starts, when it
// has walked the folder, after the glue loads, after `init()` returns and after the first painted frame, and
// publishes them as `globalThis.rscode.metrics`. `folderMs + glueMs` is the document's age when the module
// starts running `main`, and `readyMs` is its age at the first frame - so the panic's window is
// `[folderMs + glueMs, readyMs]`, and a boot whose `readyMs` is under 200 ms spent its whole `Workbench::new`
// inside it. Every boot that comes out under 200 ms is a boot the old `Instant - Duration` would have had to
// survive by luck.
//
// A failed reload exits non-zero with its index, the console's errors and the overlay's text, the same way
// `probe-boot.mjs` does.
import fs from "node:fs";
import { launch, openPage, waitForWorkbench, canvasOf } from "./probe-page.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8080/";
const reloads = Number(process.argv[3] ?? 50);
const out = process.argv[4] ?? "/tmp/n8";

fs.mkdirSync(out, { recursive: true });

const browser = await launch();
const boots = [];
let failed = null;
try {
  const { page, errors } = await openPage(browser, url);
  for (let index = 0; index < reloads; index += 1) {
    if (index > 0) {
      await page.reload({ waitUntil: "load", timeout: 120000 });
    }
    const before = errors.length;
    const metrics = await waitForWorkbench(page);
    // One more frame, so the canvas a probe reads is the one the workbench finished drawing.
    await page.waitForTimeout(120);
    const canvas = await canvasOf(page);
    const record = {
      index,
      readyMs: metrics.readyMs,
      // The document's age when the module begins to run `main`, and an upper bound on its age once `main` has
      // built the workbench and returned: the interval `Workbench::new` runs inside, which is the interval the
      // old `Instant::now() - 200ms` had to survive.
      mainStartMs: metrics.folderMs + metrics.glueMs,
      builtByMs: metrics.folderMs + metrics.glueMs + metrics.initMs,
      initMs: metrics.initMs,
      frameMs: metrics.frameMs,
      wasmMs: metrics.wasm?.ms ?? null,
      canvas: canvas ? `${canvas.width}x${canvas.height}` : null,
    };
    boots.push(record);
    if (!canvas) {
      failed = { index, why: "no canvas", errors: errors.slice(before) };
      break;
    }
    if (errors.length > before) {
      failed = { index, why: "console", errors: errors.slice(before) };
      break;
    }
  }
} finally {
  await browser.close();
}

const ready = boots.map((boot) => boot.readyMs).sort((a, b) => a - b);
const percentile = (p) => ready[Math.min(ready.length - 1, Math.floor((p / 100) * ready.length))] ?? null;
const median = ready.length ? ready[Math.floor(ready.length / 2)] : null;
const summary = {
  url,
  reloads,
  boots: boots.length,
  failed,
  readyMs: {
    min: ready[0] ?? null,
    median,
    p90: percentile(90),
    max: ready[ready.length - 1] ?? null,
    spread: ready.length ? ready[ready.length - 1] - ready[0] : null,
  },
  // The window the old `Instant - Duration` had to survive: `FADE = 200 ms`. A boot is inside it when the
  // workbench was built before the document was 200 ms old, and `builtByMs` is an upper bound on that age, so a
  // boot counted here is a boot on which `Instant::now() - FADE` would have subtracted past the epoch.
  fadeWindowMs: 200,
  builtInsideFade: boots.filter((boot) => boot.builtByMs < 200).length,
  builtByMs: {
    min: boots.length ? Math.min(...boots.map((boot) => boot.builtByMs)) : null,
    max: boots.length ? Math.max(...boots.map((boot) => boot.builtByMs)) : null,
  },
  mainStartMaxMs: boots.length ? Math.max(...boots.map((boot) => boot.mainStartMs)) : null,
  canvases: [...new Set(boots.map((boot) => boot.canvas))],
  boot: boots,
};
fs.writeFileSync(`${out}/n8.json`, JSON.stringify(summary, null, 2));
console.log(JSON.stringify(summary, null, 2));
process.exit(failed ? 1 : 0);
