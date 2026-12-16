// The WASI preview1 host, and the runner that executes one busybox applet per command.
//
// `busybox.wasm` is a `wasm32-wasip1` command module: it imports `wasi_snapshot_preview1` and nothing else, so
// this file is the whole machine it runs on. Every one of the 46 preview1 functions is answered; a call this
// host cannot be honest about answers an errno rather than trapping, because a trap in a page is a dialog and
// an errno is a message the applet prints. The layouts below are `wasip1`'s `typenames.witx`, not guesses:
// errno is its 77th value `notcapable`, `fdstat` is 24 bytes, `filestat` 64, `dirent` 24, `event` 40.
//
// Three things shape the whole file:
//
// - **The file system is a Tree** - the folder the editor has open, in the shape `web/terminal.md` freezes:
//   `list`, `stat`, `read`, `write`, `mkdir`, `remove`, `rename` over absolute, normalised paths. The shim
//   never touches a browser API, so `web/tools/test-wasi.mjs` runs it on an in-memory Tree under node.
// - **`fd_readdir` is real**, not a stub: `ls` walks it, and so does every applet that recurses, so the
//   dirents carry `d_next`, `d_ino`, `d_namlen` and `d_type`, and resuming from a cookie works.
// - **Two things stand in for the signals a page does not have.** A wasm instance cannot be preempted, so
//   stdout and stderr together are capped (8 MiB) and the applet is stopped by throwing out of `fd_write`;
//   and `poll_oneoff` answers every subscription as ready at once, which is what makes `sleep` a no-op
//   instead of a locked-up tab. Both are `web/terminal.md`'s, and both are the reason a command that waits
//   is a command that must not exist in a page.
//
// The cwd is the one part of the ABI that cannot be honest, and it is worth knowing why before reading
// `resolve`. wasi-libc keeps the process's working directory itself and preview1 has no call that sets it,
// so an applet's cwd is always "/" and `getcwd` always answers "/". A path in argv therefore reaches this
// file already resolved against "/": wasi-libc strips the preopen prefix, so `/src/a.txt` arrives as
// `src/a.txt`, `/` arrives as `""` and `.` arrives as itself. That leaves exactly one rule that can be
// written down, and one consequence that has to be stated:
//
// - **A relative path is relative to `io.cwd`.** That is what makes `cd src` mean anything: a bare `ls` is
//   `opendir(".")`, `cat main.rs` is `main.rs`, and `grep -rn foo .` recurses from the shell's folder, all
//   of which are the commands a terminal is made of. A path of `""` is still the preopen's own root, since
//   that is what an absolute `/` arrives as, so `ls /` and `grep -rn x /` are the tree's root.
// - **An absolute path in argv is read relative to `io.cwd` too, and that is the cost.** `cat a.txt` at
//   `cwd /src` and `cat /a.txt` at `cwd /src` are the same call to this host - wasi-libc resolved the
//   absolute one before we saw it - so one of them has to lose. This file answers the relative reading,
//   because the shell resolves its own paths against the cwd too (`cd`, `>` and globs are all
//   `toTreePath(cwd, word)`), and because losing it means `cd src; ls` lists the parent folder. The shell
//   can spell an absolute path relative to the cwd (`../hello.txt`) if it wants the other reading; nothing
//   here can tell the two apart. At `cwd "/"`, where the panel starts, they are the same path.

// ### The ABI's numbers
//
// Named the way `typenames.witx` names them, because a reader checking `fd_seek` against the spec should
// not have to hold two vocabularies. `ERRNO` is exported for `web/tools/test-wasi.mjs`, which asserts
// against these rather than against bare integers.

export const ERRNO = {
    SUCCESS: 0,
    TOOBIG: 1,
    ACCES: 2,
    ADDRINUSE: 3,
    ADDRNOTAVAIL: 4,
    AFNOSUPPORT: 5,
    AGAIN: 6,
    ALREADY: 7,
    BADF: 8,
    BADMSG: 9,
    BUSY: 10,
    CANCELED: 11,
    CHILD: 12,
    CONNABORTED: 13,
    CONNREFUSED: 14,
    CONNRESET: 15,
    DEADLK: 16,
    DESTADDRREQ: 17,
    DOM: 18,
    DQUOT: 19,
    EXIST: 20,
    FAULT: 21,
    FBIG: 22,
    HOSTUNREACH: 23,
    IDRM: 24,
    ILSEQ: 25,
    INPROGRESS: 26,
    INTR: 27,
    INVAL: 28,
    IO: 29,
    ISCONN: 30,
    ISDIR: 31,
    LOOP: 32,
    MFILE: 33,
    MLINK: 34,
    MSGSIZE: 35,
    MULTIHOP: 36,
    NAMETOOLONG: 37,
    NETDOWN: 38,
    NETRESET: 39,
    NETUNREACH: 40,
    NFILE: 41,
    NOBUFS: 42,
    NODEV: 43,
    NOENT: 44,
    NOEXEC: 45,
    NOLCK: 46,
    NOLINK: 47,
    NOMEM: 48,
    NOMSG: 49,
    NOPROTOOPT: 50,
    NOSPC: 51,
    NOSYS: 52,
    NOTCONN: 53,
    NOTDIR: 54,
    NOTEMPTY: 55,
    NOTRECOVERABLE: 56,
    NOTSOCK: 57,
    NOTSUP: 58,
    NOTTY: 59,
    NXIO: 60,
    OVERFLOW: 61,
    OWNERDEAD: 62,
    PERM: 63,
    PIPE: 64,
    PROTO: 65,
    PROTONOSUPPORT: 66,
    PROTOTYPE: 67,
    RANGE: 68,
    ROFS: 69,
    SPIPE: 70,
    SRCH: 71,
    STALE: 72,
    TIMEDOUT: 73,
    TXTBSY: 74,
    XDEV: 75,
    NOTCAPABLE: 76,
};

export const FILETYPE = {
    UNKNOWN: 0,
    BLOCK_DEVICE: 1,
    CHARACTER_DEVICE: 2,
    DIRECTORY: 3,
    REGULAR_FILE: 4,
    SOCKET_DGRAM: 5,
    SOCKET_STREAM: 6,
    SYMBOLIC_LINK: 7,
};

export const OFLAGS = { CREAT: 1, DIRECTORY: 2, EXCL: 4, TRUNC: 8 };
export const FDFLAGS = { APPEND: 1, DSYNC: 2, NONBLOCK: 4, RSYNC: 8, SYNC: 16 };
export const LOOKUPFLAGS = { SYMLINK_FOLLOW: 1 };
export const WHENCE = { SET: 0, CUR: 1, END: 2 };
export const CLOCKID = { REALTIME: 0, MONOTONIC: 1, PROCESS_CPUTIME: 2, THREAD_CPUTIME: 3 };

// The `rights` flags, in `typenames.witx`'s order, so bit n is the n-th row of the spec's list.
export const RIGHTS = {
    FD_DATASYNC: 1 << 0,
    FD_READ: 1 << 1,
    FD_SEEK: 1 << 2,
    FD_FDSTAT_SET_FLAGS: 1 << 3,
    FD_SYNC: 1 << 4,
    FD_TELL: 1 << 5,
    FD_WRITE: 1 << 6,
    FD_ADVISE: 1 << 7,
    FD_ALLOCATE: 1 << 8,
    PATH_CREATE_DIRECTORY: 1 << 9,
    PATH_CREATE_FILE: 1 << 10,
    PATH_LINK_SOURCE: 1 << 11,
    PATH_LINK_TARGET: 1 << 12,
    PATH_OPEN: 1 << 13,
    FD_READDIR: 1 << 14,
    PATH_READLINK: 1 << 15,
    PATH_RENAME_SOURCE: 1 << 16,
    PATH_RENAME_TARGET: 1 << 17,
    PATH_FILESTAT_GET: 1 << 18,
    PATH_FILESTAT_SET_SIZE: 1 << 19,
    PATH_FILESTAT_SET_TIMES: 1 << 20,
    FD_FILESTAT_GET: 1 << 21,
    FD_FILESTAT_SET_SIZE: 1 << 22,
    FD_FILESTAT_SET_TIMES: 1 << 23,
    PATH_SYMLINK: 1 << 24,
    PATH_REMOVE_DIRECTORY: 1 << 25,
    PATH_UNLINK_FILE: 1 << 26,
    POLL_FD_READWRITE: 1 << 27,
    SOCK_SHUTDOWN: 1 << 28,
    SOCK_ACCEPT: 1 << 29,
};

// Thirty bits, which is every right there is: what a preopen hands out, so wasi-libc's own `open` asks for
// nothing the tree cannot give.
const ALL_RIGHTS = (1 << 30) - 1;

// The cap `web/terminal.md` names. Exported so the panel can print the number it tripped.
export const DEFAULT_LIMIT = 8 * 1024 * 1024;

// The dirent and event sizes the witx layouts come to; named because the offsets below are arithmetic on them.
const DIRENT_SIZE = 24;
const EVENT_SIZE = 40;
const SUBSCRIPTION_SIZE = 40;

const EMPTY = new Uint8Array(0);

const encode = new TextEncoder();
const decodePath = new TextDecoder();

// ### Errors this file answers with
//
// A `WasiErr` never leaves an import: `answer()` turns it into the errno the guest sees. The two classes
// that do leave are the ones that unwind the instance on purpose - `proc_exit` and the output cap - and the
// runner catches exactly those.

class WasiErr extends Error {
    constructor(errno) {
        super(`wasi errno ${errno}`);
        this.errno = errno;
    }
}

class Exit extends Error {
    constructor(code) {
        super(`exit ${code}`);
        this.code = code;
    }
}

class OutputLimit extends Error {}

function fail(errno) {
    throw new WasiErr(errno);
}

// ### Paths
//
// `normalisePath` is the whole of path handling: a leading "/" restarts from the root, "." is dropped, ".."
// pops, and ".." at the root stays at the root. That last rule is the guest's own: it sees one preopen, so
// there is nothing above the opened folder to walk to, and answering EACCES instead would make `..` a trap
// for every applet that starts by resolving its own directory.

export function normalisePath(cwd, path) {
    const parts = [];
    const base = typeof path === "string" && path.startsWith("/") ? "/" : cwd || "/";
    for (const segment of `${base}/${path}`.split("/")) {
        if (segment === "" || segment === ".") {
            continue;
        }
        if (segment === "..") {
            parts.pop();
            continue;
        }
        parts.push(segment);
    }
    return `/${parts.join("/")}`;
}

// A path the guest handed us, as text: names are UTF-8, and a name that is not is a name we cannot answer.
function decodeName(bytes) {
    return decodePath.decode(bytes);
}

// ### Trees
//
// The shim speaks the Tree interface of `web/terminal.md` and nothing else, so `/tmp` is the same interface
// over a Map: the second preopen preview1 needs (every program that writes a temporary file opens
// `/tmp/...`), and it must not touch the opened folder. `web/app/wasi-tree.js` is the same interface over
// the page's tree; this one is here because the shim is useless without a `write` target that always works.

export function memoryTree() {
    // Keyed by absolute path inside this tree; "/" is the root and is never a key.
    const files = new Map();

    const parent = (path) => (path === "/" ? null : path.slice(0, path.lastIndexOf("/")) || "/");
    const name = (path) => path.slice(path.lastIndexOf("/") + 1);

    function entriesBelow(path) {
        const prefix = path === "/" ? "/" : `${path}/`;
        const found = new Map();
        for (const [candidate, node] of files) {
            if (!candidate.startsWith(prefix)) {
                continue;
            }
            const rest = candidate.slice(prefix.length);
            const cut = rest.indexOf("/");
            const child = cut === -1 ? rest : rest.slice(0, cut);
            if (!found.has(child)) {
                found.set(child, cut === -1 ? node.kind : "directory");
            }
        }
        return found;
    }

    return {
        list(path) {
            const node = path === "/" ? { kind: "directory" } : files.get(path);
            if (node && node.kind !== "directory") {
                return null;
            }
            const found = entriesBelow(path);
            if (!node && found.size === 0) {
                return null;
            }
            return [...found].map(([child, kind]) => ({
                name: child,
                kind,
                size: kind === "file" ? files.get(path === "/" ? `/${child}` : `${path}/${child}`).bytes.length : 0,
            }));
        },
        stat(path) {
            if (path === "/") {
                return { kind: "directory", size: 0, mtime: 0 };
            }
            const node = files.get(path);
            if (node) {
                return { kind: node.kind, size: node.bytes ? node.bytes.length : 0, mtime: 0 };
            }
            // A folder that exists only because a file was written below it, which is what a `mkdir` the
            // guest did not make looks like from here.
            const prefix = `${path}/`;
            for (const key of files.keys()) {
                if (key.startsWith(prefix)) {
                    return { kind: "directory", size: 0, mtime: 0 };
                }
            }
            return null;
        },
        read(path) {
            const node = files.get(path);
            return node && node.bytes ? node.bytes.slice() : null;
        },
        write(path, bytes) {
            if (path === "/" || parent(path) === null) {
                return false;
            }
            files.set(path, { kind: "file", bytes: Uint8Array.from(bytes) });
            return true;
        },
        mkdir(path) {
            if (path === "/") {
                return false;
            }
            if (files.has(path)) {
                return true;
            }
            files.set(path, { kind: "directory", bytes: null });
            return true;
        },
        remove(path) {
            if (path === "/") {
                return false;
            }
            // A folder that has no entry of its own still has what is below it, which is what a `mkdir` the
            // guest never made looks like: the shim asks `list` first and answers ENOTEMPTY itself.
            const victims = [...files.keys()].filter((key) => key === path || key.startsWith(`${path}/`));
            for (const key of victims) {
                files.delete(key);
            }
            return victims.length > 0;
        },
        rename(from, to) {
            if (!files.has(from)) {
                return false;
            }
            for (const candidate of [...files.keys()]) {
                if (candidate === from || candidate.startsWith(`${from}/`)) {
                    const moved = `${to}${candidate.slice(from.length)}`;
                    files.set(moved, files.get(candidate));
                    files.delete(candidate);
                }
            }
            return true;
        },
    };
}

// A Tree with nothing in it, for the one command that needs no filesystem (`busybox --list`).
const NOTHING = memoryTree();

// ### The shim
//
// `createShim` answers the ABI over one Tree. It is separate from `createEngine` so the ABI can be driven
// without a wasm module - `web/tools/test-wasi.mjs` binds a `WebAssembly.Memory` and calls the imports - and
// so a host that instantiates its own module can use it.
//
// The descriptor table is three streams, two preopens and whatever the guest opened: 0, 1, 2 are the
// command's stdin and its onStdout/onStderr; 3 is "/" (the Tree, read-write) and 4 is "/tmp" (in memory,
// read-write). Numbers are reused once closed, as a POSIX table's are.

export function createShim({
    argv = [],
    env = {},
    tree,
    cwd = "/",
    stdin = null,
    limitBytes = DEFAULT_LIMIT,
    onStdout = null,
    onStderr = null,
} = {}) {
    if (!tree || typeof tree.stat !== "function") {
        throw new TypeError("createShim: tree is the folder the applet runs over");
    }
    if (!Number.isFinite(limitBytes) || limitBytes <= 0) {
        throw new TypeError("createShim: limitBytes must be a positive number");
    }

    // Longest first, so `/tmp` wins over the tree's own root: `findMount` walks this in order and the first
    // match is the most specific one.
    const mounts = [
        { at: "/tmp", tree: memoryTree() },
        { at: "", tree },
    ];

    const startedCwd = normalisePath("/", cwd);

    // The delegated clock. `performance.now` is the monotonic one a page has; `Date.now` is the wall clock.
    const monotonic =
        typeof performance !== "undefined" && typeof performance.now === "function"
            ? () => performance.now()
            : () => Date.now();
    const monoStart = monotonic();

    // --- memory -----------------------------------------------------------------------------------------
    //
    // The module owns its memory, so the imports cannot capture it at construction: `bind` is called with
    // `instance.exports.memory` before `_start`. A view is re-derived whenever the buffer moves, which it
    // does on every `memory.grow`.

    let memory = null;
    let view = null;
    let bytes = null;

    function bind(instanceMemory) {
        memory = instanceMemory;
    }

    function data() {
        if (!memory) {
            throw new Error("createShim: bind(instance.exports.memory) must be called before the module runs");
        }
        if (view === null || view.buffer !== memory.buffer) {
            view = new DataView(memory.buffer);
            bytes = new Uint8Array(memory.buffer);
        }
        return view;
    }

    function u8(ptr, len) {
        data();
        return bytes.subarray(ptr, ptr + len);
    }

    function copyIn(ptr, len) {
        return len === 0 ? EMPTY : Uint8Array.from(u8(ptr, len));
    }

    function readName(ptr, len) {
        return decodeName(copyIn(ptr, len));
    }

    const toNumber = (value) => (typeof value === "bigint" ? Number(value) : value);

    // --- argv and environ -------------------------------------------------------------------------------
    //
    // Both are the same shape: a list of NUL-terminated strings, an array of pointers into one buffer, and a
    // sizes call that reports the count and the byte total including the terminators.

    function pack(list) {
        const parts = list.map((item) => encode.encode(item));
        const total = parts.reduce((sum, part) => sum + part.length + 1, 0);
        const buffer = new Uint8Array(total);
        const offsets = [];
        let at = 0;
        for (const part of parts) {
            offsets.push(at);
            buffer.set(part, at);
            at += part.length + 1;
        }
        return { count: parts.length, size: total, buffer, offsets };
    }

    const args = pack(argv.map((item) => String(item)));
    const environ = pack(Object.entries(env ?? {}).map(([key, value]) => `${key}=${value}`));

    function sizesOf(packed, countPtr, sizePtr) {
        const dv = data();
        dv.setUint32(countPtr, packed.count, true);
        dv.setUint32(sizePtr, packed.size, true);
        return ERRNO.SUCCESS;
    }

    function writePacked(packed, ptrsPtr, bufPtr) {
        const dv = data();
        for (let index = 0; index < packed.offsets.length; index += 1) {
            dv.setUint32(ptrsPtr + index * 4, bufPtr + packed.offsets[index], true);
        }
        if (packed.buffer.length > 0) {
            bytes.set(packed.buffer, bufPtr);
        }
        return ERRNO.SUCCESS;
    }

    // --- output -----------------------------------------------------------------------------------------
    //
    // One stream per direction, decoded incrementally so a write that splits a UTF-8 sequence still reaches
    // the panel as text, and one counter for both directions so the cap is the pair's, as `terminal.md`
    // writes it. The throw is the cap: it unwinds the instance, which is the only way to stop an applet.

    const streams = {
        1: { text: "", decoder: new TextDecoder(), push: onStdout },
        2: { text: "", decoder: new TextDecoder(), push: onStderr },
    };

    let written = 0;
    let limitTripped = false;

    function notify(stream, text) {
        if (typeof stream.push !== "function" || text === "") {
            return;
        }
        try {
            stream.push(text);
        } catch (thrown) {
            // The panel's own drawing must not fail a command; the console is where its bug belongs.
            console.warn("wasi: an output callback threw", thrown);
        }
    }

    function emit(which, chunk) {
        if (limitTripped) {
            throw new OutputLimit();
        }
        const room = limitBytes - written;
        if (room <= 0) {
            limitTripped = true;
            throw new OutputLimit();
        }
        const take = chunk.length <= room ? chunk : chunk.subarray(0, room);
        const stream = streams[which];
        const text = stream.decoder.decode(take, { stream: true });
        stream.text += text;
        written += take.length;
        notify(stream, text);
        if (take.length < chunk.length) {
            limitTripped = true;
            throw new OutputLimit();
        }
    }

    // A line for the panel that is not the applet's output: the cap's message, or a trap's. It is written
    // after the applet stopped, so it is not counted against the cap it describes.
    function note(text) {
        const stream = streams[2];
        stream.text += stream.decoder.decode() + text;
        notify(stream, text);
    }

    function finish() {
        const stdout = streams[1].text + streams[1].decoder.decode();
        const stderr = streams[2].text + streams[2].decoder.decode();
        return { stdout, stderr };
    }

    // --- the descriptor table ---------------------------------------------------------------------------

    const fds = new Map();

    function makeStream(which) {
        return {
            kind: "stream",
            which,
            rightsBase:
                which === 0
                    ? RIGHTS.FD_READ | RIGHTS.FD_FILESTAT_GET | RIGHTS.FD_ADVISE | RIGHTS.POLL_FD_READWRITE
                    : RIGHTS.FD_WRITE | RIGHTS.FD_FILESTAT_GET | RIGHTS.FD_ADVISE | RIGHTS.POLL_FD_READWRITE,
            rightsInheriting: 0,
            fdflags: 0,
            filetype: FILETYPE.REGULAR_FILE,
            closed: false,
        };
    }

    fds.set(0, makeStream(0));
    fds.set(1, makeStream(1));
    fds.set(2, makeStream(2));

    const input = stdin ? Uint8Array.from(stdin) : EMPTY;
    let inputAt = 0;

    // A preopen: the mount root, named the way the guest spells it, and the rights it hands to `path_open`.
    function makePreopen(at) {
        return {
            kind: "dir",
            mount: mounts.find((mount) => mount.at === at),
            rel: at === "" ? "/" : at,
            guest: at === "" ? "/" : at,
            preopen: at === "" ? "/" : at,
            cookie: 0,
            rightsBase: ALL_RIGHTS,
            rightsInheriting: ALL_RIGHTS,
            fdflags: 0,
            filetype: FILETYPE.DIRECTORY,
            closed: false,
        };
    }

    fds.set(3, makePreopen(""));
    fds.set(4, makePreopen("/tmp"));

    function fdAt(number) {
        const fd = fds.get(number);
        if (!fd || fd.closed) {
            fail(ERRNO.BADF);
        }
        return fd;
    }

    function nextFd() {
        let number = 5;
        while (fds.has(number)) {
            number += 1;
        }
        return number;
    }

    function need(fd, rights) {
        if ((fd.rightsBase & rights) !== rights) {
            fail(ERRNO.NOTCAPABLE);
        }
    }

    // --- resolving a path -------------------------------------------------------------------------------
    //
    // The mount is the longest preopen whose name is a prefix of the path, and what the tree under it sees is
    // the rest, as an absolute path inside that tree. The two special cases are the ones the section at the
    // top of this file explains: `""` is the preopen's own root, and `.` from a preopen is `io.cwd`.

    function findMount(path) {
        for (const mount of mounts) {
            if (mount.at === "") {
                return { mount, rel: path === "/" ? "/" : path };
            }
            if (path === mount.at || path.startsWith(`${mount.at}/`)) {
                return { mount, rel: path === mount.at ? "/" : path.slice(mount.at.length) };
            }
        }
        return { mount: mounts[0], rel: path };
    }

    function resolve(dir, raw) {
        if (dir.kind !== "dir") {
            fail(ERRNO.NOTDIR);
        }
        let path;
        if (raw === "") {
            // The preopen's own root, which is what an absolute `/` arrives as once wasi-libc has stripped
            // the preopen prefix; a directory fd opened by `path_open` is its own root.
            path = dir.guest;
        } else if (dir.preopen === "/") {
            // Everything else from the tree's preopen is the guest resolving against a cwd it thinks is "/",
            // so it means the shell's cwd - see the section at the top of this file for why that, and not the
            // tree's root, is the reading that keeps `cd src; ls` working.
            path = normalisePath(startedCwd, raw);
            // A guest cannot tell us which of `a.txt` or `/a.txt` it was given: wasi-libc strips the preopen
            // prefix off an absolute path, so both arrive here as `a.txt`. The cwd reading above is the one
            // that has to win - it is what `cd src; cat a.txt` is - and this is the other one, taken only
            // when it names something that exists and the cwd reading does not: `cd src; cat /a.txt` at a
            // root that holds `a.txt`. Where both exist the cwd reading wins, so an absolute path to a file
            // that exists under the cwd *and* at the root reads the one under the cwd (`web/terminal.md`).
            if (statOf(path) === null) {
                const fromRoot = normalisePath("/", raw);
                if (fromRoot !== path && statOf(fromRoot) !== null) {
                    path = fromRoot;
                }
            }
        } else {
            // A second preopen or a directory the applet opened itself: the path is under that directory,
            // because wasi-libc could only have handed us a relative path here from an absolute one.
            path = normalisePath(dir.guest, raw);
        }
        const found = findMount(path);
        return { path, mount: found.mount, rel: found.rel };
    }

    function statOf(path) {
        const { mount, rel } = findMount(path);
        return mount.tree.stat(rel);
    }

    function kindOf(path) {
        const node = statOf(path);
        return node ? node.kind : null;
    }

    function inoOf(path) {
        // A stable, non-zero inode from the path: `ls -i` needs a number and `find` needs it stable, and the
        // page publishes none. FNV-1a, 32 bits.
        let hash = 0x811c9dc5;
        for (let index = 0; index < path.length; index += 1) {
            hash ^= path.charCodeAt(index);
            hash = Math.imul(hash, 0x01000193) >>> 0;
        }
        return hash === 0 ? 1 : hash;
    }

    const now = () => Date.now();

    // --- file descriptors over files --------------------------------------------------------------------

    function makeFile(resolved, rightsBase, fdflags, contents, dirty) {
        const fd = {
            kind: "file",
            mount: resolved.mount,
            rel: resolved.rel,
            guest: resolved.path,
            buf: contents.slice(),
            size: contents.length,
            pos: 0,
            append: (fdflags & FDFLAGS.APPEND) !== 0,
            rightsBase,
            rightsInheriting: 0,
            fdflags,
            filetype: FILETYPE.REGULAR_FILE,
            dirty,
            mtime: now(),
            closed: false,
        };
        return fd;
    }

    function growFile(fd, end) {
        if (end <= fd.buf.length) {
            return;
        }
        let capacity = Math.max(fd.buf.length, 64);
        while (capacity < end) {
            capacity *= 2;
        }
        const next = new Uint8Array(capacity);
        next.set(fd.buf.subarray(0, fd.size));
        fd.buf = next;
    }

    function fileWriteAt(fd, offset, chunk) {
        growFile(fd, offset + chunk.length);
        fd.buf.set(chunk, offset);
        fd.size = Math.max(fd.size, offset + chunk.length);
        fd.dirty = true;
        fd.mtime = now();
    }

    function flush(fd) {
        if (fd.kind !== "file" || !fd.dirty) {
            return ERRNO.SUCCESS;
        }
        const accepted = fd.mount.tree.write(fd.rel, fd.buf.subarray(0, fd.size));
        if (!accepted) {
            // The page refused the write - no folder is open, or its queue rejected it. The bytes are still
            // here, so the fd stays dirty and a later flush or close tries again.
            return ERRNO.IO;
        }
        fd.dirty = false;
        return ERRNO.SUCCESS;
    }

    function flushAll() {
        let errno = ERRNO.SUCCESS;
        for (const fd of fds.values()) {
            if (fd.kind === "file" && fd.dirty) {
                errno = flush(fd);
            }
        }
        return errno;
    }

    // --- reading and writing through iovecs ---------------------------------------------------------------

    function iovecs(ptr, count) {
        const dv = data();
        const list = [];
        for (let index = 0; index < count; index += 1) {
            list.push({ ptr: dv.getUint32(ptr + index * 8, true), len: dv.getUint32(ptr + index * 8 + 4, true) });
        }
        return list;
    }

    function readInto(list, at, nreadPtr) {
        let total = 0;
        for (const iovec of list) {
            if (iovec.len === 0) {
                continue;
            }
            const available = Math.max(0, input.length - at);
            const take = Math.min(iovec.len, available);
            if (take > 0) {
                u8(iovec.ptr, take).set(input.subarray(at, at + take));
                at += take;
                total += take;
            }
            if (take < iovec.len) {
                break;
            }
        }
        data().setUint32(nreadPtr, total, true);
        inputAt = at;
        return ERRNO.SUCCESS;
    }

    function writeFrom(fd, list, at, nwrittenPtr) {
        let total = 0;
        for (const iovec of list) {
            if (iovec.len === 0) {
                continue;
            }
            const chunk = copyIn(iovec.ptr, iovec.len);
            if (fd.kind === "stream") {
                if (fd.which === 0) {
                    fail(ERRNO.BADF);
                }
                emit(fd.which, chunk);
                total += chunk.length;
                continue;
            }
            const offset = fd.append ? fd.size : at;
            fileWriteAt(fd, offset, chunk);
            at = offset + chunk.length;
            fd.pos = at;
            total += chunk.length;
        }
        data().setUint32(nwrittenPtr, total, true);
        return ERRNO.SUCCESS;
    }

    // ### The imports
    //
    // Every one answers an errno (or writes a result and answers 0). A function here may `fail(...)`, throw
    // `Exit` from `proc_exit`, or throw `OutputLimit` from the cap; `answer()` decides which of those reach
    // the guest.

    const wasi = {
        // --- arguments and environment ---

        args_get(ptrsPtr, bufPtr) {
            return writePacked(args, ptrsPtr, bufPtr);
        },

        args_sizes_get(countPtr, sizePtr) {
            return sizesOf(args, countPtr, sizePtr);
        },

        environ_get(ptrsPtr, bufPtr) {
            return writePacked(environ, ptrsPtr, bufPtr);
        },

        environ_sizes_get(countPtr, sizePtr) {
            return sizesOf(environ, countPtr, sizePtr);
        },

        // --- clocks ---

        clock_res_get(id, outPtr) {
            data().setBigUint64(outPtr, toNumber(id) === CLOCKID.REALTIME ? 1_000_000n : 1_000n, true);
            return ERRNO.SUCCESS;
        },

        clock_time_get(id, _precision, outPtr) {
            const which = toNumber(id);
            const nanos =
                which === CLOCKID.REALTIME
                    ? BigInt(Math.trunc(Date.now())) * 1_000_000n
                    : BigInt(Math.round((monotonic() - monoStart) * 1000)) * 1000n;
            data().setBigUint64(outPtr, nanos, true);
            return ERRNO.SUCCESS;
        },

        // --- advice, allocation, syncing ---
        //
        // `fd_advise` is advice and is taken as such. `fd_allocate` grows the buffer, because a program that
        // preallocates expects the bytes back on `fstat`. `fd_datasync` and `fd_sync` are the page's write
        // queue: both flush, and a queue that refused is EIO.

        fd_advise(fdNumber) {
            fdAt(fdNumber);
            return ERRNO.SUCCESS;
        },

        fd_allocate(fdNumber, offset, len) {
            const fd = fdAt(fdNumber);
            need(fd, RIGHTS.FD_ALLOCATE);
            if (fd.kind !== "file") {
                fail(ERRNO.NOTSUP);
            }
            const end = toNumber(offset) + toNumber(len);
            if (end > fd.buf.length) {
                growFile(fd, end);
            }
            if (end > fd.size) {
                fd.size = end;
                fd.dirty = true;
            }
            return ERRNO.SUCCESS;
        },

        fd_close(fdNumber) {
            const fd = fdAt(fdNumber);
            let errno = ERRNO.SUCCESS;
            if (fd.kind === "file") {
                errno = flush(fd);
            }
            fd.closed = true;
            fds.delete(fdNumber);
            return errno;
        },

        fd_datasync(fdNumber) {
            return flush(fdAt(fdNumber));
        },

        fd_sync(fdNumber) {
            return flush(fdAt(fdNumber));
        },

        // --- the descriptor table ---

        fd_fdstat_get(fdNumber, bufPtr) {
            const fd = fdAt(fdNumber);
            const dv = data();
            dv.setUint8(bufPtr, fd.filetype);
            dv.setUint16(bufPtr + 2, fd.fdflags, true);
            dv.setBigUint64(bufPtr + 8, BigInt(fd.rightsBase), true);
            dv.setBigUint64(bufPtr + 16, BigInt(fd.rightsInheriting), true);
            return ERRNO.SUCCESS;
        },

        fd_fdstat_set_flags(fdNumber, flags) {
            const fd = fdAt(fdNumber);
            const wanted = toNumber(flags);
            // NONBLOCK is recorded and means nothing: every call here completes. APPEND is honoured by
            // `fd_write`, and the four sync flags are the page's queue.
            fd.fdflags = wanted & (FDFLAGS.APPEND | FDFLAGS.DSYNC | FDFLAGS.NONBLOCK | FDFLAGS.RSYNC | FDFLAGS.SYNC);
            if (fd.kind === "file") {
                fd.append = (wanted & FDFLAGS.APPEND) !== 0;
            }
            return ERRNO.SUCCESS;
        },

        fd_fdstat_set_rights(fdNumber, base, inheriting) {
            const fd = fdAt(fdNumber);
            const wantedBase = toNumber(base);
            const wantedInheriting = toNumber(inheriting);
            // Rights may be dropped and never added: the whole point of the call.
            if ((wantedBase & ~fd.rightsBase) !== 0 || (wantedInheriting & ~fd.rightsInheriting) !== 0) {
                fail(ERRNO.NOTCAPABLE);
            }
            fd.rightsBase = wantedBase;
            fd.rightsInheriting = wantedInheriting;
            return ERRNO.SUCCESS;
        },

        fd_filestat_get(fdNumber, bufPtr) {
            const fd = fdAt(fdNumber);
            const size =
                fd.kind === "file" ? fd.size : fd.kind === "stream" && fd.which === 0 ? input.length - inputAt : 0;
            const mtime = fd.kind === "file" ? fd.mtime : 0;
            writeFilestat(bufPtr, {
                kind: fd.kind === "dir" ? "directory" : "file",
                size,
                mtime,
                ino: inoOf(fd.guest ?? "/"),
            });
            return ERRNO.SUCCESS;
        },

        fd_filestat_set_size(fdNumber, size) {
            const fd = fdAt(fdNumber);
            need(fd, RIGHTS.FD_FILESTAT_SET_SIZE);
            if (fd.kind !== "file") {
                fail(ERRNO.ISDIR);
            }
            const wanted = toNumber(size);
            if (wanted > fd.buf.length) {
                growFile(fd, wanted);
            }
            fd.size = wanted;
            fd.dirty = true;
            return ERRNO.SUCCESS;
        },

        fd_filestat_set_times(fdNumber) {
            // The tree carries no timestamps to set: the page publishes none and its seam has no call for
            // them, so this is accepted and does nothing - `touch` still creates the file, which is what a
            // terminal's `touch` is for.
            fdAt(fdNumber);
            return ERRNO.SUCCESS;
        },

        fd_pread(fdNumber, iovsPtr, iovsLen, offset, nreadPtr) {
            const fd = fdAt(fdNumber);
            need(fd, RIGHTS.FD_READ);
            if (fd.kind !== "file") {
                fail(fd.kind === "dir" ? ERRNO.ISDIR : ERRNO.NOTSUP);
            }
            let at = toNumber(offset);
            let total = 0;
            for (const iovec of iovecs(iovsPtr, iovsLen)) {
                const take = Math.max(0, Math.min(iovec.len, fd.size - at));
                if (take > 0) {
                    u8(iovec.ptr, take).set(fd.buf.subarray(at, at + take));
                    at += take;
                    total += take;
                }
                if (take < iovec.len) {
                    break;
                }
            }
            data().setUint32(nreadPtr, total, true);
            return ERRNO.SUCCESS;
        },

        fd_pwrite(fdNumber, iovsPtr, iovsLen, offset, nwrittenPtr) {
            const fd = fdAt(fdNumber);
            need(fd, RIGHTS.FD_WRITE);
            if (fd.kind !== "file") {
                fail(fd.kind === "dir" ? ERRNO.ISDIR : ERRNO.NOTSUP);
            }
            let at = toNumber(offset);
            let total = 0;
            for (const iovec of iovecs(iovsPtr, iovsLen)) {
                const chunk = copyIn(iovec.ptr, iovec.len);
                fileWriteAt(fd, at, chunk);
                at += chunk.length;
                total += chunk.length;
            }
            data().setUint32(nwrittenPtr, total, true);
            return ERRNO.SUCCESS;
        },

        fd_prestat_get(fdNumber, bufPtr) {
            const fd = fdAt(fdNumber);
            if (fd.kind !== "dir" || !fd.preopen) {
                fail(ERRNO.BADF);
            }
            const dv = data();
            dv.setUint8(bufPtr, 0);
            dv.setUint32(bufPtr + 4, encode.encode(fd.preopen).length, true);
            return ERRNO.SUCCESS;
        },

        fd_prestat_dir_name(fdNumber, pathPtr, pathLen) {
            const fd = fdAt(fdNumber);
            if (fd.kind !== "dir" || !fd.preopen) {
                fail(ERRNO.BADF);
            }
            const name = encode.encode(fd.preopen);
            if (pathLen < name.length) {
                fail(ERRNO.NAMETOOLONG);
            }
            u8(pathPtr, name.length).set(name);
            return ERRNO.SUCCESS;
        },

        fd_read(fdNumber, iovsPtr, iovsLen, nreadPtr) {
            const fd = fdAt(fdNumber);
            need(fd, RIGHTS.FD_READ);
            if (fd.kind === "dir") {
                fail(ERRNO.ISDIR);
            }
            if (fd.kind === "stream") {
                if (fd.which !== 0) {
                    fail(ERRNO.BADF);
                }
                return readInto(iovecs(iovsPtr, iovsLen), inputAt, nreadPtr);
            }
            let at = fd.pos;
            let total = 0;
            for (const iovec of iovecs(iovsPtr, iovsLen)) {
                const take = Math.max(0, Math.min(iovec.len, fd.size - at));
                if (take > 0) {
                    u8(iovec.ptr, take).set(fd.buf.subarray(at, at + take));
                    at += take;
                    total += take;
                }
                if (take < iovec.len) {
                    break;
                }
            }
            fd.pos = at;
            data().setUint32(nreadPtr, total, true);
            return ERRNO.SUCCESS;
        },

        // `fd_readdir` emits real dirents, because `ls` and every applet that recurses walk them. The cookie
        // is the index of the next entry, so a caller that ran out of buffer resumes exactly; an entry that
        // does not fit is left for the next call, and if the very first one does not fit the name is
        // truncated - which is how a caller knows to ask again with a bigger buffer, since `d_namlen` says
        // how much was cut.
        fd_readdir(fdNumber, bufPtr, bufLen, cookie, nreadPtr) {
            const fd = fdAt(fdNumber);
            if (fd.kind !== "dir") {
                fail(fd.kind === "file" ? ERRNO.NOTDIR : ERRNO.BADF);
            }
            const listing = (fd.mount.tree.list(fd.rel) ?? []).slice();
            if (listing.length === 0 && fd.mount.tree.stat(fd.rel)?.kind !== "directory") {
                fail(ERRNO.NOENT);
            }
            listing.sort((left, right) => (left.name < right.name ? -1 : left.name > right.name ? 1 : 0));
            const dv = data();
            let start = toNumber(cookie);
            if (!Number.isFinite(start) || start < 0) {
                start = 0;
            }
            let at = 0;
            let index = start;
            for (; index < listing.length; index += 1) {
                const entry = listing[index];
                const name = encode.encode(entry.name);
                const guestPath =
                    fd.guest === "/" ? `/${entry.name}` : `${fd.guest === "/" ? "" : fd.guest}/${entry.name}`;
                const fits = at + DIRENT_SIZE + name.length <= bufLen;
                if (!fits && at + DIRENT_SIZE > bufLen) {
                    break;
                }
                const room = fits ? name.length : bufLen - at - DIRENT_SIZE;
                dv.setBigUint64(bufPtr + at, BigInt(index + 1), true);
                dv.setBigUint64(bufPtr + at + 8, BigInt(inoOf(guestPath)), true);
                dv.setUint32(bufPtr + at + 16, name.length, true);
                dv.setUint8(bufPtr + at + 20, entry.kind === "directory" ? FILETYPE.DIRECTORY : FILETYPE.REGULAR_FILE);
                bytes.subarray(bufPtr + at + DIRENT_SIZE, bufPtr + at + DIRENT_SIZE + room).set(name.subarray(0, room));
                at += DIRENT_SIZE + room;
                if (!fits) {
                    index += 1;
                    break;
                }
            }
            fd.cookie = index;
            dv.setUint32(nreadPtr, at, true);
            return ERRNO.SUCCESS;
        },

        fd_renumber(from, to) {
            const fd = fdAt(from);
            const target = fds.get(to);
            if (target && !target.closed) {
                if (target.kind === "file") {
                    flush(target);
                }
                fds.delete(to);
            }
            if (fd.kind === "file") {
                flush(fd);
            }
            fds.delete(from);
            fds.set(to, fd);
            return ERRNO.SUCCESS;
        },

        fd_seek(fdNumber, offset, whence, newOffsetPtr) {
            const fd = fdAt(fdNumber);
            const by = toNumber(offset);
            const from = toNumber(whence);
            let at;
            if (fd.kind === "dir") {
                // A directory's "offset" is its cookie: `rewinddir` and `seekdir` are the same call.
                if (from !== WHENCE.SET) {
                    fail(ERRNO.INVAL);
                }
                fd.cookie = Math.max(0, by);
                data().setBigUint64(newOffsetPtr, BigInt(fd.cookie), true);
                return ERRNO.SUCCESS;
            }
            if (fd.kind === "stream") {
                fail(ERRNO.SPIPE);
            }
            need(fd, RIGHTS.FD_SEEK);
            if (from === WHENCE.SET) {
                at = by;
            } else if (from === WHENCE.CUR) {
                at = fd.pos + by;
            } else if (from === WHENCE.END) {
                at = fd.size + by;
            } else {
                fail(ERRNO.INVAL);
            }
            if (at < 0) {
                fail(ERRNO.INVAL);
            }
            fd.pos = at;
            data().setBigUint64(newOffsetPtr, BigInt(Math.trunc(at)), true);
            return ERRNO.SUCCESS;
        },

        fd_tell(fdNumber, offsetPtr) {
            const fd = fdAt(fdNumber);
            const at = fd.kind === "dir" ? fd.cookie : fd.kind === "file" ? fd.pos : 0;
            data().setBigUint64(offsetPtr, BigInt(Math.trunc(at)), true);
            return ERRNO.SUCCESS;
        },

        fd_write(fdNumber, iovsPtr, iovsLen, nwrittenPtr) {
            const fd = fdAt(fdNumber);
            need(fd, RIGHTS.FD_WRITE);
            if (fd.kind === "dir") {
                fail(ERRNO.ISDIR);
            }
            const at = fd.kind === "file" ? (fd.append ? fd.size : fd.pos) : 0;
            return writeFrom(fd, iovecs(iovsPtr, iovsLen), at, nwrittenPtr);
        },

        // --- paths ---

        path_create_directory(fdNumber, pathPtr, pathLen) {
            const dir = fdAt(fdNumber);
            need(dir, RIGHTS.PATH_CREATE_DIRECTORY);
            if (dir.kind !== "dir") {
                fail(ERRNO.NOTDIR);
            }
            const target = resolve(dir, readName(pathPtr, pathLen));
            if (statOf(target.path)) {
                fail(ERRNO.EXIST);
            }
            if (!parentIsDirectory(target.path)) {
                fail(ERRNO.NOENT);
            }
            if (!target.mount.tree.mkdir(target.rel)) {
                fail(ERRNO.IO);
            }
            return ERRNO.SUCCESS;
        },

        path_filestat_get(fdNumber, _flags, pathPtr, pathLen, bufPtr) {
            const dir = fdAt(fdNumber);
            need(dir, RIGHTS.PATH_FILESTAT_GET);
            const target = resolve(dir, readName(pathPtr, pathLen));
            const node = statOf(target.path);
            if (!node) {
                fail(ERRNO.NOENT);
            }
            writeFilestat(bufPtr, { ...node, ino: inoOf(target.path) });
            return ERRNO.SUCCESS;
        },

        path_filestat_set_times(fdNumber, _flags, pathPtr, pathLen) {
            // Accepted and ignored, as `fd_filestat_set_times` is: `touch` creates the file, which is the
            // effect a terminal's `touch` has.
            const dir = fdAt(fdNumber);
            need(dir, RIGHTS.PATH_FILESTAT_SET_TIMES);
            const target = resolve(dir, readName(pathPtr, pathLen));
            if (!statOf(target.path)) {
                fail(ERRNO.NOENT);
            }
            return ERRNO.SUCCESS;
        },

        path_link() {
            // A hard link is a second name for an inode, and a browser's file is a handle: there is no
            // inode to name twice.
            return ERRNO.NOTSUP;
        },

        // The only way a file opens. `oflags` are honoured as POSIX means them - CREAT creates, TRUNC empties,
        // EXCL refuses an existing file, DIRECTORY refuses a file - and the rights are the ones the caller
        // asked for, checked against what its directory may hand out.
        path_open(fdNumber, _dirflags, pathPtr, pathLen, oflags, rightsBase, rightsInheriting, fdflags, fdOutPtr) {
            const dir = fdAt(fdNumber);
            need(dir, RIGHTS.PATH_OPEN);
            if (dir.kind !== "dir") {
                fail(ERRNO.NOTDIR);
            }
            const wanted = toNumber(rightsBase);
            const inheriting = toNumber(rightsInheriting);
            if ((wanted & ~dir.rightsInheriting) !== 0 || (inheriting & ~dir.rightsInheriting) !== 0) {
                fail(ERRNO.NOTCAPABLE);
            }
            const flags = toNumber(oflags);
            const fileFlags = toNumber(fdflags) & (FDFLAGS.APPEND | FDFLAGS.DSYNC | FDFLAGS.NONBLOCK | FDFLAGS.RSYNC | FDFLAGS.SYNC);
            const target = resolve(dir, readName(pathPtr, pathLen));
            const node = statOf(target.path);

            let descriptor;
            if (node && node.kind === "directory") {
                if ((flags & OFLAGS.CREAT) !== 0 && (flags & OFLAGS.EXCL) !== 0) {
                    fail(ERRNO.EXIST);
                }
                if ((flags & OFLAGS.TRUNC) !== 0) {
                    fail(ERRNO.ISDIR);
                }
                descriptor = {
                    kind: "dir",
                    mount: target.mount,
                    rel: target.rel,
                    guest: target.path,
                    preopen: null,
                    cookie: 0,
                    rightsBase: wanted,
                    rightsInheriting: inheriting,
                    fdflags: fileFlags,
                    filetype: FILETYPE.DIRECTORY,
                    closed: false,
                };
            } else {
                if ((flags & OFLAGS.DIRECTORY) !== 0) {
                    fail(node ? ERRNO.NOTDIR : ERRNO.NOENT);
                }
                if (node && (flags & OFLAGS.CREAT) !== 0 && (flags & OFLAGS.EXCL) !== 0) {
                    fail(ERRNO.EXIST);
                }
                if (!node && (flags & OFLAGS.CREAT) === 0) {
                    fail(ERRNO.NOENT);
                }
                let contents = EMPTY;
                let dirty = false;
                if (node) {
                    if ((flags & OFLAGS.TRUNC) !== 0) {
                        need(dir, RIGHTS.PATH_FILESTAT_SET_SIZE);
                        dirty = true;
                    } else {
                        const read = target.mount.tree.read(target.rel);
                        if (read === null) {
                            // The page would not decode this file, so there are no bytes to read. EIO rather
                            // than an empty file that looks like a truncation: `cat` says so, and `wc -c`
                            // prints no number rather than a wrong one.
                            fail(ERRNO.IO);
                        }
                        contents = read;
                    }
                } else {
                    need(dir, RIGHTS.PATH_CREATE_FILE);
                    if (!parentIsDirectory(target.path)) {
                        fail(ERRNO.NOENT);
                    }
                    dirty = true;
                }
                descriptor = makeFile(target, wanted, fileFlags, contents, dirty);
            }
            const number = nextFd();
            fds.set(number, descriptor);
            data().setUint32(fdOutPtr, number, true);
            return ERRNO.SUCCESS;
        },

        path_readlink() {
            // A browser's folder has no symbolic links, so there is nothing to read: the tree only ever
            // publishes files and folders.
            return ERRNO.NOTSUP;
        },

        path_remove_directory(fdNumber, pathPtr, pathLen) {
            const dir = fdAt(fdNumber);
            need(dir, RIGHTS.PATH_REMOVE_DIRECTORY);
            if (dir.kind !== "dir") {
                fail(ERRNO.NOTDIR);
            }
            const target = resolve(dir, readName(pathPtr, pathLen));
            const node = statOf(target.path);
            if (!node) {
                fail(ERRNO.NOENT);
            }
            if (node.kind !== "directory") {
                fail(ERRNO.NOTDIR);
            }
            if ((target.mount.tree.list(target.rel) ?? []).length > 0) {
                fail(ERRNO.NOTEMPTY);
            }
            if (!target.mount.tree.remove(target.rel)) {
                fail(ERRNO.IO);
            }
            return ERRNO.SUCCESS;
        },

        path_rename(fdNumber, oldPathPtr, oldPathLen, newFdNumber, newPathPtr, newPathLen) {
            const from = fdAt(fdNumber);
            const to = fdAt(newFdNumber);
            need(from, RIGHTS.PATH_RENAME_SOURCE);
            need(to, RIGHTS.PATH_RENAME_TARGET);
            const source = resolve(from, readName(oldPathPtr, oldPathLen));
            const target = resolve(to, readName(newPathPtr, newPathLen));
            if (!statOf(source.path)) {
                fail(ERRNO.NOENT);
            }
            if (statOf(target.path)) {
                fail(ERRNO.EXIST);
            }
            if (!parentIsDirectory(target.path)) {
                fail(ERRNO.NOENT);
            }
            const same = source.mount === target.mount;
            const done = same
                ? source.mount.tree.rename(source.rel, target.rel)
                : moveAcross(source, target);
            if (!done) {
                fail(ERRNO.IO);
            }
            return ERRNO.SUCCESS;
        },

        path_symlink() {
            return ERRNO.NOTSUP;
        },

        path_unlink_file(fdNumber, pathPtr, pathLen) {
            const dir = fdAt(fdNumber);
            need(dir, RIGHTS.PATH_UNLINK_FILE);
            if (dir.kind !== "dir") {
                fail(ERRNO.NOTDIR);
            }
            const target = resolve(dir, readName(pathPtr, pathLen));
            const node = statOf(target.path);
            if (!node) {
                fail(ERRNO.NOENT);
            }
            if (node.kind === "directory") {
                fail(ERRNO.ISDIR);
            }
            if (!target.mount.tree.remove(target.rel)) {
                fail(ERRNO.IO);
            }
            return ERRNO.SUCCESS;
        },

        // --- waiting ---
        //
        // There is nothing to wait for and nowhere to wait: a page's command runs to its end inside one
        // `_start`, and a subscription that never became ready would hang the tab, not the command. Every
        // subscription is therefore answered as ready, which makes `sleep` a no-op (`terminal.md`).
        poll_oneoff(inPtr, outPtr, nsubscriptions, neventsPtr) {
            const dv = data();
            const count = toNumber(nsubscriptions);
            for (let index = 0; index < count; index += 1) {
                const sub = inPtr + index * SUBSCRIPTION_SIZE;
                const event = outPtr + index * EVENT_SIZE;
                const userdata = dv.getBigUint64(sub, true);
                const type = dv.getUint8(sub + 8);
                dv.setBigUint64(event, userdata, true);
                dv.setUint16(event + 8, ERRNO.SUCCESS, true);
                dv.setUint8(event + 10, type);
                if (type === 1 || type === 2) {
                    // fd_read or fd_write: the byte count a caller would act on, taken from the fd itself.
                    const target = fds.get(dv.getUint32(sub + 16, true));
                    let available = 0;
                    if (target && !target.closed) {
                        available =
                            target.kind === "file"
                                ? Math.max(0, target.size - target.pos)
                                : target.kind === "stream" && target.which === 0
                                  ? input.length - inputAt
                                  : 65536;
                    }
                    dv.setBigUint64(event + 16, BigInt(available), true);
                    dv.setUint16(event + 24, 0, true);
                } else {
                    // A clock: echo the subscription's own clock and timeout so nanosecond arithmetic in the
                    // caller sees a deadline it recognises as passed.
                    dv.setUint32(event + 16, dv.getUint32(sub + 16, true), true);
                    dv.setBigUint64(event + 24, dv.getBigUint64(sub + 24, true), true);
                    dv.setBigUint64(event + 32, dv.getBigUint64(sub + 32, true), true);
                }
            }
            dv.setUint32(neventsPtr, count, true);
            return ERRNO.SUCCESS;
        },

        // --- the ends of a process ---

        proc_exit(code) {
            throw new Exit(toNumber(code) >>> 0);
        },

        proc_raise() {
            // A signal to itself is a process model this host does not have; an applet that wants to die
            // calls `proc_exit`.
            return ERRNO.NOSYS;
        },

        random_get(bufPtr, bufLen) {
            const howMany = Number(bufLen);
            const crypto = globalThis.crypto;
            if (!crypto || typeof crypto.getRandomValues !== "function") {
                fail(ERRNO.NOSYS);
            }
            // `getRandomValues` refuses more than 64 KiB at a time.
            for (let at = 0; at < howMany; at += 65536) {
                crypto.getRandomValues(u8(bufPtr + at, Math.min(65536, howMany - at)));
            }
            return ERRNO.SUCCESS;
        },

        sched_yield() {
            return ERRNO.SUCCESS;
        },

        // --- sockets ---
        //
        // A page has its own network, and it is not a raw socket (`terminal.md`): `wget` and `nc` are out,
        // and every call answers NOTSUP so the applet says so rather than hanging.
        sock_accept() {
            return ERRNO.NOTSUP;
        },

        sock_recv() {
            return ERRNO.NOTSUP;
        },

        sock_send() {
            return ERRNO.NOTSUP;
        },

        sock_shutdown() {
            return ERRNO.NOTSUP;
        },
    };

    function parentIsDirectory(path) {
        if (path === "/") {
            return true;
        }
        const parent = path.slice(0, path.lastIndexOf("/")) || "/";
        return kindOf(parent) === "directory";
    }

    function moveAcross(source, target) {
        const node = statOf(source.path);
        if (node.kind === "directory") {
            fail(ERRNO.NOTSUP);
        }
        const contents = source.mount.tree.read(source.rel);
        if (contents === null) {
            return false;
        }
        if (!target.mount.tree.write(target.rel, contents)) {
            return false;
        }
        return source.mount.tree.remove(source.rel);
    }

    function writeFilestat(bufPtr, node) {
        const dv = data();
        const mtime = BigInt(Math.max(0, Math.trunc(node.mtime ?? 0))) * 1_000_000n;
        dv.setBigUint64(bufPtr, 0n, true);
        dv.setBigUint64(bufPtr + 8, BigInt(node.ino ?? 0), true);
        dv.setUint8(bufPtr + 16, node.kind === "directory" ? FILETYPE.DIRECTORY : FILETYPE.REGULAR_FILE);
        dv.setBigUint64(bufPtr + 24, 1n, true);
        dv.setBigUint64(bufPtr + 32, BigInt(Math.max(0, Math.trunc(node.size ?? 0))), true);
        dv.setBigUint64(bufPtr + 40, mtime, true);
        dv.setBigUint64(bufPtr + 48, mtime, true);
        dv.setBigUint64(bufPtr + 56, mtime, true);
    }

    // ### Answering
    //
    // One wrapper, so that no import can trap the page by accident. Three things pass straight through - the
    // applet's own exit, the output cap, and nothing else - and everything a host function throws becomes an
    // errno: a `fail(...)` keeps its errno, a bad pointer the guest passed becomes EFAULT, and a bug in this
    // file is reported once on the console and answered as EIO, because a page that stops dead is worse than
    // one applet that says "I/O error".

    const reported = new Set();

    function answer(name, fn) {
        return (...call) => {
            try {
                return fn(...call);
            } catch (thrown) {
                if (thrown instanceof Exit || thrown instanceof OutputLimit) {
                    throw thrown;
                }
                if (thrown instanceof WasiErr) {
                    return thrown.errno;
                }
                if (thrown instanceof RangeError) {
                    return ERRNO.FAULT;
                }
                if (!reported.has(name)) {
                    reported.add(name);
                    console.warn(`wasi: ${name} failed`, thrown);
                }
                return ERRNO.IO;
            }
        };
    }

    const imports = {
        wasi_snapshot_preview1: Object.fromEntries(
            Object.entries(wasi).map(([name, fn]) => [name, answer(name, fn)]),
        ),
    };

    return {
        imports,
        bind,
        finish,
        note,
        flushAll,
        // What the runner needs to report an applet's own end, and what `web/tools/test-wasi.mjs` reads to
        // check that a close flushed.
        exitAll() {
            for (const [number, fd] of [...fds]) {
                if (fd.kind === "file") {
                    flush(fd);
                }
                fd.closed = true;
                fds.delete(number);
            }
        },
        get limitTripped() {
            return limitTripped;
        },
        get written() {
            return written;
        },
        inspect(number) {
            const fd = fds.get(number);
            return fd ? { kind: fd.kind, guest: fd.guest, size: fd.size, pos: fd.pos } : null;
        },
    };
}

// ### The runner
//
// One instance per command, and one module for the page: `WebAssembly.compile` is the expensive half (a
// second of work for a 400 KiB module) and an `Instance` is cheap, so the module is compiled once, on the
// first command, and cached for the ones after it. `--list` is how busybox names its own applets, so the
// engine runs it once, lazily, and fills `applets` - which is the same array the caller already holds.

export async function createEngine({ url = "busybox.wasm" } = {}) {
    const applets = [];
    let compiled = null;
    let listing = null;

    function compile() {
        if (compiled === null) {
            compiled = (async () => {
                let response;
                try {
                    response = await fetch(url);
                } catch (thrown) {
                    throw new Error(`the terminal needs ${url}: ${thrown && thrown.message ? thrown.message : thrown}`);
                }
                if (!response.ok) {
                    throw new Error(`the terminal needs ${url}: ${response.status} ${response.statusText}`.trim());
                }
                return WebAssembly.compile(await response.arrayBuffer());
            })();
            // A failed fetch or a module that will not compile is retried by the next command: the page may
            // have been offline for the first one.
            compiled.catch(() => {
                compiled = null;
            });
        }
        return compiled;
    }

    function message(thrown) {
        if (thrown && typeof thrown.message === "string" && thrown.message !== "") {
            return thrown.message;
        }
        return String(thrown);
    }

    async function run(argv, io = {}) {
        if (!Array.isArray(argv) || argv.length === 0) {
            throw new TypeError("run(argv, io): argv must start with the applet name");
        }
        if (!io || !io.tree) {
            throw new TypeError("run(argv, io): io.tree is the folder the applet runs over");
        }
        const name = String(argv[0]);
        const module = await compile();
        const shim = createShim({
            argv,
            env: io.env ?? {},
            tree: io.tree,
            cwd: io.cwd ?? "/",
            stdin: io.stdin ?? null,
            limitBytes: io.limitBytes ?? DEFAULT_LIMIT,
            onStdout: io.onStdout ?? null,
            onStderr: io.onStderr ?? null,
        });

        let instance;
        try {
            instance = await WebAssembly.instantiate(module, shim.imports);
        } catch (thrown) {
            // An import this host does not answer, or a module that cannot be built at all: that is not the
            // applet's exit code, and it is worth saying which applet could not start.
            throw new Error(`${name}: the module could not be instantiated: ${message(thrown)}`);
        }
        if (!instance.exports.memory) {
            throw new Error(`${name}: the module exports no memory, so it is not a wasip1 command module`);
        }
        shim.bind(instance.exports.memory);

        let code = 0;
        let stopped = null;
        try {
            const start = instance.exports._start;
            if (typeof start !== "function") {
                throw new Error(`${name}: the module exports no _start, so it is not a wasip1 command module`);
            }
            start();
        } catch (thrown) {
            if (thrown instanceof Exit) {
                code = thrown.code;
            } else if (thrown instanceof OutputLimit) {
                stopped = "limit";
                code = 1;
            } else {
                stopped = "trap";
                code = 134;
                shim.note(`${name}: trap: ${message(thrown)}\n`);
            }
        }

        // The applet is over: whatever it wrote and did not close is still a file the next command must see.
        shim.flushAll();
        shim.exitAll();

        if (stopped === "limit") {
            shim.note(`${name}: output limit of ${io.limitBytes ?? DEFAULT_LIMIT} bytes reached; stopped\n`);
        }

        const output = shim.finish();
        const result = { code, stdout: output.stdout, stderr: output.stderr };

        if (argv.length === 2 && name === "busybox" && argv[1] === "--list") {
            // Both streams, because busybox does not pick one for us: it starts with `dup2(1, 2)`, so a build
            // whose `dup` is ENOSYS - which is every preview1 host - leaves `--list` on fd 2 rather than on
            // stdout. Reading only stdout answers zero applets, and the shell then refuses every command with
            // "not found" (web/tools/test-terminal-e2e.mjs, `the module lists its applets`).
            const names = `${result.stdout}\n${result.stderr}`
                .split("\n")
                .map((line) => line.trim())
                .filter((line) => line !== "");
            applets.length = 0;
            applets.push(...names);
        }

        return result;
    }

    // busybox names its own applets, so the engine asks it once and before it answers. One instance and no
    // files, so there is nothing to be lazy about: `applets` is a real array the moment `createEngine`
    // resolves, which is what lets the shell refuse an unknown name with its own "not found" and 127
    // instead of starting an instance that can only trap. A module whose `--list` fails leaves the array
    // empty rather than rejecting - the terminal still runs commands it was told the names of.
    async function fill() {
        if (listing === null) {
            // `["busybox", "--list"]` and not `["--list"]`: `--list` is an option of busybox's own multiplexer
            // applet, not the name of one, so as argv[0] it answers "-list: applet not found" and the engine
            // comes up with an empty list.
            listing = run(["busybox", "--list"], { tree: NOTHING, cwd: "/", env: {} }).catch(() => {});
        }
        await listing;
    }

    // The fetch and the compile are what can fail, and they fail here: a page that cannot reach
    // `busybox.wasm` learns so when it opens the terminal, with the URL in the message.
    await compile();
    await fill();

    return {
        run,
        // busybox's own names, in the order it printed them: the same array for the engine's life, empty
        // only if the module could not list itself.
        applets,
    };
}
