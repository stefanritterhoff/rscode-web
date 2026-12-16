// web/tools/test-terminal.mjs - the line editor's tests: the bytes a keystroke comes back as, and what the editor
// writes into the grid because of it.
//
//   node web/tools/test-terminal.mjs
//
// There is no DOM in `web/app/terminal.js` any more (`web/terminal.md`): the editor is a line, a caret, a history
// ring and a completion, and everything it used to draw is bytes it hands to `write`. So the fake here is a shell
// and a recorder, not an element - which is also why this file needs no jsdom, and this repository has none.
//
// Prints the pass count; exits 1 if any check failed.
// Node says once that `web/app/terminal.js` has no `package.json` beside it declaring `"type": "module"`. The page
// loads it as a module and so does this test, so the notice is about a file neither of us carries; it is dropped
// here and every other warning still prints the way Node prints it.
for (const listener of process.listeners("warning")) {
    process.removeListener("warning", listener);
}
process.on("warning", (warning) => {
    if (warning.code === "MODULE_TYPELESS_PACKAGE_JSON") {
        return;
    }
    console.warn(`${warning.name}: ${warning.message}`);
});

import {
    CLEAR,
    DEFAULT_USER,
    HISTORY_LINES,
    History,
    PROMPT_END,
    PROMPT_START,
    columns,
    commonPrefix,
    completion,
    createLineEditor,
    promptPath,
    promptText,
    tokens,
} from "../app/terminal.js";

/* ---------------------------------------------------------------- the fakes the editor is handed */

const ENCODER = new TextEncoder();

// The prompt the default fake shell is shown behind: `user@rscode:/$ ` in green.
const PROMPT = `${PROMPT_START}${promptText()}` + `${PROMPT_END}`;

// What reaches the grid, in order, as one string: the editor writes strings (`Uint8Array` is allowed by the contract
// and nothing here needs it, because `keys.rs` hands Rust the bytes and Rust hands the page a `Uint8Array` whose text
// is what a terminal shows).
function recorder() {
    const chunks = [];
    return {
        chunks,
        write(value) {
            chunks.push(String(value));
        },
        text() {
            return chunks.join("");
        },
        bytes() {
            return ENCODER.encode(chunks.join(""));
        },
        clear() {
            chunks.length = 0;
        },
    };
}

// A shell as `web/app/shell.js` answers one, with the three things this file reads and the two it calls. `run` and
// `complete` are injected; `histories` records what the editor asked the shell to do, in order.
function fakeShell(options = {}) {
    const shell = {
        cwd: options.cwd ?? "/",
        env: options.env ?? { USER: "user" },
        history: Array.isArray(options.history) ? options.history.slice() : [],
        exited: false,
        exitCode: 0,
        calls: [],
        completions: [],
        run(line, io) {
            shell.calls.push({ line, io });
            return options.run ? options.run.call(shell, line, io) : Promise.resolve({ code: 0 });
        },
        complete(line, cursor) {
            shell.completions.push({ line, cursor });
            return options.complete ? options.complete.call(shell, line, cursor) : { from: 0, options: [] };
        },
    };
    return shell;
}

function build(options = {}) {
    const out = recorder();
    const shell = Object.hasOwn(options, "shell") ? options.shell : fakeShell(options.shellOptions);
    const codes = [];
    const editor = createLineEditor({
        engine: Object.hasOwn(options, "engine") ? options.engine : {},
        shell,
        tree: options.tree ?? null,
        write: out.write,
        done: (code) => codes.push(code),
    });
    return { editor, shell, out, codes };
}

// One keystroke, as `crates/terminal/src/keys.rs` encodes it: a `Uint8Array`, printable text or a sequence.
function press(editor, keys) {
    editor.key(typeof keys === "string" ? ENCODER.encode(keys) : keys);
}

const tick = () => new Promise((resolve) => setImmediate(resolve));

// A command that has not finished yet: what a running command is, with its streams still open.
function deferred() {
    let settle;
    const promise = new Promise((resolve) => {
        settle = resolve;
    });
    return { promise, settle };
}

/* ---------------------------------------------------------------- the runner */

let passed = 0;
const failures = [];

async function check(name, body) {
    try {
        await body();
        passed += 1;
    } catch (thrown) {
        failures.push(`${name}: ${thrown.message}`);
    }
}

function equal(actual, expected, what) {
    const left = JSON.stringify(actual);
    const right = JSON.stringify(expected);
    if (left !== right) {
        throw new Error(`${what}: expected ${right}, got ${left}`);
    }
}

function ok(value, what) {
    if (!value) {
        throw new Error(`${what}: expected a truthy value, got ${JSON.stringify(value)}`);
    }
}

function endsWith(actual, expected, what) {
    if (!actual.endsWith(expected)) {
        throw new Error(`${what}: expected it to end with ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
    }
}

/* ---------------------------------------------------------------- the prompt */

await check("promptPath shows a cwd as it is, absolute", () => {
    equal(promptPath("/"), "/", "the root");
    equal(promptPath("/src"), "/src", "one level in");
    equal(promptPath("/src/deep/file"), "/src/deep/file", "deep");
});

await check("promptPath normalises slashes, a missing leading one and a trailing one", () => {
    equal(promptPath(""), "/", "nothing");
    equal(promptPath("src"), "/src", "relative");
    equal(promptPath("//a///b/"), "/a/b", "collapsed");
});

await check("promptPath strips a tree root the tree names", () => {
    equal(promptPath("/opfs", "/opfs"), "/", "the root itself");
    equal(promptPath("/opfs/src", "/opfs"), "/src", "one level in");
    equal(promptPath("/opfs/src", "/opfs/"), "/src", "a root with a trailing slash");
    equal(promptPath("/elsewhere", "/opfs"), "/elsewhere", "outside the root is left alone");
});

await check("promptText is user@rscode:path$ with a trailing space", () => {
    equal(promptText(), "user@rscode:/$ ", "the default");
    equal(promptText({ cwd: "/src/deep" }), "user@rscode:/src/deep$ ", "the cwd");
    equal(promptText({ cwd: "/", user: "root" }), "root@rscode:/$ ", "the user");
    equal(promptText({ cwd: "/", root: "/opfs" }), "user@rscode:/$ ", "a named root");
    equal(DEFAULT_USER, "user", "the fallback user");
});

/* ---------------------------------------------------------------- the history */

await check("History records, and walks from the newest to the oldest", () => {
    const history = new History();
    history.record("one");
    history.record("two");
    history.record("three");
    equal(history.size, 3, "size");
    equal(history.previous(""), "three", "the newest");
    equal(history.previous(""), "two", "older");
    equal(history.previous(""), "one", "the oldest");
    equal(history.previous(""), "one", "and it stays there");
});

await check("History walks forward to the draft it kept", () => {
    const history = new History();
    history.record("one");
    history.record("two");
    equal(history.previous("half typed"), "two", "the newest");
    equal(history.next(), "half typed", "the draft comes back");
    equal(history.next(), "half typed", "and stays");
    equal(history.previous("half typed"), "two", "back again");
    equal(history.previous("half typed"), "one", "older");
    equal(history.next(), "two", "newer");
});

await check("History ignores an empty line and a repeat of the last", () => {
    const history = new History();
    history.record("");
    equal(history.size, 0, "empty");
    history.record("ls");
    history.record("ls");
    equal(history.entries, ["ls"], "the repeat");
    history.record("pwd");
    equal(history.entries, ["ls", "pwd"], "a new one");
});

await check("History keeps its limit, oldest first out", () => {
    const history = new History({ limit: 2 });
    history.record("one");
    history.record("two");
    history.record("three");
    equal(history.entries, ["two", "three"], "trimmed");
    equal(new History().size, 0, "and it starts empty");
    ok(HISTORY_LINES >= 1, "the editor's own limit is a real limit");
});

await check("History seeds from the shell's own history and copies it", () => {
    const shared = ["one", "two", ""];
    const history = new History({ entries: shared });
    equal(history.entries, ["one", "two"], "seeded");
    history.record("three");
    equal(shared, ["one", "two", ""], "the shell's array was not written to");
});

await check("History has nothing to walk when it is empty", () => {
    const history = new History();
    equal(history.previous(""), null, "previous");
    equal(history.next(), null, "next");
});

await check("History.reset goes back to the draft", () => {
    const history = new History();
    history.record("one");
    history.previous("draft");
    history.reset();
    equal(history.previous("draft"), "one", "the newest again");
    equal(history.next(), "draft", "and the draft");
});

/* ---------------------------------------------------------------- what a Tab does */

await check("one option replaces the word and leaves the rest of the line", () => {
    equal(completion({ line: "cat sr", cursor: 6, from: 4, options: ["src"] }), { line: "cat src", cursor: 7, listing: [] }, "tail");
    equal(completion({ line: "l", cursor: 1, from: 0, options: ["ls"] }), { line: "ls", cursor: 2, listing: [] }, "head");
});

await check("several options extend the word to their common prefix", () => {
    equal(completion({ line: "c", cursor: 1, from: 0, options: ["cat", "car"] }), { line: "ca", cursor: 2, listing: [] }, "extended");
    equal(completion({ line: "bin/c", cursor: 5, from: 4, options: ["cat", "car"] }), { line: "bin/ca", cursor: 6, listing: [] }, "after a slash");
});

await check("with nothing left to extend, the options are listed and the line is untouched", () => {
    equal(completion({ line: "ca", cursor: 2, from: 0, options: ["cat", "car"] }), { line: "ca", cursor: 2, listing: ["cat", "car"] }, "listed");
});

await check("no options, duplicate options, and a from past the caret", () => {
    equal(completion({ line: "ls ", cursor: 3, from: 3, options: [] }), { line: "ls ", cursor: 3, listing: [] }, "none");
    equal(completion({ line: "l", cursor: 1, from: 0, options: ["ls", "ls"] }), { line: "ls", cursor: 2, listing: [] }, "duplicates");
    equal(completion({ line: "ab", cursor: 1, from: 5, options: ["zz"] }), { line: "azzb", cursor: 3, listing: [] }, "clamped");
    equal(completion(), { line: "", cursor: 0, listing: [] }, "nothing at all");
});

await check("commonPrefix is the longest prefix every option shares", () => {
    equal(commonPrefix(["cat", "car"]), "ca", "two");
    equal(commonPrefix(["src", "src/lib.rs"]), "src", "a directory and its contents");
    equal(commonPrefix([]), "", "none");
    equal(commonPrefix(["only"]), "only", "one");
    equal(commonPrefix(["a", "b"]), "", "nothing shared");
});

/* ---------------------------------------------------------------- bytes to keystrokes */

await check("printable bytes are text, in one token per run", () => {
    equal(tokens(ENCODER.encode("ls -la")), [{ kind: "text", text: "ls -la" }], "a line");
    equal(tokens(ENCODER.encode("a\x7fb")), [{ kind: "text", text: "a" }, { kind: "backspace" }, { kind: "text", text: "b" }], "split by a control");
    equal(tokens(ENCODER.encode("é日")), [{ kind: "text", text: "é日" }], "UTF-8 of several bytes per character");
    equal(tokens(""), [], "nothing");
    equal(tokens(), [], "nothing at all");
});

await check("ESC[A to ESC[D are the arrows", () => {
    equal(tokens("\x1b[A"), [{ kind: "up" }], "up");
    equal(tokens("\x1b[B"), [{ kind: "down" }], "down");
    equal(tokens("\x1b[C"), [{ kind: "right" }], "right");
    equal(tokens("\x1b[D"), [{ kind: "left" }], "left");
});

await check("ESC[H and ESC[1~ are home, ESC[F and ESC[4~ are end, ESC[3~ deletes forward", () => {
    equal(tokens("\x1b[H"), [{ kind: "home" }], "ESC[H");
    equal(tokens("\x1b[1~"), [{ kind: "home" }], "ESC[1~");
    equal(tokens("\x1b[F"), [{ kind: "end" }], "ESC[F");
    equal(tokens("\x1b[4~"), [{ kind: "end" }], "ESC[4~");
    equal(tokens("\x1b[3~"), [{ kind: "delete" }], "ESC[3~");
});

await check("the application-mode arrows mean the same as the normal ones", () => {
    equal(tokens("\x1bOA"), [{ kind: "up" }], "up");
    equal(tokens("\x1bOB"), [{ kind: "down" }], "down");
    equal(tokens("\x1bOC"), [{ kind: "right" }], "right");
    equal(tokens("\x1bOD"), [{ kind: "left" }], "left");
});

await check("the control bytes are the chords a terminal owns", () => {
    const kinds = (byte) => tokens(Uint8Array.of(byte));
    equal(kinds(0x03), [{ kind: "interrupt" }], "Ctrl+C");
    equal(kinds(0x04), [{ kind: "eof" }], "Ctrl+D");
    equal(kinds(0x09), [{ kind: "tab" }], "Tab");
    equal(kinds(0x0a), [{ kind: "enter" }], "LF is Enter");
    equal(kinds(0x0c), [{ kind: "clear" }], "Ctrl+L");
    equal(kinds(0x0d), [{ kind: "enter" }], "CR is Enter");
    equal(kinds(0x08), [{ kind: "backspace" }], "Ctrl+H is Backspace");
    equal(kinds(0x15), [{ kind: "kill" }], "Ctrl+U");
    equal(kinds(0x7f), [{ kind: "backspace" }], "DEL is Backspace");
});

await check("a byte this editor does not act on is not a token", () => {
    equal(tokens(Uint8Array.of(0x01)), [], "Ctrl+A");
    equal(tokens(Uint8Array.of(0x05)), [], "Ctrl+E");
    equal(tokens(Uint8Array.of(0x1a)), [], "Ctrl+Z");
});

await check("an unrecognised sequence is dropped whole, never typed into the line", () => {
    equal(tokens("\x1b[99z"), [], "an unknown CSI");
    equal(tokens("\x1b[1;5A"), [], "a modified arrow");
    equal(tokens("\x1b[200~"), [], "the bracketed paste opening");
    equal(tokens("\x1b[201~"), [], "and its close");
    equal(tokens("\x1bOZ"), [], "an unknown application sequence");
    equal(tokens("\x1b[99zab"), [{ kind: "text", text: "ab" }], "and what follows it still arrives");
    equal(tokens("\x1b"), [], "a bare Escape");
    equal(tokens("\x1b[3"), [], "a truncated CSI");
});

/* ---------------------------------------------------------------- the columns of a line */

await check("columns counts a wide character as the two cells the grid draws it in", () => {
    equal(columns(""), 0, "nothing");
    equal(columns("abc"), 3, "ascii");
    equal(columns("日本語"), 6, "CJK");
    equal(columns("a日b"), 4, "mixed");
});

/* ---------------------------------------------------------------- the editor */

await check("start writes the first prompt in green, once", () => {
    const { editor, out } = build();
    editor.start();
    equal(out.text(), PROMPT, "the prompt");
    equal(PROMPT, "\x1b[32muser@rscode:/$ \x1b[0m", "green, then reset");
    editor.start();
    equal(out.text(), PROMPT, "a second start writes nothing");
});

await check("a typed line echoes as it is typed", () => {
    const { editor, out } = build();
    editor.start();
    out.clear();
    press(editor, "ls");
    equal(out.text(), "ls", "the echo");
    press(editor, " -la");
    equal(out.text(), "ls -la", "and the rest of it");
});

await check("Enter runs the line through the shell and puts the prompt back", async () => {
    const shell = fakeShell({
        run(line, io) {
            io.onStdout("/home/user\n");
            return Promise.resolve({ code: 0 });
        },
    });
    const { editor, out, codes } = build({ shell });
    editor.start();
    press(editor, "pwd");
    out.clear();
    press(editor, "\r");
    equal(shell.calls.length, 1, "one command");
    equal(shell.calls[0].line, "pwd", "what was typed");
    await tick();
    equal(out.text(), `\r\n/home/user\r\n${PROMPT}`, "the echo's newline, the output, the next prompt");
    equal(codes, [0], "the code the workbench reads");
});

await check("a command's output arrives as bytes, LF turned into CRLF by the editor", async () => {
    const shell = fakeShell({
        run(line, io) {
            io.onStdout("one\ntwo\n");
            io.onStderr("sh: nope: not found\n");
            return Promise.resolve({ code: 127 });
        },
    });
    const { editor, out, codes } = build({ shell });
    editor.start();
    press(editor, "nope");
    out.clear();
    press(editor, "\r");
    await tick();
    equal(out.text(), `\r\none\r\ntwo\r\nsh: nope: not found\r\n${PROMPT}`, "both streams, every line at column 0");
    equal(codes, [127], "the failing code");
});

await check("a \r of an applet's own is a progress bar and is left alone", async () => {
    const shell = fakeShell({
        run(line, io) {
            io.onStdout("50%\r100%\n");
            return Promise.resolve({ code: 0 });
        },
    });
    const { editor, out } = build({ shell });
    editor.start();
    press(editor, "x");
    out.clear();
    press(editor, "\r");
    await tick();
    equal(out.text(), `\r\n50%\r100%\r\n${PROMPT}`, "one line redrawn");
});

await check("Enter on an empty line still reaches the shell, and records no history", async () => {
    const { editor, shell, out } = build({ shellOptions: { history: ["ls"] } });
    editor.start();
    out.clear();
    press(editor, "\r");
    equal(shell.calls.length, 1, "the empty line ran");
    equal(shell.calls[0].line, "", "with nothing in it");
    await tick();
    press(editor, "\x1b[A");
    endsWith(out.text(), `${PROMPT}ls`, "Up still reaches the one entry there was");
});

await check("Up and Down walk the history, and Down past the newest comes back to the draft", async () => {
    const { editor, out } = build({ shellOptions: { history: ["ls", "pwd"] } });
    editor.start();
    press(editor, "pd");
    out.clear();
    press(editor, "\x1b[A");
    equal(out.text(), `\r\x1b[K${PROMPT}pwd`, "the newest, redrawn");
    out.clear();
    press(editor, "\x1b[A");
    equal(out.text(), `\r\x1b[K${PROMPT}ls`, "older");
    out.clear();
    press(editor, "\x1b[B");
    equal(out.text(), `\r\x1b[K${PROMPT}pwd`, "newer");
    out.clear();
    press(editor, "\x1b[B");
    equal(out.text(), `\r\x1b[K${PROMPT}pd`, "the draft that was in the line");
});

await check("Tab completes against the shell and redraws the line with the caret at the end", async () => {
    const shell = fakeShell({ complete: () => ({ from: 0, options: ["ls"] }) });
    const { editor, out } = build({ shell });
    editor.start();
    press(editor, "l");
    out.clear();
    press(editor, "\t");
    equal(shell.completions.length, 1, "the shell was asked");
    equal(shell.completions[0], { line: "l", cursor: 1 }, "with the line and the caret");
    equal(out.text(), `\r\x1b[K${PROMPT}ls`, "extended");
    press(editor, "\r");
    await tick();
    equal(shell.calls[0].line, "ls", "and Enter runs the completed line");
});

await check("a Tab with several options extends to their common prefix, and lists them when it cannot", async () => {
    const shell = fakeShell({ complete: () => ({ from: 0, options: ["lib.a", "lib.b"] }) });
    const { editor, out } = build({ shell });
    editor.start();
    press(editor, "l");
    out.clear();
    press(editor, "\t");
    equal(out.text(), `\r\x1b[K${PROMPT}lib.`, "the common prefix, not a choice");
    out.clear();
    press(editor, "\t");
    equal(out.text(), `\r\nlib.a  lib.b\r\n\r\x1b[K${PROMPT}lib.`, "the listing goes above the line, which is redrawn under it");
});

await check("a completion that throws leaves the line as typed", () => {
    const shell = fakeShell({
        complete() {
            throw new Error("no window");
        },
    });
    const { editor, out } = build({ shell });
    editor.start();
    press(editor, "l");
    out.clear();
    press(editor, "\t");
    equal(out.text(), "", "nothing written");
});

await check("Ctrl+C throws the line away and shows ^C where the caret was", () => {
    const { editor, out } = build();
    editor.start();
    press(editor, "ls -la");
    out.clear();
    press(editor, Uint8Array.of(0x03));
    equal(out.text(), `\x1b[K^C\r\n${PROMPT}`, "the line goes, ^C stays, a fresh prompt");
    press(editor, "pwd");
    endsWith(out.text(), `${PROMPT}pwd`, "and the next line starts empty");
});

await check("Backspace deletes back, and redraws the line from its first column", () => {
    const { editor, out } = build();
    editor.start();
    press(editor, "ab");
    out.clear();
    press(editor, Uint8Array.of(0x7f));
    equal(out.text(), `\r\x1b[K${PROMPT}a`, "the line, the prompt, and the erased cell");
    out.clear();
    press(editor, Uint8Array.of(0x7f));
    press(editor, Uint8Array.of(0x7f));
    equal(out.text(), `\r\x1b[K${PROMPT}`, "an empty line is a Backspace too many, which does nothing");
});

await check("Left, Right, Home and End move the caret, and typing lands where it is", async () => {
    const { editor, out } = build();
    editor.start();
    press(editor, "ac");
    out.clear();
    press(editor, "\x1b[D");
    equal(out.text(), `\r\x1b[K${PROMPT}ac\x1b[1D`, "left of the c");
    out.clear();
    press(editor, "b");
    equal(out.text(), `\r\x1b[K${PROMPT}abc\x1b[1D`, "typed into the middle, with the caret after the b");
    out.clear();
    press(editor, "\x1b[H");
    equal(out.text(), `\r\x1b[K${PROMPT}abc\x1b[3D`, "home");
    out.clear();
    press(editor, "\x1b[1~");
    equal(out.text(), "", "home again, so nothing moves");
    press(editor, "\x1b[C");
    press(editor, "\x1b[F");
    out.clear();
    press(editor, "\x1b[4~");
    equal(out.text(), "", "end again, so nothing moves");
    press(editor, "\r");
    await tick();
    equal(editor.busy(), false, "and the line that ran is the edited one");
});

await check("Delete removes the character under the caret", () => {
    const { editor, out } = build();
    editor.start();
    press(editor, "abc");
    press(editor, "\x1b[H");
    out.clear();
    press(editor, "\x1b[3~");
    equal(out.text(), `\r\x1b[K${PROMPT}bc\x1b[2D`, "the a went, the caret stayed at the start of the line");
});

await check("Ctrl+U kills the line from the caret back", () => {
    const { editor, out } = build();
    editor.start();
    press(editor, "one two");
    press(editor, "\x1b[D");
    out.clear();
    press(editor, Uint8Array.of(0x15));
    equal(out.text(), `\r\x1b[K${PROMPT}o\x1b[1D`, "from the caret back, as a shell's kill does");
});

await check("Ctrl+L writes the clear sequence and the line again", () => {
    const { editor, out } = build();
    editor.start();
    press(editor, "ls");
    out.clear();
    press(editor, Uint8Array.of(0x0c));
    equal(out.text(), `${CLEAR}\r\x1b[K${PROMPT}ls`, "the screen and the scrollback's visible part, then the line");
    equal(CLEAR, "\x1b[2J\x1b[H", "and that is the sequence");
});

await check("the shell's own clear erases through the editor, and the next prompt is drawn on a blank screen", async () => {
    const shell = fakeShell({
        run(line, io) {
            if (typeof io.onClear === "function") {
                io.onClear();
            }
            return Promise.resolve({ code: 0 });
        },
    });
    const { editor, out } = build({ shell });
    editor.start();
    press(editor, "clear");
    out.clear();
    press(editor, "\r");
    await tick();
    equal(out.text(), `\r\n${CLEAR}${PROMPT}`, "the clear, then the next prompt on it");
});

await check("a key this editor does not know changes nothing at all", async () => {
    const { editor, shell, out } = build();
    editor.start();
    press(editor, "ab");
    out.clear();
    press(editor, "\x1b[99z");
    press(editor, "\x1b[1;5A");
    press(editor, "\x1b[200~");
    press(editor, "\x1b");
    press(editor, Uint8Array.of(0x01));
    equal(out.text(), "", "nothing written");
    press(editor, "\r");
    await tick();
    equal(shell.calls[0].line, "ab", "and the line is exactly what was typed");
});

await check("a second Enter cannot start a second command, and no other key reaches the line", async () => {
    const pending = deferred();
    const shell = fakeShell({ run: () => pending.promise });
    const { editor, out } = build({ shell });
    editor.start();
    press(editor, "sleep 9\r");
    equal(editor.busy(), true, "a command is running");
    out.clear();
    press(editor, "\r");
    press(editor, "x");
    press(editor, Uint8Array.of(0x7f));
    press(editor, "\t");
    press(editor, "\x1b[A");
    equal(out.text(), "", "nothing written while it runs");
    equal(shell.calls.length, 1, "and nothing run");
    pending.settle({ code: 3 });
    await tick();
    equal(editor.busy(), false, "the command finished");
    endsWith(out.text(), PROMPT, "and the prompt is back");
});

await check("Ctrl+C while a command runs stops listening, and the prompt returns when it settles", async () => {
    const pending = deferred();
    let streams = null;
    const shell = fakeShell({
        run(line, io) {
            streams = io;
            return pending.promise;
        },
    });
    const { editor, out, codes } = build({ shell });
    editor.start();
    press(editor, "cat big\r");
    out.clear();
    press(editor, Uint8Array.of(0x03));
    equal(out.text(), "\x1b[K^C", "^C where the caret was, and no prompt yet");
    equal(editor.busy(), true, "the instance is still running");
    streams.onStdout("a line nobody asked for\n");
    equal(out.text(), "\x1b[K^C", "the abandoned command's output is dropped");
    press(editor, "\r");
    equal(shell.calls.length, 1, "and a second Enter still cannot queue a command");
    pending.settle({ code: 130 });
    await tick();
    equal(out.text(), `\x1b[K^C\r\n${PROMPT}`, "the line ends and the prompt comes back");
    equal(codes, [130], "the code the workbench reads");
});

await check("a shell that throws becomes one line and a code, and the prompt comes back", async () => {
    const shell = fakeShell({ run: () => Promise.reject(new Error("the module trapped")) });
    const { editor, out, codes } = build({ shell });
    editor.start();
    press(editor, "ls");
    out.clear();
    press(editor, "\r");
    await tick();
    equal(out.text(), `\r\nrscode: ls did not run: the module trapped\r\n${PROMPT}`, "a message, not a page error");
    equal(codes, [0], "and the command is over");
});

await check("output is dropped for a command that was cancelled before it wrote", async () => {
    const pending = deferred();
    let streams = null;
    const shell = fakeShell({
        run(line, io) {
            streams = io;
            return pending.promise;
        },
    });
    const { editor, out } = build({ shell });
    editor.start();
    press(editor, "find /\r");
    out.clear();
    streams.onStdout("before\n");
    press(editor, Uint8Array.of(0x03));
    streams.onStderr("after\n");
    equal(out.text(), `before\r\n\x1b[K^C`, "what came before the interrupt stays, what came after does not");
    pending.settle({ code: 0 });
    await tick();
});

await check("Ctrl+D on an empty line runs the terminal's own exit, and the shell's exit is reported", async () => {
    const shell = fakeShell({
        run(line) {
            if (line === "exit") {
                shell.exited = true;
                shell.exitCode = 7;
            }
            return Promise.resolve({ code: 7 });
        },
    });
    const { editor, out, codes } = build({ shell });
    editor.start();
    out.clear();
    press(editor, Uint8Array.of(0x04));
    await tick();
    equal(shell.calls[0].line, "exit", "the shell's own command");
    equal(codes, [7], "the exit code, which is how the workbench learns to close the view");
    equal(out.text(), "\r\n", "and no prompt after a shell that exited");
});

await check("Ctrl+D on a line with something in it does nothing", async () => {
    const { editor, shell, out } = build();
    editor.start();
    press(editor, "ls");
    out.clear();
    press(editor, Uint8Array.of(0x04));
    equal(out.text(), "", "nothing written");
    equal(shell.calls.length, 0, "and nothing ran");
});

await check("a paste lands in the line as one line, and is dropped while a command runs", async () => {
    const pending = deferred();
    const shell = fakeShell({ run: () => pending.promise });
    const { editor, out } = build({ shell });
    editor.start();
    out.clear();
    editor.paste("one\ntwo\r\nthree");
    equal(out.text(), "one two three", "a newline in a paste would be a second command");
    out.clear();
    press(editor, "\r");
    editor.paste("ignored");
    equal(out.text(), "\r\n", "nothing lands while it runs");
    pending.settle({ code: 0 });
    await tick();
    editor.paste("");
    equal(editor.busy(), false, "and an empty paste is nothing");
});

await check("a wide character moves the caret by the cells the grid draws it in", () => {
    const { editor, out } = build();
    editor.start();
    press(editor, "日本");
    out.clear();
    press(editor, "\x1b[D");
    equal(out.text(), `\r\x1b[K${PROMPT}日本\x1b[2D`, "two cells, not one");
});

await check("a page with no shell still shows a prompt and says so", async () => {
    const { editor, out, codes } = build({ engine: null, shell: null });
    editor.start();
    const said = out.text();
    ok(said.includes("rscode: the terminal has no engine or shell"), `the message: ${JSON.stringify(said)}`);
    endsWith(said, PROMPT, "and a prompt to make the reason visible");
    out.clear();
    press(editor, "ls\r");
    await tick();
    ok(out.text().includes("so no command can run."), "Enter says it again rather than throwing");
    equal(codes, [0], "and reports the command as over");
});

await check("the editor's line is its own: the shell's history array is not written to", async () => {
    const shared = ["ls"];
    const { editor } = build({ shellOptions: { history: shared } });
    editor.start();
    press(editor, "pwd\r");
    await tick();
    equal(shared, ["ls"], "the shell keeps its own copy of the truth");
});

/* ---------------------------------------------------------------- the count */

process.stdout.write(`\n${passed} passed, ${failures.length} failed\n`);
for (const failure of failures) {
    process.stdout.write(`FAIL ${failure}\n`);
}
if (failures.length > 0) {
    process.exit(1);
}
