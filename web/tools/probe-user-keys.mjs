// N10, the user's own files: a `keybindings.json` in the page's folder is read, and the OS the workbench follows is
// the browser's - so a page that says it is a Mac loads the Mac default table, draws Mac labels and answers a `Cmd`
// chord.
//
//   node web/tools/probe-user-keys.mjs [url] [outdir]
//   sh web/tools/build-app.sh && node web/tools/serve.mjs web/app/dist 8080 &
//   node web/tools/probe-user-keys.mjs http://127.0.0.1:8080/ /tmp/user-keys
//
// Everything is measured in the drawn frame, because a frame is what the page has: it owns a canvas, an `#error`
// overlay and the folder it walked, and no DOM mirror of the buffer (`web/tools/probe-page.mjs`).
//
//   1. the rebound chord is inert before `keybindings.json` exists, so what runs it afterwards is the file;
//   2. with the file, the same chord toggles the primary side bar - twice, so the frame came back;
//   3. on a page whose `navigator.platform` and `navigator.userAgentData.platform` say macOS, the Cmd form of the same
//      rebinding runs that command;
//   4. the OS the workbench acts on is proven without any user keybinding: `Cmd+B` toggles the side bar and `Ctrl+B`
//      does not, because `keybindings/default-macos.json` binds `cmd+b` where `keybindings/default-linux.json` binds
//      `ctrl+b` - which default table the build loaded is `keybindings::os()`;
//   5. the two pages' frames are compared with no key in play, and they differ exactly where the workbench decides per
//      platform - the title bar's left part and the watermark's shortcut caps - and nowhere else;
//   6. the page reports macOS back to the probe and its console stayed quiet.
//
// The two screenshots are `<outdir>/user-keys-linux.png` and `<outdir>/user-keys-mac.png`; every measurement also
// leaves the before/after pair it read under `<outdir>/`.
import fs from "node:fs";
import { launch, openPage, seedFolder, waitForWorkbench, readState, pixels, distance } from "./probe-page.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8080/";
const out = process.argv[3] ?? "/tmp/user-keys";
fs.mkdirSync(out, { recursive: true });

// The folder the page boots with: a project, and beside it the user's own file.
const PROJECT = { "main.rs": "fn main() {\n    println!(\"hi\");\n}\n", "README.md": "# notes\n" };

// One file, one rule per platform: `ctrl+alt+u` for a page that is not a Mac, `cmd+alt+u` for one that is. Neither
// chord is in any of the three default tables, so the same press without this file is the control.
const KEYBINDINGS = `${JSON.stringify(
  [
    { key: "ctrl+alt+u", command: "workbench.action.toggleSidebarVisibility" },
    { key: "cmd+alt+u", command: "workbench.action.toggleSidebarVisibility" },
  ],
  null,
  4,
)}\n`;

// The same page, told by the browser that its host is a Mac: both of the facts a platform layer reads. `userAgentData`
// is the modern one and `platform` the deprecated one every browser still answers; gpui_web reads user agent and
// platform, so both are set and both are read back.
const MAC = () => {
  Object.defineProperty(navigator, "platform", { get: () => "MacIntel", configurable: true });
  // `navigator.userAgentData` is a getter that answers a fresh object, so the override goes on the type.
  const data = navigator.userAgentData;
  if (data) {
    Object.defineProperty(Object.getPrototypeOf(data), "platform", { get: () => "macOS", configurable: true });
  }
};

// A sample of the frame, so a difference is a number rather than a picture: every grid step in both directions, a
// sample changed when its three channels moved at all. The page draws the same frame twice when nothing happened - the
// control below measures zero changed samples - so the tolerance only has to clear a PNG round trip. It is deliberately
// under 21, the distance between the side bar's background (`#191a1b`) and the editor's (`#121314`), because hiding the
// side bar is exactly that shift under the former side bar's area.
const GRID = 4;
const TOLERANCE = 10;

function difference(before, after, band) {
  const width = Math.min(before.width, after.width);
  const height = Math.min(before.height, after.height);
  const top = band?.top ?? 0;
  const bottom = band?.bottom ?? height;
  let sampled = 0;
  let changed = 0;
  let minX = width;
  let maxX = -1;
  let minY = height;
  let maxY = -1;
  for (let y = top; y < Math.min(bottom, height); y += GRID) {
    for (let x = 0; x < width; x += GRID) {
      sampled += 1;
      if (distance(before.at(x, y), after.at(x, y)) > TOLERANCE) {
        changed += 1;
        if (x < minX) minX = x;
        if (x > maxX) maxX = x;
        if (y < minY) minY = y;
        if (y > maxY) maxY = y;
      }
    }
  }
  const box = maxX < 0 ? null : { minX, minY, maxX, maxY };
  return { width, height, sampled, changed, ratio: sampled ? changed / sampled : 0, box };
}

// A press that does nothing moves no sample at all; a press that hides or shows the primary side bar repaints the
// column it occupied - measured at 14.1% of the frame's samples at 1200x800, so this is a third of what a toggle does
// and 70 times what a press that misses does.
const INERT = 0.002;
const TOGGLES = 0.04;

const checks = [];
function check(name, ok, detail) {
  checks.push({ name, ok, detail });
  console.log(JSON.stringify({ check: name, ok, ...detail }));
}

// Opens the page, remembers what it reported, and seeds the folder the page boots with (`seedFolder` reloads: the page
// walks the tree once and Rust keeps a cache of it, so a file is a boot and not an edit).
async function open(browser, url, initScript) {
  const { page, errors } = await openPage(browser, url, { initScript });
  const reported = await page.evaluate(() => ({
    userAgentData: globalThis.navigator.userAgentData?.platform ?? null,
    platform: globalThis.navigator.platform ?? null,
  }));
  return {
    page,
    errors,
    context: page.context(),
    reported,
    seed: async (files) => {
      await seedFolder(page, files);
      await waitForWorkbench(page);
      // The first frame after a boot is the workbench's layout, not an animation: give it one settle before the frame
      // is used as a baseline.
      await page.waitForTimeout(700);
    },
  };
}

// One key press and the frame it caused: the chord in, the share of the frame that moved out.
async function press(page, chord, name) {
  const before = await pixels(page, `${out}/${name}-before.png`);
  await page.keyboard.press(chord);
  await page.waitForTimeout(400);
  const after = await pixels(page, `${out}/${name}-after.png`);
  return { chord, ...difference(before, after) };
}

// The measurements a page gets, in an order where each starts from the frame the previous one left.
async function measure(held, { name, rebound, own, foreign }) {
  // 1. Before the file the chord belongs to the app, and to no default table: it does nothing.
  const absent = await press(held.page, rebound, `${name}-1-inert-without-file`);

  // 2. With the file in the folder, the same chord runs the command it names - and again, so the frame returns.
  await held.seed({ ...PROJECT, "keybindings.json": KEYBINDINGS });
  const reboundFirst = await press(held.page, rebound, `${name}-2-rebound`);
  const reboundBack = await press(held.page, rebound, `${name}-3-rebound-back`);

  // 3. The OS, with no user keybinding in play: the chord this platform's default table binds runs the command, and
  //    the other platform's does not.
  const others = await press(held.page, foreign, `${name}-4-other-platform`);
  const ownFirst = await press(held.page, own, `${name}-5-default-table`);
  const ownBack = await press(held.page, own, `${name}-6-default-table-back`);

  const state = await readState(held.page);
  check(`${name}: the page reports its platform`, true, held.reported);
  check(`${name}: the rebound chord is inert before the file`, absent.ratio <= INERT, { chord: rebound, moved: absent.ratio });
  check(`${name}: the rebinding in the folder runs the command`, reboundFirst.ratio >= TOGGLES, { chord: rebound, moved: reboundFirst.ratio, box: reboundFirst.box });
  check(`${name}: and the same chord undoes it`, reboundBack.ratio >= TOGGLES, { chord: rebound, moved: reboundBack.ratio, box: reboundBack.box });
  check(`${name}: the other platform's chord does nothing`, others.ratio <= INERT, { chord: foreign, moved: others.ratio });
  check(`${name}: the platform's own chord runs from the default table`, ownFirst.ratio >= TOGGLES, { chord: own, moved: ownFirst.ratio, box: ownFirst.box });
  check(`${name}: and undoes it`, ownBack.ratio >= TOGGLES, { chord: own, moved: ownBack.ratio, box: ownBack.box });
  check(`${name}: the console stayed quiet`, held.errors.length === 0, { errors: held.errors.slice(0, 4) });
  return {
    navigatorPlatform: held.reported.platform,
    navigatorUserAgentData: held.reported.userAgentData,
    readyMs: state.metrics?.readyMs ?? null,
    inert: absent.ratio,
    rebound: reboundFirst.ratio,
    reboundBack: reboundBack.ratio,
    otherPlatform: others.ratio,
    defaultTable: ownFirst.ratio,
    defaultTableBack: ownBack.ratio,
    consoleErrors: held.errors.length,
  };
}

const browser = await launch();
const result = { url, out, linux: null, mac: null };
let linuxFrame = null;
let macFrame = null;
try {
  // The page as the browser is: a Linux host, which is the answer a compile-time `OS` gave every page.
  const linux = await open(browser, url);
  await linux.seed(PROJECT);
  result.linux = await measure(linux, { name: "linux", rebound: "Control+Alt+u", own: "Control+B", foreign: "Meta+B" });
  linuxFrame = await pixels(linux.page, `${out}/user-keys-linux.png`);

  // The same page told it is a Mac, which is the half a compile-time `OS` could not answer. Both stay open until the
  // frames have been compared: the folders are the same and no key is pressed between the two screenshots.
  const mac = await open(browser, url, MAC);
  await mac.seed(PROJECT);
  result.mac = await measure(mac, { name: "mac", rebound: "Meta+Alt+u", own: "Meta+B", foreign: "Control+B" });
  macFrame = await pixels(mac.page, `${out}/user-keys-mac.png`);
} finally {
  await browser.close();
}

// The OS as pixels, with no key in play: the same folder, the same page, and the two frames differ where the workbench
// decides per platform and nowhere else - the title bar's left part, which `os() != Macintosh` decides to draw at all
// (the app icon and the custom menu bar, `workbench.rs` `render`), and the editor group's watermark, whose shortcut
// caps come from `Chord::key_caps()` (`workbench/editor_group_watermark.rs`), `Ctrl`/`Shift` on one page and the
// symbols on the other.
const titleBar = difference(linuxFrame, macFrame, { top: 0, bottom: 40 });
const pageFrames = difference(linuxFrame, macFrame);
check("the two pages draw different title bars", titleBar.changed > 20, { changed: titleBar.changed, box: titleBar.box });
check("and the rest of the frame is the same workbench", pageFrames.ratio < 0.02, { moved: pageFrames.ratio, box: pageFrames.box });

// The premise of the Mac half, said out loud: the page's own platform is macOS, so the OS the workbench acts on came
// from the browser rather than from the build.
check("mac page: the browser reports macOS", result.mac.navigatorPlatform === "MacIntel" && result.mac.navigatorUserAgentData === "macOS", {
  platform: result.mac.navigatorPlatform,
  userAgentData: result.mac.navigatorUserAgentData,
});
check("linux page: the browser is untouched", result.linux.navigatorPlatform !== "MacIntel", { platform: result.linux.navigatorPlatform });

const failed = checks.filter((one) => !one.ok);
console.log(JSON.stringify({ out, screenshots: [`${out}/user-keys-linux.png`, `${out}/user-keys-mac.png`], mac: result.mac, linux: result.linux, passed: checks.length - failed.length, failed: failed.map((one) => one.name) }, null, 2));
process.exit(failed.length ? 1 : 0);
