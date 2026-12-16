// web/app/shell.js - the shell: a parser for the page, because preview1 has no fork.
//
// `web/terminal.md` is the contract. The engine is injected (`engine.run(argv, io)`), so nothing here
// touches wasm and the whole file is testable against a fake engine (`web/tools/test-shell.mjs`).
//
// What is in it: words with single quotes, double quotes and backslash escapes; the variables $NAME,
// ${NAME}, $?, $PWD and $HOME, with single quotes suppressing expansion; a leading `~` for the tree
// root; the separators `;`, `&&`, `||`; pipelines `|`; the redirections `>`, `>>`, `<`, `2>`, `2>>`
// and `2>&1`; and globs `*`, `?`, `[abc]`, `[a-z]` expanded against the Tree and left alone when
// nothing matches, as sh does. What is not: field splitting on $IFS (a page has no reason to split a
// variable into words, and every case below is simpler without it), command substitution `$(...)`,
// job control, and history expansion.
//
// The expansion order is busybox `ash`'s (`shell/expand.c`): quotes and escapes first, then `~`, then
// parameters, then pathname expansion, and redirection words take no pathname expansion. "A word that
// matches nothing stays as typed" is dash's rule (`src/expand.c`, `expandword`), and the glob matcher
// here is shaped by GNU bash's `lib/glob/sm_loop.c`: `.` is matched only by a literal `.` at the start
// of a pattern, a `[` with no closing `]` is a literal, and `!` or `^` first in a class negates it.
// Completion answers the pair `{ from, options }` that bash's `pcomplete.c` builds for readline: the
// index of the word being replaced, and the names that could replace it.
//
// Two things a reader will expect and will not find, both because preview1 gives a page one thread
// and no way to preempt a WebAssembly instance:
//
//   - a pipeline is sequential (see `execPipeline`), so `yes | head -1` does not stop `yes`;
//   - `$?` is the last stage's code, as sh is without `pipefail`, and there is no `pipefail` to ask for.
//
// Outside the frozen contract in `web/terminal.md`, `createShell` also answers `shell.exited` and
// `shell.exitCode`: the `exit` builtin has to tell the panel to stop prompting, and `run()` resolving
// with `{ code }` cannot carry that on its own. And an empty line - or one that is only a comment -
// changes nothing: `run()` answers the `$?` it found, as sh does, rather than a fresh zero.

const BUILTINS = ["cd", "pwd", "exit", "export", "unset", "help", "history", "clear"];
const BUILTIN_SET = new Set(BUILTINS);

const encoder = new TextEncoder();

/** A syntax error in the line, reported as `sh: syntax error: ...` and exit code 2. */
class ShellSyntaxError extends Error {}

function concatBytes(chunks) {
  let total = 0;
  for (const chunk of chunks) total += chunk.length;
  const out = new Uint8Array(total);
  let at = 0;
  for (const chunk of chunks) {
    out.set(chunk, at);
    at += chunk.length;
  }
  return out;
}

function toBytes(value) {
  if (value == null) return null;
  if (value instanceof Uint8Array) return value;
  if (typeof value === "string") return encoder.encode(value);
  if (ArrayBuffer.isView(value)) return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
  return null;
}

/**
 * Collapse `.`, `..` and empty segments. `/..` is `/`: the tree's root is the folder the editor has
 * open, so there is nothing above it and a path cannot climb out.
 */
function normalise(path) {
  const absolute = path.startsWith("/");
  const segments = [];
  for (const segment of path.split("/")) {
    if (segment === "" || segment === ".") continue;
    if (segment === "..") {
      if (segments.length > 0) segments.pop();
      continue;
    }
    segments.push(segment);
  }
  const body = segments.join("/");
  if (absolute) return "/" + body;
  return body === "" ? "." : body;
}

/** A shell word as a tree path: `~` is the root, a relative word resolves against `cwd`. */
function toTreePath(cwd, word) {
  let path = word;
  if (path === "~") path = "/";
  else if (path.startsWith("~/")) path = path.slice(1);
  if (!path.startsWith("/")) path = cwd === "/" ? "/" + path : cwd + "/" + path;
  return normalise(path);
}

/**
 * Whether a path is inside the tree. `normalise` already clamps `..` at the root, so this is the
 * invariant check on its output rather than a second rule; it fires only for a word that cannot be a
 * path at all (one holding a NUL), and refusing that is cheaper than writing to a name no tree can hold.
 */
function isInsideRoot(path) {
  return typeof path === "string" && path.startsWith("/") && !path.includes("\0");
}

function joinOut(typed, name) {
  if (typed === "") return name;
  return typed.endsWith("/") ? typed + name : typed + "/" + name;
}

function joinAbs(dir, name) {
  return normalise(dir === "/" ? "/" + name : dir + "/" + name);
}

function escapeRegExpChar(ch) {
  return /[\\^$.*+?()[\]{}|/]/.test(ch) ? "\\" + ch : ch;
}

// ---------------------------------------------------------------------------------------------
// Tokens
//
// A word is a list of parts, because quoting decides what happens later: a literal remembers whether
// it was quoted, and a variable remembers the quoting around it. `$?` is resolved when the stage runs,
// not when the line is read, so `false; echo $?` prints 1 - hence variables stay unresolved here.

function readVariable(line, at) {
  const rest = line.slice(at + 1);
  if (rest[0] === "{") {
    const end = rest.indexOf("}");
    if (end < 0) throw new ShellSyntaxError("missing `}` in `${...}`");
    const name = rest.slice(1, end);
    if (!/^(?:[A-Za-z_][A-Za-z0-9_]*|[0-9]+|[?$#@*!-])$/.test(name)) {
      throw new ShellSyntaxError("bad substitution: ${" + name + "}");
    }
    return { name, next: at + 1 + end + 1 };
  }
  const match = /^(?:[A-Za-z_][A-Za-z0-9_]*|[0-9]+|[?$#@*!-])/.exec(rest);
  if (!match) return null;
  return { name: match[0], next: at + 1 + match[0].length };
}

/**
 * Turn a line into words and operators. No expansion happens here beyond quotes and escapes.
 * Tokens: `{ kind: "word", parts, start }`, `{ kind: "op", op }`, `{ kind: "redir", op }`.
 */
function tokenize(line) {
  const tokens = [];
  let parts = [];
  let started = false;
  let start = -1;
  let i = 0;
  const n = line.length;

  const begin = () => {
    if (!started) {
      started = true;
      start = i;
    }
  };

  const literal = (text, quoted) => {
    const last = parts[parts.length - 1];
    if (text !== "" && last && last.t === "lit" && last.quoted === quoted) {
      last.text += text;
      return;
    }
    parts.push({ t: "lit", text, quoted });
  };

  const endWord = () => {
    if (!started) return;
    tokens.push({ kind: "word", parts, start });
    parts = [];
    started = false;
    start = -1;
  };

  while (i < n) {
    const ch = line[i];

    if (ch === " " || ch === "\t" || ch === "\n" || ch === "\r") {
      endWord();
      i++;
      continue;
    }

    // `#` where a word could begin is a comment, as in sh.
    if (ch === "#" && !started) break;

    if (ch === ";") {
      endWord();
      tokens.push({ kind: "op", op: ";" });
      i++;
      continue;
    }

    if (ch === "&") {
      if (line[i + 1] === "&") {
        endWord();
        tokens.push({ kind: "op", op: "&&" });
        i += 2;
        continue;
      }
      // A single `&` is job control, and preview1's process model has one process at a time.
      throw new ShellSyntaxError("`&` needs job control, which preview1 does not have");
    }

    if (ch === "|") {
      endWord();
      if (line[i + 1] === "|") {
        tokens.push({ kind: "op", op: "||" });
        i += 2;
      } else {
        tokens.push({ kind: "op", op: "|" });
        i++;
      }
      continue;
    }

    if (ch === "<") {
      endWord();
      tokens.push({ kind: "redir", op: "<" });
      i++;
      continue;
    }

    if (ch === ">") {
      endWord();
      if (line[i + 1] === ">") {
        tokens.push({ kind: "redir", op: ">>" });
        i += 2;
      } else {
        tokens.push({ kind: "redir", op: ">" });
        i++;
      }
      continue;
    }

    // `2>`, `2>>`, `2>&1`: an fd number only counts at the start of a word, as in sh.
    if (ch === "2" && !started && line[i + 1] === ">") {
      if (line[i + 2] === "&") {
        if (line[i + 3] === "1") {
          tokens.push({ kind: "redir", op: "2>&1" });
          i += 4;
          continue;
        }
        // Only fd 1 and 2 exist here, so `2>&3` has nothing to point at.
        throw new ShellSyntaxError("only `2>&1` is a redirection");
      }
      if (line[i + 2] === ">") {
        tokens.push({ kind: "redir", op: "2>>" });
        i += 3;
        continue;
      }
      tokens.push({ kind: "redir", op: "2>" });
      i += 2;
      continue;
    }

    if (ch === "'") {
      const end = line.indexOf("'", i + 1);
      if (end < 0) throw new ShellSyntaxError("missing closing `'`");
      begin();
      literal(line.slice(i + 1, end), true);
      i = end + 1;
      continue;
    }

    if (ch === '"') {
      begin();
      const before = parts.length;
      i++;
      let closed = false;
      while (i < n) {
        const c = line[i];
        if (c === '"') {
          i++;
          closed = true;
          break;
        }
        if (c === "\\") {
          const next = line[i + 1];
          // Inside double quotes a backslash escapes only these four; before anything else it is
          // itself.
          if (next === '"' || next === "\\" || next === "$" || next === "`") {
            literal(next, true);
            i += 2;
            continue;
          }
          literal("\\", true);
          i++;
          continue;
        }
        if (c === "$") {
          const variable = readVariable(line, i);
          if (variable) {
            parts.push({ t: "var", name: variable.name, quoted: true });
            i = variable.next;
            continue;
          }
        }
        literal(c, true);
        i++;
      }
      if (!closed) throw new ShellSyntaxError('missing closing `"`');
      // `""` is one empty word, so the quoted run has to leave a part behind even when it is empty.
      if (parts.length === before) literal("", true);
      continue;
    }

    if (ch === "$") {
      begin();
      const variable = readVariable(line, i);
      if (variable) {
        parts.push({ t: "var", name: variable.name, quoted: false });
        i = variable.next;
        continue;
      }
      literal("$", false);
      i++;
      continue;
    }

    if (ch === "\\") {
      begin();
      const next = line[i + 1];
      if (next === undefined) {
        literal("\\", true);
        i++;
        continue;
      }
      if (next === "\n") {
        i += 2;
        continue;
      }
      literal(next, true);
      i += 2;
      continue;
    }

    begin();
    literal(ch, false);
    i++;
  }

  endWord();
  return tokens;
}

/**
 * Group the tokens into the commands of the line: one item per `;`, `&&` or `||`, each item a list of
 * pipeline stages, each stage a list of words and a list of redirections.
 */
function parse(tokens) {
  const items = [];
  let at = 0;
  let separator = null;

  for (;;) {
    const stages = [];
    for (;;) {
      const stage = { words: [], redirs: [] };
      while (at < tokens.length && tokens[at].kind !== "op") {
        const token = tokens[at];
        if (token.kind === "redir") {
          if (token.op === "2>&1") {
            stage.redirs.push({ op: token.op });
            at++;
            continue;
          }
          const target = tokens[at + 1];
          if (!target || target.kind !== "word") {
            throw new ShellSyntaxError("missing target for `" + token.op + "`");
          }
          stage.redirs.push({ op: token.op, target });
          at += 2;
          continue;
        }
        stage.words.push(token);
        at++;
      }
      if (stage.words.length === 0 && stage.redirs.length === 0) {
        if (stages.length > 0) throw new ShellSyntaxError("unexpected `|`");
        break;
      }
      stages.push(stage);
      if (at < tokens.length && tokens[at].op === "|") {
        at++;
        continue;
      }
      break;
    }

    if (stages.length === 0) {
      if (at < tokens.length) throw new ShellSyntaxError("unexpected `" + tokens[at].op + "`");
      if (separator === "&&" || separator === "||") {
        throw new ShellSyntaxError("unexpected end of line after `" + separator + "`");
      }
      break;
    }

    items.push({ separator, stages });

    if (at < tokens.length) {
      const token = tokens[at];
      if (token.kind !== "op" || token.op === "|") {
        throw new ShellSyntaxError("unexpected `" + (token.op || "word") + "`");
      }
      separator = token.op;
      at++;
      continue;
    }
    break;
  }

  return items;
}

// ---------------------------------------------------------------------------------------------
// Globs

function segmentHasGlob(segment) {
  for (let i = 0; i < segment.text.length; i++) {
    const ch = segment.text[i];
    if (segment.mask[i] !== "q" && (ch === "*" || ch === "?" || ch === "[")) return true;
  }
  return false;
}

function wordHasGlob(word) {
  for (let i = 0; i < word.text.length; i++) {
    const ch = word.text[i];
    if (word.mask[i] !== "q" && (ch === "*" || ch === "?" || ch === "[")) return true;
  }
  return false;
}

/**
 * One path segment as a regular expression: `*` and `?` only where they were not quoted, a bracket
 * expression copied through, everything else escaped. A leading `.` needs a literal `.`, as in sh.
 */
function segmentPattern(segment) {
  const { text, mask } = segment;
  const allowDot = text[0] === ".";
  let body = allowDot ? "" : "(?!\\.)";
  let i = 0;
  while (i < text.length) {
    const ch = text[i];
    const active = mask[i] !== "q";
    if (active && ch === "*") {
      while (i + 1 < text.length && mask[i + 1] !== "q" && text[i + 1] === "*") i++;
      body += "[^/]*";
      i++;
      continue;
    }
    if (active && ch === "?") {
      body += "[^/]";
      i++;
      continue;
    }
    if (active && ch === "[") {
      let k = i + 1;
      let negated = false;
      if (text[k] === "!" || text[k] === "^") {
        negated = true;
        k++;
      }
      let cls = "";
      let empty = true;
      while (k < text.length && !(text[k] === "]" && !empty)) {
        const inner = text[k];
        empty = false;
        if (inner === "\\" || inner === "]" || inner === "^") cls += "\\" + inner;
        else cls += inner;
        k++;
      }
      if (k >= text.length) {
        // No closing `]`: a literal bracket.
        body += "\\[";
        i++;
        continue;
      }
      body += "[" + (negated ? "^" : "") + cls + "]";
      i = k + 1;
      continue;
    }
    body += escapeRegExpChar(ch);
    i++;
  }
  return new RegExp("^" + body + "$");
}

/**
 * Expand one pathname against the tree. The user's own text is kept as typed (so `../*.js` prints
 * `../a.js`, not an absolute path) and matching names are substituted into it; unmatched literal
 * segments are walked as written and only a pattern segment has to list a directory. An empty answer
 * means "no match" and the caller keeps the word as typed.
 */
function expandGlob(tree, cwd, word) {
  const segments = [];
  let text = "";
  let mask = "";
  for (let i = 0; i < word.text.length; i++) {
    if (word.text[i] === "/") {
      segments.push({ text, mask });
      text = "";
      mask = "";
      continue;
    }
    text += word.text[i];
    mask += word.mask[i];
  }
  segments.push({ text, mask });

  const absolute = word.text.startsWith("/");
  let candidates = [{ typed: absolute ? "/" : "", dir: absolute ? "/" : cwd }];

  for (const segment of segments) {
    if (segment.text === "") continue;
    const pattern = segmentHasGlob(segment) ? segmentPattern(segment) : null;
    const next = [];
    for (const candidate of candidates) {
      if (!pattern) {
        next.push({ typed: joinOut(candidate.typed, segment.text), dir: joinAbs(candidate.dir, segment.text) });
        continue;
      }
      let listing = null;
      try {
        listing = tree.list(candidate.dir);
      } catch {
        listing = null;
      }
      if (!Array.isArray(listing)) continue;
      for (const entry of listing) {
        if (!entry || typeof entry.name !== "string") continue;
        if (!pattern.test(entry.name)) continue;
        next.push({ typed: joinOut(candidate.typed, entry.name), dir: joinAbs(candidate.dir, entry.name) });
      }
    }
    candidates = next;
    if (candidates.length === 0) return [];
  }

  const answers = [];
  const trailingSlash = word.text.endsWith("/");
  for (const candidate of candidates) {
    if (candidate.typed === "") continue;
    answers.push(trailingSlash ? candidate.typed + "/" : candidate.typed);
  }
  answers.sort();
  return answers;
}

// ---------------------------------------------------------------------------------------------

/**
 * createShell({ engine, tree, env, cwd }) -> { run, complete, cwd, env, history, exited, exitCode }
 */
export function createShell({ engine, tree, env, cwd } = {}) {
  if (!engine || typeof engine.run !== "function") {
    throw new TypeError("createShell needs an engine with run(argv, io)");
  }
  if (!tree || typeof tree.read !== "function") {
    throw new TypeError("createShell needs a Tree");
  }

  const state = {
    cwd: normalise(typeof cwd === "string" && cwd !== "" ? cwd : "/"),
    env: { HOME: "/", ...(env || {}) },
    status: 0,
    exited: false,
    exitCode: 0,
    history: [],
  };
  if (!state.env.HOME) state.env.HOME = "/";
  state.env.PWD = state.cwd;

  // --------------------------------------------------------------------------- tree, defensively
  // Nothing a tree does may throw past `run()`: a fake tree, a real one over an OPFS queue that has
  // not flushed, and a tree that simply answers null all have to come out as a message and a code.

  function safeRead(path) {
    try {
      return toBytes(tree.read(path));
    } catch {
      return null;
    }
  }

  function safeStat(path) {
    try {
      const stat = tree.stat(path);
      return stat && typeof stat === "object" ? stat : null;
    } catch {
      return null;
    }
  }

  function safeList(path) {
    try {
      const listing = tree.list(path);
      return Array.isArray(listing) ? listing : null;
    } catch {
      return null;
    }
  }

  function safeWrite(path, bytes) {
    try {
      return tree.write(path, bytes) !== false;
    } catch {
      return false;
    }
  }

  // --------------------------------------------------------------------------- expansion

  function lookup(name) {
    if (name === "?") return String(state.status);
    if (name === "PWD") return state.cwd;
    if (name === "HOME") return state.env.HOME || "/";
    // A page has no pid, no arguments and no `$!`, so those expand to nothing rather than to a lie.
    if (name === "$" || name === "!" || name === "@" || name === "*" || /^[0-9]+$/.test(name)) return "";
    const value = state.env[name];
    return value == null ? "" : String(value);
  }

  /**
   * Expand the words of one stage: part by part, keeping a mask that marks each character as
   * glob-eligible ("u", unquoted) or literal ("q", from a quote or a backslash). A word that is only
   * an unquoted variable and comes out empty disappears, as in sh; `""` stays as an empty argument.
   */
  function expandWords(words) {
    const expanded = [];
    for (const word of words) {
      let text = "";
      const mask = [];
      let quoted = false;
      for (const part of word.parts) {
        const piece = part.t === "lit" ? part.text : lookup(part.name);
        if (part.quoted) quoted = true;
        text += piece;
        for (let i = 0; i < piece.length; i++) mask.push(part.quoted ? "q" : "u");
      }
      if (text === "" && !quoted) continue;
      if (text[0] === "~" && mask[0] === "u" && (text.length === 1 || text[1] === "/")) {
        // `~` is the tree's root, so it becomes the root's own path.
        if (text.length === 1) {
          text = "/";
        } else {
          text = "/" + text.slice(2);
          mask.splice(0, 2, "u");
        }
      }
      expanded.push({ text, mask: mask.join("") });
    }
    return expanded;
  }

  function takeAssignment(word) {
    const eq = word.text.indexOf("=");
    if (eq <= 0) return null;
    const name = word.text.slice(0, eq);
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) return null;
    for (let i = 0; i < eq; i++) if (word.mask[i] !== "u") return null;
    return { name, value: word.text.slice(eq + 1) };
  }

  function commandEnv(assignments) {
    const out = { ...state.env, PWD: state.cwd };
    for (const assignment of assignments) out[assignment.name] = assignment.value;
    return out;
  }

  // --------------------------------------------------------------------------- redirections

  function makeFile(path, append) {
    return { path, append, chunks: [] };
  }

  /**
   * Write one redirect target. `>>` reads the old bytes first: a tree write is a whole file, and the
   * page's queue has no append.
   */
  function flushFile(file, report) {
    const chunks = file.append ? [safeRead(file.path) || new Uint8Array(0), ...file.chunks] : file.chunks;
    const bytes = concatBytes(chunks);
    if (!safeWrite(file.path, bytes)) report("sh: " + file.path + ": Permission denied\n");
  }

  // --------------------------------------------------------------------------- stages

  function expandRedirTarget(word) {
    const expanded = expandWords([word]);
    if (expanded.length !== 1) {
      throw new ShellSyntaxError("missing target for a redirection");
    }
    return expanded[0].text;
  }

  /**
   * Run one stage: expand its words and globs, apply its redirections, then hand it to a builtin or to
   * the engine. Returns the code and the bytes its stdout produced, which is the next stage's stdin.
   * Every failure inside answers a message and a code, never a throw.
   */
  async function execStage(stage, stdin, last, callbacks) {
    const empty = new Uint8Array(0);

    let words;
    try {
      words = expandWords(stage.words);
    } catch (error) {
      callbacks.onStderr("sh: syntax error: " + message(error) + "\n");
      return { code: 2, stdout: empty };
    }

    // Leading `NAME=value` words, in the order sh reads them: they belong to this command only, and
    // to the shell itself when there is no command.
    const assignments = [];
    let first = 0;
    while (first < words.length) {
      const assignment = takeAssignment(words[first]);
      if (!assignment) break;
      assignments.push(assignment);
      first++;
    }

    const argv = [];
    for (let i = first; i < words.length; i++) {
      const word = words[i];
      if (wordHasGlob(word)) {
        const matches = expandGlob(tree, state.cwd, word);
        if (matches.length > 0) {
          for (const match of matches) argv.push(match);
          continue;
        }
      }
      argv.push(word.text);
    }

    // Destinations, resolved left to right, so that `>f 2>&1` sends both to `f` while `2>&1 >f`
    // sends stderr where stdout used to go. `stream: "out"` on the error destination marks a `2>&1`
    // that points at stdout rather than at the panel.
    let outDest = { stream: "out", panel: last, file: null };
    let errDest = { stream: "err", panel: true, file: null };
    const files = [];
    let input = stdin;

    for (const redirection of stage.redirs) {
      if (redirection.op === "2>&1") {
        errDest = { ...outDest };
        continue;
      }
      let target;
      try {
        target = expandRedirTarget(redirection.target);
      } catch (error) {
        callbacks.onStderr("sh: syntax error: " + message(error) + "\n");
        return { code: 2, stdout: empty };
      }
      const path = toTreePath(state.cwd, target);
      if (!isInsideRoot(path)) {
        callbacks.onStderr("sh: " + target + ": Permission denied\n");
        return { code: 1, stdout: empty };
      }
      if (redirection.op === "<") {
        const bytes = safeRead(path);
        if (bytes == null) {
          callbacks.onStderr("sh: " + target + ": No such file or directory\n");
          return { code: 1, stdout: empty };
        }
        input = bytes;
        continue;
      }
      if (redirection.op === "2>" || redirection.op === "2>>") {
        const file = makeFile(path, redirection.op === "2>>");
        files.push(file);
        errDest = { stream: "err", panel: false, file };
        continue;
      }
      const file = makeFile(path, redirection.op === ">>");
      files.push(file);
      outDest = { stream: "out", panel: false, file };
    }

    const pipeChunks = [];
    const emitOut = (text) => {
      if (text === "" || text == null) return;
      const value = String(text);
      if (outDest.file) outDest.file.chunks.push(encoder.encode(value));
      else pipeChunks.push(encoder.encode(value));
      if (outDest.panel) callbacks.onStdout(value);
    };
    const emitErr = (text) => {
      if (text === "" || text == null) return;
      const value = String(text);
      if (errDest.file) errDest.file.chunks.push(encoder.encode(value));
      else if (errDest.stream === "out") pipeChunks.push(encoder.encode(value));
      if (errDest.panel) {
        if (errDest.stream === "out") callbacks.onStdout(value);
        else callbacks.onStderr(value);
      }
    };

    // sh opens its redirections before it runs the command, so `>` truncates and `>>` creates even if
    // the command then fails, and a target that cannot be written stops the command from running.
    for (const file of files) {
      const opened = file.append
        ? safeWrite(file.path, safeRead(file.path) || new Uint8Array(0))
        : safeWrite(file.path, new Uint8Array(0));
      if (!opened) {
        callbacks.onStderr("sh: " + file.path + ": Permission denied\n");
        return { code: 1, stdout: empty };
      }
    }

    const command = argv.length === 0 ? null : argv[0];
    let code = 0;

    if (command === null) {
      // Redirections with no command: the files are already created, and the assignments persist.
      for (const assignment of assignments) state.env[assignment.name] = assignment.value;
      return { code: 0, stdout: empty };
    }

    const context = {
      args: argv.slice(1),
      assignments,
      input,
      callbacks,
      emitOut,
      emitErr,
    };

    try {
      if (BUILTIN_SET.has(command)) code = await runBuiltin(command, context);
      else code = await runApplet(command, context);
    } catch (error) {
      emitErr("sh: " + command + ": " + message(error) + "\n");
      code = 1;
    }

    for (const file of files) if (file.chunks.length > 0) flushFile(file, callbacks.onStderr);

    return { code, stdout: concatBytes(pipeChunks) };
  }

  function message(error) {
    if (error && typeof error.message === "string" && error.message !== "") return error.message;
    return String(error);
  }

  /**
   * One pipeline, stage by stage - and that is the whole design, not an implementation detail: a page
   * has one thread and preview1 has no fork, so there is no way to keep two wasm instances alive and
   * pass bytes between them. A real pipe pair would also be the only way to tell a producer that its
   * reader has stopped.
   *
   * What it costs: a stage's stdout is buffered whole before the next stage starts, so nothing shows
   * while the producer runs; `yes | head -1` collects `yes`'s 8 MiB cap instead of stopping it after
   * one line; and a command that would block on a full pipe cannot block here, because nobody writes
   * until the writer has already exited. For the applets a page can actually run - `ls`, `cat`,
   * `grep -n`, `sort`, `wc` - the difference is latency and memory, not output.
   */
  async function execPipeline(stages, stdin, callbacks) {
    let code = 0;
    let input = stdin;
    for (let i = 0; i < stages.length; i++) {
      const result = await execStage(stages[i], input, i === stages.length - 1, callbacks);
      code = result.code;
      input = result.stdout;
      if (state.exited) break;
    }
    return code;
  }

  // --------------------------------------------------------------------------- the engine

  async function runApplet(name, context) {
    const applets = engine.applets;
    if (Array.isArray(applets) && !applets.includes(name)) {
      // The module is loaded and does not list the name, so the answer is sh's own 127 rather than a
      // wasm instance that would only trap.
      context.emitErr("sh: " + name + ": not found\n");
      return 127;
    }

    let sawStdout = false;
    let sawStderr = false;
    let result;
    try {
      result = await engine.run([name, ...context.args], {
        tree,
        cwd: state.cwd,
        env: commandEnv(context.assignments),
        stdin: context.input ?? null,
        onStdout: (text) => {
          sawStdout = true;
          context.emitOut(String(text));
        },
        onStderr: (text) => {
          sawStderr = true;
          context.emitErr(String(text));
        },
      });
    } catch (error) {
      context.emitErr("sh: " + name + ": " + message(error) + "\n");
      return 126;
    }

    // An engine that answers in one piece instead of streaming: use what it returned, once. A
    // streaming engine has already delivered these bytes and is not printed twice.
    if (!sawStdout && result && typeof result.stdout === "string" && result.stdout !== "") {
      context.emitOut(result.stdout);
    }
    if (!sawStderr && result && typeof result.stderr === "string" && result.stderr !== "") {
      context.emitErr(result.stderr);
    }

    return result && typeof result.code === "number" ? result.code : 0;
  }

  // --------------------------------------------------------------------------- builtins

  function runBuiltin(name, context) {
    const { args, emitOut, emitErr } = context;
    switch (name) {
      case "pwd":
        emitOut(state.cwd + "\n");
        return 0;

      case "cd":
        return builtinCd(args, emitOut, emitErr);

      case "exit": {
        let code = state.status;
        if (args.length > 0) {
          if (!/^-?[0-9]+$/.test(args[0])) {
            emitErr("sh: exit: " + args[0] + ": numeric argument required\n");
            code = 2;
          } else {
            code = Number(args[0]) & 0xff;
          }
        }
        state.exited = true;
        state.exitCode = code;
        return code;
      }

      case "export": {
        if (args.length === 0) {
          for (const key of Object.keys(state.env).sort()) emitOut("export " + key + "=" + quote(state.env[key]) + "\n");
          return 0;
        }
        let code = 0;
        for (const arg of args) {
          const eq = arg.indexOf("=");
          const key = eq < 0 ? arg : arg.slice(0, eq);
          if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) {
            emitErr("sh: export: " + key + ": not a valid identifier\n");
            code = 1;
            continue;
          }
          // There are no local variables here: every name is in the environment already, so `export
          // NAME` on its own only has to make sure the name exists.
          if (eq >= 0) state.env[key] = arg.slice(eq + 1);
          else if (!(key in state.env)) state.env[key] = "";
        }
        return code;
      }

      case "unset": {
        for (const arg of args) delete state.env[arg];
        return 0;
      }

      case "help": {
        emitOut("builtins: " + BUILTINS.join(" ") + "\n");
        const applets = Array.isArray(engine.applets) ? engine.applets.slice().sort() : [];
        if (applets.length === 0) {
          emitOut("applets: none listed yet - the busybox module has not been fetched\n");
        } else {
          emitOut("applets (" + applets.length + "):\n");
          let line = "";
          for (const applet of applets) {
            const piece = (line === "" ? "  " : " ") + applet;
            if ((line + piece).length > 78) {
              emitOut(line + "\n");
              line = "  " + applet;
            } else {
              line += piece;
            }
          }
          if (line !== "") emitOut(line + "\n");
        }
        emitOut("a pipeline runs one stage after another: `a | b` finishes a before b starts\n");
        return 0;
      }

      case "history": {
        const width = String(state.history.length).length;
        state.history.forEach((entry, index) => {
          emitOut(String(index + 1).padStart(width) + "  " + entry + "\n");
        });
        return 0;
      }

      case "clear": {
        if (typeof context.callbacks.onClear === "function") context.callbacks.onClear();
        else emitOut("\x1b[2J\x1b[H");
        return 0;
      }

      default:
        emitErr("sh: " + name + ": not found\n");
        return 127;
    }
  }

  function quote(value) {
    return "'" + String(value).replace(/'/g, "'\\''") + "'";
  }

  function builtinCd(args, emitOut, emitErr) {
    if (args.length > 1) {
      emitErr("sh: cd: too many arguments\n");
      return 1;
    }
    let target = args[0];
    let echo = false;
    if (target === undefined) {
      target = state.env.HOME || "/";
    } else if (target === "-") {
      if (!state.env.OLDPWD) {
        emitErr("sh: cd: OLDPWD not set\n");
        return 1;
      }
      target = state.env.OLDPWD;
      echo = true;
    }
    const path = toTreePath(state.cwd, target);
    if (!isInsideRoot(path)) {
      emitErr("sh: cd: " + target + ": Permission denied\n");
      return 1;
    }
    const stat = safeStat(path);
    if (stat == null) {
      emitErr("sh: cd: " + target + ": No such file or directory\n");
      return 1;
    }
    if (stat.kind !== "directory") {
      emitErr("sh: cd: " + target + ": Not a directory\n");
      return 1;
    }
    state.env.OLDPWD = state.cwd;
    state.cwd = path;
    state.env.PWD = path;
    if (echo) emitOut(path + "\n");
    return 0;
  }

  // --------------------------------------------------------------------------- run

  async function run(line, io) {
    const callbacks = {
      onStdout: typeof io?.onStdout === "function" ? io.onStdout : () => {},
      onStderr: typeof io?.onStderr === "function" ? io.onStderr : () => {},
      onClear: typeof io?.onClear === "function" ? io.onClear : null,
    };
    const text = typeof line === "string" ? line : String(line ?? "");
    if (text.trim() !== "") state.history.push(text);

    let items;
    try {
      items = parse(tokenize(text));
    } catch (error) {
      const detail = error instanceof ShellSyntaxError ? "syntax error: " + error.message : message(error);
      callbacks.onStderr("sh: " + detail + "\n");
      state.status = 2;
      return { code: 2 };
    }

    const stdin = toBytes(io?.stdin);
    let code = state.status;

    try {
      for (const item of items) {
        if (item.separator === "&&" && code !== 0) continue;
        if (item.separator === "||" && code === 0) continue;
        code = await execPipeline(item.stages, stdin, callbacks);
        state.status = code;
        if (state.exited) break;
      }
    } catch (error) {
      // A shell that throws has taken the page's prompt with it, so there is no case for letting one
      // through: an internal failure is a message and a code, like every other failure here.
      callbacks.onStderr("sh: internal error: " + message(error) + "\n");
      code = 1;
      state.status = code;
    }

    return { code };
  }

  // --------------------------------------------------------------------------- completion

  /**
   * What could replace the word at `cursor`. `from` is where the replacement starts - past an opening
   * quote, so that completing `cat "my fi` keeps the quote the user typed - and `options` holds the
   * names under that word, plus the builtins and the applets the caller passed in, when the word is
   * where a command name goes. Directories carry a trailing `/`; the list is sorted and deduplicated.
   */
  function complete(line, cursor) {
    const source = typeof line === "string" ? line : String(line ?? "");
    const at = Math.max(0, Math.min(typeof cursor === "number" ? cursor : source.length, source.length));
    try {
      let index = 0;
      let quote = null;
      let wordStart = -1;
      let words = 0;
      let afterRedirection = false;

      const endWord = () => {
        if (wordStart >= 0) {
          words++;
          wordStart = -1;
        }
      };

      while (index < at) {
        const ch = source[index];
        if (quote) {
          if (ch === "\\" && quote === '"') {
            index += 2;
            continue;
          }
          if (ch === quote) {
            quote = null;
            index++;
            continue;
          }
          index++;
          continue;
        }
        if (ch === "\\") {
          if (wordStart < 0) wordStart = index;
          index += 2;
          continue;
        }
        if (ch === "'" || ch === '"') {
          if (wordStart < 0) wordStart = index;
          quote = ch;
          index++;
          continue;
        }
        if (ch === " " || ch === "\t" || ch === "\n") {
          endWord();
          afterRedirection = false;
          index++;
          continue;
        }
        if (ch === ";" || ch === "|") {
          endWord();
          words = 0;
          afterRedirection = false;
          index += ch === "|" && source[index + 1] === "|" ? 2 : 1;
          continue;
        }
        if (ch === "&") {
          endWord();
          words = 0;
          afterRedirection = false;
          index += source[index + 1] === "&" ? 2 : 1;
          continue;
        }
        if (ch === "<" || ch === ">") {
          endWord();
          afterRedirection = true;
          index++;
          if (source[index] === ">" || source[index] === "&") index++;
          continue;
        }
        if (wordStart < 0) wordStart = index;
        index++;
      }

      let from = wordStart >= 0 ? wordStart : at;
      let typed = wordStart >= 0 ? source.slice(wordStart, at) : "";
      if (quote && (typed[0] === "'" || typed[0] === '"')) {
        typed = typed.slice(1);
        from += 1;
      }
      // A backslash-escaped character is the character itself for the purpose of matching.
      const prefix = typed.replace(/\\(.)/g, "$1");

      const slash = prefix.lastIndexOf("/");
      const dirText = slash >= 0 ? prefix.slice(0, slash + 1) : "";
      const base = slash >= 0 ? prefix.slice(slash + 1) : prefix;
      const options = [];

      const dir = dirText === "" ? state.cwd : toTreePath(state.cwd, dirText);
      const listing = isInsideRoot(dir) ? safeList(dir) : null;
      if (listing) {
        if (base.startsWith(".")) options.push(dirText + ".", dirText + "..");
        for (const entry of listing) {
          if (!entry || typeof entry.name !== "string") continue;
          if (entry.name.startsWith(".") && !base.startsWith(".")) continue;
          if (!entry.name.startsWith(base)) continue;
          options.push(dirText + entry.name + (entry.kind === "directory" ? "/" : ""));
        }
      }

      if (words === 0 && !afterRedirection && dirText === "") {
        const applets = Array.isArray(engine.applets) ? engine.applets : [];
        for (const applet of applets) {
          if (typeof applet === "string" && applet.startsWith(base)) options.push(applet);
        }
        for (const builtin of BUILTINS) {
          if (builtin.startsWith(base)) options.push(builtin);
        }
      }

      return { from, options: [...new Set(options)].sort() };
    } catch {
      return { from: at, options: [] };
    }
  }

  return {
    run,
    complete,
    get cwd() {
      return state.cwd;
    },
    get env() {
      return state.env;
    },
    get history() {
      return state.history;
    },
    get exited() {
      return state.exited;
    },
    get exitCode() {
      return state.exitCode;
    },
  };
}
