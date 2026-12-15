#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";

const web = path.resolve(new URL(".", import.meta.url).pathname, "..");
const root = path.resolve(web, "..");
const native = path.join(root, "native");
const statusPath = path.join(web, "status.md");
const distWasm = path.join(web, "app/dist/rscode_bg.wasm");
const target = "wasm32-unknown-unknown";

const args = process.argv.slice(2);
const checkOnly = args.includes("--check");

if (!fs.existsSync(statusPath)) {
  console.error(`missing ${path.relative(root, statusPath)}`);
  process.exit(2);
}

const crates = fs
  .readdirSync(path.join(native, "crates"), { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .filter((name) => fs.existsSync(path.join(native, "crates", name, "Cargo.toml")))
  .sort();

function blocker(output) {
  const builds = [...output.matchAll(/failed to run custom build command for `([^`]+)`/g)]
    .map((match) => match[1])
    .map((name) => name.split(" ")[0]);
  if (builds.length > 0) return `build script: ${[...new Set(builds)].sort().join(", ")}`;
  if (output.includes("targets are not supported by default")) return "target unsupported by a C dependency";
  if (output.includes("can't find crate for `core`")) return "wasm32 target not installed for the pinned toolchain";
  if (output.includes("errno crate")) return "a dependency refuses the wasm target";
  const code = output.match(/^error(?:\[[^\]]+\])?: (.+)$/m);
  return code ? code[1].replace(/\s+/g, " ").trim().slice(0, 70) : "error";
}

function checkCrate(crate) {
  try {
    execFileSync("cargo", ["check", "-p", crate, "--target", target], {
      cwd: native,
      stdio: "pipe",
      env: process.env,
    });
    return { ok: true };
  } catch (error) {
    const output = `${error.stdout ?? ""}${error.stderr ?? ""}`;
    return { ok: false, detail: blocker(output) };
  }
}

console.log(`checking ${crates.length} crates for ${target}`);
const results = crates.map((crate) => {
  const result = checkCrate(crate);
  console.log(`  ${crate.padEnd(12)} ${result.ok ? "pass" : "fail"}`);
  return { crate, ...result };
});

const passing = results.filter((result) => result.ok).length;
const crateTable = [
  `| crate | ${target} | blocker |`,
  "|---|---|---|",
  ...results.map(({ crate, ok, detail }) =>
    ok ? `| \`${crate}\` | **pass** | — |` : `| \`${crate}\` | fail | ${detail.replace(/\|/g, "\\|")} |`,
  ),
].join("\n");

let doc = fs.readFileSync(statusPath, "utf8");

function replaceBlock(document, name, body) {
  const pattern = new RegExp(`(<!-- ${name}:begin -->)([\\s\\S]*?)(<!-- ${name}:end -->)`);
  if (!pattern.test(document)) throw new Error(`no ${name} block in web/status.md`);
  return document.replace(pattern, `$1\n${body}\n$3`);
}

doc = replaceBlock(doc, "crates", crateTable);

const capabilities = doc
  .split("\n")
  .filter((line) => line.startsWith("| ") && !line.startsWith("| capability") && !line.startsWith("|---") && !line.startsWith("| **total**"))
  .map((line) => line.split("|").map((cell) => cell.trim()))
  .filter((cells) => cells.length >= 5 && /^\d+$/.test(cells[2]) && /^\d+$/.test(cells[4]))
  .map((cells) => ({ points: Number(cells[2]), earned: Number(cells[4]) }));

const points = capabilities.reduce((sum, entry) => sum + entry.points, 0);
const earned = capabilities.reduce((sum, entry) => sum + entry.earned, 0);
const percent = points === 0 ? 0 : Math.round((earned / points) * 100);

doc = doc
  .split("\n")
  .map((line) => (line.startsWith("| **total**") ? `| **total** | **${points}** | | **${earned}** |` : line))
  .join("\n");

let size = "not built";
let gzip = "not built";
if (fs.existsSync(distWasm)) {
  const bytes = fs.readFileSync(distWasm);
  size = `${bytes.length.toLocaleString("en-US")} bytes`;
  gzip = `${zlib.gzipSync(bytes, { level: 9 }).length.toLocaleString("en-US")} bytes`;
}

doc = replaceBlock(
  doc,
  "headline",
  [
    `- editor capabilities in a browser tab: **${percent}%** (${earned} of ${points} points)`,
    `- crates that check for \`${target}\`: **${passing} of ${results.length}**`,
    `- the port's own page (\`web/app/dist\`) after \`wasm-bindgen\`: ${size}, ${gzip} gzipped`,
  ].join("\n"),
);

// What `--check` compares: each crate's verdict, and the capability totals row, points and earned.
// Everything else is informational - the blocker column depends on cargo's build order, the prose is
// written by hand, and the page weight describes whichever build produced web/app/dist.
const crateSignature = (document) =>
  document
    .split("\n")
    .filter((line) => line.startsWith("| `"))
    .map((line) => line.split("|").slice(1, 3).map((cell) => cell.trim()).join("="))
    .join("\n");

const totalsSignature = (document) => {
  const row = document.split("\n").find((line) => line.startsWith("| **total**"));
  if (!row) return "missing";
  const cells = row.split("|").map((cell) => cell.trim());
  return `points=${cells[2]} earned=${cells[4]}`;
};

if (checkOnly) {
  const current = fs.readFileSync(statusPath, "utf8");
  const recorded = { crates: crateSignature(current), totals: totalsSignature(current) };
  const measured = { crates: crateSignature(doc), totals: totalsSignature(doc) };
  const cratesMoved = recorded.crates !== measured.crates;
  const totalsMoved = recorded.totals !== measured.totals;
  if (cratesMoved || totalsMoved) {
    fs.writeFileSync(path.join(web, ".status.pending"), doc);
    console.error(
      `web/status.md is stale: ${
        cratesMoved ? "a crate's pass/fail changed" : "the capability earned points do not add up to the total"
      }`,
    );
    if (cratesMoved) {
      console.error(`crates recorded:\n${recorded.crates}`);
      console.error(`crates measured:\n${measured.crates}`);
    }
    if (totalsMoved) {
      console.error(`totals recorded: ${recorded.totals}`);
      console.error(`totals measured: ${measured.totals}`);
    }
    process.exit(1);
  }
  if (current !== doc) {
    console.log("web/status.md differs in prose, blockers or the page weight but the crate rows and the totals agree; regenerate when convenient");
  }
  console.log(`web/status.md is current: ${percent}% capabilities, ${passing}/${results.length} crates`);
  process.exit(0);
}

fs.writeFileSync(statusPath, doc);
console.log(`web/status.md: ${percent}% capabilities, ${passing}/${results.length} crates, ${gzip} gzipped`);
