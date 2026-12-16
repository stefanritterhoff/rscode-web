#!/usr/bin/env node
// web/tools/test-shell.mjs - the shell against a fake engine. Plain node, no framework:
//
//     node web/tools/test-shell.mjs
//
// The fake engine is the point of the file: `web/app/shell.js` holds no wasm, so every case here can
// assert exactly what each stage was called with (its argv, the bytes it was fed, its cwd and env) and
// exactly what came out (the bytes on the panel, the files written through the Tree, the exit code).
// It prints `ok`/`not ok` per case, a pass and fail count, and exits 1 on any failure.

import { createShell } from "../app/shell.js";

const APPLETS = ["boom", "cat", "echo", "false", "fail", "ls", "quiet", "true"];

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function makeTree(initial = {}) {
  const files = new Map();
  const dirs = new Set(["/"]);
  const writes = [];

  function parent(path) {
    const at = path.lastIndexOf("/");
    return at <= 0 ? "/" : path.slice(0, at);
  }

  function ensureDirs(path) {
    const parts = path.split("/").filter(Boolean);
    parts.pop();
    let at = "";
    for (const part of parts) {
      at += "/" + part;
      dirs.add(at);
    }
  }

  function put(path, content) {
    ensureDirs(path);
    files.set(path, typeof content === "string" ? encoder.encode(content) : new Uint8Array(content));
  }

  for (const [path, content] of Object.entries(initial)) put(path, content);

  const tree = {
    list(path) {
      if (!dirs.has(path)) return null;
      const prefix = path === "/" ? "/" : path + "/";
      const out = [];
      for (const [p, bytes] of files) {
        if (!p.startsWith(prefix)) continue;
        const rest = p.slice(prefix.length);
        if (rest === "" || rest.includes("/")) continue;
        out.push({ name: rest, kind: "file", size: bytes.length });
      }
      for (const d of dirs) {
        if (d === "/" || !d.startsWith(prefix)) continue;
        const rest = d.slice(prefix.length);
        if (rest === "" || rest.includes("/")) continue;
        out.push({ name: rest, kind: "directory", size: 0 });
      }
      return out;
    },
    stat(path) {
      if (dirs.has(path)) return { kind: "directory", size: 0, mtime: 0 };
      const bytes = files.get(path);
      if (!bytes) return null;
      return { kind: "file", size: bytes.length, mtime: 0 };
    },
    read(path) {
      return files.get(path) ?? null;
    },
    write(path, bytes) {
      // A target whose directory does not exist is refused, the way a real tree refuses it.
      if (!dirs.has(parent(path))) return false;
      writes.push({ path, bytes: new Uint8Array(bytes) });
      files.set(path, new Uint8Array(bytes));
      return true;
    },
    mkdir(path) {
      dirs.add(path);
      return true;
    },
    remove(path) {
      files.delete(path);
      return dirs.delete(path);
    },
    rename(from, to) {
      const bytes = files.get(from);
      if (!bytes) return false;
      files.delete(from);
      put(to, bytes);
      return true;
    },
  };

  return {
    tree,
    writes,
    text(path) {
      const bytes = files.get(path);
      return bytes ? decoder.decode(bytes) : null;
    },
    dirs,
    files,
  };
}

function makeEngine(applets = APPLETS) {
  const calls = [];
  return {
    applets,
    calls,
    async run(argv, io) {
      const stdin = io.stdin ? new Uint8Array(io.stdin) : null;
      calls.push({ argv: argv.slice(), stdin, cwd: io.cwd, env: { ...io.env } });
      const name = argv[0];
      const args = argv.slice(1);
      const say = (text) => {
        if (typeof io.onStdout === "function") io.onStdout(text);
      };
      const warn = (text) => {
        if (typeof io.onStderr === "function") io.onStderr(text);
      };
      switch (name) {
        case "echo":
          say(args.join(" ") + "\n");
          return { code: 0 };
        case "cat":
          if (stdin) say(new TextDecoder().decode(stdin));
          return { code: 0 };
        case "false":
          return { code: 1 };
        case "fail":
          warn("boom\n");
          return { code: 3 };
        case "quiet":
          // An engine that answers in one piece instead of streaming.
          return { code: 0, stdout: "one-piece\n" };
        case "boom":
          throw new Error("trap");
        default:
          return { code: 0 };
      }
    },
  };
}

async function makeSession({ files = {}, applets = APPLETS, env = { HOME: "/" }, cwd } = {}) {
  const fs = makeTree(files);
  const engine = makeEngine(applets);
  const shell = createShell({ engine, tree: fs.tree, env, cwd });
  const out = [];
  const err = [];
  const cleared = [];
  const io = {
    onStdout: (text) => out.push(text),
    onStderr: (text) => err.push(text),
    onClear: () => cleared.push(true),
  };
  return {
    shell,
    engine,
    fs,
    cleared,
    out,
    err,
    get cwd() {
      return shell.cwd;
    },
    async sh(line) {
      out.length = 0;
      err.length = 0;
      engine.calls.length = 0;
      const result = await shell.run(line, io);
      return {
        code: result.code,
        stdout: out.join(""),
        stderr: err.join(""),
        calls: engine.calls,
        argv: engine.calls.map((call) => call.argv),
        fed: engine.calls.map((call) => (call.stdin ? decoder.decode(call.stdin) : null)),
      };
    },
  };
}

// ---------------------------------------------------------------------------------------------
// A plain harness.

function eq(actual, expected, what) {
  const a = JSON.stringify(actual);
  const e = JSON.stringify(expected);
  if (a !== e) throw new Error(`${what}: expected ${e}, got ${a}`);
}

function ok(value, what) {
  if (!value) throw new Error(`${what}: expected truthy, got ${JSON.stringify(value)}`);
}

function has(list, value, what) {
  if (!list.includes(value)) throw new Error(`${what}: ${JSON.stringify(value)} not in ${JSON.stringify(list)}`);
}

const cases = [];
function test(name, body) {
  cases.push({ name, body });
}

// ---------------------------------------------------------------------------------------------
// Words, quotes, escapes.

test("quoting: single, double, backslash", async (t) => {
  const r = await t.sh("echo 'a b' \"c d\" e\\ f");
  eq(r.argv, [["echo", "a b", "c d", "e f"]], "argv");
  eq(r.stdout, "a b c d e f\n", "stdout");
  eq(r.code, 0, "code");
});

test("quoting: empty words survive, unquoted expansions do not", async (t) => {
  const r = await t.sh('echo "" \'\' x');
  eq(r.argv, [["echo", "", "", "x"]], "argv");
});

test("quoting: single quotes suppress expansion, double quotes do not", async (t) => {
  const s = await makeSession({ env: { FOO: "bar" } });
  const r = await s.sh("echo $FOO \"$FOO\" '$FOO'");
  eq(r.argv, [["echo", "bar", "bar", "$FOO"]], "argv");
});

test("quoting: ${VAR} braces and text around them", async (t) => {
  const s = await makeSession({ env: { NAME: "web" } });
  eq((await s.sh("echo ${NAME}s ${NAME}${NAME}")).argv, [["echo", "webs", "webweb"]], "argv");
});

test("quoting: a backslash stops a glob", async (t) => {
  const r = await t.sh("echo \\*.js");
  eq(r.argv, [["echo", "*.js"]], "argv");
});

test("quoting: an unterminated quote is a syntax error, not a throw", async (t) => {
  const s = await makeSession();
  const r = await s.sh('echo "abc');
  eq(r.code, 2, "code");
  eq(r.stderr, 'sh: syntax error: missing closing `"`\n', "stderr");
});

// ---------------------------------------------------------------------------------------------
// Variables and $?.

test("$? is the last stage's code, so false then echo", async (t) => {
  const r = await t.sh("false; echo $?");
  eq(r.argv, [["false"], ["echo", "1"]], "argv");
  eq(r.code, 0, "code");
});

test("$? after a success and after an unknown command", async (t) => {
  const r = await t.sh("true && echo $?");
  eq(r.stdout, "0\n", "stdout");
  const u = await t.sh("nosuch; echo $?");
  eq(u.stderr, "sh: nosuch: not found\n", "stderr");
  eq(u.stdout, "127\n", "stdout");
});

test("$PWD and $HOME follow the shell", async (t) => {
  const s = await makeSession({ cwd: "/sub", env: { HOME: "/sub" } });
  const r = await s.sh("echo $PWD $HOME");
  eq(r.stdout, "/sub /sub\n", "stdout");
  const e = await s.sh("pwd");
  eq(e.stdout, "/sub\n", "pwd");
});

test("an applet's cwd, env.PWD and argv reach the engine", async (t) => {
  const s = await makeSession({ cwd: "/sub", env: { HOME: "/" } });
  await s.sh("cd ..");
  const r = await s.sh("ls -l x");
  eq(r.calls[0].cwd, "/", "cwd");
  eq(r.calls[0].env.PWD, "/", "env.PWD");
  eq(r.argv, [["ls", "-l", "x"]], "argv");
});

test("assignment alone persists; a prefix assignment is for that command only", async (t) => {
  const s = await makeSession();
  await s.sh("FOO=one");
  eq(s.shell.env.FOO, "one", "FOO persisted");
  const r = await s.sh("FOO=two echo $FOO");
  eq(r.argv, [["echo", "one"]], "argv expands with the old value");
  eq(r.calls[0].env.FOO, "two", "the command saw two");
  eq(s.shell.env.FOO, "one", "and the shell kept one");
});

// ---------------------------------------------------------------------------------------------
// Builtins.

test("cd takes no argument for $HOME and '-' for OLDPWD", async (t) => {
  const s = await makeSession({ files: { "/sub/a.txt": "a\n" }, cwd: "/sub" });
  const r = await s.sh("cd");
  eq(r.code, 0, "code");
  eq(s.cwd, "/", "cwd is $HOME");
  const b = await s.sh("cd sub; cd -");
  eq(b.stdout, "/\n", "cd - prints where it went");
  eq(s.cwd, "/", "cwd");
});

test("cd refuses a file and a missing directory with sh's messages", async (t) => {
  const s = await makeSession({ files: { "/a.txt": "a\n" } });
  const f = await s.sh("cd a.txt");
  eq(f.code, 1, "code");
  eq(f.stderr, "sh: cd: a.txt: Not a directory\n", "stderr");
  const m = await s.sh("cd nope");
  eq(m.code, 1, "code");
  eq(m.stderr, "sh: cd: nope: No such file or directory\n", "stderr");
});

test("cd cannot escape the root: /.. is /", async (t) => {
  const s = await makeSession({ files: { "/sub/a.txt": "a\n" } });
  const r = await s.sh("cd /sub/../../..; pwd");
  eq(r.stdout, "/\n", "stdout");
  eq(s.cwd, "/", "cwd");
});

test("export, unset and the environment the engine is handed", async (t) => {
  const s = await makeSession({ env: { A: "1" } });
  await s.sh("export B=2; unset A");
  eq(s.shell.env.B, "2", "B set");
  eq("A" in s.shell.env, false, "A gone");
  const r = await s.sh("echo [$A]");
  eq(r.argv, [["echo", "[]"]], "argv");
});

test("exit ends the line with its code", async (t) => {
  const s = await makeSession();
  const r = await s.sh("exit 3");
  eq(r.code, 3, "code");
  eq(s.shell.exited, true, "exited");
  const d = await s.sh("false; exit");
  eq(d.code, 1, "exit with no argument keeps $?");
});

test("history counts the lines, help names what there is", async (t) => {
  const s = await makeSession();
  await s.sh("echo a");
  await s.sh("echo b");
  const r = await s.sh("history");
  eq(r.stdout, "1  echo a\n2  echo b\n3  history\n", "history");
  const h = await s.sh("help");
  has(h.stdout, "builtins: cd pwd exit export unset help history clear\n", "help lists builtins");
  has(h.stdout, "applets (8):", "help counts the applets");
});

test("clear calls the panel's onClear, or writes the escape when there is none", async (t) => {
  const s = await makeSession();
  await s.sh("clear");
  eq(s.cleared.length, 1, "onClear called");
  const out = [];
  await s.shell.run("clear", { onStdout: (text) => out.push(text) });
  eq(out.join(""), "\x1b[2J\x1b[H", "escape without onClear");
});

// ---------------------------------------------------------------------------------------------
// Separators, pipelines, exit codes.

test("&& and || decide on the previous code", async (t) => {
  const r = await t.sh("false && echo no; echo yes");
  eq(r.argv, [["false"], ["echo", "yes"]], "&& skipped echo no");
  const o = await t.sh("false || echo yes");
  eq(o.argv, [["false"], ["echo", "yes"]], "|| ran");
});

test("a pipeline hands stdout bytes to the next stage", async (t) => {
  const r = await t.sh("echo hi | cat");
  eq(r.argv, [["echo", "hi"], ["cat"]], "argv per stage");
  eq(r.fed, [null, "hi\n"], "bytes fed");
  eq(r.stdout, "hi\n", "stdout printed once");
  eq(r.code, 0, "code");
});

test("a three stage pipeline threads the middle stage", async (t) => {
  const r = await t.sh("echo abc | cat | cat");
  eq(r.fed, [null, "abc\n", "abc\n"], "fed");
  eq(r.stdout, "abc\n", "stdout");
});

test("a builtin's own output can be the first stage's stdout", async (t) => {
  const s = await makeSession({ cwd: "/sub" });
  const r = await s.sh("pwd | cat");
  eq(r.argv, [["cat"]], "only the applet called the engine");
  eq(r.fed, ["/sub\n"], "the builtin's stdout");
  eq(r.stdout, "/sub\n", "stdout");
});

test("$? is the last stage of a pipeline", async (t) => {
  const r = await t.sh("echo hi | false");
  eq(r.code, 1, "code");
  const q = await t.sh("echo hi | false; echo $?");
  eq(q.stdout, "1\n", "stdout");
});

test("an unknown name is 127, an applet that fails keeps its own code", async (t) => {
  const s = await makeSession();
  const u = await s.sh("nosuch");
  eq(u.code, 127, "code");
  eq(u.stderr, "sh: nosuch: not found\n", "stderr");
  eq(u.argv, [], "the engine was not called");
  const f = await s.sh("fail");
  eq(f.code, 3, "code kept");
  eq(f.stderr, "boom\n", "stderr");
});

test("an engine that throws answers a message and 126", async (t) => {
  const r = await t.sh("boom");
  eq(r.code, 126, "code");
  eq(r.stderr, "sh: boom: trap\n", "stderr");
});

test("an engine that answers in one piece still prints", async (t) => {
  const r = await t.sh("quiet");
  eq(r.stdout, "one-piece\n", "stdout");
  eq(r.code, 0, "code");
});

// ---------------------------------------------------------------------------------------------
// Redirections.

test("> writes the last stage's stdout and prints none of it", async (t) => {
  const s = await makeSession();
  const r = await s.sh("echo hi > out.txt");
  eq(r.stdout, "", "nothing on the panel");
  eq(s.fs.text("/out.txt"), "hi\n", "file");
  // Two writes per `>`: sh truncates before it runs the command, and the bytes land after it.
  eq(s.fs.writes.map((write) => decoder.decode(write.bytes)), ["", "hi\n"], "truncate, then write");
});

test(">> appends by reading the old bytes first", async (t) => {
  const s = await makeSession({ files: { "/out.txt": "a\n" } });
  await s.sh("echo b >> out.txt");
  eq(s.fs.text("/out.txt"), "a\nb\n", "file");
});

test("a redirection target takes variables and resolves against cwd", async (t) => {
  const s = await makeSession({ files: { "/sub/a.txt": "a\n" }, cwd: "/sub" });
  await s.sh("echo hi > out.txt");
  eq(s.fs.text("/sub/out.txt"), "hi\n", "relative to cwd");
  await s.sh("echo hi > $HOME/abs.txt");
  eq(s.fs.text("/abs.txt"), "hi\n", "expanded");
  eq((await s.sh("echo x > 'quoted name.txt'")).code, 0, "a quoted target is one word");
  eq(s.fs.text("/sub/quoted name.txt"), "x\n", "with the space in the name");
});

test("< feeds a file as stdin", async (t) => {
  const s = await makeSession({ files: { "/in.txt": "xyz\n" } });
  const r = await s.sh("cat < in.txt");
  eq(r.fed, ["xyz\n"], "fed");
  eq(r.stdout, "xyz\n", "stdout");
  const p = await s.sh("cat < in.txt | cat");
  eq(p.fed, ["xyz\n", "xyz\n"], "fed through a pipeline");
});

test("2> sends stderr to a file and keeps the code", async (t) => {
  const s = await makeSession();
  const r = await s.sh("fail 2> err.txt");
  eq(r.stderr, "", "nothing on the panel");
  eq(s.fs.text("/err.txt"), "boom\n", "file");
  eq(r.code, 3, "code");
});

test("2>&1 merges stderr into stdout, in a pipe or in a file", async (t) => {
  const s = await makeSession();
  const p = await s.sh("fail 2>&1 | cat");
  eq(p.fed, [null, "boom\n"], "fed into the pipe");
  eq(p.stdout, "boom\n", "stdout");
  const f = await s.sh("fail > both.txt 2>&1");
  eq(s.fs.text("/both.txt"), "boom\n", "both in the file");
  eq(f.stdout, "", "nothing on the panel");
});

test("2>&1 is read left to right, so '2>&1 >f' leaves stderr where stdout was", async (t) => {
  const s = await makeSession();
  const r = await s.sh("fail 2>&1 > only.txt");
  eq(r.stdout, "boom\n", "merged into stdout, which was still the panel");
  eq(r.stderr, "", "not on stderr's own stream");
  eq(s.fs.text("/only.txt"), "", "the file is created and empty");
});

test("a missing < file answers a message and a code", async (t) => {
  const s = await makeSession();
  const r = await s.sh("cat < nope.txt");
  eq(r.code, 1, "code");
  eq(r.stderr, "sh: nope.txt: No such file or directory\n", "stderr");
  eq(r.argv, [], "the applet did not run");
});

test("a redirection into a missing directory answers a message and a code", async (t) => {
  const s = await makeSession();
  const r = await s.sh("echo hi > nodir/x.txt");
  eq(r.code, 1, "code");
  eq(r.stderr, "sh: /nodir/x.txt: Permission denied\n", "stderr");
  eq(r.argv, [], "the command did not run");
});

// ---------------------------------------------------------------------------------------------
// Globs.

test("a glob matches against the tree and is sorted", async (t) => {
  const s = await makeSession({ files: { "/b.js": "b", "/a.js": "a", "/c.txt": "c" } });
  const r = await s.sh("echo *.js");
  eq(r.argv, [["echo", "a.js", "b.js"]], "argv");
});

test("a glob that matches nothing stays as typed", async (t) => {
  const r = await t.sh("echo *.zzz nothing?.txt");
  eq(r.argv, [["echo", "*.zzz", "nothing?.txt"]], "argv");
});

test("a bracket range, a directory prefix and the hidden rule", async (t) => {
  const s = await makeSession({ files: { "/src/a.txt": "a", "/src/b.txt": "b", "/.hidden": "h", "/.js": "j" } });
  eq((await s.sh("echo src/[a-b].txt")).argv, [["echo", "src/a.txt", "src/b.txt"]], "range");
  eq((await s.sh("echo *")).argv, [["echo", "src"]], "* skips dot files");
  eq((await s.sh("echo .*")).argv, [["echo", ".hidden", ".js"]], ".* finds them");
});

test("a quoted glob is never expanded", async (t) => {
  const s = await makeSession({ files: { "/a.js": "a" } });
  eq((await s.sh('echo "*.js"')).argv, [["echo", "*.js"]], "double quotes");
  eq((await s.sh("echo '*.js'")).argv, [["echo", "*.js"]], "single quotes");
});

test("a glob keeps the trailing slash the user typed", async (t) => {
  const s = await makeSession({ files: { "/src/a.txt": "a", "/bin/b": "b" } });
  eq((await s.sh("echo */")).argv, [["echo", "bin/", "src/"]], "argv");
});

test("a leading ~ is the tree's root", async (t) => {
  const s = await makeSession({ files: { "/in.txt": "root\n" }, cwd: "/sub" });
  eq((await s.sh("echo ~")).argv, [["echo", "/"]], "~ alone");
  eq((await s.sh("cat < ~/in.txt")).fed, ["root\n"], "~/file");
});

// ---------------------------------------------------------------------------------------------
// Nothing throws.

test("a comment line does nothing at all", async (t) => {
  const r = await t.sh("# just a note");
  eq(r.code, 0, "code");
  eq(r.argv, [], "nothing ran");
  eq(r.stderr, "", "nothing said");
});

test("an empty line leaves $? where it was", async (t) => {
  await t.sh("false");
  const r = await t.sh("   ");
  eq(r.code, 1, "the code the shell already had");
  eq(r.argv, [], "nothing ran");
  eq(t.shell.history.length, 1, "and nothing was added to the history");
});

test("a pipeline with a missing stage is a syntax error", async (t) => {
  const s = await makeSession();
  const r = await s.sh("echo hi |");
  eq(r.code, 2, "code");
  ok(r.stderr.startsWith("sh: syntax error:"), "stderr is a syntax error");
  const u = await s.sh("| cat");
  eq(u.code, 2, "leading pipe");
});

test("a tree that throws does not take the prompt with it", async (t) => {
  const fs = makeTree({ "/in.txt": "x" });
  const engine = makeEngine();
  const shell = createShell({ engine, tree: Object.assign({}, fs.tree, { read() { throw new Error("queue"); } }) });
  const err = [];
  const r = await shell.run("cat < in.txt", { onStderr: (text) => err.push(text) });
  eq(r.code, 1, "code");
  eq(err.join(""), "sh: in.txt: No such file or directory\n", "stderr");
});

// ---------------------------------------------------------------------------------------------
// Completion.

test("complete offers applets and builtins where a command name goes", async (t) => {
  const s = await makeSession({ files: { "/notes.txt": "n" } });
  const r = s.shell.complete("ech", 3);
  eq(r.from, 0, "from");
  has(r.options, "echo", "applet");
  const b = s.shell.complete("exp", 3);
  has(b.options, "export", "builtin");
  const l = s.shell.complete("l", 1);
  has(l.options, "ls", "applet by prefix");
  eq(l.options.includes("ech") || l.options.includes("cat"), false, "prefix filters");
});

test("complete lists the names under a word, directories with a slash", async (t) => {
  const s = await makeSession({ files: { "/docs/a.txt": "a", "/door": "d" } });
  const r = s.shell.complete("cat do", 6);
  eq(r.from, 4, "from");
  eq(r.options, ["docs/", "door"], "options");
  const deeper = s.shell.complete("cat docs/", 9);
  eq(deeper.options, ["docs/a.txt"], "a slash walks into the directory");
});

test("complete after a command name offers paths and no applets", async (t) => {
  const s = await makeSession({ applets: ["ls", "cat"], files: { "/les": "x" } });
  const r = s.shell.complete("cat l", 5);
  eq(r.options, ["les"], "no applet in a word position");
  const e = s.shell.complete("cat ", 4);
  eq(e.from, 4, "a fresh word starts at the cursor");
  eq(e.options, ["les"], "the cwd's names");
});

test("complete keeps the quoting it found", async (t) => {
  const s = await makeSession({ files: { "/a b.txt": "x" } });
  const r = s.shell.complete('cat "a b', 9);
  eq(r.from, 5, "from is past the quote");
  eq(r.options, ["a b.txt"], "options");
});

test("complete never throws and deduplicates", async (t) => {
  const s = await makeSession({ applets: ["ls", "ls"] });
  const r = s.shell.complete("ls", 2);
  eq(r.options.filter((o) => o === "ls").length, 1, "deduplicated");
  const bad = s.shell.complete("cat \u0000", 5);
  ok(Array.isArray(bad.options), "an unprintable word answers an empty list");
});

// ---------------------------------------------------------------------------------------------

let passed = 0;
const failures = [];

for (const { name, body } of cases) {
  // One fixture for the cases that do not need their own: a few files, two directories, an applet for
  // each interesting exit code.
  const t = await makeSession({
    files: {
      "/docs/a.txt": "a\n",
      "/door": "d\n",
      "/notes.txt": "n\n",
      "/sub/inner.txt": "i\n",
      "/a.js": "a\n",
    },
  });
  try {
    await body(t);
    passed++;
    console.log("ok " + name);
  } catch (error) {
    failures.push({ name, message: error && error.message ? error.message : String(error) });
    console.log("not ok " + name + " - " + (error && error.message ? error.message : String(error)));
  }
}

console.log(`\n${passed} passed, ${failures.length} failed`);
if (failures.length > 0) {
  for (const failure of failures) console.log("FAIL " + failure.name + ": " + failure.message);
  process.exit(1);
}
