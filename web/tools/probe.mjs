import { chromium } from "playwright";

const url = process.argv[2] ?? "http://127.0.0.1:8080/";
const out = process.argv[3] ?? "probe.png";
const typed = process.argv[4] ?? "const x = 42;";

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const page = await browser.newPage({ viewport: { width: 1000, height: 760 } });
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

const started = Date.now();
await page.goto(url, { waitUntil: "load", timeout: 120000 });
await page.waitForSelector("canvas", { timeout: 120000 });
const canvasMs = Date.now() - started;
await page.waitForTimeout(1200);
await page.mouse.click(400, 300);
await page.keyboard.type(typed);
await page.waitForTimeout(600);
await page.screenshot({ path: out });
const state = await page.evaluate(() => {
  const canvas = document.querySelector("canvas");
  return {
    size: canvas ? `${canvas.width}x${canvas.height}` : null,
    crossOriginIsolated: self.crossOriginIsolated,
  };
});
console.log(JSON.stringify({ canvasMs, state, errors }, null, 2));
await browser.close();
process.exit(errors.length === 0 ? 0 : 1);
