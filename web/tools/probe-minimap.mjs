// Checks the two surfaces a screenshot of vscode.dev is recognised by: the minimap and the
// breadcrumb band.
//
//   node web/tools/probe-minimap.mjs http://127.0.0.1:8083/
//
// A canvas has no DOM to read, so the spike mirrors both surfaces into the page - `__rscodeMinimap`
// (`web/feasibility/src/minimap.rs`) and `__rscodeBreadcrumbs` (`breadcrumbs.rs`) - with the boxes their
// pixels are drawn in. The pixels themselves are asserted on screenshots: a column at the right width
// that nothing was drawn in is not a minimap.
//
// What the tree says, so the numbers here are not guesses:
//
//   * `editor.minimap.size` "proportional", `scale` 1, `renderCharacters` true and `maxColumn` 120 are
//     the defaults (editor/common/config/editorOptions.ts). At `scale / pixelRatio` = 1 a column is
//     1px and a line is `baseCharHeight` 2px (minimap.ts `_computeMinimapLayout`,
//     minimapCharSheet.ts `Constants`).
//   * The width is `min(maxColumn * charWidth, floor((remainingWidth - scrollbar - 2) * charWidth /
//     (typicalHalfwidthCharacterWidth + charWidth)) + MINIMAP_GUTTER_WIDTH)` - `minimapWidth` in
//     `_computeMinimapLayout` - and `minimapLeft` puts its right edge against the scrollbar's left.
//   * The slider is `MinimapLayout.create`: its height is the viewport's line count at the minimap's
//     line height, its top the scroll position's share. `_renderSlider` shows it only when
//     `sliderNeeded`, and `showSlider`'s default "mouseover" leaves it transparent until the pointer
//     is over the minimap (`minimap.css` `slider-mouseover`).
//   * Its colours are `minimapSlider.background`, `.hoverBackground` and `.activeBackground`
//     (platform/theme/common/colors/minimapColors.ts): `scrollbarSlider.*` at half its alpha,
//     composited onto `editor.background` here because the spike paints opaque colours.
//   * A press on the minimap body is `_pointerDown` -> `revealLineNumber`, which is
//     `revealRange(..., VerticalRevealType.Center)` (minimap.ts).
//   * The breadcrumb band is `BreadcrumbsControl.HEIGHT` 22 (workbench/browser/parts/editor/
//     breadcrumbsControl.ts), its background `breadcrumb.background` = `editor.background`, its ink
//     `breadcrumb.foreground` = `foreground` at 0.8 and the current item's
//     `breadcrumb.focusForeground` = `foreground` lightened 0.1 (editorColors.ts). The separator is a
//     16px box with the `chevronRight` codicon in it (editortitlecontrol.css, breadcrumbsControl.ts).
import fs from "node:fs";
import { chromium } from "playwright";
import { readPng } from "./png.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8083/";
const WIDTH = 1000;
const HEIGHT = 760;
/// `editor.scrollbar.verticalScrollbarSize`, and the last column the minimap may occupy.
const SCROLLBAR = 14;
const SCROLLBAR_LEFT = WIDTH - SCROLLBAR;
/// `editor.minimap.maxColumn` at `scale` 1, and `MINIMAP_GUTTER_WIDTH` (editorOptions.ts).
const MAX_COLUMN = 120;
const MINIMAP_GUTTER_WIDTH = 8;
/// `BreadcrumbsControl.HEIGHT`.
const BREADCRUMBS_HEIGHT = 22;
/// The theme's colours, composited where upstream is translucent: `editor.background`, the editor's
/// own foreground, and the four token colours `syntax.rs` draws with.
const BG = [0x1e, 0x1e, 0x1e];
const FG = [0xd4, 0xd4, 0xd4];
const KEYWORD = [0x56, 0x9c, 0xd6];
const STRING = [0xce, 0x91, 0x78];
/// `minimapSlider.*`: `scrollbarSlider.*` at half its alpha over `BG` - 0.2*#79 + 0.8*#1e,
/// 0.35*#64 + 0.65*#1e and 0.2*#bf + 0.8*#1e.
const MINIMAP_SLIDER = [0x30, 0x30, 0x30];
const MINIMAP_SLIDER_HOVER = [0x37, 0x37, 0x37];
const MINIMAP_SLIDER_ACTIVE = [0x3e, 0x3e, 0x3e];
/// `scrollbarSlider.background` over `BG`, from probe-scroll: the thumb beside the minimap.
const THUMB = [0x42, 0x42, 0x42];
/// `breadcrumb.foreground` (0.8*#d4 + 0.2*#1e), `breadcrumb.focusForeground` (lighten(#d4, 0.1) in
/// HSL) and `list.hoverBackground`.
const BREADCRUMB_FG = [0xb0, 0xb0, 0xb0];
const BREADCRUMB_FG_CURRENT = [0xe9, 0xe9, 0xe9];
const BREADCRUMB_HOVER = [0x2a, 0x2d, 0x2e];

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
const bright = (pixel) => Math.max(pixel[0], pixel[1], pixel[2]);

/// Two lines: the second indented by four, both starting with a keyword so the run that moves is the
/// same colour and only its x can explain the difference. `alpha` is plain text and `"gamma"` a string.
const INDENTED = ['fn alpha() {', '    let beta = "gamma";', "}", ""].join("\n");
/// 401 lines: more than the minimap's canvas holds, so the minimap has to scroll its drawn window
/// with the viewport. Every line but the first is indented four columns, which is what tells the two
/// apart in a pixel: the file's first line has ink at the gutter and the rest do not.
const DEEP = ["fn first() {"].concat(Array.from({ length: 400 }, (_, line) => `    let deep_${line} = 1;`)).join("\n") + "\n";
/// A 200-line buffer: long enough that the viewport is a small share of the minimap.
const TALL = Array.from({ length: 200 }, (_, line) => `line ${String(line + 1).padStart(3, "0")} of the tall buffer`).join("\n") + "\n";

const browser = await chromium.launch({ args: ["--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: WIDTH, height: HEIGHT }, deviceScaleFactor: 1 });
await context.grantPermissions(["clipboard-read", "clipboard-write"], { origin: new URL(url).origin });
const page = await context.newPage();
const errors = [];
page.on("console", (message) => {
  if (message.type() === "error") errors.push(message.text().slice(0, 300));
});
page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));
await page.addInitScript(() => {
  globalThis.__rscodeMinimapSink = (state) => {
    globalThis.__rscodeMinimap = state;
  };
  globalThis.__rscodeBreadcrumbsSink = (state) => {
    globalThis.__rscodeBreadcrumbs = state;
  };
  globalThis.__rscodeScrollSink = (state) => {
    globalThis.__rscodeScroll = state;
  };
  globalThis.__rscodeSearchSink = (state) => {
    globalThis.__rscodeSearch = state;
  };
});

await page.goto(url, { waitUntil: "load", timeout: 120000 });
await Promise.race([
  page
    .waitForSelector("#store", { state: "visible", timeout: 8000 })
    .then(() => page.click("#store"))
    .catch(() => {}),
  page.waitForSelector("canvas", { timeout: 8000 }).catch(() => {}),
]);
await page.waitForSelector("canvas", { timeout: 120000 });
await page.waitForTimeout(1200);

const minimap = () => page.evaluate(() => globalThis.__rscodeMinimap ?? null);
const breadcrumbs = () => page.evaluate(() => globalThis.__rscodeBreadcrumbs ?? null);
const scroll = () => page.evaluate(() => globalThis.__rscodeScroll ?? null);
const search = () => page.evaluate(() => globalThis.__rscodeSearch ?? null);

/** A screenshot, read once. */
async function shot() {
  const file = `/tmp/probe-minimap-${Math.random().toString(36).slice(2)}.png`;
  await page.screenshot({ path: file });
  return { file, image: readPng(fs.readFileSync(file)) };
}

/** The brightest pixel in a box, which is what a glyph of a given ink reaches. */
function brightest(image, box) {
  let best = [0, 0, 0];
  for (let y = box.y; y < box.y + box.height; y += 1) {
    for (let x = box.x; x < box.x + box.width; x += 1) {
      const pixel = image.at(x, y);
      if (bright(pixel) > bright(best)) best = pixel;
    }
  }
  return best;
}

/** The rows of a box that hold a given colour at all, which is where a band starts and stops. */
function rowsOf(image, box, colour, tolerance) {
  const rows = [];
  for (let y = box.y; y < box.y + box.height; y += 1) {
    for (let x = box.x; x < box.x + box.width; x += 1) {
      if (near(image.at(x, y), colour, tolerance)) {
        rows.push(y);
        break;
      }
    }
  }
  return rows;
}

// 1. The minimap's column: upstream's width, its right edge against the scrollbar's left edge.
const initial = await minimap();
const band = await breadcrumbs();
check("the page publishes the minimap's layout", initial !== null, "globalThis.__rscodeMinimap is unset");
check("the page publishes the breadcrumb band", band !== null, "globalThis.__rscodeBreadcrumbs is unset");
if (initial === null || band === null) {
  console.log(JSON.stringify({ failures, errors }, null, 2));
  await browser.close();
  process.exit(1);
}
const expectedWidth = Math.min(
  MAX_COLUMN * initial.charWidth,
  Math.floor(((initial.remaining - SCROLLBAR - 2) * initial.charWidth) / (initial.advance + initial.charWidth)) + MINIMAP_GUTTER_WIDTH,
);
check(
  "the minimap is `_computeMinimapLayout`'s width",
  initial.width === expectedWidth && initial.lineHeight === 2 && initial.charWidth === 1,
  `width ${initial.width}, expected ${expectedWidth} (remaining ${initial.remaining}, advance ${initial.advance}), line ${initial.lineHeight}, column ${initial.charWidth}`,
);
check(
  "the minimap's right edge is the scrollbar's left edge, and it is left of the text it sits over",
  Math.round(initial.x + initial.width) === SCROLLBAR_LEFT && initial.x + initial.gutter < SCROLLBAR_LEFT,
  `x ${initial.x} + ${initial.width} against ${SCROLLBAR_LEFT}`,
);
check(
  "the minimap starts on the editor's first row and runs to the status bar",
  initial.y === band.y + band.height && initial.height === HEIGHT - initial.y - 22,
  `${initial.y}..${initial.y + initial.height} against the band's ${band.y}..${band.y + band.height}`,
);

// 2. A known buffer: the same keyword run at two x positions, an indented line and an unindented one,
// and each line two pixels tall.
await page.evaluate((pasted) => navigator.clipboard.writeText(pasted), INDENTED);
await page.mouse.click(500, 300);
await page.waitForTimeout(200);
await page.keyboard.press("Control+a");
await page.waitForTimeout(150);
await page.keyboard.press("Control+v");
await page.waitForTimeout(700);
await page.mouse.move(600, 400);
await page.waitForTimeout(300);
const known = await minimap();
const knownShot = await shot();
const left = Math.round(known.x);
const gutterX = left + MINIMAP_GUTTER_WIDTH;
const rowY = (line) => known.y + (line - 1) * known.lineHeight;
check(
  "the paste is the minimap's four lines and the caret did not scroll them away",
  known.firstLine === 1 && known.lastLine === 4 && known.slider.needed === false,
  `lines ${known.firstLine}..${known.lastLine}, slider needed ${known.slider.needed}`,
);
check(
  "the unindented line's first run starts at MINIMAP_GUTTER_WIDTH and is the keyword's colour",
  near(knownShot.image.at(gutterX, rowY(1)), KEYWORD, 12) && near(knownShot.image.at(gutterX, rowY(1) + 1), KEYWORD, 12),
  JSON.stringify(knownShot.image.at(gutterX, rowY(1))),
);
check(
  "the line is two pixels tall: the third pixel of its row is the next line's, not its own",
  near(knownShot.image.at(gutterX + 3, rowY(1) + 2), BG, 8),
  JSON.stringify(knownShot.image.at(gutterX + 3, rowY(1) + 2)),
);
check(
  "plain text is the editor's foreground, not a colour of the minimap's own",
  near(knownShot.image.at(gutterX + 3, rowY(1)), FG, 12),
  JSON.stringify(knownShot.image.at(gutterX + 3, rowY(1))),
);
check(
  "a string is the string's colour, from the same tokenizer the editor draws with",
  near(knownShot.image.at(gutterX + 15, rowY(2)), STRING, 12),
  JSON.stringify(knownShot.image.at(gutterX + 15, rowY(2))),
);
// The indented line's `let` starts four columns right, so the gutter's own column is empty there and
// the run starts at the same x as `fn` on the line above plus four.
check(
  "the indented line's run starts four columns right of the unindented line's",
  near(knownShot.image.at(gutterX + 4, rowY(2)), KEYWORD, 12) &&
    near(knownShot.image.at(gutterX, rowY(2)), BG, 8) &&
    near(knownShot.image.at(gutterX + 3, rowY(2)), BG, 8),
  `${JSON.stringify(knownShot.image.at(gutterX, rowY(2)))} at the gutter, ${JSON.stringify(knownShot.image.at(gutterX + 4, rowY(2)))} four columns in`,
);

// 3. The slider: the viewport's share of the minimap, at the scroll position's share, shown while the
// pointer is over the minimap and in none of its three colours while the pointer is elsewhere.
await page.evaluate((pasted) => navigator.clipboard.writeText(pasted), TALL);
await page.mouse.click(500, 300);
await page.waitForTimeout(200);
await page.keyboard.press("Control+a");
await page.waitForTimeout(150);
await page.keyboard.press("Control+v");
await page.waitForTimeout(700);
await page.keyboard.press("Control+Home");
await page.waitForTimeout(300);
await page.mouse.move(600, 400);
await page.waitForTimeout(300);
const tall = await minimap();
const hidden = await shot();
check(
  "a tall buffer needs the slider and the pointer away from the minimap hides it",
  tall.slider.needed === true && tall.slider.shown === false,
  JSON.stringify(tall.slider),
);
check(
  "no slider is drawn while the pointer is elsewhere",
  !near(hidden.image.at(left + tall.width - 2, tall.y + 2), MINIMAP_SLIDER, 6),
  JSON.stringify(hidden.image.at(left + tall.width - 2, tall.y + 2)),
);
await page.mouse.move(left + Math.round(tall.width / 2), tall.y + 200);
await page.waitForTimeout(400);
const hovered = await minimap();
check("hovering the minimap shows the slider", hovered.slider.shown === true, JSON.stringify(hovered.slider));
check(
  "the slider's height is the visible rows' share of the minimap",
  hovered.slider.height === hovered.visibleLines * hovered.lineHeight,
  `${hovered.slider.height} for ${hovered.visibleLines} rows at ${hovered.lineHeight}px`,
);
const atTop = await scroll();
check(
  "the slider's top is the scroll position's share of the minimap",
  hovered.slider.top === atTop.scrollTop * hovered.lineHeight && atTop.scrollTop === 0,
  `${hovered.slider.top} for scrollTop ${atTop.scrollTop}`,
);
const hoverShot = await shot();
const bandColumn = left + tall.width - 2;
check(
  "the slider paints `minimapSlider.background` over the minimap's width",
  near(hoverShot.image.at(bandColumn, tall.y + Math.round(hovered.slider.top) + 4), MINIMAP_SLIDER, 6) &&
    near(hoverShot.image.at(left + 2, tall.y + Math.round(hovered.slider.top) + 4), MINIMAP_SLIDER, 6),
  JSON.stringify(hoverShot.image.at(bandColumn, tall.y + 4)),
);
check(
  "the slider is `slider.height` tall: the row under it is the minimap's own background",
  near(hoverShot.image.at(bandColumn, tall.y + Math.round(hovered.slider.height)), BG, 6) &&
    near(hoverShot.image.at(bandColumn, tall.y + Math.round(hovered.slider.height) - 2), MINIMAP_SLIDER, 6),
  `${JSON.stringify(hoverShot.image.at(bandColumn, tall.y + Math.round(hovered.slider.height) - 2))} inside, ${JSON.stringify(hoverShot.image.at(bandColumn, tall.y + Math.round(hovered.slider.height)))} under it`,
);
// Over the slider itself the band takes `.hoverBackground`.
const sliderMid = tall.y + Math.round(hovered.slider.top) + Math.round(hovered.slider.height / 2);
await page.mouse.move(left + Math.round(tall.width / 2), sliderMid);
await page.waitForTimeout(300);
const sliderHoverShot = await shot();
check(
  "the slider takes `minimapSlider.hoverBackground` under the pointer",
  near(sliderHoverShot.image.at(bandColumn, tall.y + 2), MINIMAP_SLIDER_HOVER, 6),
  JSON.stringify(sliderHoverShot.image.at(bandColumn, tall.y + 2)),
);

// 4. A press on the minimap's body reveals the line under the pointer in the middle of the viewport,
// which is `revealLineNumber`'s `VerticalRevealType.Center`.
const before = await scroll();
const pressLine = 121;
const pressY = tall.y + (pressLine - tall.firstLine) * tall.lineHeight + 1;
await page.mouse.click(left + Math.round(tall.width / 2), pressY);
await page.waitForTimeout(500);
const pressed = await scroll();
const centred = pressLine - 1 - Math.floor(pressed.visibleLines / 2);
check(
  `a press on the minimap at line ${pressLine} centres that line in the viewport`,
  pressed.scrollTop === centred,
  `scrollTop ${before.scrollTop} -> ${pressed.scrollTop}, expected ${centred}`,
);
check(
  "the press moved the view and the slider followed it",
  pressed.scrollTop !== before.scrollTop && near((await shot()).image.at(bandColumn, tall.y + Math.round(pressed.scrollTop * tall.lineHeight) + 2), MINIMAP_SLIDER, 6),
  `scrollTop ${pressed.scrollTop}`,
);
check(
  "the press left the caret alone: it is a scroll, not a click into the text",
  pressed.caretLine === before.caretLine,
  `${before.caretLine} -> ${pressed.caretLine}`,
);

// 5. The wheel scrolls the editor and the slider follows it with no click: a drag of the thumb is the
// active colour and moves the view by the distance over the slider's ratio.
const wheelBefore = await scroll();
await page.mouse.move(600, 400);
await page.mouse.wheel(0, -240);
await page.waitForTimeout(400);
const wheelAfter = await scroll();
const wheelSlid = await minimap();
check(
  "the wheel moves the view and the slider with no click",
  wheelAfter.scrollTop !== wheelBefore.scrollTop &&
    wheelSlid.slider.top === wheelAfter.scrollTop * wheelSlid.lineHeight,
  `scrollTop ${wheelBefore.scrollTop} -> ${wheelAfter.scrollTop}, slider top ${wheelSlid.slider.top}`,
);
await page.mouse.move(left + Math.round(tall.width / 2), tall.y + Math.round(wheelSlid.slider.top) + 4);
await page.waitForTimeout(250);
await page.mouse.down();
await page.waitForTimeout(250);
const dragging = await shot();
check(
  "holding the slider paints it in `minimapSlider.activeBackground`",
  near(dragging.image.at(bandColumn, tall.y + Math.round(wheelSlid.slider.top) + 6), MINIMAP_SLIDER_ACTIVE, 6),
  JSON.stringify(dragging.image.at(bandColumn, tall.y + Math.round(wheelSlid.slider.top) + 6)),
);
await page.mouse.move(left + Math.round(tall.width / 2), tall.y + Math.round(wheelSlid.slider.top) + 44, { steps: 8 });
await page.waitForTimeout(300);
await page.mouse.up();
await page.waitForTimeout(300);
const dragged = await scroll();
const expectedDrag = wheelAfter.scrollTop + Math.round(40 / (wheelSlid.slider.ratio * 20));
check(
  "dragging the slider 40px scrolls the lines that distance is worth",
  Math.abs(dragged.scrollTop - expectedDrag) <= 1,
  `${wheelAfter.scrollTop} -> ${dragged.scrollTop}, ratio ${wheelSlid.slider.ratio}, expected ${expectedDrag}`,
);

// 6. The breadcrumb band: 22px above the editor's first row, one label per path segment, a dim
// separator between them, and the segment under the pointer on `list.hoverBackground`.
const crumbs = band;
const segments = crumbs.segments ?? [];
check(
  "the band is 22px tall and its last row is the row above the editor's first",
  crumbs.height === BREADCRUMBS_HEIGHT && crumbs.y + crumbs.height === (await minimap()).y,
  `band ${crumbs.y}..${crumbs.y + crumbs.height}, editor at ${(await minimap()).y}`,
);
check(
  "it lists one segment per part of the path, the file last and current",
  segments.length >= 2 &&
    segments[segments.length - 1].current === true &&
    segments.every((segment) => segment.label.length > 0 && segment.width > 0) &&
    segments[0].label.length > 0,
  JSON.stringify(segments.map((segment) => segment.label)),
);
check(
  "each segment's box is inside the band and they do not overlap",
  segments.every((segment) => segment.x >= crumbs.x) &&
    segments.every((segment, index) => index === 0 || segment.x >= segments[index - 1].x + segments[index - 1].width),
  JSON.stringify(segments.map((segment) => [segment.x, segment.width])),
);
await page.mouse.move(600, 400);
await page.waitForTimeout(300);
const restShot = await shot();
for (const [index, segment] of segments.entries()) {
  const ink = brightest(restShot.image, {
    x: Math.round(segment.x),
    y: crumbs.y,
    width: Math.max(1, Math.round(segment.width)),
    height: crumbs.height,
  });
  check(
    `segment ${index} "${segment.label}" is drawn in the theme's breadcrumb ink`,
    bright(ink) > bright(BG) + 40,
    JSON.stringify(ink),
  );
}
check(
  "the current segment is brighter than the folder's own",
  bright(brightest(restShot.image, {
    x: Math.round(segments[segments.length - 1].x),
    y: crumbs.y,
    width: Math.round(segments[segments.length - 1].width),
    height: crumbs.height,
  })) > bright(brightest(restShot.image, {
    x: Math.round(segments[0].x),
    y: crumbs.y,
    width: Math.round(segments[0].width),
    height: crumbs.height,
  })),
  `current ${JSON.stringify(brightest(restShot.image, { x: Math.round(segments[segments.length - 1].x), y: crumbs.y, width: Math.round(segments[segments.length - 1].width), height: crumbs.height }))} against ${JSON.stringify(brightest(restShot.image, { x: Math.round(segments[0].x), y: crumbs.y, width: Math.round(segments[0].width), height: crumbs.height }))}`,
);
// The separator between the two: `editortitlecontrol.css`'s 16px box, and the ink dimmer than either
// label's - which is what `BREADCRUMB_SEPARATOR`'s 0.7 alpha over `BG` buys.
const separatorBox = {
  x: Math.round(segments[0].x + segments[0].width),
  y: crumbs.y,
  width: Math.round(crumbs.separatorWidth),
  height: crumbs.height,
};
const separatorInk = brightest(restShot.image, separatorBox);
check(
  "the separator is drawn, and dimmer than the labels either side of it",
  bright(separatorInk) > bright(BG) + 40 &&
    bright(separatorInk) < bright(brightest(restShot.image, { x: Math.round(segments[0].x), y: crumbs.y, width: Math.round(segments[0].width), height: crumbs.height })),
  `${JSON.stringify(separatorInk)} at x ${separatorBox.x}`,
);

// The hover background: `list.hoverBackground` over exactly the band's 22 rows, and not one row more.
const last = segments[segments.length - 1];
await page.mouse.move(Math.round(last.x + last.width / 2), crumbs.y + Math.round(crumbs.height / 2));
await page.waitForTimeout(400);
const crumbHoverShot = await shot();
const hoverBox = { x: Math.round(last.x) + 2, y: crumbs.y - 2, width: Math.max(1, Math.round(last.width) - 3), height: crumbs.height + 6 };
const hoverRows = rowsOf(crumbHoverShot.image, hoverBox, BREADCRUMB_HOVER, 2);
check(
  "hovering a segment paints `list.hoverBackground` over the band and no further",
  hoverRows.length > 0 && hoverRows[0] === crumbs.y && hoverRows[hoverRows.length - 1] === crumbs.y + crumbs.height - 1,
  `rows ${hoverRows[0]}..${hoverRows[hoverRows.length - 1]} of ${crumbs.y}..${crumbs.y + crumbs.height - 1}`,
);
check(
  "the hover background is the segment's own box, not the whole band",
  !near(crumbHoverShot.image.at(Math.round(segments[0].x) + 2, crumbs.y + 1), BREADCRUMB_HOVER, 2),
  JSON.stringify(crumbHoverShot.image.at(Math.round(segments[0].x) + 2, crumbs.y + 1)),
);

// 7. A file taller than the minimap's canvas: `MinimapLayout.create` scrolls the drawn window with the
// viewport, so the row at the minimap's top is the line the viewport starts on, not the first line.
await page.evaluate((pasted) => navigator.clipboard.writeText(pasted), DEEP);
await page.mouse.click(500, 300);
await page.waitForTimeout(200);
await page.keyboard.press("Control+a");
await page.waitForTimeout(150);
await page.keyboard.press("Control+v");
await page.waitForTimeout(800);
await page.keyboard.press("Control+End");
await page.waitForTimeout(400);
await page.mouse.move(600, 400);
await page.waitForTimeout(300);
const deep = await minimap();
const deepShot = await shot();
const rows = Math.floor(deep.height / deep.lineHeight);
check(
  "a file taller than the minimap scrolls the drawn lines with the viewport",
  deep.firstLine > 1 && deep.lastLine - deep.firstLine + 1 === rows,
  `lines ${deep.firstLine}..${deep.lastLine} in ${rows} rows`,
);
check(
  "the minimap's top row is the line the viewport starts on, not the file's first line",
  near(deepShot.image.at(left + MINIMAP_GUTTER_WIDTH, deep.y), BG, 8) &&
    near(deepShot.image.at(left + MINIMAP_GUTTER_WIDTH + 4, deep.y), KEYWORD, 12),
  `${JSON.stringify(deepShot.image.at(left + MINIMAP_GUTTER_WIDTH, deep.y))} at the gutter, ${JSON.stringify(deepShot.image.at(left + MINIMAP_GUTTER_WIDTH + 4, deep.y))} four columns in`,
);

// 8. The folder segment's click is the one thing a click on this band can honestly do: the explorer's
// drawer comes back, which is where that folder's row is.
await page.mouse.move(600, 400);
await page.waitForTimeout(200);
await page.mouse.click(24, 100);
await page.waitForTimeout(400);
const searching = await search();
check("the search icon opens the Search view", searching?.sidebar === "search", JSON.stringify(searching?.sidebar));
await page.mouse.click(Math.round(segments[0].x + segments[0].width / 2), crumbs.y + Math.round(crumbs.height / 2));
await page.waitForTimeout(500);
const revealed = await search();
check(
  "clicking the folder segment reveals the folder in the explorer",
  revealed?.sidebar === "explorer",
  JSON.stringify(revealed?.sidebar),
);

check("the page logged no errors", errors.length === 0, JSON.stringify(errors));
console.log(
  JSON.stringify(
    {
      minimap: { x: tall.x, width: tall.width, height: tall.height, lineHeight: tall.lineHeight },
      slider: hovered.slider,
      breadcrumbs: { y: crumbs.y, height: crumbs.height, labels: segments.map((segment) => segment.label) },
      failures,
      errors,
    },
    null,
    2,
  ),
);
await browser.close();
process.exit(failures.length === 0 && errors.length === 0 ? 0 : 1);
