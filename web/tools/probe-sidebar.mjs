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
// whose `aria-describedby` node holds the "Line L, Column C" label - the same seam `probe-a11y.mjs` uses.
// Its left edge is the editor's column, because `a11y.rs` places the mirror from the same insets the
// canvas draws with, so it is also the geometry check: 238 wide open, 48 with the sidebar hidden.
//
// Nothing here taps the sidebar while it is drawn. That lands on an explorer row, which opens a file
// and resets the caret - correct behaviour, and a different test.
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

/// The "Line L, Column C" the accessible mirror describes, and the x its left edge sits at.
async function position() {
  return page.evaluate(() => {
    const text = document.querySelector('[role="textbox"]');
    const described = text?.getAttribute("aria-describedby");
    const node = described ? document.getElementById(described) : null;
    const label = node?.textContent ?? "";
    const match = /Line (\d+), Column (\d+)/.exec(label);
    const left = text ? Math.round(text.getBoundingClientRect().left) : null;
    return match
      ? { line: Number(match[1]), column: Number(match[2]), left, label }
      : { left, label };
  });
}

const ROW_Y = 120;
const CELL_X_WITH_SIDEBAR = 340;
const CELL_X_WITHOUT_SIDEBAR = 150;
const SIDEBAR_SHIFT = CELL_X_WITH_SIDEBAR - CELL_X_WITHOUT_SIDEBAR;
// `metrics.rs`: `activity_bar_width` 48, plus `sidebar_width` 190 while the sidebar is drawn.
const MIRROR_LEFT_WITH_SIDEBAR = 238;
const MIRROR_LEFT_WITHOUT_SIDEBAR = 48;

const boot = await position();
check("the mirror describes a position", Number.isInteger(boot.column), JSON.stringify(boot));
check(
  "the mirror starts after the sidebar",
  boot.left === MIRROR_LEFT_WITH_SIDEBAR,
  `the mirror starts at ${boot.left}, expected ${MIRROR_LEFT_WITH_SIDEBAR}`,
);

// 1. With the sidebar drawn, the far x names a column well past the first one.
await page.mouse.click(CELL_X_WITH_SIDEBAR, ROW_Y);
await page.waitForTimeout(400);
const visible = await position();
check(
  "a tap in the text names its column",
  Number.isInteger(visible.column) && visible.column > 3,
  JSON.stringify(visible),
);

// 2. Hide the sidebar. The editor column takes its width, so the text moves left by exactly that,
// and the caret does not move with it.
await page.keyboard.press("Control+b");
await page.waitForTimeout(500);
const hidden = await position();
check(
  "Ctrl+B keeps the caret where it was",
  hidden.column === visible.column && hidden.line === visible.line,
  `${JSON.stringify(visible)} -> ${JSON.stringify(hidden)}`,
);
check(
  "Ctrl+B moves the editor under the activity bar",
  hidden.left === MIRROR_LEFT_WITHOUT_SIDEBAR,
  `the mirror starts at ${hidden.left}, expected ${MIRROR_LEFT_WITHOUT_SIDEBAR}`,
);

// 3. The same character cell is now 190px to the left: the two taps must name the same column.
await page.mouse.click(CELL_X_WITHOUT_SIDEBAR, ROW_Y);
await page.waitForTimeout(400);
const moved = await position();
check(
  "a tap at the moved cell names the same column",
  moved.column === visible.column && moved.line === visible.line,
  `${CELL_X_WITH_SIDEBAR} names ${visible.line}:${visible.column}, ${CELL_X_WITHOUT_SIDEBAR} names ${moved.line}:${moved.column} (shift ${SIDEBAR_SHIFT})`,
);

// 4. And back: the sidebar returns, the editor returns, and the caret is untouched by all of it.
await page.keyboard.press("Control+b");
await page.waitForTimeout(500);
const restored = await position();
check(
  "Ctrl+B puts the sidebar back",
  restored.left === MIRROR_LEFT_WITH_SIDEBAR && restored.column === visible.column,
  `the mirror starts at ${restored.left}, the caret is at ${JSON.stringify(restored)}`,
);

await page.screenshot({ path: out });
check("no console errors", errors.length === 0, errors.join(" | "));

console.log(JSON.stringify({ boot, visible, hidden, moved, restored, shot: out }, null, 2));
await browser.close();
process.exit(failures.length === 0 ? 0 : 1);
