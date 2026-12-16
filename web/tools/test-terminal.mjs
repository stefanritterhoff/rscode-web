// web/tools/test-terminal.mjs - the panel's tests: everything in `web/app/terminal.js` that can be answered without a
// browser, and `mount` itself against a fake element.
//
//   node web/tools/test-terminal.mjs
//
// The fake answers what the panel actually uses - createElement, appendChild, insertBefore, removeChild,
// className, hidden, value, disabled, focus, setSelectionRange, addEventListener - and dispatches an event up the
// parent chain the way a browser bubbles a keydown, so the panel's single listener on its own box is tested through
// the entry it wraps. No jsdom: this repository has none, and the panel is written so it needs none.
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
    HISTORY_LINES,
    History,
    LineWriter,
    SCROLLBACK_LINES,
    Scrollback,
    commonPrefix,
    completion,
    keyDecision,
    mount,
    promptPath,
    promptText,
} from "../app/terminal.js";

/* ---------------------------------------------------------------- the fake element */

class FakeNode {
    constructor(document, tag) {
        this.ownerDocument = document;
        this.tagName = String(tag).toUpperCase();
        this.children = [];
        this.parentNode = null;
        this.className = "";
        this.textContent = "";
        this.hidden = false;
        this.disabled = false;
        this.value = "";
        this.attributes = new Map();
        this.listeners = new Map();
        this.focusCount = 0;
        this.selectionStart = 0;
        this.selectionEnd = 0;
    }

    appendChild(child) {
        this.children.push(child);
        child.parentNode = this;
        return child;
    }

    insertBefore(child, reference) {
        const at = reference ? this.children.indexOf(reference) : -1;
        if (at < 0) {
            this.children.push(child);
        } else {
            this.children.splice(at, 0, child);
        }
        child.parentNode = this;
        return child;
    }

    removeChild(child) {
        const at = this.children.indexOf(child);
        if (at >= 0) {
            this.children.splice(at, 1);
        }
        child.parentNode = null;
        return child;
    }

    get firstChild() {
        return this.children[0] ?? null;
    }

    setAttribute(name, value) {
        this.attributes.set(name, String(value));
    }

    getAttribute(name) {
        return this.attributes.has(name) ? this.attributes.get(name) : null;
    }

    addEventListener(type, listener) {
        if (!this.listeners.has(type)) {
            this.listeners.set(type, []);
        }
        this.listeners.get(type).push(listener);
    }

    removeEventListener(type, listener) {
        const list = this.listeners.get(type) ?? [];
        const at = list.indexOf(listener);
        if (at >= 0) {
            list.splice(at, 1);
        }
    }

    focus() {
        this.focusCount += 1;
        this.ownerDocument.activeElement = this;
    }

    setSelectionRange(start, end) {
        this.selectionStart = start;
        this.selectionEnd = end;
    }
}

class FakeDocument {
    constructor() {
        this.activeElement = null;
    }

    createElement(tag) {
        return new FakeNode(this, tag);
    }
}

function fire(node, type, init = {}) {
    const event = {
        type,
        bubbles: true,
        stopped: false,
        defaultPrevented: false,
        target: node,
        currentTarget: null,
        key: "",
        ctrlKey: false,
        altKey: false,
        metaKey: false,
        shiftKey: false,
        isComposing: false,
        ...init,
        preventDefault() {
            this.defaultPrevented = true;
        },
        stopPropagation() {
            this.stopped = true;
        },
    };
    for (let at = node; at; at = at.parentNode) {
        event.currentTarget = at;
        for (const listener of [...(at.listeners.get(type) ?? [])]) {
            listener(event);
        }
        if (event.stopped || event.bubbles === false) {
            break;
        }
    }
    return event;
}

/* ---------------------------------------------------------------- reading the panel */

function all(node, name, found = []) {
    if (String(node.className ?? "").split(/\s+/).includes(name)) {
        found.push(node);
    }
    for (const child of node.children ?? []) {
        all(child, name, found);
    }
    return found;
}

function one(node, name) {
    const found = all(node, name);
    if (found.length !== 1) {
        throw new Error(`expected one .${name}, found ${found.length}`);
    }
    return found[0];
}

function textOf(node) {
    return node.children.length === 0 ? node.textContent : node.children.map(textOf).join("");
}

function rows(element) {
    const scroll = one(element, "term-scrollback");
    const entry = one(element, "term-entry-line");
    return scroll.children.filter((child) => child !== entry);
}

function lines(element) {
    return rows(element).map(textOf);
}

function kinds(element) {
    return rows(element).map((row) =>
        String(row.className)
            .split(/\s+/)
            .filter((name) => name !== "term-line")
            .map((name) => name.replace(/^term-/, ""))
            .join(" "),
    );
}

/* ---------------------------------------------------------------- the fakes the panel is handed */

function fakeShell({ cwd = "/", run = null, complete = null } = {}) {
    const shell = {
        cwd,
        env: { USER: "user" },
        history: [],
        calls: [],
        run(line, io) {
            shell.calls.push({ line, io });
            return run ? run.call(shell, line, io) : Promise.resolve({ code: 0 });
        },
        complete(line, cursor) {
            return complete ? complete.call(shell, line, cursor) : { from: 0, options: [] };
        },
    };
    return shell;
}

function platform(options = {}) {
    const doc = new FakeDocument();
    const textarea = doc.createElement("textarea");
    // What the page leaves focused: the workbench's hidden textarea, where the canvas binds its keystrokes.
    doc.activeElement = textarea;
    const element = doc.createElement("div");
    // The page takes `hidden` off the box, mounts, and then calls toggle().
    element.hidden = false;
    const shell = Object.hasOwn(options, "shell") ? options.shell : fakeShell();
    const engine = Object.hasOwn(options, "engine") ? options.engine : {};
    const terminal = mount({ element, engine, shell, tree: options.tree ?? null });
    return { doc, element, textarea, shell, terminal, input: () => one(element, "term-entry") };
}

const tick = () => new Promise((resolve) => setImmediate(resolve));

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

// A DOM node cannot be JSON.stringify'd - its ownerDocument points back at it - so identity is its own check.
function same(actual, expected, what) {
    if (actual !== expected) {
        throw new Error(`${what}: expected the same node, got a different one`);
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
});

/* ---------------------------------------------------------------- the scrollback */

await check("a Scrollback keeps its lines in order and answers at/last", () => {
    const buffer = new Scrollback({ cap: 8 });
    equal(buffer.push("a"), 0, "nothing evicted");
    buffer.push({ stream: "err", text: "b" });
    buffer.push({ stream: "cmd", prompt: "user@rscode:/$ ", text: "ls" });
    equal(buffer.size, 3, "size");
    equal(buffer.at(0).text, "a", "oldest");
    equal(buffer.at(1).stream, "err", "a stream");
    equal(buffer.last().prompt, "user@rscode:/$ ", "a command keeps its prompt");
    equal(buffer.at(3), null, "past the end");
    equal(buffer.at(-1), null, "before the start");
});

await check("a string is output, and an odd line is normalised", () => {
    const buffer = new Scrollback();
    buffer.push("plain");
    equal(buffer.last(), { stream: "out", text: "plain" }, "a string");
    buffer.push({ text: 42 });
    equal(buffer.last(), { stream: "out", text: "42" }, "no stream, a number");
});

await check("the cap evicts the oldest line and says how many it dropped", () => {
    const buffer = new Scrollback({ cap: 2 });
    equal(buffer.push("a"), 0, "under the cap");
    equal(buffer.push("b"), 0, "at the cap");
    equal(buffer.push("c"), 1, "past it");
    equal(buffer.size, 2, "size stays at the cap");
    equal(buffer.toArray().map((line) => line.text), ["b", "c"], "the oldest went");
    equal(buffer.cap, 2, "cap");
});

await check("the default cap is the panel's", () => {
    equal(new Scrollback().cap, SCROLLBACK_LINES, "default cap");
    equal(new Scrollback({ cap: 0 }).cap, SCROLLBACK_LINES, "a cap of zero is refused");
});

await check("clear empties the buffer and keeps its cap", () => {
    const buffer = new Scrollback({ cap: 4 });
    buffer.push("a");
    buffer.push("b");
    buffer.clear();
    equal(buffer.size, 0, "size");
    equal(buffer.last(), null, "nothing left");
    equal(buffer.cap, 4, "cap");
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
    equal(HISTORY_LINES >= 1, true, "the panel's own limit is a real limit");
});

/* ---------------------------------------------------------------- chunks to lines */

await check("LineWriter hands back every complete line in a chunk", () => {
    const writer = new LineWriter();
    equal(
        writer.write("out", "one\ntwo\n"),
        [
            { stream: "out", text: "one" },
            { stream: "out", text: "two" },
        ],
        "two lines",
    );
    equal(writer.partial, "", "nothing pending");
});

await check("LineWriter keeps a half line until the rest of it arrives", () => {
    const writer = new LineWriter();
    equal(writer.write("out", "half"), [], "nothing yet");
    equal(writer.partial, "half", "the half line");
    equal(writer.write("out", " line\nmore"), [{ stream: "out", text: "half line" }], "the line");
    equal(writer.partial, "more", "and the next half");
});

await check("LineWriter flushes a last line with no newline, and drops one on reset", () => {
    const writer = new LineWriter();
    writer.write("err", "no newline");
    equal(writer.flush(), [{ stream: "err", text: "no newline" }], "flushed");
    equal(writer.flush(), [], "nothing twice");
    writer.write("out", "cancelled");
    writer.reset();
    equal(writer.flush(), [], "reset dropped it");
});

await check("LineWriter flushes the other stream first, so an error is never drawn as output", () => {
    const writer = new LineWriter();
    writer.write("out", "half a line");
    equal(
        writer.write("err", "boom\n"),
        [
            { stream: "out", text: "half a line" },
            { stream: "err", text: "boom" },
        ],
        "the switch",
    );
});

await check("LineWriter normalises CRLF and drops a lone CR", () => {
    const writer = new LineWriter();
    equal(writer.write("out", "a\r\nb\r\n"), [
        { stream: "out", text: "a" },
        { stream: "out", text: "b" },
    ], "CRLF");
    equal(writer.write("out", "progress\r"), [], "a CR is not a line");
    equal(writer.partial, "progress", "the text is kept");
});

await check("LineWriter keeps a blank line", () => {
    const writer = new LineWriter();
    writer.write("out", "a\n\nb");
    equal(writer.write("out", "c\n"), [{ stream: "out", text: "bc" }], "the rest");
    const blank = new LineWriter();
    equal(blank.write("out", "a\n\n"), [
        { stream: "out", text: "a" },
        { stream: "out", text: "" },
    ], "a blank line is a line");
});

/* ---------------------------------------------------------------- what a key means */

const plain = { key: "", ctrl: false, alt: false, meta: false, shift: false, line: "", busy: false };

await check("Enter runs, and Enter while running is swallowed rather than queued", () => {
    equal(keyDecision({ ...plain, key: "Enter" }), { kind: "run" }, "idle");
    equal(keyDecision({ ...plain, key: "Enter", busy: true }), { kind: "busy" }, "busy");
    equal(keyDecision({ ...plain, key: "Enter", shift: true }), { kind: "ignore" }, "shift+enter is the browser's");
});

await check("Escape closes, Ctrl+L clears, Ctrl+C cancels", () => {
    equal(keyDecision({ ...plain, key: "Escape" }), { kind: "close" }, "escape");
    equal(keyDecision({ ...plain, key: "Escape", busy: true }), { kind: "close" }, "escape while running");
    equal(keyDecision({ ...plain, key: "l", ctrl: true }), { kind: "clear" }, "ctrl+l");
    equal(keyDecision({ ...plain, key: "c", ctrl: true }), { kind: "cancel" }, "ctrl+c");
    equal(keyDecision({ ...plain, key: "c", ctrl: true, busy: true }), { kind: "cancel" }, "ctrl+c while running");
});

await check("a copy is not a cancel: Ctrl+Shift+C and Cmd+C are left to the browser", () => {
    equal(keyDecision({ ...plain, key: "c", ctrl: true, shift: true }), { kind: "ignore" }, "ctrl+shift+c");
    equal(keyDecision({ ...plain, key: "c", meta: true }), { kind: "ignore" }, "cmd+c");
});

await check("Ctrl+D closes only an empty line", () => {
    equal(keyDecision({ ...plain, key: "d", ctrl: true }), { kind: "close" }, "empty");
    equal(keyDecision({ ...plain, key: "d", ctrl: true, line: "ls" }), { kind: "ignore" }, "not empty");
});

await check("Up and Down walk the history, Tab completes", () => {
    equal(keyDecision({ ...plain, key: "ArrowUp" }), { kind: "history", direction: "previous" }, "up");
    equal(keyDecision({ ...plain, key: "ArrowDown" }), { kind: "history", direction: "next" }, "down");
    equal(keyDecision({ ...plain, key: "Tab" }), { kind: "complete" }, "tab");
    equal(keyDecision({ ...plain, key: "Tab", shift: true }), { kind: "ignore" }, "shift+tab is the browser's");
});

await check("everything else is the browser's", () => {
    equal(keyDecision({ ...plain, key: "a" }), { kind: "ignore" }, "a letter");
    equal(keyDecision({ ...plain, key: "ArrowLeft" }), { kind: "ignore" }, "left");
    equal(keyDecision({ ...plain, key: "Home" }), { kind: "ignore" }, "home");
    equal(keyDecision({ ...plain, key: "a", ctrl: true }), { kind: "ignore" }, "ctrl+a");
    equal(keyDecision(), { kind: "ignore" }, "nothing at all");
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
    equal(commonPrefix(["/a/b", "/a/c"]), "/a/", "two");
    equal(commonPrefix(["one"]), "one", "one");
    equal(commonPrefix(["cat", "dog"]), "", "none");
    equal(commonPrefix([]), "", "empty");
});

/* ---------------------------------------------------------------- mounting */

await check("mount starts closed and leaves the page's hidden attribute alone", () => {
    const { element, terminal } = platform();
    equal(terminal.isOpen(), false, "isOpen at mount");
    equal(element.hidden, false, "the page's hidden is untouched");
});

await check("mount builds the strip, the close button and one scrollback ending in the prompt", () => {
    const { element } = platform();
    equal(one(element, "term-title").children.length, 2, "the strip");
    equal(one(element, "term-label").textContent, "Terminal", "the label");
    equal(one(element, "term-close").getAttribute("aria-label"), "Close Panel", "the close button's label");
    equal(one(element, "term-close").textContent, "\u00d7", "the close button's glyph");
    equal(one(element, "term-running").hidden, true, "no marker while nothing runs");
    const scroll = one(element, "term-scrollback");
    equal(scroll.getAttribute("role"), "log", "the output's role");
    const entry = one(element, "term-entry-line");
    same(scroll.children[scroll.children.length - 1], entry, "the prompt line is the last line");
    equal(entry.children[0].textContent, "user@rscode:/$ ", "the prompt");
    same(entry.children[1], one(element, "term-entry"), "the input is inside the prompt line");
    equal(rows(element).length, 0, "an empty scrollback");
});

await check("open shows the panel and focuses the entry, and close gives the focus back", () => {
    const { doc, element, textarea, terminal, input } = platform();
    terminal.open();
    equal(element.hidden, false, "shown");
    equal(terminal.isOpen(), true, "isOpen");
    same(doc.activeElement, input(), "the entry has the focus");
    terminal.close();
    equal(element.hidden, true, "hidden");
    equal(terminal.isOpen(), false, "isOpen after close");
    equal(textarea.focusCount, 1, "the textarea got the focus back");
    same(doc.activeElement, textarea, "and it is the active element");
});

await check("open twice does not overwrite the element close() restores", () => {
    const { doc, element, textarea, terminal } = platform();
    const other = doc.createElement("div");
    terminal.open();
    doc.activeElement = other;
    terminal.open();
    terminal.close();
    equal(textarea.focusCount, 1, "the first element, once");
    equal(other.focusCount, 0, "the second was never recorded");
});

await check("close twice is safe, and toggle is open then close", () => {
    const { element, terminal } = platform();
    terminal.close();
    equal(element.hidden, false, "a close with nothing open changes nothing");
    terminal.toggle();
    equal(element.hidden, false, "toggle opened");
    terminal.toggle();
    equal(element.hidden, true, "toggle closed");
});

await check("the close button closes the panel", () => {
    const { element, terminal } = platform();
    terminal.open();
    fire(one(element, "term-close"), "click");
    equal(terminal.isOpen(), false, "closed");
    equal(element.hidden, true, "hidden");
});

await check("a missing engine and shell answers one line and leaves the panel usable", async () => {
    const { element, terminal, input } = platform({ engine: null, shell: null });
    const said = lines(element);
    equal(said.length, 1, "one line");
    ok(said[0].includes("no engine or shell"), `the line names both: ${said[0]}`);
    equal(kinds(element), ["err"], "in the error colour");
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(terminal.busy(), false, "never busy");
    equal(lines(element).length, 3, "the echo and the same line again");
    terminal.open();
    equal(terminal.isOpen(), true, "still openable");
});

await check("a shell with no engine answers one line and runs nothing", async () => {
    const shell = fakeShell();
    const { element, input } = platform({ engine: null, shell });
    ok(lines(element)[0].includes("no engine"), `the line: ${lines(element)[0]}`);
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(shell.calls.length, 0, "no run");
});

await check("Enter echoes the command, runs it once, and draws what it wrote", async () => {
    const shell = fakeShell({
        run(line, io) {
            io.onStdout("one\ntwo\n");
            io.onStderr("bad\n");
            return Promise.resolve({ code: 0 });
        },
    });
    const { element, terminal, input } = platform({ shell });
    terminal.open();
    input().value = "ls -l";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(shell.calls.length, 1, "one run");
    equal(shell.calls[0].line, "ls -l", "the line that ran");
    equal(lines(element), ["user@rscode:/$ ls -l", "one", "two", "bad"], "the scrollback");
    equal(kinds(element), ["cmd", "out", "out", "err"], "the colours");
    equal(input().value, "", "the entry is cleared");
    equal(terminal.busy(), false, "settled");
});

await check("an empty Enter still echoes the prompt and runs the empty line", async () => {
    const shell = fakeShell();
    const { element, input } = platform({ shell });
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(shell.calls.length, 1, "one run");
    equal(shell.calls[0].line, "", "the empty line");
    equal(lines(element), ["user@rscode:/$ "], "the echo");
});

await check("output is drawn a line at a time as it is produced, and a half line waits", async () => {
    let settle = null;
    let io = null;
    const shell = fakeShell({
        run(line, stdio) {
            io = stdio;
            return new Promise((resolve) => {
                settle = resolve;
            });
        },
    });
    const { element, terminal, input } = platform({ shell });
    terminal.open();
    input().value = "find";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    io.onStdout("a\nb");
    equal(lines(element), ["user@rscode:/$ find", "a"], "the complete line only");
    settle({ code: 0 });
    await tick();
    equal(lines(element), ["user@rscode:/$ find", "a", "b"], "the half line is flushed at the end");
    equal(terminal.busy(), false, "settled");
});

await check("while a command runs the entry is disabled, the marker shows, and a second Enter queues nothing", async () => {
    let settle = null;
    const shell = fakeShell({
        run() {
            return new Promise((resolve) => {
                settle = resolve;
            });
        },
    });
    const { element, terminal, input } = platform({ shell });
    terminal.open();
    input().value = "du";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(terminal.busy(), true, "busy");
    equal(input().disabled, true, "the entry is disabled");
    equal(one(element, "term-running").hidden, false, "the marker shows");
    fire(input(), "keydown", { key: "Enter" });
    equal(shell.calls.length, 1, "the second Enter queued nothing");
    equal(input().disabled, true, "and did not start a second command");
    settle({ code: 0 });
    await tick();
    equal(input().disabled, false, "the entry comes back");
    equal(one(element, "term-running").hidden, true, "the marker goes");
    equal(terminal.busy(), false, "not busy");
});

await check("Ctrl+C during a run drops the rest of its output and marks the line", async () => {
    let settle = null;
    let io = null;
    const shell = fakeShell({
        run(line, stdio) {
            io = stdio;
            return new Promise((resolve) => {
                settle = resolve;
            });
        },
    });
    const { element, terminal, input } = platform({ shell });
    terminal.open();
    input().value = "cat big";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    io.onStdout("first\n");
    fire(one(element, "term-entry"), "keydown", { key: "c", ctrlKey: true });
    io.onStdout("dropped\n");
    io.onStderr("dropped too\n");
    settle({ code: 0 });
    await tick();
    equal(lines(element), ["user@rscode:/$ cat big^C", "first"], "only what arrived before the cancel");
    equal(input().disabled, false, "the entry came back");
});

await check("Ctrl+C on an idle panel clears the line, or prints ^C", () => {
    const { element, input } = platform();
    input().value = "half typed";
    fire(input(), "keydown", { key: "c", ctrlKey: true });
    equal(input().value, "", "the line is gone");
    equal(lines(element), ["user@rscode:/$ half typed^C"], "echoed with ^C");
    fire(input(), "keydown", { key: "c", ctrlKey: true });
    equal(lines(element)[1], "user@rscode:/$ ^C", "an empty line prints ^C alone");
});

await check("Ctrl+L clears the scrollback and keeps the history", async () => {
    const shell = fakeShell({
        run(line, io) {
            io.onStdout("one\ntwo\n");
            return Promise.resolve({ code: 0 });
        },
    });
    const { element, input } = platform({ shell });
    input().value = "ls";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(lines(element).length, 3, "the output is there");
    fire(input(), "keydown", { key: "l", ctrlKey: true });
    equal(lines(element), [], "cleared");
    equal(one(element, "term-entry-line").children[0].textContent, "user@rscode:/$ ", "the prompt line stays");
    fire(input(), "keydown", { key: "ArrowUp" });
    equal(input().value, "ls", "the history is kept");
});

await check("Up and Down walk the history and come back to the draft", async () => {
    const shell = fakeShell();
    const { element, input } = platform({ shell });
    for (const command of ["one", "two"]) {
        input().value = command;
        fire(input(), "keydown", { key: "Enter" });
        await tick();
    }
    equal(shell.history, [], "the shell's own history is read, never written");
    input().value = "typing";
    fire(input(), "keydown", { key: "ArrowUp" });
    equal(input().value, "two", "the newest");
    fire(input(), "keydown", { key: "ArrowUp" });
    equal(input().value, "one", "older");
    fire(input(), "keydown", { key: "ArrowDown" });
    equal(input().value, "two", "newer");
    fire(input(), "keydown", { key: "ArrowDown" });
    equal(input().value, "typing", "the draft");
    equal(input().selectionStart, 6, "the caret is after it");
});

await check("Tab goes through shell.complete and writes what it answers", () => {
    const shell = fakeShell({ complete: () => ({ from: 0, options: ["src/"] }) });
    const { element, input } = platform({ shell });
    input().value = "s";
    input().selectionStart = 1;
    fire(input(), "keydown", { key: "Tab" });
    equal(input().value, "src/", "completed");
    equal(input().selectionStart, 4, "the caret is after the completion");
    equal(lines(element), [], "nothing listed");
});

await check("Tab lists the options when there is nothing to extend", () => {
    const shell = fakeShell({ complete: () => ({ from: 0, options: ["cat", "dog"] }) });
    const { element, input } = platform({ shell });
    input().value = "c";
    input().selectionStart = 1;
    fire(input(), "keydown", { key: "Tab" });
    equal(input().value, "c", "the line is untouched");
    equal(lines(element), ["cat  dog"], "listed");
});

await check("Escape and Ctrl+D close; Ctrl+D on a typed line does not", () => {
    const first = platform();
    first.terminal.open();
    fire(first.input(), "keydown", { key: "Escape" });
    equal(first.terminal.isOpen(), false, "escape closed it");
    const second = platform();
    second.terminal.open();
    fire(second.input(), "keydown", { key: "d", ctrlKey: true });
    equal(second.terminal.isOpen(), false, "ctrl+d on an empty line");
    const third = platform();
    third.terminal.open();
    third.input().value = "ls";
    fire(third.input(), "keydown", { key: "d", ctrlKey: true });
    equal(third.terminal.isOpen(), true, "ctrl+d on a typed line");
});

await check("Enter on the close button presses the button, not a command", async () => {
    const shell = fakeShell();
    const { element, terminal } = platform({ shell });
    terminal.open();
    fire(one(element, "term-close"), "keydown", { key: "Enter" });
    await tick();
    equal(shell.calls.length, 0, "no command ran");
    equal(terminal.isOpen(), true, "the panel is still open");
});

await check("a key that is not the panel's is left to the browser", () => {
    const { element, input } = platform();
    const event = fire(input(), "keydown", { key: "a" });
    equal(event.defaultPrevented, false, "not prevented");
    const copy = fire(input(), "keydown", { key: "c", ctrlKey: true, shiftKey: true });
    equal(copy.defaultPrevented, false, "a copy is not prevented");
    equal(lines(element), [], "nothing was drawn");
});

await check("an IME's Enter does not run a command", async () => {
    const shell = fakeShell();
    const { input } = platform({ shell });
    fire(input(), "keydown", { key: "Enter", isComposing: true });
    await tick();
    equal(shell.calls.length, 0, "no run");
});

await check("a command that rejects answers one error line and leaves the panel usable", async () => {
    let fail = true;
    const shell = fakeShell({
        run() {
            return fail ? Promise.reject(new Error("the engine trapped")) : Promise.resolve({ code: 0 });
        },
    });
    const { element, terminal, input } = platform({ shell });
    terminal.open();
    input().value = "grep";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(kinds(element), ["cmd", "err"], "the echo and the error");
    ok(lines(element)[1].includes("the engine trapped"), `the reason: ${lines(element)[1]}`);
    equal(terminal.busy(), false, "not busy");
    equal(input().disabled, false, "the entry came back");
    fail = false;
    input().value = "ls";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(shell.calls.length, 2, "it ran again");
});

await check("while a command runs, only Enter is taken from the browser", () => {
    equal(keyDecision({ ...plain, key: "Enter", busy: true }), { kind: "busy" }, "enter");
    equal(keyDecision({ ...plain, key: "Enter", busy: true, shift: true }), { kind: "busy" }, "shift+enter");
    equal(keyDecision({ ...plain, key: "F5", busy: true }), { kind: "ignore" }, "a reload is still the browser's");
    equal(keyDecision({ ...plain, key: "f", ctrl: true, busy: true }), { kind: "ignore" }, "a find too");
    equal(keyDecision({ ...plain, key: "ArrowUp", busy: true }), { kind: "ignore" }, "and the scrollback scrolls");
});

await check("a shell whose run throws before it returns is reported, not thrown", async () => {
    const shell = fakeShell({
        run() {
            throw new Error("no module");
        },
    });
    const { element, input } = platform({ shell });
    input().value = "ls";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(kinds(element), ["cmd", "err"], "the error line");
    ok(lines(element)[1].includes("no module"), `the reason: ${lines(element)[1]}`);
});

await check("the prompt follows the shell's cwd after a command", async () => {
    const shell = fakeShell({
        run() {
            shell.cwd = "/src/deep";
            return Promise.resolve({ code: 0 });
        },
    });
    const { element, input } = platform({ shell });
    input().value = "cd src/deep";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    equal(one(element, "term-entry-line").children[0].textContent, "user@rscode:/src/deep$ ", "the new prompt");
    equal(lines(element)[0], "user@rscode:/$ cd src/deep", "the echo kept the old one");
});

await check("the log fits the cap, and drops the oldest lines with it", async () => {
    const shell = fakeShell({
        run(line, io) {
            const many = [];
            for (let index = 0; index < SCROLLBACK_LINES + 1; index += 1) {
                many.push(`line ${index + 1}`);
            }
            io.onStdout(`${many.join("\n")}\n`);
            return Promise.resolve({ code: 0 });
        },
    });
    const { element, input } = platform({ shell });
    input().value = "yes";
    fire(input(), "keydown", { key: "Enter" });
    await tick();
    const drawn = lines(element);
    equal(drawn.length, SCROLLBACK_LINES, "the cap");
    equal(drawn[0], "line 2", "the oldest line went");
    equal(drawn[drawn.length - 1], `line ${SCROLLBACK_LINES + 1}`, "the newest is last");
});

await check("mount never throws, whatever it is handed", () => {
    for (const handed of [undefined, {}, { element: null }, { element: { ownerDocument: null } }]) {
        const terminal = mount(handed);
        terminal.open();
        terminal.close();
        terminal.toggle();
        terminal.focus();
        equal(terminal.isOpen(), false, "closed");
        equal(terminal.busy(), false, "idle");
    }
});

await check("a host with no document gets a terminal that answers and does nothing", () => {
    const terminal = mount({ element: { ownerDocument: null }, engine: {}, shell: fakeShell() });
    terminal.open();
    equal(terminal.isOpen(), false, "nothing to open");
});

/* ---------------------------------------------------------------- the result */

const total = passed + failures.length;
if (failures.length === 0) {
    console.log(`test-terminal: ${passed} of ${total} checks passed`);
} else {
    console.log(`test-terminal: ${passed} of ${total} checks passed, ${failures.length} failed`);
    for (const failure of failures) {
        console.error(`  ${failure}`);
    }
}
process.exit(failures.length === 0 ? 0 : 1);
