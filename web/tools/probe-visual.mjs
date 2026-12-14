// Asks the two questions `web/plan-visuals.md` leaves open, on one page: does `gpui_web` paint a
// `box-shadow`, and does it tick `with_animation`?
//
//   node web/tools/probe-visual.mjs http://127.0.0.1:8084/ /tmp/visual.png
//
// The page (`web/spike/visual`) is a white sheet with two 200px squares. The left one carries a
// 40px-blur drop shadow offset 24px down; the right one is animated by `with_animation` and fades
// from transparent to opaque over four seconds, repeating.
//
// A shadow is asserted as a *gradient*, not as a dark pixel: three samples below the square's bottom
// edge must get strictly brighter with distance. A 1px border would give one dark row and then
// white, so the monotonic ramp is what separates the two. The animation is asserted by sampling the
// same patch on two screenshots 1.4s apart.
import chromiumBundle from "@sparticuz/chromium";
import { chromium } from "playwright";
import { readFileSync } from "node:fs";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8084/";
const out = process.argv[3] ?? "/tmp/visual.png";

const SQUARE = { left: 120, top: 120, size: 200 };
const BOTTOM = SQUARE.top + SQUARE.size;
const FADE = { left: 520, top: 120, size: 200 };

const failures = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${detail}`}`);
    failures.push(what);
  }
}

const brightness = ([r, g, b]) => (r + g + b) / 3;

function patch(png, x, y, size = 8) {
  let sum = 0;
  let count = 0;
  for (let dy = 0; dy < size; dy += 1) {
    for (let dx = 0; dx < size; dx += 1) {
      sum += brightness(png.at(x + dx, y + dy));
      count += 1;
    }
  }
  return sum / count;
}

const browser = await chromium.launch({
  executablePath: await chromiumBundle.executablePath(),
  args: [
    ...chromiumBundle.args,
    "--use-gl=angle",
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--no-sandbox",
  ],
});
const context = await browser.newContext({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 1 });
const page = await context.newPage();
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

await page.goto(url, { waitUntil: "load", timeout: 120000 });
await page.waitForSelector("canvas", { timeout: 60000 });
await page.waitForTimeout(1000);
await page.screenshot({ path: out });
const first = readPng(readFileSync(out));

await page.waitForTimeout(1400);
const secondPath = out.replace(/\.png$/, "-later.png");
await page.screenshot({ path: secondPath });
const second = readPng(readFileSync(secondPath));

const control = brightness(first.at(900, 700));
const squarePixel = first.at(220, 220);
const below = [BOTTOM + 12, BOTTOM + 32, BOTTOM + 52, BOTTOM + 80].map((y) => patch(first, 216, y));
const beside = patch(first, 96, 220);

check("the sheet is white", control >= 250, `control ${control.toFixed(1)}`);
check(
  "the square paints its own colour",
  squarePixel[2] > 150 && squarePixel[0] < 120,
  `rgb(${squarePixel.join(",")})`,
);
check(
  "a drop shadow darkens the sheet below the square",
  below[0] < control - 8,
  `${below[0].toFixed(1)} vs control ${control.toFixed(1)}`,
);
check(
  "the shadow is a gradient, so it is a shadow and not a border",
  below[0] < below[1] - 3 && below[1] < below[2] - 2 && below[2] < below[3] - 1,
  below.map((value) => value.toFixed(1)).join(" -> "),
);
check(
  "the shadow also bleeds sideways",
  beside < control - 3,
  `${beside.toFixed(1)} vs control ${control.toFixed(1)}`,
);

const fadeEarly = patch(first, FADE.left + 40, FADE.top + 40, 40);
const fadeLate = patch(second, FADE.left + 40, FADE.top + 40, 40);
check(
  "with_animation produces frames without input",
  Math.abs(fadeLate - fadeEarly) >= 20,
  `${fadeEarly.toFixed(1)} -> ${fadeLate.toFixed(1)}`,
);

check("no console errors", errors.length === 0, errors.join(" | "));

console.log(
  JSON.stringify(
    {
      shot: out,
      control: control.toFixed(1),
      below: below.map((value) => Number(value.toFixed(1))),
      beside: beside.toFixed(1),
      fade: [Number(fadeEarly.toFixed(1)), Number(fadeLate.toFixed(1))],
    },
    null,
    2,
  ),
);
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
