// Checks that hiding the sidebar moves where a tap names a character.
//
//   node web/tools/probe-sidebar.mjs http://127.0.0.1:8083/ /tmp/sidebar.png
//
// The bug this exists for: `Ctrl+B` moved the editor's column left by the sidebar's width but the
// caret's hit test kept subtracting the constant 238, so a tap only landed in the columns the text
// had occupied *before* the sidebar was hidden - and the rest of the line clamped to column 1.
//
// The check is exact and needs no advance arithmetic: the same character cell sits at two different
// x values, one with the sidebar drawn and one without, and a tap at each must name the same column.
// The two x values are 190 apart, which is `metrics.rs`' `sidebar_width`: if that value moves, these
// two constants move with it, and the failure message prints both.
//
// The caret's position is read from the accessible mirror, which is a real `<textarea role="textbox">`
// whose `aria-describedby` node holds the "Ln L, Col C" label - the same seam `probe-a11y.mjs` uses.
const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const out = process.argv[3] ?? "/tmp/sidebar.png";

const failures = [];
function check(what, ok, detail) {
  if (ok) {
    console.log(`ok   ${what}`);
  } else {
    console.log(`FAIL ${what}${detail === undefined ? "" : `: ${detail}`}`);
    failures.push(what);
  }
}

const { chromium } = await import("playwright");
const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const page = await browser.newPage({ viewport: { width: 1000, height: 760 }, deviceScaleFactor: 1 });
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));

await page.goto(url, { waitUntil: "load", timeout: 120000 });
// The start screen appears when the browser has a folder picker; a headless Chromium has the
// function but no dialog, so pick browser storage. A page without one is already booting.
await Promise.race([
  page.waitForSelector("#store", { state: "visible", timeout: 8000 }).then(() => page.click("#store")).catch(() => {}),
  page.waitForSelector("canvas", { timeout: 8000 }).catch(() => {}),
]);
await page.waitForSelector("canvas", { timeout: 120000 });
await page.waitForTimeout(1200);

/// The "Ln L, Col C" the accessible mirror describes, and the insets the editor published with it.
async function position() {
  return page.evaluate(() => {
    const text = document.querySelector('[role="textbox"]');
    const described = text?.getAttribute("aria-describedby");
    const node = described ? document.getElementById(described) : null;
    const label = node?.textContent ?? "";
    const match = /Ln (\d+), Col (\d+)/.exec(label);
    return match ? { line: Number(match[1]), column: Number(match[2]), label } : { label };
  });
}

const ROW_Y = 120;
const CELL_X_WITH_SIDEBAR = 340;
const CELL_X_WITHOUT_SIDEBAR = 150;
const SIDEBAR_SHIFT = CELL_X_WITH_SIDEBAR - CELL_X_WITHOUT_SIDEBAR;

const boot = await position();
check("the mirror describes a position", Number.isInteger(boot.column), JSON.stringify(boot));

// 1. With the sidebar drawn, the far x names a column well past the first one.
await page.mouse.click(CELL_X_WITH_SIDEBAR, ROW_Y);
await page.waitForTimeout(400);
const visible = await position();
check("a tap in the text names its column", visible.column > 3, JSON.stringify(visible));

// 2. The near x is inside the sidebar, so it does not reach the text at all.
await page.mouse.click(CELL_X_WITHOUT_SIDEBAR, ROW_Y);
await page.waitForTimeout(400);
const inSidebar = await position();
check(
  "a tap on the sidebar leaves the caret alone",
  inSidebar.column === visible.column && inSidebar.line === visible.line,
  `${JSON.stringify(visible)} -> ${JSON.stringify(inSidebar)}`,
);

// 3. Hide the sidebar. The editor column takes its width, so the text moves left by exactly that.
await page.keyboard.press("Control+b");
await page.waitForTimeout(500);
const hidden = await position();
check("Ctrl+B keeps the caret where it was", hidden.column === visible.column, JSON.stringify(hidden));

// 4. The same character cell is now 190px to the left: the two taps must name the same column.
await page.mouse.click(CELL_X_WITHOUT_SIDEBAR, ROW_Y);
await page.waitForTimeout(400);
const moved = await position();
check(
  "a tap at the moved cell names the same column",
  moved.column === visible.column,
  `${CELL_X_WITH_SIDEBAR} names ${visible.column}, ${CELL_X_WITHOUT_SIDEBAR} names ${moved.column} (shift ${SIDEBAR_SHIFT})`,
);

// 5. And back: the sidebar returns and the near tap is the sidebar's again.
await page.keyboard.press("Control+b");
await page.waitForTimeout(500);
await page.mouse.click(CELL_X_WITHOUT_SIDEBAR, ROW_Y);
await page.waitForTimeout(400);
const restored = await position();
check("Ctrl+B puts the sidebar back", restored.column === visible.column, JSON.stringify(restored));

await page.screenshot({ path: out });
check("no console errors", errors.length === 0, errors.join(" | "));

console.log(
  JSON.stringify({ boot, visible, inSidebar, hidden, moved, restored, shot: out }, null, 2),
);
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
