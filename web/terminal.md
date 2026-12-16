# The terminal

How a page runs programs, and what it cannot run. This file is the contract the four halves of the
terminal are written against; `web/plan.md` holds the queue row and `web/decisions.md` the reasoning.

## What runs

`busybox` compiled to `wasm32-wasip1`: one module, ~400 applets, fetched once when the terminal is
first opened and never part of the first load. Its own shell (`ash`) does not run, and the reason is
the whole shape of this design: **WASI preview1 has no `fork`, no `exec` and no `spawn`**. `ash`
parses a line and then forks for every word that is not a builtin, so without those three calls it is
a parser that cannot reach its applets. So the parser is ours (`web/app/shell.js`) and busybox is a
library of one-shot programs.

An applet is one `WebAssembly.Instance`, argv and stdio, then `proc_exit`. That covers most of what a
terminal is used for over an open folder - `ls`, `cat`, `grep -rn`, `sed`, `wc`, `find`, `sort`,
`head`, `du`, `tree`, `xargs` apart - and it is why there is no PTY, no job control and no signal
handling: nothing here outlives one command.

## The parts

```
busybox.wasm            wasm32-wasip1, built by web/tools/build-busybox.sh
      ^ imports wasi_snapshot_preview1
web/app/wasi.js         the preview1 shim, and the runner: one instance per command
web/app/wasi-tree.js    the shim's Tree over the folder the page has open
      ^ exports createEngine / run over a Tree
web/app/shell.js        the shell: quotes, globs, variables, pipes, redirects, builtins
web/app/terminal.js     the line editor: prompt, echo, history, completion - and no DOM at all
      ^ globalThis.rscode.term.run / .key, answered by rscode_term_write
crates/terminal         the VT engine (alacritty_terminal) and the keystroke-to-bytes table
crates/app              terminal_view: the grid, drawn by GPUI, in the workbench's bottom panel part
```

The split is by who owns the screen, and after N20 that is one side only: **the page writes every byte
that reaches the grid** - the prompt, the echo of what was typed, and each command's output - and the Rust
side interprets them. Nothing in Rust draws a prompt of its own, so there is one owner of the terminal's
contents and the scrollback is one stream.

## The contracts

Frozen; change one and change this file in the same commit.

```js
// web/app/wasi.js
export async function createEngine({ url = "busybox.wasm" } = {}) -> Engine
// Engine.run(argv, io) -> Promise<{ code, stdout, stderr }>
//   argv: string[]           argv[0] is the applet name, as busybox's own multiplexer expects
//   io: {
//     tree: Tree,            // required
//     cwd: string,           // absolute, "/" is the tree's root
//     env: Record<string, string>,
//     stdin?: Uint8Array | null,
//     onStdout?(text: string), onStderr?(text: string),   // streamed as the applet writes
//     limitBytes?: number,   // stdout + stderr cap, 8 MiB by default
//   }
```

```js
// A Tree is the folder the editor has open, in the shape preview1 needs.
// Paths are absolute and normalised ("/", "/a/b"); the root is the opened folder, not the host's "/".
export interface Tree {
  list(path): Array<{ name, kind: "file" | "directory", size }> | null
  stat(path): { kind, size, mtime } | null
  read(path): Uint8Array | null
  write(path, bytes): boolean
  mkdir(path): boolean
  remove(path): boolean
  rename(from, to): boolean
}
```

```js
// web/app/shell.js
export function createShell({ engine, tree, env, cwd }) -> Shell
// Shell.run(line, io) -> Promise<{ code }>
//   io: { onStdout(text), onStderr(text), stdin?, onClear? }
// Shell.complete(line, cursor) -> { from, options: string[] }   // Tab
// Shell.cwd, Shell.env, Shell.history: string[]
// Shell.exited, Shell.exitCode   // the user typed `exit`; `{ code }` cannot say it
```

`engine.applets` is read live and is authoritative when it is an array: a name it does not hold
answers `sh: <name>: not found` with 127 and no `run` call. It is `undefined` while the module has not
listed itself yet, and that means "run it and let the engine answer" - which is why the page's lazy
engine returns `undefined` rather than `[]` before busybox's `--list` has run.

```js
// web/app/terminal.js - no DOM, no element: it owns the line and writes bytes
export function createLineEditor({ engine, shell, tree, write, done }) -> LineEditor
//   write(bytes: Uint8Array | string)   what reaches the grid: prompt, echo, output
//   done(code: number)                  a command finished
// LineEditor: {
//   key(bytes),        // a keystroke, already encoded by crates/terminal/src/keys.rs
//   paste(text),       // a paste from the browser
//   start(),           // write the first prompt
//   busy(),            // a command is running
// }
```

The four bridge names above are the whole seam: `rscode_term_write` and `rscode_term_done` are the
module's exports, `globalThis.rscode.term.key` and `.paste` are the page's, and `web/app/index.html`
builds the pair once. `rscode_term_rows/cols` are the module's own business - the workbench knows its
panel's size and resizes the engine itself.

`rscode_toggle_terminal` is the one name the seam needs beyond those four, and only because the chord cannot be a keybinding: `Ctrl+\`` is `Backquote` on a US board and *shifted* `Equal` on a German one, so the workbench's matcher never produces the chord it binds, and the page is the only side that sees the raw event. The page matches every spelling a board emits (`Backquote`, `Equal`, `` ` ``, `´`, `Dead`) and asks Rust, which sets a flag for the next frame to take with `take_toggle()`; that frame calls `Workbench::toggle_terminal`, which shows the panel's `Terminal` tab while the panel holds the terminal and brings the editor-area tab forward when it does not - the same method the command palette entry and `workbench.action.terminal.toggleTerminal` run, because `TerminalViewPane._initializeTerminal` would start a second panel terminal and a page cannot start a second shell.

## What the shim answers, and what it declines

Every preview1 import is answered; none traps. The ones that cannot be honest are answered with the
behaviour written here rather than a `panic!`:

- `poll_oneoff` returns at once, so `sleep` is a no-op instead of a locked-up page. A command that
  waits is a command that must not exist in a page.
- Stdout and stderr are capped (8 MiB). `yes`, `cat /dev/urandom` and `find /` end with a message
  rather than a frozen tab - a wasm instance cannot be preempted, so the cap is what stands in for a
  signal.
- `proc_exit` is the only way out; a module that traps is reported as a trap with its exit code.
- No `sock_*`: no `wget`, no `nc`. A page has its own network and it is not a raw socket.
- A file the page could not decode - not UTF-8, or over its one-megabyte text limit - has no bytes to
  hand over, so `read` answers `EIO` rather than emptiness. That is why `grep -r` over a folder holding an
  image finds its matches and still exits 2, naming the file: the honest reading of a file whose content
  the page does not have, and the reason the exit code is not the thing to check there.

Two things the guest cannot say, and what the shim does about each:

- **Whether a path is absolute, or relative to the cwd.** wasi-libc strips the preopen prefix off an
  absolute path, so `a.txt` and `/a.txt` both arrive at `path_open` as `a.txt`. The shim reads that as being
  under the shell's cwd, which is what makes `cd src; cat a.txt` right, and falls back to the tree's root
  when the cwd reading names nothing and the root reading does - which is what makes `cd src; cat /a.txt`
  right. Where both exist the cwd reading wins, so an absolute path to a file that exists under the cwd
  *and* at the root reads the one under the cwd. preview1 has no `chdir` either, so `cd` is the shell's own
  state and every applet starts at the root of what it was handed.
- **`--list`, which is not an applet's name** but an option of busybox's own multiplexer: it runs as
  `["busybox", "--list"]`, and as `argv[0]` it answers `-list: applet not found`. It arrives on **fd 2**,
  because busybox opens with `dup2(1, 2)` and `dup` is `ENOSYS` here. The engine reads both streams.

## What is not in it

`sh`, `ash`, `hush` (fork), `xargs` and `find -exec` and `time` and `nice` (fork), `vi`/`ed`
(terminal control), `crontab`, `init`, `su`, `chroot`. `busybox <applet>` is the honest list; the
panel's `help` prints what the module reported it can do.

Command substitution (`$(...)`, backticks) and job control are not in the shell. Both are written
here because both are the first things a reader will type: `$(...)` is a second pipeline and
`createShell` can run one, so it is a small gap, not a missing design; job control needs a process
model preview1 does not have, and it is not coming.

## Where the terminal is drawn, and who owns the line

**The engine is `alacritty_terminal`, from git master**, compiled into `app.wasm`: the reasoning, the
measurements and the two claims that turned out wrong are in `web/decisions.md`. The short version is that
Ghostty's engine has a better wasm artifact and cannot be called from our Rust (for wasm it is a standalone
module, not a static library), while `alacritty_terminal` is a library that happens to build for wasm from
master - so cells are borrowed per frame rather than copied, and `Term::damage` means only what changed is
drawn again.

**There is still no pty, and that decides the seam.** WASI preview1 has no pty and the applet is one-shot,
so nothing echoes input for us and there is no readline in the guest. The line editor therefore stays where
it already was: `web/app/terminal.js`, which keeps the prompt, the echo, the history ring and the completion
it had as a panel - and stops drawing. It writes bytes into the terminal instead, and reads keystrokes out
of it.

That bridge is two directions, four names and one ask:

```js
// The page calls these, exported from the module (wasm-bindgen, `crates/app/src/terminal_bridge.rs`).
rscode_term_write(bytes: Uint8Array)   // feed the VT: output, prompt, echo - everything on screen
rscode_term_done(code: number)         // a command finished; the caret goes back to the prompt
rscode_toggle_terminal()               // the page's Ctrl+`: show or hide the panel's Terminal tab

// Rust calls these, on the object the page published (like `globalThis.rscode.fs`).
globalThis.rscode.term.key(bytes: Uint8Array)   // one keystroke, already encoded to what a terminal sends
globalThis.rscode.term.paste(text: string)      // a paste, whether or not the terminal is in bracketed mode
```

A keystroke travels out and comes back as bytes, which looks like a detour and is what keeps the echo
honest: the same path handles backspace, ctrl-c's `^C`, a command that switches to the alternate screen and
one that redraws a progress bar with `\r`.

**What moved into Rust.** Interpreting the stream: SGR colour, cursor motion, erase, scroll regions,
alternate screen, wide and combining characters, bracketed paste, mouse reporting modes, resize reflow,
scrollback, `Term::damage` for redrawing, and the keystroke-to-bytes table (`crates/terminal/src/keys.rs`)
that knows about application-cursor mode and modifiers.

**What is the page's still.** The shell, the prompt's text - `user@rscode:/path$` - the history, the
completion, and knowing when a command is running. Those are the parts N19 built and tested, and they did
not change except for where they write.

**Where it is drawn.** Not in the page at all: the grid is `crates/app/src/workbench/terminal_view_web.rs`, and there is one of it, because a page runs one shell behind the `terminal_bridge` singleton. What the workbench holds is the grid and a `TerminalLocation` (`Panel` or `Editor`, upstream's name), and two hosts place that one grid: `terminal_panel_body` puts it in the panel's `Terminal` container, where it is the panel's default and `Ctrl+J` shows it like any other view, and `terminal_editor_body` puts it in an editor-area tab (`workbench/terminal_editor_web.rs`) named `Terminal`, a `vscode-terminal` resource at `/terminal/1` that opens the way the Settings editor does. Moving it changes the host and nothing else - the cwd, the history and the scrollback survive, because the engine is never touched. Rows are read from the engine on `Term::damage`, shaped once and cached, and repainted from that cache when the damage is `Damage::None`; the palette is rebuilt from the theme and handed to the engine with `set_palette` when its fingerprint changes. The label the crate reads is a `Cell` and not a glyph-bearing cell, so a combining mark that the engine attaches to a cell is dropped on the way to the screen.
