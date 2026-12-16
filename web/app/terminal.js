// web/app/terminal.js - the panel: the scrollback, the prompt, the entry, history and completion.
//
// The contract is `web/terminal.md`. The shape is VS Code's bottom panel: a title strip with the word the panel's
// own tab carries and a close button at its right, then one scrollable column of lines whose last line is the
// prompt with a real `<input>` in it - so the caret, the selection, an IME and a paste are the browser's rather
// than a line editor's.
//
// Four rules this file is built around:
//
// - The panel never throws. A missing engine or a missing shell answers one line in the scrollback and leaves
//   every method working, and the promise `run()` makes is settled inside this file so nothing reaches the page's
//   `unhandledrejection` handler.
// - It owns nothing outside the element it is handed. Every listener is on that element or inside it, never on
//   `window`: the page answers Ctrl+` itself in the capture phase, and a second listener would toggle twice.
// - Nothing blocks the page. `shell.run()` is awaited and output is drawn one line at a time from the
//   `onStdout`/`onStderr` callbacks as it is produced.
// - `mount()` starts closed and does not touch `element.hidden`. The page takes `hidden` off the box it created,
//   mounts, then calls `toggle()` once, and that call is the first `open()`.
//
// What has no DOM in it - the scrollback buffer and its cap, the history ring, the prompt string, what a key
// means, and what a Tab makes of the shell's answer - is exported above `mount`, because
// `web/tools/test-terminal.mjs` tests exactly those in Node against a fake element and this repository has no
// jsdom.

// Both caps are lines, not bytes: a page that ran `cat` on a large file must not grow a DOM node per line
// forever. The scrollback's cap is what the panel draws; the model underneath keeps the same number.
export const SCROLLBACK_LINES = 5000;
export const HISTORY_LINES = 1000;
export const DEFAULT_USER = "user";

// The host half of the prompt, as upstream's own shell integration composes it: `<user>@<host>:<path>[$|#] `.
const HOST = "rscode";

// A path as the prompt shows it: absolute, normalised, and relative to the tree root when the tree names one, so
// a folder the page opened as `/opfs` reads as `/` at its root and `/src` one level in.
export function promptPath(cwd, root = "/") {
    let path = typeof cwd === "string" && cwd !== "" ? cwd : "/";
    if (typeof root === "string" && root !== "" && root !== "/") {
        const prefix = root.endsWith("/") ? root.slice(0, -1) : root;
        if (path === prefix) {
            path = "/";
        } else if (path.startsWith(`${prefix}/`)) {
            path = path.slice(prefix.length);
        }
    }
    path = path.replace(/\/{2,}/g, "/");
    if (!path.startsWith("/")) {
        path = `/${path}`;
    }
    if (path.length > 1 && path.endsWith("/")) {
        path = path.slice(0, -1);
    }
    return path;
}

// The prompt string, `$` and a trailing space included: the panel puts it before the entry and before every echoed
// command, so a copied line reads as the shell's own would.
export function promptText({ cwd = "/", root = "/", user = DEFAULT_USER } = {}) {
    const name = typeof user === "string" && user !== "" ? user : DEFAULT_USER;
    return `${name}@${HOST}:${promptPath(cwd, root)}$ `;
}

// The scrollback, as a ring: `push` evicts the oldest line once the cap is reached and answers how many the
// caller's own rows must drop, which is the one number the DOM side needs to stay the same length as the model.
export class Scrollback {
    #cap;
    #items;
    #start = 0;
    #size = 0;

    constructor({ cap = SCROLLBACK_LINES } = {}) {
        const wanted = Number.isFinite(cap) ? Math.floor(cap) : SCROLLBACK_LINES;
        this.#cap = wanted >= 1 ? wanted : SCROLLBACK_LINES;
        this.#items = new Array(this.#cap);
    }

    get cap() {
        return this.#cap;
    }

    get size() {
        return this.#size;
    }

    // One line: `{ stream, text }`, where `stream` is `"out"`, `"err"` or `"cmd"` and a command line also carries
    // the prompt it was typed after. A bare string is output.
    push(line) {
        const entry =
            typeof line === "string"
                ? { stream: "out", text: line }
                : {
                      stream: typeof line?.stream === "string" ? line.stream : "out",
                      text: String(line?.text ?? ""),
                      ...(line?.prompt === undefined ? {} : { prompt: String(line.prompt) }),
                  };
        if (this.#size < this.#cap) {
            this.#items[(this.#start + this.#size) % this.#cap] = entry;
            this.#size += 1;
            return 0;
        }
        this.#items[this.#start] = entry;
        this.#start = (this.#start + 1) % this.#cap;
        return 1;
    }

    // Oldest first, so `at(0)` is the top of the scrollback.
    at(index) {
        return index >= 0 && index < this.#size ? this.#items[(this.#start + index) % this.#cap] : null;
    }

    last() {
        return this.at(this.#size - 1);
    }

    clear() {
        this.#items = new Array(this.#cap);
        this.#start = 0;
        this.#size = 0;
    }

    toArray() {
        const all = [];
        for (let index = 0; index < this.#size; index += 1) {
            all.push(this.at(index));
        }
        return all;
    }
}

// The history ring behind Up and Down. It keeps the draft that was in the entry when the walk started, so Down
// from the newest entry comes back to what was being typed rather than to an empty line.
export class History {
    #entries = [];
    #limit;
    #index = 0;
    #draft = "";

    constructor({ limit = HISTORY_LINES, entries = [] } = {}) {
        const wanted = Number.isFinite(limit) ? Math.floor(limit) : HISTORY_LINES;
        this.#limit = wanted >= 1 ? wanted : HISTORY_LINES;
        for (const line of Array.isArray(entries) ? entries : []) {
            if (typeof line === "string" && line !== "") {
                this.#entries.push(line);
            }
        }
        this.#trim();
        this.#index = this.#entries.length;
    }

    get entries() {
        return this.#entries.slice();
    }

    get size() {
        return this.#entries.length;
    }

    // An empty line is not an entry and neither is a repeat of the last one, which is a shell's rule and what
    // makes `ls`, Enter, Enter, Up reach `ls` rather than an empty line.
    record(line) {
        const text = String(line ?? "");
        this.#index = this.#entries.length;
        this.#draft = "";
        if (text === "" || this.#entries[this.#entries.length - 1] === text) {
            return;
        }
        this.#entries.push(text);
        this.#trim();
        this.#index = this.#entries.length;
    }

    // Older, given what is in the entry now so the first step can keep it as the draft. `null` when there is
    // nothing older, which the caller reads as "leave the entry alone".
    previous(current = "") {
        if (this.#entries.length === 0) {
            return null;
        }
        if (this.#index >= this.#entries.length) {
            this.#draft = String(current ?? "");
        }
        if (this.#index === 0) {
            return this.#entries[0];
        }
        this.#index -= 1;
        return this.#entries[this.#index];
    }

    // Newer, and the draft once past the newest.
    next() {
        if (this.#entries.length === 0) {
            return null;
        }
        if (this.#index >= this.#entries.length - 1) {
            this.#index = this.#entries.length;
            return this.#draft;
        }
        this.#index += 1;
        return this.#entries[this.#index];
    }

    // Back to the draft without touching the entries: what a command that ran changes about the walk.
    reset() {
        this.#index = this.#entries.length;
        this.#draft = "";
    }

    #trim() {
        if (this.#entries.length > this.#limit) {
            this.#entries.splice(0, this.#entries.length - this.#limit);
        }
    }
}

// Chunks in, lines out: an applet writes when it likes, so a chunk can hold a line and a half. The writer keeps
// the half, and switches stream by flushing what it holds, so an error is never printed as output.
export class LineWriter {
    #pending = { stream: "out", text: "" };

    get partial() {
        return this.#pending.text;
    }

    write(stream, text) {
        const lines = [];
        let rest = String(text ?? "").replace(/\r\n/g, "\n").replace(/\r/g, "");
        if (rest === "") {
            return lines;
        }
        if (this.#pending.stream !== stream && this.#pending.text !== "") {
            lines.push(this.#pending);
            this.#pending = { stream, text: "" };
        }
        this.#pending = { stream, text: this.#pending.text };
        for (;;) {
            const at = rest.indexOf("\n");
            if (at < 0) {
                this.#pending.text += rest;
                break;
            }
            lines.push({ stream, text: this.#pending.text + rest.slice(0, at) });
            this.#pending.text = "";
            rest = rest.slice(at + 1);
        }
        return lines;
    }

    // What is left when the command is over: a last line with no newline after it is still a line.
    flush() {
        if (this.#pending.text === "") {
            return [];
        }
        const line = { stream: this.#pending.stream, text: this.#pending.text };
        this.#pending = { stream: this.#pending.stream, text: "" };
        return [line];
    }

    // A cancelled command's half line is not a line: it is dropped with the rest of its output.
    reset() {
        this.#pending = { stream: this.#pending.stream, text: "" };
    }
}

// What one keystroke means to the panel, answered without a DOM so it can be tested as a table.
//
// `kind` is one of "ignore" (the browser's: typing, Left/Right, Home/End, paste, selection), "run", "cancel"
// (Ctrl+C), "clear" (Ctrl+L), "close" (Escape, or Ctrl+D on an empty line), "history" with a `direction`,
// "complete" (Tab), or "busy": Enter while a command runs, which is swallowed and queues nothing. Only Enter is
// taken from the browser while a command runs - a long `find` must not also swallow a reload or a copy.
export function keyDecision(state = {}) {
    const { key = "", ctrl = false, alt = false, meta = false, shift = false, line = "", busy = false } = state;
    // "Plain" is the key with no modifier at all, which is what separates Enter from Shift+Enter and Up from
    // Shift+Up: the browser still has work to do with those.
    const plain = !ctrl && !alt && !meta && !shift;
    if (plain && key === "Escape") {
        return { kind: "close" };
    }
    // Ctrl+Shift+C is a copy in a terminal and Ctrl+C is the interrupt; Cmd+C on a Mac is a copy too.
    if (ctrl && !alt && !meta && !shift) {
        if (key === "c" || key === "C") {
            return { kind: "cancel" };
        }
        if (key === "l" || key === "L") {
            return { kind: "clear" };
        }
        if (key === "d" || key === "D") {
            return line === "" ? { kind: "close" } : { kind: "ignore" };
        }
    }
    if (busy) {
        return key === "Enter" ? { kind: "busy" } : { kind: "ignore" };
    }
    if (plain && key === "Enter") {
        return { kind: "run" };
    }
    if (plain && key === "ArrowUp") {
        return { kind: "history", direction: "previous" };
    }
    if (plain && key === "ArrowDown") {
        return { kind: "history", direction: "next" };
    }
    if (key === "Tab" && !ctrl && !alt && !meta && !shift) {
        return { kind: "complete" };
    }
    return { kind: "ignore" };
}

// The longest prefix every option shares: what a Tab extends a word to before it has to ask.
export function commonPrefix(options) {
    const list = Array.isArray(options) ? options : [];
    if (list.length === 0) {
        return "";
    }
    let prefix = String(list[0] ?? "");
    for (const option of list.slice(1)) {
        const other = String(option ?? "");
        let at = 0;
        while (at < prefix.length && at < other.length && prefix[at] === other[at]) {
            at += 1;
        }
        prefix = prefix.slice(0, at);
        if (prefix === "") {
            break;
        }
    }
    return prefix;
}

// What a Tab makes of `shell.complete`'s answer: one option replaces the word, several extend it to their common
// prefix, and when there is nothing to extend the options are `listing` for the scrollback to print. `from` is the
// shell's index of the word's first character and the caret is where the word ends.
export function completion({ line = "", cursor, from = 0, options = [] } = {}) {
    const text = String(line ?? "");
    const at = Math.max(0, Math.min(Number.isFinite(cursor) ? Math.floor(cursor) : text.length, text.length));
    const start = Math.max(0, Math.min(Number.isFinite(from) ? Math.floor(from) : 0, at));
    const unique = [...new Set(Array.isArray(options) ? options.filter((option) => typeof option === "string" && option !== "") : [])];
    if (unique.length === 0) {
        return { line: text, cursor: at, listing: [] };
    }
    if (unique.length === 1) {
        return { line: `${text.slice(0, start)}${unique[0]}${text.slice(at)}`, cursor: start + unique[0].length, listing: [] };
    }
    const prefix = commonPrefix(unique);
    if (prefix.length > text.slice(start, at).length) {
        return { line: `${text.slice(0, start)}${prefix}${text.slice(at)}`, cursor: start + prefix.length, listing: [] };
    }
    return { line: text, cursor: at, listing: unique };
}

// A terminal that could not be built: every method answers and nothing throws, which is what the page's error
// path can rely on.
function detached() {
    const nothing = () => {};
    return { open: nothing, close: nothing, toggle: nothing, focus: nothing, isOpen: () => false, busy: () => false };
}

export function mount(options = {}) {
    try {
        return create(options ?? {});
    } catch (thrown) {
        if (typeof console === "object" && console !== null && typeof console.warn === "function") {
            console.warn("rscode: the terminal panel did not mount", thrown);
        }
        return detached();
    }
}

function create({ element = null, engine = null, shell = null, tree = null } = {}) {
    if (!element || typeof element !== "object") {
        return detached();
    }
    const doc = element.ownerDocument ?? globalThis.document ?? null;
    if (!doc || typeof doc.createElement !== "function") {
        return detached();
    }

    const panel = element;
    const scrollback = new Scrollback({ cap: SCROLLBACK_LINES });
    const history = new History({ limit: HISTORY_LINES, entries: Array.isArray(shell?.history) ? shell.history : [] });
    const writer = new LineWriter();

    // The panel is one box: the host's element, the title strip, and the scrollback whose last line is the prompt.
    panel.className = typeof panel.className === "string" && panel.className !== "" ? `${panel.className} term-panel` : "term-panel";
    // Focusable only by this file: while a command runs the entry is disabled, and the panel takes the focus so
    // Ctrl+C is still heard after the browser has taken the caret away.
    panel.setAttribute("tabindex", "-1");

    const make = (tag, name) => {
        const node = doc.createElement(tag);
        if (name) {
            node.className = name;
        }
        return node;
    };

    const strip = make("div", "term-title");
    const label = make("span", "term-label");
    // "Terminal" in title case, as the workbench's own labels are, and the stylesheet uppercases it for the strip
    // exactly as `paneCompositePart.css` uppercases the panel's tab: on screen the word is TERMINAL either way.
    label.textContent = "Terminal";
    const actions = make("div", "term-actions");
    const marker = make("span", "term-running");
    marker.textContent = "Running";
    marker.hidden = true;
    const closer = make("button", "term-close");
    closer.type = "button";
    closer.setAttribute("aria-label", "Close Panel");
    closer.setAttribute("title", "Close Panel");
    closer.textContent = "\u00d7";
    actions.appendChild(marker);
    actions.appendChild(closer);
    strip.appendChild(label);
    strip.appendChild(actions);

    const scroll = make("div", "term-scrollback");
    scroll.setAttribute("role", "log");
    scroll.setAttribute("aria-label", "Terminal Output");
    // A log a screen reader may read, and not one it announces line by line: `find` on a folder writes thousands
    // of them and a terminal's output is read after the fact, which is what VS Code's own accessible buffer does.
    scroll.setAttribute("aria-live", "off");
    const entryLine = make("div", "term-line term-entry-line");
    const promptSpan = make("span", "term-prompt");
    const input = make("input", "term-entry");
    input.type = "text";
    input.setAttribute("aria-label", "Command Input");
    input.setAttribute("autocomplete", "off");
    input.setAttribute("autocorrect", "off");
    input.setAttribute("autocapitalize", "off");
    input.setAttribute("spellcheck", "false");
    entryLine.appendChild(promptSpan);
    entryLine.appendChild(input);
    scroll.appendChild(entryLine);
    panel.appendChild(strip);
    panel.appendChild(scroll);

    // State the page cannot see, and the two things `open()` records so `close()` can give them back.
    let visible = false;
    let working = false;
    let aborted = false;
    let restore = null;
    // The echoed command row a cancel appends `^C` to, while the command it echoes is the one running.
    let current = null;

    function user() {
        const env = shell?.env;
        if (typeof env?.USER === "string" && env.USER !== "") {
            return env.USER;
        }
        if (typeof env?.LOGNAME === "string" && env.LOGNAME !== "") {
            return env.LOGNAME;
        }
        return DEFAULT_USER;
    }

    // The tree's root is the tree's own business - the WASI tree roots at "/" and says nothing else - so a tree
    // that names one is honoured and one that does not gets "/".
    function treeRoot() {
        const named = tree?.root ?? shell?.root;
        return typeof named === "string" && named !== "" ? named : "/";
    }

    function promptString() {
        return promptText({ cwd: shell?.cwd, root: treeRoot(), user: user() });
    }

    function refreshPrompt() {
        promptSpan.textContent = promptString();
    }

    // Whether the view is at the bottom, and so whether new output should follow it: a reader who scrolled up to
    // read something must not be dragged back down by `find`.
    function pinned() {
        if (typeof scroll.scrollTop !== "number" || typeof scroll.scrollHeight !== "number") {
            return false;
        }
        return scroll.scrollTop + (scroll.clientHeight ?? 0) >= scroll.scrollHeight - 4;
    }

    function append(entry, row) {
        const stick = pinned();
        const evicted = scrollback.push(entry);
        scroll.insertBefore(row, entryLine);
        for (let dropped = 0; dropped < evicted; dropped += 1) {
            const oldest = scroll.firstChild;
            if (!oldest || oldest === entryLine) {
                break;
            }
            scroll.removeChild(oldest);
        }
        if (stick) {
            scroll.scrollTop = scroll.scrollHeight;
        }
        return row;
    }

    // One line of output or error; the stream is the class the stylesheet colours it by.
    function say(stream, text) {
        const row = make("div", `term-line term-${stream}`);
        row.textContent = String(text ?? "");
        append({ stream, text: String(text ?? "") }, row);
        return row;
    }

    // The echo of a command: the prompt in green, then what was typed in the foreground colour.
    function echo(text) {
        const prompt = make("span", "term-prompt");
        prompt.textContent = promptString();
        const command = make("span", "term-command");
        command.textContent = text;
        const row = make("div", "term-line term-cmd");
        row.appendChild(prompt);
        row.appendChild(command);
        const entry = { stream: "cmd", prompt: prompt.textContent, text };
        append(entry, row);
        return { command, entry };
    }

    // The applet's output, as it is produced: one line in, one line drawn, and nothing waited for.
    function drain(stream, text) {
        if (aborted) {
            return;
        }
        for (const line of writer.write(stream, text)) {
            say(line.stream, line.text);
        }
    }

    function setWorking(value) {
        working = value;
        marker.hidden = !value;
        input.disabled = value;
        if (value) {
            // The entry is disabled, so the focus would go to the page; it goes to the panel instead, where the
            // keydown listener still hears Ctrl+C.
            focusPanel();
        }
    }

    function caret(at) {
        if (typeof input.setSelectionRange === "function") {
            try {
                input.setSelectionRange(at, at);
            } catch {
                // An entry that refuses a range keeps its own caret, which is still the visible one.
            }
        }
    }

    function caretAt() {
        return typeof input.selectionStart === "number" ? input.selectionStart : String(input.value ?? "").length;
    }

    function focusInput() {
        if (!visible || typeof input.focus !== "function") {
            return;
        }
        try {
            input.focus();
        } catch {
            // A hidden or disabled entry cannot take the caret; the panel stays usable without it.
        }
    }

    function focusPanel() {
        if (!visible || typeof panel.focus !== "function") {
            return;
        }
        try {
            panel.focus();
        } catch {
            // Same: no caret is a smaller loss than an exception out of a keystroke.
        }
    }

    // The panel's own ring, and nothing written to `shell.history`: the shell's array is read once at mount, so a
    // shell that records what it runs keeps its own copy of the truth without the panel second-guessing it.
    function remember(line) {
        history.record(line);
    }

    function reason(thrown) {
        if (typeof thrown === "string" && thrown !== "") {
            return thrown;
        }
        if (typeof thrown?.message === "string" && thrown.message !== "") {
            return thrown.message;
        }
        return String(thrown ?? "unknown error");
    }

    // One line, and one only: the panel's own messages are sentences, as upstream's terminal errors are, and its
    // labels are the title-style ones above.
    const missing = [!engine ? "engine" : null, !shell ? "shell" : null].filter(Boolean).join(" or ");
    const unavailable = missing === "" ? "" : `rscode: the terminal has no ${missing}, so no command can run.`;
    const runnable = missing === "";

    async function run() {
        const typed = String(input.value ?? "");
        current = echo(typed);
        remember(typed);
        input.value = "";
        caret(0);
        refreshPrompt();
        if (!runnable) {
            say("err", unavailable);
            return;
        }
        setWorking(true);
        aborted = false;
        writer.reset();
        try {
            await shell.run(typed, {
                onStdout: (text) => drain("out", text),
                onStderr: (text) => drain("err", text),
            });
        } catch (thrown) {
            say("err", `rscode: ${typed === "" ? "the command" : typed} did not run: ${reason(thrown)}`);
        } finally {
            if (aborted) {
                writer.reset();
            } else {
                for (const line of writer.flush()) {
                    say(line.stream, line.text);
                }
            }
            aborted = false;
            current = null;
            setWorking(false);
            refreshPrompt();
            focusInput();
        }
    }

    function submit() {
        if (working) {
            // A second Enter must not queue a command: the instance cannot be preempted, and two would overlap.
            return;
        }
        run().catch((thrown) => {
            // `run` reports its own failures; this is the guard that keeps a stray one off the page.
            say("err", `rscode: the terminal failed: ${reason(thrown)}`);
            aborted = false;
            current = null;
            setWorking(false);
            refreshPrompt();
            focusInput();
        });
    }

    function cancel() {
        if (working) {
            // There is no signal to send to a wasm instance: the panel stops listening instead, and the entry
            // comes back when the promise settles.
            aborted = true;
            writer.reset();
            if (current) {
                current.entry.text = `${current.entry.text}^C`;
                current.command.textContent = current.entry.text;
            }
            return;
        }
        const typed = String(input.value ?? "");
        input.value = "";
        caret(0);
        echo(`${typed}^C`);
        refreshPrompt();
    }

    function clearScrollback() {
        scrollback.clear();
        while (scroll.firstChild && scroll.firstChild !== entryLine) {
            scroll.removeChild(scroll.firstChild);
        }
        current = null;
        refreshPrompt();
    }

    function walk(direction) {
        const value = direction === "previous" ? history.previous(input.value) : history.next();
        if (value === null) {
            return;
        }
        input.value = value;
        caret(String(value).length);
    }

    function tab() {
        if (typeof shell?.complete !== "function") {
            return;
        }
        const typed = String(input.value ?? "");
        const at = caretAt();
        let answer = null;
        try {
            answer = shell.complete(typed, at);
        } catch {
            // A completion that throws leaves the line exactly as it was typed.
            return;
        }
        if (!answer || !Array.isArray(answer.options)) {
            return;
        }
        const done = completion({ line: typed, cursor: at, from: Number(answer.from), options: answer.options });
        if (done.line !== typed) {
            input.value = done.line;
            caret(done.cursor);
        }
        if (done.listing.length > 0) {
            say("out", done.listing.join("  "));
        }
    }

    function open() {
        if (!visible) {
            // Recorded once, at the first open: the workbench's hidden textarea, which is where the page's
            // keystrokes come from and where they must go back to.
            restore = doc.activeElement ?? null;
        }
        visible = true;
        panel.hidden = false;
        refreshPrompt();
        focusInput();
    }

    function close() {
        if (!visible) {
            return;
        }
        visible = false;
        panel.hidden = true;
        const target = restore;
        restore = null;
        if (target && target !== input && typeof target.focus === "function") {
            try {
                target.focus();
            } catch {
                // An element the page has removed has nowhere to put the focus; the panel has no say in that.
            }
        }
    }

    function toggle() {
        if (visible) {
            close();
        } else {
            open();
        }
    }

    function focus() {
        if (visible) {
            focusInput();
        } else {
            open();
        }
    }

    function onKeyDown(event) {
        // The entry, or the panel itself while the entry is disabled: anything else inside the panel - the close
        // button - keeps its own keys, so Enter presses the button rather than running a command.
        if (event.target !== input && event.target !== panel) {
            return;
        }
        // An IME owns the keyboard until it is done: Enter picks a candidate, it does not run a command.
        if (event.isComposing === true) {
            return;
        }
        const decision = keyDecision({
            key: event.key,
            ctrl: event.ctrlKey === true,
            alt: event.altKey === true,
            meta: event.metaKey === true,
            shift: event.shiftKey === true,
            line: String(input.value ?? ""),
            busy: working,
        });
        switch (decision.kind) {
            case "run":
                event.preventDefault();
                submit();
                return;
            case "busy":
                event.preventDefault();
                return;
            case "cancel":
                event.preventDefault();
                cancel();
                return;
            case "clear":
                event.preventDefault();
                clearScrollback();
                return;
            case "close":
                event.preventDefault();
                close();
                return;
            case "history":
                event.preventDefault();
                walk(decision.direction);
                return;
            case "complete":
                event.preventDefault();
                tab();
                return;
            default:
                return;
        }
    }

    function onClick() {
        // A click in the scrollback puts the caret back in the entry - unless it is dragging a selection out to
        // copy, which is the one thing a terminal's output is for.
        const selection = typeof globalThis.getSelection === "function" ? globalThis.getSelection() : null;
        if (selection && selection.isCollapsed === false) {
            return;
        }
        focusInput();
    }

    closer.addEventListener("click", close);
    scroll.addEventListener("click", onClick);
    // One listener, on the box: the entry's keys bubble to it, and the entry is disabled mid-command, so a
    // listener on the entry alone would stop hearing Ctrl+C the moment a command started.
    panel.addEventListener("keydown", onKeyDown);

    refreshPrompt();
    if (!runnable) {
        say("err", unavailable);
    }

    return {
        open,
        close,
        toggle,
        focus,
        isOpen: () => visible,
        busy: () => working,
    };
}
