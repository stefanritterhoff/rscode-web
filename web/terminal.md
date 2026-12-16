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

## The four halves

```
busybox.wasm          wasm32-wasip1, built by web/tools/build-busybox.sh
      ^ imports wasi_snapshot_preview1
web/app/wasi.js       the preview1 shim, and the runner: one instance per command
web/app/wasi-tree.js  the shim's Tree over the page's tree, writes through the page's queue
      ^ exports createEngine / run over a Tree
web/app/shell.js      the shell: quotes, globs, variables, pipes, redirects, builtins
      ^ exports createShell
web/app/terminal.js   the panel: scrollback, prompt, input, history, completion
      ^ exports mount
web/app/index.html    two lines: build the Tree, mount the panel
```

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
// web/app/terminal.js
export function mount({ element, engine, shell, tree }) -> Terminal
// Terminal: { open(), close(), toggle(), focus(), isOpen(), busy() }
```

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

## Why the panel is DOM and not GPUI

`ghostty_vt` does not compile for wasm (11 of 13 crates check; it and `treesitter` do not), and the
workbench's terminal module is behind the v1 fence with it. A terminal drawn by the port therefore
costs porting that module plus a VT engine, which `web/plan.md` prices in weeks. The panel here is
the page's own, in the page shell the pickers and the grammar fetch already live in, and it is
`globalThis.rscode.term` - one object - so the day the workbench draws its own panel, the engine,
the shim and the shell stay and the surface is what is replaced.
