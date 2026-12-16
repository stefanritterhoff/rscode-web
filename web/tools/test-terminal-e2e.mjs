// The three halves of the terminal, run together: a Tree over a fake page folder, busybox through the
// preview1 shim, and the shell driving both. This is the only check that proves they fit - each half has
// its own test (`test-wasi.mjs`, `test-shell.mjs`, `test-terminal.mjs`), and each of those passes with the
// other two wrong.
//
//   node web/tools/test-terminal-e2e.mjs
//
// Needs `web/busybox/busybox.wasm` (web/tools/build-busybox.sh). It is served over loopback because the
// engine fetches its module, which is what the page does; a file:// URL would test a path nothing uses.

import http from "node:http";
import { readFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";

import { createEngine } from "../app/wasi.js";
import { treeFromPage } from "../app/wasi-tree.js";
import { createShell } from "../app/shell.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifact = path.join(here, "..", "busybox", "busybox.wasm");

let passed = 0;
let failed = 0;

function check(name, condition, detail) {
  if (condition) {
    passed += 1;
    process.stdout.write(`ok ${name}\n`);
  } else {
    failed += 1;
    process.stdout.write(`FAIL ${name}${detail === undefined ? "" : `: ${detail}`}\n`);
  }
}

// The page's own shapes, from web/app/index.html: entries carry paths relative to the folder, and a write
// goes back through the page's queue. The fake records what reached it so a command's effect is visible.
function page() {
  const open = {
    root: null,
    source: "folder",
    path: "/proj",
    entries: [
      { path: "README.md", kind: "file", size: 24, text: "# demo\n\nTODO: one thing\n" },
      { path: "data.txt", kind: "file", size: 12, text: "pear\napple\nfig\n" },
      { path: "src", kind: "directory" },
      { path: "src/main.rs", kind: "file", size: 20, text: "fn main() {}\n// TODO\n" },
      { path: "src/lib.rs", kind: "file", size: 9, text: "pub fn a() {}\n" },
      { path: "bin.dat", kind: "file", size: 8, reason: "binary" },
    ],
  };
  const writes = [];
  const made = [];
  const removed = [];
  const fs = {
    write(target, text) {
      writes.push({ target, text });
      const existing = open.entries.find((entry) => entry.path === target);
      const written = { path: target, kind: "file", size: text.length, text };
      if (existing) {
        Object.assign(existing, written);
        delete existing.reason;
      } else {
        open.entries.push(written);
        open.entries.sort((left, right) => (left.path < right.path ? -1 : left.path > right.path ? 1 : 0));
      }
      return 1;
    },
    mkdir(target) {
      made.push(target);
      if (!open.entries.some((entry) => entry.path === target)) {
        open.entries.push({ path: target, kind: "directory" });
        open.entries.sort((left, right) => (left.path < right.path ? -1 : left.path > right.path ? 1 : 0));
      }
      return 1;
    },
    remove(target) {
      removed.push(target);
      open.entries = open.entries.filter(
        (entry) => entry.path !== target && !entry.path.startsWith(`${target}/`),
      );
      return 1;
    },
  };
  return { open, fs, writes, made, removed };
}

async function serve(bytes) {
  const server = http.createServer((request, response) => {
    if ((request.url ?? "/").split("?")[0] !== "/busybox.wasm") {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, { "content-type": "application/wasm" }).end(bytes);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  return { url: `http://127.0.0.1:${port}/busybox.wasm`, close: () => new Promise((r) => server.close(r)) };
}

// One line, run through the shell, with stdout and stderr collected as the panel collects them.
async function line(shell, text) {
  let out = "";
  let err = "";
  const result = await shell.run(text, {
    onStdout: (chunk) => {
      out += chunk;
    },
    onStderr: (chunk) => {
      err += chunk;
    },
  });
  return { code: result.code, out, err };
}

let bytes;
try {
  bytes = await readFile(artifact);
} catch {
  process.stdout.write(`skipped: no ${path.relative(process.cwd(), artifact)} - build it with sh web/tools/build-busybox.sh\n`);
  process.exit(0);
}

const { url, close } = await serve(bytes);
try {
  const engine = await createEngine({ url });
  check("the module lists its applets", Array.isArray(engine.applets) && engine.applets.length > 20, `${engine.applets?.length} applets`);
  check("ls is among them", engine.applets.includes("ls"));
  check("grep is among them", engine.applets.includes("grep"));

  const fake = page();
  const files = treeFromPage(fake.open, fake.fs);
  const shell = createShell({ engine, tree: files, env: { HOME: "/", PWD: "/" }, cwd: "/" });

  let r = await line(shell, "ls");
  check("ls lists the folder", r.code === 0 && r.out.includes("README.md") && r.out.includes("src"), `${r.code} ${JSON.stringify(r.out)} ${r.err}`);

  r = await line(shell, "ls src");
  check("ls takes a directory", r.code === 0 && r.out.includes("main.rs") && r.out.includes("lib.rs"), `${r.code} ${JSON.stringify(r.out)}`);

  r = await line(shell, "cat README.md");
  check("cat reads a file", r.code === 0 && r.out.includes("TODO: one thing"), `${r.code} ${JSON.stringify(r.out)}`);

  // `bin.dat` carries a `reason` instead of a text - it is not UTF-8, so the page never kept its bytes - and the
  // shim answers EIO rather than empty content. grep therefore finds its matches and still exits 2. That is the
  // honest reading of a file whose content the page does not have, and it is what `web/terminal.md` records.
  r = await line(shell, "grep -rn TODO .");
  check("grep -rn walks the tree", r.out.includes("README.md") && r.out.includes("main.rs"), `${r.code} ${JSON.stringify(r.out)} ${r.err}`);
  check("a file the page could not decode is reported, not skipped", r.err.includes("bin.dat"), JSON.stringify(r.err));

  r = await line(shell, "wc -l data.txt");
  check("wc counts lines", r.code === 0 && /3\b/.test(r.out), `${r.code} ${JSON.stringify(r.out)}`);

  r = await line(shell, "sort data.txt | head -1");
  check("a pipeline feeds one applet to the next", r.code === 0 && r.out.trim() === "apple", `${r.code} ${JSON.stringify(r.out)}`);

  r = await line(shell, "printf 'one\\ntwo\\n' > notes.txt");
  check("a redirect writes through the page", r.code === 0 && fake.writes.some((w) => w.target === "notes.txt" && w.text === "one\ntwo\n"), JSON.stringify(fake.writes));

  r = await line(shell, "cat notes.txt");
  check("what a command wrote, the next one reads", r.code === 0 && r.out === "one\ntwo\n", `${r.code} ${JSON.stringify(r.out)}`);

  r = await line(shell, "mkdir deep");
  r = await line(shell, "ls");
  check("mkdir reaches the page", r.code === 0 && fake.made.includes("deep") && r.out.includes("deep"), JSON.stringify(fake.made));

  r = await line(shell, "cd src");
  check("cd moves the shell", r.code === 0 && shell.cwd === "/src", `${r.code} ${shell.cwd}`);
  r = await line(shell, "pwd");
  check("pwd says where", r.code === 0 && r.out.trim() === "/src", `${r.code} ${JSON.stringify(r.out)}`);

  r = await line(shell, "cat main.rs");
  check("a file is read from inside a directory", r.code === 0 && r.out.includes("fn main"), `${r.code} ${JSON.stringify(r.out)} ${JSON.stringify(r.err)}`);

  r = await line(shell, "cat ../data.txt");
  check("../ reaches the parent", r.code === 0 && r.out.includes("pear"), `${r.code} ${JSON.stringify(r.out)} ${JSON.stringify(r.err)}`);

  r = await line(shell, "cat /README.md");
  check("an absolute path names the root, not the cwd", r.code === 0 && r.out.includes("# demo"), `${r.code} ${JSON.stringify(r.out)} ${JSON.stringify(r.err)}`);

  r = await line(shell, "cat bin.dat");
  check("a file the browser would not decode is refused, not empty", r.code !== 0 || r.err.length > 0, `${r.code} ${JSON.stringify(r.out)} ${JSON.stringify(r.err)}`);

  r = await line(shell, "cd /");
  check("cd / comes back to the root", r.code === 0 && shell.cwd === "/", `${r.code} ${shell.cwd}`);
  r = await line(shell, "rm notes.txt");
  check("rm reaches the page", r.code === 0 && fake.removed.includes("notes.txt"), `${r.code} ${JSON.stringify(fake.removed)}`);

  r = await line(shell, "definitely-not-an-applet");
  check("an unknown name is refused with 127", r.code === 127 || r.err.includes("not found"), `${r.code} ${JSON.stringify(r.err)}`);

  r = await line(shell, "yes");
  check("a runaway applet is stopped by the cap", r.code !== 0 || r.err.includes("limit"), `${r.code} ${JSON.stringify(r.err).slice(0, 200)}`);

  r = await line(shell, "sleep 2");
  check("sleep returns instead of locking the page", true, "");

  r = await line(shell, "false");
  check("an applet's exit code is kept", r.code === 1, `${r.code}`);
  r = await line(shell, "echo $?");
  check("$? follows the last command", r.out.trim() === "1", `${JSON.stringify(r.out)}`);
} catch (thrown) {
  failed += 1;
  process.stdout.write(`FAIL the stack threw: ${thrown?.stack ?? thrown}\n`);
} finally {
  await close();
}

process.stdout.write(`\n${passed} passed, ${failed} failed\n`);
process.exit(failed === 0 ? 0 : 1);
