// web/app/terminal.js - the line editor: the prompt, the echo, the history and the completion, and no DOM at all.
//
// The contract is `web/terminal.md`. Since N20 owns the grid, this file draws nothing: it writes the bytes a terminal
// would show - the prompt with its colour, the echo of what is typed, `^C`, each command's stdout and stderr - through
// `write`, and it reads keystrokes off `key`, encoded by `crates/terminal/src/keys.rs` to exactly what a terminal
// sends. The Rust half interprets them (SGR colour, cursor motion, erase, scrollback), so there is one owner of the
// terminal's contents and the scrollback is one stream.
//
// What stays here is the model N19 built and tested, because a page has no pty and no readline: nobody echoes input
// for us, so the line, its caret, the history ring, the completion and "a command is running" are the page's.
//
// Three rules this file is built around:
//
// - Nothing throws. A keystroke it does not recognise changes nothing, a completion that fails leaves the line as
//   typed, and a shell that throws becomes one line of output and a code.
// - An escape sequence is never mangled. `crates/terminal` sends one keystroke's bytes per call, so a sequence is
//   whole when it arrives: it is matched against the table below, and anything unrecognised is dropped as a sequence
//   rather than leaked into the line as text.
// - The page is the pty as well as the shell. There is no tty to turn `\n` into `\r\n` (ONLCR), so output is
//   normalised here; without that, every line of an applet's output would stair-step down the grid.
//
// The editor itself is `createLineEditor`, at the bottom, and everything it uses is exported beside it so
// `web/tools/test-terminal.mjs` can test the pieces on their own in Node - which has no jsdom and needs none.

export const HISTORY_LINES = 1000;
export const DEFAULT_USER = "user";

// The host half of the prompt, as upstream's own shell integration composes it: `<user>@<host>:<path>[$|#] `.
const HOST = "rscode";

// The sequences this file writes: the prompt is green, as a shell's prompt is in the workbench's own terminal, and
// Ctrl+L and the `clear` builtin erase the screen and put the cursor in the corner.
export const CLEAR = "\x1b[2J\x1b[H";
export const PROMPT_START = "\x1b[32m";
export const PROMPT_END = "\x1b[0m";
const ERASE_LINE = "\r\x1b[K";
const ERASE_RIGHT = "\x1b[K";
const CONTROL = "\r\n";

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

// The prompt string, `$` and a trailing space included: it is written before the line being edited and before every
// echoed command, so a copied line reads as the shell's own would.
export function promptText({ cwd = "/", root = "/", user = DEFAULT_USER } = {}) {
    const name = typeof user === "string" && user !== "" ? user : DEFAULT_USER;
    return `${name}@${HOST}:${promptPath(cwd, root)}$ `;
}

// The history ring behind the arrows. It keeps the draft that was in the line when the walk started, so Down from the
// newest entry comes back to what was being typed rather than to an empty line.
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

    // An empty line is not an entry and neither is a repeat of the last one, which is a shell's rule and what makes
    // `ls`, Enter, Enter, Up reach `ls` rather than an empty line.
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

    // Older, given what is in the line now so the first step can keep it as the draft. `null` when there is nothing
    // older, which the caller reads as "leave the line alone".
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
// prefix, and when there is nothing to extend the options are `listing` for the grid to show. `from` is the shell's
// index of the word's first character and the caret is where the word ends.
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

/* ---------------------------------------------------------------- bytes to keystrokes */

// One keystroke arrives as the bytes a terminal would send (`crates/terminal/src/keys.rs`), and the editor reads them
// as tokens: `text` inserts, and every other kind is one thing a line editor does. A byte or a sequence that means
// nothing here is not a token at all, so it changes nothing.
//
// `\x1b[100~` is the bracketed-paste opening and `\x1b[201~` its close: the page's own `paste` path carries the text,
// so both are sequences this table does not know, and dropping them is right.

// A control byte to what it does. `\t` is Tab and `\r`/`\n` are Enter; the rest are the chords a terminal owns.
const CONTROL_BYTES = new Map([
    [0x03, "interrupt"], // Ctrl+C
    [0x04, "eof"], // Ctrl+D
    [0x09, "tab"],
    [0x0a, "enter"],
    [0x0c, "clear"], // Ctrl+L
    [0x0d, "enter"],
    [0x08, "backspace"], // Ctrl+H, which some terminals send for Backspace
    [0x15, "kill"], // Ctrl+U
    [0x7f, "backspace"],
]);

// The final byte of a cursor sequence with no parameters.
const CURSOR_SEQUENCES = new Map([
    ["A", "up"],
    ["B", "down"],
    ["C", "right"],
    ["D", "left"],
    ["H", "home"],
    ["F", "end"],
]);

// The numbered sequences, which is how a keyboard sends Home, Delete and End.
const NUMBERED_SEQUENCES = new Map([
    ["1", "home"],
    ["3", "delete"],
    ["4", "end"],
]);

const ENCODER = new TextEncoder();
let decoder = null;

function toBytes(value) {
    if (value instanceof Uint8Array) {
        return value;
    }
    if (typeof value === "string") {
        return ENCODER.encode(value);
    }
    if (value && ArrayBuffer.isView(value)) {
        return new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    }
    if (Array.isArray(value)) {
        return Uint8Array.from(value);
    }
    return new Uint8Array(0);
}

function toText(bytes) {
    decoder ??= new TextDecoder();
    return decoder.decode(bytes);
}

// One escape sequence, from `at` to the end of it: a CSI (`\x1b[` parameters final), an application-mode cursor
// (`\x1bOA`) or a bare two-byte sequence. It answers how many bytes it took and what it means, and `null` for a
// sequence this file does not act on - which the caller drops whole, so `\x1b[99z` cannot leak `[99z` into the line.
function sequence(bytes, at) {
    const next = bytes[at + 1];
    if (next === undefined) {
        return { length: 1, kind: null };
    }
    if (next === 0x5b) {
        // CSI: parameters and intermediates, then a final byte in 0x40..=0x7e.
        let end = at + 2;
        while (end < bytes.length && !(bytes[end] >= 0x40 && bytes[end] <= 0x7e)) {
            end += 1;
        }
        if (end >= bytes.length) {
            return { length: bytes.length - at, kind: null };
        }
        const final = String.fromCharCode(bytes[end]);
        const parameters = String.fromCharCode(...bytes.subarray(at + 2, end));
        const length = end - at + 1;
        if (parameters === "") {
            return { length, kind: CURSOR_SEQUENCES.get(final) ?? null };
        }
        if (final === "~") {
            return { length, kind: NUMBERED_SEQUENCES.get(parameters) ?? null };
        }
        // `\x1b[1;5A` and its neighbours: a modified cursor key, which this line editor has no meaning for.
        return { length, kind: null };
    }
    if (next === 0x4f) {
        // `\x1bOA`: the arrows in application cursor mode, which an applet may turn on and which mean the same here.
        const final = bytes[at + 2];
        if (final === undefined) {
            return { length: 2, kind: null };
        }
        return { length: 3, kind: CURSOR_SEQUENCES.get(String.fromCharCode(final)) ?? null };
    }
    // `\x1b` and one more byte: a sequence this file does not know, dropped with its payload.
    return { length: 2, kind: null };
}

// The bytes of one keystroke as the tokens the editor acts on, in order.
export function tokens(value) {
    const bytes = toBytes(value);
    const read = [];
    let at = 0;
    while (at < bytes.length) {
        const byte = bytes[at];
        if (byte === 0x1b) {
            const found = sequence(bytes, at);
            at += found.length;
            if (found.kind !== null) {
                read.push({ kind: found.kind });
            }
            continue;
        }
        if (byte < 0x20 || byte === 0x7f) {
            const kind = CONTROL_BYTES.get(byte);
            if (kind !== undefined) {
                read.push({ kind });
            }
            at += 1;
            continue;
        }
        // A run of printable bytes: one `text` token, decoded as UTF-8, which is what a keystroke and a paste of
        // several characters both are.
        let end = at;
        while (end < bytes.length && bytes[end] >= 0x20 && bytes[end] !== 0x7f && bytes[end] !== 0x1b) {
            end += 1;
        }
        read.push({ kind: "text", text: toText(bytes.subarray(at, end)) });
        at = end;
    }
    return read;
}

/* ---------------------------------------------------------------- the line, as the grid measures it */

// How many columns a character takes: East Asian wide and emoji are two cells in the grid, everything else is one.
// Combining marks are counted as one here, which is the one place a caret can land a cell off.
function wide(code) {
    return (
        (code >= 0x1100 && code <= 0x115f) ||
        (code >= 0x2e80 && code <= 0xa4cf) ||
        (code >= 0xac00 && code <= 0xd7a3) ||
        (code >= 0xf900 && code <= 0xfaff) ||
        (code >= 0xfe30 && code <= 0xfe6f) ||
        (code >= 0xff00 && code <= 0xff60) ||
        (code >= 0xffe0 && code <= 0xffe6) ||
        (code >= 0x1f300 && code <= 0x1f64f) ||
        (code >= 0x1f900 && code <= 0x1f9ff) ||
        (code >= 0x20000 && code <= 0x3fffd)
    );
}

// The columns a piece of the line takes.
export function columns(text) {
    let total = 0;
    for (const character of String(text ?? "")) {
        total += wide(character.codePointAt(0)) ? 2 : 1;
    }
    return total;
}

// The index one character before `at`, so a surrogate pair is one Backspace: a line editor may not cut one in half.
function back(text, at) {
    if (at <= 0) {
        return 0;
    }
    const low = text.charCodeAt(at - 1);
    if (low >= 0xdc00 && low <= 0xdfff && at >= 2) {
        const high = text.charCodeAt(at - 2);
        if (high >= 0xd800 && high <= 0xdbff) {
            return at - 2;
        }
    }
    return at - 1;
}

// The index one character after `at`, for Delete.
function forward(text, at) {
    if (at >= text.length) {
        return text.length;
    }
    const high = text.charCodeAt(at);
    if (high >= 0xd800 && high <= 0xdbff && at + 1 < text.length) {
        const low = text.charCodeAt(at + 1);
        if (low >= 0xdc00 && low <= 0xdfff) {
            return at + 2;
        }
    }
    return at + 1;
}

/* ---------------------------------------------------------------- the editor */

/**
 * createLineEditor({ engine, shell, tree, write, done }) -> { key, paste, start, busy }
 *
 * `write(bytes)` is everything that reaches the grid - the prompt, the echo, each command's output - and `done(code)`
 * is one command finished, which is what the workbench's running indicator reads.
 *
 * The editor writes the prompt itself, so a page whose shell is missing still shows one and says so instead of
 * leaving a blank grid, and every method answers whatever it was handed.
 */
export function createLineEditor({ engine = null, shell = null, tree = null, write = null, done = null } = {}) {
    const ink = typeof write === "function" ? write : () => {};
    const finished = typeof done === "function" ? done : () => {};
    const history = new History({ limit: HISTORY_LINES, entries: Array.isArray(shell?.history) ? shell.history : [] });

    let line = "";
    let caret = 0;
    let running = false;
    let aborted = false;
    let started = false;

    const missing = [!engine ? "engine" : null, !shell ? "shell" : null].filter(Boolean).join(" or ");
    const runnable = missing === "";
    const unavailable = runnable ? "" : `rscode: the terminal has no ${missing}, so no command can run.`;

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

    // The tree's root is the tree's own business - the WASI tree roots at "/" and says nothing else - so a tree that
    // names one is honoured and one that does not gets "/".
    function treeRoot() {
        const named = tree?.root ?? shell?.root;
        return typeof named === "string" && named !== "" ? named : "/";
    }

    function promptString() {
        return promptText({ cwd: shell?.cwd, root: treeRoot(), user: user() });
    }

    // The prompt in its colour: green, then reset, so the line typed after it draws in the foreground colour.
    function prompt() {
        return `${PROMPT_START}${promptString()}${PROMPT_END}`;
    }

    // Output, as an applet streams it: a page has no tty to turn `\n` into `\r\n` for it, so the editor is the tty
    // and does it here. A `\r` of its own is a progress bar redrawing itself and is left alone.
    function stream(text) {
        ink(String(text ?? "").replace(/\r?\n/g, CONTROL));
    }

    // The line redrawn from its first column, with the caret put back where it belongs: what every edit that is not
    // an append needs, and what makes Backspace in the middle of a line honest.
    function draw() {
        const after = columns(line.slice(caret));
        ink(`${ERASE_LINE}${prompt()}${line}${after > 0 ? `\x1b[${after}D` : ""}`);
    }

    function insert(text) {
        if (text === "") {
            return;
        }
        if (caret === line.length) {
            line += text;
            caret = line.length;
            ink(text);
            return;
        }
        line = `${line.slice(0, caret)}${text}${line.slice(caret)}`;
        caret += text.length;
        draw();
    }

    function eraseBack() {
        if (caret === 0) {
            return;
        }
        const at = back(line, caret);
        line = `${line.slice(0, at)}${line.slice(caret)}`;
        caret = at;
        draw();
    }

    function eraseForward() {
        if (caret >= line.length) {
            return;
        }
        line = `${line.slice(0, caret)}${line.slice(forward(line, caret))}`;
        draw();
    }

    function move(to) {
        const next = Math.max(0, Math.min(to, line.length));
        if (next === caret) {
            return;
        }
        caret = next;
        draw();
    }

    function walk(direction) {
        const value = direction === "previous" ? history.previous(line) : history.next();
        if (value === null) {
            return;
        }
        line = String(value);
        caret = line.length;
        draw();
    }

    function complete() {
        if (typeof shell?.complete !== "function") {
            return;
        }
        let answer = null;
        try {
            answer = shell.complete(line, caret);
        } catch {
            // A completion that throws leaves the line exactly as it was typed.
            return;
        }
        if (!answer || !Array.isArray(answer.options)) {
            return;
        }
        const done = completion({ line, cursor: caret, from: Number(answer.from), options: answer.options });
        const changed = done.line !== line;
        if (changed) {
            line = done.line;
            caret = done.cursor;
        }
        if (done.listing.length > 0) {
            // The options go above the line being edited, which is redrawn under them.
            ink(`${CONTROL}${done.listing.join("  ")}${CONTROL}`);
            draw();
            return;
        }
        if (changed) {
            draw();
        }
    }

    // Ctrl+L and the `clear` builtin: the screen and the scrollback's visible part go, and the line comes back under
    // its prompt with the caret where it was.
    function clear() {
        ink(CLEAR);
        draw();
    }

    // Ctrl+U: the line from its start to the caret is what a shell's kill takes, and the line editor has no earlier
    // word to fall back to.
    function killLine() {
        line = line.slice(caret);
        caret = 0;
        draw();
    }

    function interrupt() {
        if (running) {
            // There is no signal to send to a wasm instance: the editor stops listening instead, and the prompt comes
            // back when the promise settles. Until then the line is not the user's - a second command would overlap
            // the one that is still running.
            aborted = true;
            ink(`${ERASE_RIGHT}^C`);
            return;
        }
        // Ctrl+C on a line that is not running: the line is thrown away where it stands, and `^C` is what a
        // terminal shows for it.
        line = "";
        caret = 0;
        ink(`${ERASE_RIGHT}^C${CONTROL}${prompt()}`);
    }

    function remember(text) {
        history.record(text);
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

    // One line through the shell, awaited: the echo is already on the grid (Enter wrote the newline), so this writes
    // the output, then the exit code out, then either the next prompt or nothing at all if the shell exited.
    async function run(typed) {
        remember(typed);
        if (!runnable) {
            ink(`${unavailable}${CONTROL}${prompt()}`);
            finished(0);
            return;
        }
        running = true;
        aborted = false;
        let code = 0;
        try {
            const answer = await shell.run(typed, {
                onStdout: (text) => {
                    if (!aborted) {
                        stream(text);
                    }
                },
                onStderr: (text) => {
                    if (!aborted) {
                        stream(text);
                    }
                },
                // The `clear` builtin erases through here, and the prompt `run` writes afterwards is the one the
                // user types after: the line being edited is empty, so there is nothing to redraw. A cancelled
                // command's clear is dropped with the rest of its output.
                onClear: () => {
                    if (!aborted) {
                        ink(CLEAR);
                    }
                },
            });
            if (typeof answer?.code === "number") {
                code = answer.code;
            }
        } catch (thrown) {
            if (!aborted) {
                stream(`rscode: ${typed === "" ? "the command" : typed} did not run: ${reason(thrown)}${"\n"}`);
            }
        }
        running = false;
        if (aborted) {
            aborted = false;
            ink(CONTROL);
        }
        if (shell?.exited === true) {
            // The terminal's own command ended it: the workbench closes its view on `done`, and a shell that has
            // exited has no prompt to write.
            finished(typeof shell.exitCode === "number" ? shell.exitCode : code);
            return;
        }
        finished(code);
        ink(prompt());
    }

    function submit(typed = line) {
        if (running) {
            // A second Enter must not queue a command: a wasm instance cannot be preempted, and two would overlap.
            return;
        }
        line = "";
        caret = 0;
        ink(CONTROL);
        // Reported through the editor's own path so a failure cannot reach the page's `unhandledrejection` handler.
        run(typed).catch((thrown) => stream(`rscode: the terminal failed: ${reason(thrown)}\n`));
    }

    function eof() {
        // Ctrl+D on an empty line: the terminal's own command, `exit`, decides - the workbench closes its view when
        // the shell reports it has exited, and a page has nothing to close a workbench view with.
        if (line !== "") {
            return;
        }
        submit("exit");
    }

    function paste(text) {
        if (running) {
            // Nothing is being edited while a command runs, and a paste must not start one either.
            return;
        }
        // One line: a pasted newline would be a second command, and the editor runs one at a time.
        insert(String(text ?? "").replace(/\r\n|\r|\n/g, " "));
    }

    function apply(token) {
        if (running) {
            // While a command runs the keys are not the line's: Ctrl+C stops listening and every other key - Enter
            // included - is swallowed.
            if (token.kind === "interrupt") {
                interrupt();
            }
            return;
        }
        switch (token.kind) {
            case "text":
                insert(token.text);
                return;
            case "enter":
                submit();
                return;
            case "tab":
                complete();
                return;
            case "backspace":
                eraseBack();
                return;
            case "delete":
                eraseForward();
                return;
            case "left":
                move(back(line, caret));
                return;
            case "right":
                move(forward(line, caret));
                return;
            case "home":
                move(0);
                return;
            case "end":
                move(line.length);
                return;
            case "up":
                walk("previous");
                return;
            case "down":
                walk("next");
                return;
            case "interrupt":
                interrupt();
                return;
            case "clear":
                clear();
                return;
            case "kill":
                killLine();
                return;
            case "eof":
                eof();
                return;
            default:
                return;
        }
    }

    return {
        // One keystroke, as `crates/terminal/src/keys.rs` encoded it.
        key(bytes) {
            for (const token of tokens(bytes)) {
                apply(token);
            }
        },
        paste,
        // The first prompt, once: the page calls it when the panel is first opened, and a second call writes nothing.
        start() {
            if (started) {
                return;
            }
            started = true;
            if (!runnable) {
                ink(`${unavailable}${CONTROL}`);
            }
            ink(prompt());
        },
        busy() {
            return running;
        },
    };
}
