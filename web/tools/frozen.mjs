// Keeps the two proof crates under `web/` from becoming a product again.
//
//   node web/tools/frozen.mjs            prints the table
//   node web/tools/frozen.mjs --check     exits 1 if a crate grew
//   node web/tools/frozen.mjs --bless     rewrites the baseline (after a shrink)
//
// `web/feasibility` is the page that proved the UI stack runs on `wasm32-unknown-unknown`, and
// `web/visual` is the pixel probe behind the `box-shadow` finding. Both answered their question.
// The port happens in `native/crates/app` (README-web.md "The goal"; the first entry of
// decisions.md), so work that lands here is work that lands nowhere: it is not in the wasm build,
// it does not reach the port's tests, and it competes with a module that already exists.
//
// A frozen crate may shrink - pulling one of its modules into `native/crates/app` is the intended
// direction of travel - and may not grow. Prose cannot enforce that; this exits 1 in CI instead.
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "..", "..");
const baselinePath = path.join(here, "frozen.tsv");
const crates = ["web/feasibility", "web/visual"];

function rustFiles(dir) {
  const found = [];
  const walk = (at) => {
    let entries;
    try {
      entries = readdirSync(at, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      const full = path.join(at, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith(".rs")) found.push(full);
    }
  };
  walk(path.join(root, dir, "src"));
  return found;
}

function lines(dir) {
  return rustFiles(dir).reduce(
    (total, file) => total + readFileSync(file, "utf8").split("\n").length - 1,
    0,
  );
}

const baseline = new Map(
  readFileSync(baselinePath, "utf8")
    .split("\n")
    .filter((line) => line.trim() && !line.startsWith("#"))
    .map((line) => {
      const [dir, count] = line.split(/\s+/);
      return [dir, Number(count)];
    }),
);

const current = crates.map((dir) => [dir, lines(dir)]);

if (process.argv.includes("--bless")) {
  writeFileSync(
    baselinePath,
    "# Lines per frozen proof crate, written by `node web/tools/frozen.mjs --bless`. A crate may\n" +
      "# shrink and may not grow; see web/tools/frozen.mjs for why.\n" +
      current.map(([dir, count]) => `${dir}\t${count}`).join("\n") +
      "\n",
  );
  console.log(`blessed ${path.relative(root, baselinePath)}`);
} else if (process.argv.includes("--check")) {
  let grew = 0;
  for (const [dir, count] of current) {
    const was = baseline.get(dir);
    const ok = was !== undefined && count <= was;
    if (!ok) grew += 1;
    const delta = was === undefined ? "no baseline" : `${count - was >= 0 ? "+" : ""}${count - was}`;
    console.log(`${ok ? "ok  " : "FAIL"} ${dir}: ${count} lines (${delta})`);
  }
  if (grew > 0) {
    console.error(
      "::error::a frozen proof crate grew. These crates answered their question and stay frozen: " +
        "land the change in native/crates/app and shrink this one, or re-baseline with --bless " +
        "if the owner approved growing it (web/feasibility/README.md).",
    );
  }
  process.exit(grew === 0 ? 0 : 1);
} else {
  for (const [dir, count] of current) console.log(`${dir}\t${count}`);
}