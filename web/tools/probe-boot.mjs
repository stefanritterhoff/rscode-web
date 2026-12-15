// Boots the port's page and checks that it drew, then reloads it as many times as asked. This is the smoke that
// every other probe assumes, and it is what proves a boot panic is gone: a boot that dies in `web-time` never writes
// `globalThis.rscode.metrics`, and one reload is enough to catch it - fifty is how a 200 ms race stops being luck.
//
//   node web/tools/probe-boot.mjs [url] [reloads] [outdir]
//   node web/tools/probe-boot.mjs http://127.0.0.1:8080/ 50 /tmp/boot
//
// A failed reload exits non-zero with its index, the console's errors and the overlay's text.
import fs from "node:fs";
import { launch, openPage, waitForWorkbench, readState, canvasOf, shot } from "./probe-page.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8080/";
const reloads = Number(process.argv[3] ?? 1);
const out = process.argv[4] ?? "/tmp";

fs.mkdirSync(out, { recursive: true });

const browser = await launch();
let failed = null;
const boots = [];
try {
  const { page, errors } = await openPage(browser, url);
  for (let index = 0; index < reloads; index += 1) {
    if (index > 0) {
      await page.reload({ waitUntil: "load", timeout: 120000 });
    }
    const before = errors.length;
    const started = Date.now();
    const metrics = await waitForWorkbench(page);
    boots.push({ index, readyMs: metrics.readyMs, initMs: metrics.initMs, wallMs: Date.now() - started });
    // The first frame is drawn two frames before this line runs; one more frame so the canvas is stable to read.
    await page.waitForTimeout(250);
    const drew = await canvasOf(page);
    if (!drew) {
      failed = { index, why: "no canvas", errors: errors.slice(before) };
      break;
    }
    if (errors.length > before) {
      failed = { index, why: "console", errors: errors.slice(before) };
      break;
    }
    await shot(page, `${out}/boot-${String(index).padStart(3, "0")}.png`);
  }
  const state = failed ? null : await readState(page);
  console.log(
    JSON.stringify(
      {
        url,
        reloads,
        boots: boots.length,
        first: boots[0] ?? null,
        last: boots[boots.length - 1] ?? null,
        slowest: boots.length ? boots.reduce((a, b) => (a.readyMs >= b.readyMs ? a : b)) : null,
        metrics: state?.metrics ?? null,
        failed,
      },
      null,
      2,
    ),
  );
} finally {
  await browser.close();
}
process.exit(failed ? 1 : 0);
