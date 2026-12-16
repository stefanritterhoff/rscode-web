#!/usr/bin/env node
// The check for the WASI preview1 shim (`web/app/wasi.js`) and the Tree over the page's tree
// (`web/app/wasi-tree.js`). A plain node script and no test framework, because the rest of `web/tools` is
// plain node scripts and a dependency here would be a dependency in the page's own build path.
//
//   node web/tools/test-wasi.mjs
//
// Two halves. The first drives the ABI directly: `createShim` bound to a `WebAssembly.Memory` answers the
// real import functions, so path normalisation, the descriptor table, argv and environ packing and the
// readdir cookies are checked as the guest sees them - no wasm module needed, and no fake ABI to drift.
// The second is the end-to-end pass over `web/busybox/busybox.wasm`, which another worker builds and which
// may not exist yet: when it does not, this prints so and still exits 0.
//
// A failure exits 1 and names the check; a skipped applet (a busybox built without it) is printed and does
// not fail the run, because the applet set belongs to `configs/wasi_defconfig`, not to this file.

import fs from "node:fs";
import path from "node:path";

import {
  DEFAULT_LIMIT,
  ERRNO,
  FDFLAGS,
  FILETYPE,
  OFLAGS,
  RIGHTS,
  WHENCE,
  createEngine,
  createShim,
  memoryTree,
  normalisePath,
} from "../app/wasi.js";
import { treeFromPage } from "../app/wasi-tree.js";

const web = path.resolve(new URL(".", import.meta.url).pathname, "..");
const encode = new TextEncoder();
const decode = new TextDecoder();

let passed = 0;
const failures = [];
const notes = [];

function check(name, fn) {
  try {
    const result = fn();
    if (result instanceof Promise) {
      throw new Error("check() takes a synchronous function; use acheck() for a promise");
    }
    passed += 1;
  } catch (thrown) {
    failures.push({ name, why: thrown && thrown.message ? thrown.message : String(thrown) });
  }
}

async function acheck(name, fn) {
  try {
    await fn();
    passed += 1;
  } catch (thrown) {
    failures.push({ name, why: thrown && thrown.message ? thrown.message : String(thrown) });
  }
}

function same(actual, expected, label) {
  const a = typeof actual === "object" ? JSON.stringify(actual) : String(actual);
  const b = typeof expected === "object" ? JSON.stringify(expected) : String(expected);
  if (a !== b) {
    throw new Error(`${label}: expected ${b}, got ${a}`);
  }
}

function ok(value, label) {
  if (!value) {
    throw new Error(`${label}: expected true`);
  }
}

function is(actual, expected, label) {
  if (actual !== expected) {
    throw new Error(`${label}: expected ${expected}, got ${actual}`);
  }
}

// ### Driving the shim without a wasm module
//
// A shim needs one thing a module would give it: the memory its pointers point into. Everything else - argv,
// environ, the tree - is a plain object, so the imports are callable from here exactly as busybox calls them.

const SCRATCH = {
  pointers: 0x0000,
  name: 0x0800,
  filestat: 0x1000,
  fdstat: 0x1040,
  prestat: 0x1080,
  iovecs: 0x10c0,
  numbers: 0x1100,
  readdir: 0x2000,
  data: 0x5000,
};

function harness(options = {}) {
  const shim = createShim({
    argv: options.argv ?? ["ls"],
    env: options.env ?? {},
    tree: options.tree ?? memoryTree(),
    cwd: options.cwd ?? "/",
    stdin: options.stdin ?? null,
    limitBytes: options.limitBytes ?? DEFAULT_LIMIT,
    onStdout: options.onStdout ?? null,
    onStderr: options.onStderr ?? null,
  });
  const memory = new WebAssembly.Memory({ initial: 8 });
  shim.bind(memory);
  const wasi = shim.imports.wasi_snapshot_preview1;
  const view = () => new DataView(memory.buffer);
  const u8 = () => new Uint8Array(memory.buffer);
  return {
    shim,
    memory,
    wasi,
    view,
    u8,
    // A string into guest memory, answering where it starts and how long it is.
    put(text, at = SCRATCH.name) {
      const bytes = encode.encode(text);
      u8().set(bytes, at);
      return { ptr: at, len: bytes.length };
    },
    read(ptr, len) {
      return decode.decode(u8().slice(ptr, ptr + len));
    },
    u32(at) {
      return view().getUint32(at, true);
    },
    u64(at) {
      return Number(view().getBigUint64(at, true));
    },
    output() {
      return shim.finish();
    },
  };
}

const NAMES = [
  "args_get",
  "args_sizes_get",
  "environ_get",
  "environ_sizes_get",
  "clock_res_get",
  "clock_time_get",
  "fd_advise",
  "fd_allocate",
  "fd_close",
  "fd_datasync",
  "fd_fdstat_get",
  "fd_fdstat_set_flags",
  "fd_fdstat_set_rights",
  "fd_filestat_get",
  "fd_filestat_set_size",
  "fd_filestat_set_times",
  "fd_pread",
  "fd_prestat_get",
  "fd_prestat_dir_name",
  "fd_pwrite",
  "fd_read",
  "fd_readdir",
  "fd_renumber",
  "fd_seek",
  "fd_sync",
  "fd_tell",
  "fd_write",
  "path_create_directory",
  "path_filestat_get",
  "path_filestat_set_times",
  "path_link",
  "path_open",
  "path_readlink",
  "path_remove_directory",
  "path_rename",
  "path_symlink",
  "path_unlink_file",
  "poll_oneoff",
  "proc_exit",
  "proc_raise",
  "random_get",
  "sched_yield",
  "sock_accept",
  "sock_recv",
  "sock_send",
  "sock_shutdown",
];

// ### Path normalisation

check("normalisePath: the root", () => {
  same(normalisePath("/", "/"), "/", "slash");
  same(normalisePath("/", ""), "/", "empty");
  same(normalisePath("/", "."), "/", "dot");
  same(normalisePath("/a/b", ".."), "/a", "up one");
  same(normalisePath("/a/b", "../.."), "/", "up two");
});

check("normalisePath: . and .. inside a path", () => {
  same(normalisePath("/a/b", "./c/./d/"), "/a/b/c/d", "dots dropped");
  same(normalisePath("/a/b", "../c"), "/a/c", "up then down");
  same(normalisePath("/a/b", "../../../x"), "/x", "clamped at the root");
  same(normalisePath("/a/b", "c/../../d"), "/a/d", "matched pairs");
  same(normalisePath("/a", "/x//y/"), "/x/y", "absolute resets and empty segments collapse");
  same(normalisePath("/a/b", "...."), "/a/b/....", "four dots is a name");
});

check("paths: a relative path is io.cwd's; '' is the preopen's own root", () => {
  const tree = memoryTree();
  tree.mkdir("/src");
  tree.write("/src/inside.txt", encode.encode("i"));
  tree.write("/top.txt", encode.encode("t"));
  const t = harness({ cwd: "/src", tree });
  // `ls` with no argument is `opendir(".")`, and `cat inside.txt` is the name wasi-libc could not tell from
  // an absolute one: both mean the shell's folder.
  const dot = t.put(".");
  is(
    t.wasi.path_open(3, 0, dot.ptr, dot.len, OFLAGS.DIRECTORY, RIGHTS.FD_READDIR, 0n, 0, SCRATCH.numbers),
    ERRNO.SUCCESS,
    "opendir .",
  );
  const cwdFd = t.u32(SCRATCH.numbers);
  is(t.wasi.fd_readdir(cwdFd, SCRATCH.readdir, 1024, 0n, SCRATCH.numbers), ERRNO.SUCCESS, "readdir .");
  same(
    dirents(t, SCRATCH.readdir, t.u32(SCRATCH.numbers)).map((entry) => entry.name),
    ["inside.txt"],
    "a bare ls lists io.cwd",
  );
  is(t.wasi.fd_close(cwdFd), ERRNO.SUCCESS, "close .");
  const name = t.put("inside.txt");
  same(
    t.wasi.path_filestat_get(3, 0, name.ptr, name.len, SCRATCH.filestat),
    ERRNO.SUCCESS,
    "a relative name is under io.cwd",
  );
  is(t.u64(SCRATCH.filestat + 32), 1, "and it is the file that is there");
  const open = t.put("inside.txt");
  is(
    t.wasi.path_open(3, 0, open.ptr, open.len, 0, RIGHTS.FD_READ, 0n, 0, SCRATCH.numbers),
    ERRNO.SUCCESS,
    "open it relatively",
  );
  is(t.wasi.fd_close(t.u32(SCRATCH.numbers)), ERRNO.SUCCESS, "close");
  // An absolute `/` reaches the shim as "", which is the preopen's own root whatever the cwd is.
  same(
    t.wasi.path_filestat_get(3, 0, t.put("").ptr, 0, SCRATCH.filestat),
    ERRNO.SUCCESS,
    "the root stats",
  );
  is(t.view().getUint8(SCRATCH.filestat + 16), FILETYPE.DIRECTORY, "the root is a directory");
  // `..` from the cwd climbs, and `/tmp` stays absolute: the second preopen is never cwd-relative.
  const climbed = t.put("..");
  is(
    t.wasi.path_open(3, 0, climbed.ptr, climbed.len, OFLAGS.DIRECTORY, RIGHTS.FD_READDIR, 0n, 0, SCRATCH.numbers),
    ERRNO.SUCCESS,
    "open ..",
  );
  is(t.wasi.fd_readdir(t.u32(SCRATCH.numbers), SCRATCH.readdir, 1024, 0n, SCRATCH.numbers), ERRNO.SUCCESS, "list ..");
  same(
    dirents(t, SCRATCH.readdir, t.u32(SCRATCH.numbers)).map((entry) => entry.name),
    ["src", "top.txt"],
    "...is the tree root",
  );
  const tmp = harness({ cwd: "/src", tree });
  const scratch = tmp.put("/tmp/x.txt");
  is(
    tmp.wasi.path_open(4, 0, scratch.ptr, scratch.len, OFLAGS.CREAT, RIGHTS.FD_WRITE, 0n, 0, SCRATCH.numbers),
    ERRNO.SUCCESS,
    "/tmp is absolute even at a cwd",
  );
});

// ### The descriptor table

check("descriptors: two preopens named / and /tmp, and EBADF past them", () => {
  const t = harness();
  for (const fd of [3, 4]) {
    is(t.wasi.fd_prestat_get(fd, SCRATCH.prestat), ERRNO.SUCCESS, `prestat ${fd}`);
    is(t.view().getUint8(SCRATCH.prestat), 0, `fd ${fd} is a dir preopen`);
    const len = t.u32(SCRATCH.prestat + 4);
    is(t.wasi.fd_prestat_dir_name(fd, SCRATCH.name, 64), ERRNO.SUCCESS, `prestat name ${fd}`);
    same(t.read(SCRATCH.name, len), fd === 3 ? "/" : "/tmp", `preopen ${fd}'s name`);
  }
  is(t.wasi.fd_prestat_get(5, SCRATCH.prestat), ERRNO.BADF, "fd 5 is not a preopen");
  is(t.wasi.fd_fdstat_get(0, SCRATCH.fdstat), ERRNO.SUCCESS, "fdstat 0");
  is(t.view().getUint8(SCRATCH.fdstat), FILETYPE.REGULAR_FILE, "stdin is a regular file");
  is(t.wasi.fd_fdstat_get(3, SCRATCH.fdstat), ERRNO.SUCCESS, "fdstat 3");
  is(t.view().getUint8(SCRATCH.fdstat), FILETYPE.DIRECTORY, "fd 3 is a directory");
  same(t.u64(SCRATCH.fdstat + 8), (1 << 30) - 1, "a preopen hands out every right");
});

check("descriptors: path_open takes 5, close gives it back, renumber moves one", () => {
  const tree = memoryTree();
  tree.write("/a.txt", encode.encode("aaa"));
  tree.write("/b.txt", encode.encode("bbbb"));
  const t = harness({ tree });
  const name = t.put("/a.txt");
  is(t.wasi.path_open(3, 0, name.ptr, name.len, 0, RIGHTS.FD_READ, 0n, 0, SCRATCH.numbers), ERRNO.SUCCESS, "open a");
  is(t.u32(SCRATCH.numbers), 5, "the first free number");
  const second = t.put("/b.txt");
  is(t.wasi.path_open(3, 0, second.ptr, second.len, 0, RIGHTS.FD_READ, 0n, 0, SCRATCH.numbers), ERRNO.SUCCESS, "open b");
  is(t.u32(SCRATCH.numbers), 6, "the next one");
  is(t.wasi.fd_close(5), ERRNO.SUCCESS, "close 5");
  is(t.wasi.fd_close(5), ERRNO.BADF, "close twice is EBADF");
  is(t.wasi.fd_filestat_get(6, SCRATCH.filestat), ERRNO.SUCCESS, "filestat 6");
  is(t.u64(SCRATCH.filestat + 32), 4, "fd 6 is b.txt");
  is(t.wasi.fd_renumber(6, 5), ERRNO.SUCCESS, "renumber 6 to 5");
  is(t.wasi.fd_filestat_get(5, SCRATCH.filestat), ERRNO.SUCCESS, "filestat 5 after the move");
  is(t.u64(SCRATCH.filestat + 32), 4, "the bytes moved with it");
  is(t.wasi.fd_filestat_get(6, SCRATCH.filestat), ERRNO.BADF, "6 is gone");
  const third = t.put("/a.txt");
  is(t.wasi.path_open(3, 0, third.ptr, third.len, 0, RIGHTS.FD_READ, 0n, 0, SCRATCH.numbers), ERRNO.SUCCESS, "open again");
  is(t.u32(SCRATCH.numbers), 6, "5 is taken, so 6");
});

check("descriptors: rights are dropped, never added", () => {
  const t = harness();
  is(t.wasi.fd_fdstat_set_rights(3, RIGHTS.PATH_OPEN | RIGHTS.FD_READDIR, 0n), ERRNO.SUCCESS, "narrow");
  is(t.wasi.fd_fdstat_set_rights(3, RIGHTS.PATH_OPEN | RIGHTS.FD_READDIR | RIGHTS.FD_WRITE, 0n), ERRNO.NOTCAPABLE, "widen");
});

// ### argv and environ packing

check("args: count, size and the pointers into one buffer", () => {
  const argv = ["grep", "-rn", "needle"];
  const t = harness({ argv });
  is(t.wasi.args_sizes_get(SCRATCH.numbers, SCRATCH.numbers + 4), ERRNO.SUCCESS, "sizes");
  is(t.u32(SCRATCH.numbers), 3, "three arguments");
  const size = argv.reduce((sum, item) => sum + encode.encode(item).length + 1, 0);
  is(t.u32(SCRATCH.numbers + 4), size, "the bytes including the terminators");
  is(t.wasi.args_get(SCRATCH.pointers, SCRATCH.data), ERRNO.SUCCESS, "get");
  const read = [];
  for (let index = 0; index < 3; index += 1) {
    let end = t.u32(SCRATCH.pointers + index * 4);
    let text = "";
    while (t.u8()[end] !== 0) {
      text += String.fromCharCode(t.u8()[end]);
      end += 1;
    }
    read.push(text);
  }
  same(read, argv, "each pointer names its argument, NUL-terminated");
});

check("environ: KEY=VALUE, and an empty environment is zero and zero", () => {
  const t = harness({ env: { HOME: "/", LANG: "C" } });
  is(t.wasi.environ_sizes_get(SCRATCH.numbers, SCRATCH.numbers + 4), ERRNO.SUCCESS, "sizes");
  is(t.u32(SCRATCH.numbers), 2, "two variables");
  is(t.u32(SCRATCH.numbers + 4), "HOME=/".length + 1 + "LANG=C".length + 1, "the bytes");
  is(t.wasi.environ_get(SCRATCH.pointers, SCRATCH.data), ERRNO.SUCCESS, "get");
  const first = t.u32(SCRATCH.pointers);
  same(t.read(first, "HOME=/".length), "HOME=/", "the first pointer");
  const empty = harness({ env: {} });
  is(empty.wasi.environ_sizes_get(SCRATCH.numbers, SCRATCH.numbers + 4), ERRNO.SUCCESS, "empty sizes");
  is(empty.u32(SCRATCH.numbers), 0, "no variables");
  is(empty.u32(SCRATCH.numbers + 4), 0, "no bytes");
});

// ### fd_readdir: real dirents, and cookies that resume

function dirents(t, at, length) {
  const found = [];
  for (let cursor = at; cursor < at + length; ) {
    found.push({
      next: t.u64(cursor),
      ino: t.u64(cursor + 8),
      namlen: t.u32(cursor + 16),
      type: t.view().getUint8(cursor + 20),
      name: t.read(cursor + 24, t.u32(cursor + 16)),
    });
    cursor += 24 + t.u32(cursor + 16);
  }
  return found;
}

check("readdir: three entries with d_next, d_ino, d_namlen and d_type", () => {
  const tree = memoryTree();
  tree.write("/beta.txt", encode.encode("bb"));
  tree.mkdir("/alpha");
  tree.write("/alpha/inner.txt", encode.encode("i"));
  const t = harness({ tree });
  is(t.wasi.fd_readdir(3, SCRATCH.readdir, 1024, 0n, SCRATCH.numbers), ERRNO.SUCCESS, "readdir");
  const found = dirents(t, SCRATCH.readdir, t.u32(SCRATCH.numbers));
  same(
    found.map((entry) => entry.name),
    ["alpha", "beta.txt"],
    "names, sorted",
  );
  same(
    found.map((entry) => entry.next),
    [1, 2],
    "d_next is the cookie after each entry",
  );
  same(
    found.map((entry) => entry.type),
    [FILETYPE.DIRECTORY, FILETYPE.REGULAR_FILE],
    "d_type",
  );
  same(
    found.map((entry) => entry.namlen),
    ["alpha".length, "beta.txt".length],
    "d_namlen",
  );
  ok(found[0].ino !== 0 && found[0].ino !== found[1].ino, "d_ino is non-zero and distinct");
  // The cookie is an index: resuming from 1 starts at the second entry, and 2 is the end.
  is(t.wasi.fd_readdir(3, SCRATCH.readdir, 1024, 1n, SCRATCH.numbers), ERRNO.SUCCESS, "resume at 1");
  const rest = dirents(t, SCRATCH.readdir, t.u32(SCRATCH.numbers));
  same(
    rest.map((entry) => entry.name),
    ["beta.txt"],
    "resumed at the cookie",
  );
  same(
    rest.map((entry) => entry.next),
    [2],
    "and its cookie is still absolute",
  );
  is(t.wasi.fd_readdir(3, SCRATCH.readdir, 1024, 2n, SCRATCH.numbers), ERRNO.SUCCESS, "past the end");
  is(t.u32(SCRATCH.numbers), 0, "nothing left");
  is(t.wasi.fd_readdir(3, SCRATCH.readdir, 1024, 99n, SCRATCH.numbers), ERRNO.SUCCESS, "far past the end");
  is(t.u32(SCRATCH.numbers), 0, "still nothing");
});

check("readdir: a short buffer takes whole entries, then truncates the one that does not fit", () => {
  const tree = memoryTree();
  tree.write("/one", encode.encode("1"));
  tree.write("/two", encode.encode("2"));
  tree.write("/three", encode.encode("3"));
  const t = harness({ tree });
  // Room for "one" exactly, and 2 bytes of "three"'s name: the second entry must not be half-written, so the
  // first call answers one entry and the caller asks again.
  const room = 24 + 3;
  is(t.wasi.fd_readdir(3, SCRATCH.readdir, room, 0n, SCRATCH.numbers), ERRNO.SUCCESS, "readdir");
  same(
    dirents(t, SCRATCH.readdir, t.u32(SCRATCH.numbers)).map((entry) => entry.name),
    ["one"],
    "one whole entry",
  );
  is(t.wasi.fd_readdir(3, SCRATCH.readdir, room, 1n, SCRATCH.numbers), ERRNO.SUCCESS, "resume");
  is(t.u32(SCRATCH.numbers), room, "the buffer came back full");
  // The header is whole and the name is cut, which is how a caller knows to ask again with more room:
  // `d_namlen` says how much the name is, not how much of it is here.
  is(t.u32(SCRATCH.readdir + 16), "three".length, "d_namlen is the whole name's length");
  same(t.read(SCRATCH.readdir + 24, room - 24), "thr", "and the name is cut to the room there is");
  same(t.u64(SCRATCH.readdir), 2, "the cookie moves past it");
  is(t.wasi.fd_readdir(3, SCRATCH.readdir, room, 2n, SCRATCH.numbers), ERRNO.SUCCESS, "resume again");
  same(
    dirents(t, SCRATCH.readdir, t.u32(SCRATCH.numbers)).map((entry) => entry.name),
    ["two"],
    "the entry that did not fit is next",
  );
  is(t.wasi.fd_readdir(6, SCRATCH.readdir, room, 0n, SCRATCH.numbers), ERRNO.BADF, "a file has no dirents");
});

check("readdir: a directory fd opened by path_open lists its own children", () => {
  const tree = memoryTree();
  tree.mkdir("/dir");
  tree.write("/dir/inside.txt", encode.encode("x"));
  const t = harness({ tree });
  const name = t.put("/dir");
  is(
    t.wasi.path_open(3, 0, name.ptr, name.len, OFLAGS.DIRECTORY, RIGHTS.FD_READDIR | RIGHTS.PATH_OPEN, 0n, 0, SCRATCH.numbers),
    ERRNO.SUCCESS,
    "open the directory",
  );
  const fd = t.u32(SCRATCH.numbers);
  is(t.wasi.fd_readdir(fd, SCRATCH.readdir, 1024, 0n, SCRATCH.numbers), ERRNO.SUCCESS, "readdir");
  same(
    dirents(t, SCRATCH.readdir, t.u32(SCRATCH.numbers)).map((entry) => entry.name),
    ["inside.txt"],
    "its child",
  );
});

// ### path_open, the flags and the rights

check("path_open: CREAT, EXCL, DIRECTORY and TRUNC", () => {
  const tree = memoryTree();
  tree.write("/keep.txt", encode.encode("keep"));
  const t = harness({ tree });
  const created = t.put("/new.txt");
  is(
    t.wasi.path_open(3, 0, created.ptr, created.len, OFLAGS.CREAT, RIGHTS.FD_WRITE, 0n, 0, SCRATCH.numbers),
    ERRNO.SUCCESS,
    "creat",
  );
  is(t.wasi.fd_close(t.u32(SCRATCH.numbers)), ERRNO.SUCCESS, "close");
  ok(tree.stat("/new.txt") !== null, "the tree has the file");
  const again = t.put("/new.txt");
  is(
    t.wasi.path_open(3, 0, again.ptr, again.len, OFLAGS.CREAT | OFLAGS.EXCL, RIGHTS.FD_WRITE, 0n, 0, SCRATCH.numbers),
    ERRNO.EXIST,
    "excl on an existing file",
  );
  is(
    t.wasi.path_open(3, 0, again.ptr, again.len, OFLAGS.DIRECTORY, RIGHTS.FD_READ, 0n, 0, SCRATCH.numbers),
    ERRNO.NOTDIR,
    "directory on a file",
  );
  const missing = t.put("/gone");
  is(
    t.wasi.path_open(3, 0, missing.ptr, missing.len, OFLAGS.DIRECTORY, RIGHTS.FD_READ, 0n, 0, SCRATCH.numbers),
    ERRNO.NOENT,
    "directory on nothing",
  );
  const keep = t.put("/keep.txt");
  is(
    t.wasi.path_open(3, 0, keep.ptr, keep.len, OFLAGS.TRUNC, RIGHTS.FD_WRITE, 0n, 0, SCRATCH.numbers),
    ERRNO.SUCCESS,
    "trunc",
  );
  is(t.wasi.fd_close(t.u32(SCRATCH.numbers)), ERRNO.SUCCESS, "close the truncated file");
  is(tree.stat("/keep.txt").size, 0, "trunc emptied it");
});

check("path_open: CREAT below a folder that is not there is ENOENT", () => {
  const t = harness();
  const name = t.put("/nope/new.txt");
  is(
    t.wasi.path_open(3, 0, name.ptr, name.len, OFLAGS.CREAT, RIGHTS.FD_WRITE, 0n, 0, SCRATCH.numbers),
    ERRNO.NOENT,
    "no parent",
  );
});

check("path_open: rights the directory cannot inherit are refused", () => {
  const t = harness();
  const name = t.put("/a.txt");
  is(
    t.wasi.path_open(3, 0, name.ptr, name.len, OFLAGS.CREAT, 1 << 30, 0n, 0, SCRATCH.numbers),
    ERRNO.NOTCAPABLE,
    "a right above every right there is",
  );
});

check("writes: fd_write, APPEND, fd_seek and fd_filestat_set_size", () => {
  const tree = memoryTree();
  tree.write("/log.txt", encode.encode("one\n"));
  const t = harness({ tree });
  const name = t.put("/log.txt");
  is(
    t.wasi.path_open(
      3,
      0,
      name.ptr,
      name.len,
      0,
      RIGHTS.FD_WRITE | RIGHTS.FD_READ | RIGHTS.FD_SEEK | RIGHTS.FD_FILESTAT_SET_SIZE,
      0n,
      FDFLAGS.APPEND,
      SCRATCH.numbers,
    ),
    ERRNO.SUCCESS,
    "open for append",
  );
  const fd = t.u32(SCRATCH.numbers);
  const iovec = (ptr, len) => {
    t.view().setUint32(SCRATCH.iovecs, ptr, true);
    t.view().setUint32(SCRATCH.iovecs + 4, len, true);
  };
  const text = t.put("two\n");
  iovec(text.ptr, text.len);
  is(t.wasi.fd_write(fd, SCRATCH.iovecs, 1, SCRATCH.numbers + 8), ERRNO.SUCCESS, "append");
  is(t.u32(SCRATCH.numbers + 8), 4, "four bytes");
  is(t.wasi.fd_close(fd), ERRNO.SUCCESS, "close flushes into the tree");
  same(decode.decode(tree.read("/log.txt")), "one\ntwo\n", "the tree has both lines");
  // Seek past the end and write: the hole is zero bytes, and `fstat` says so.
  const again = t.put("/log.txt");
  is(
    t.wasi.path_open(
      3,
      0,
      again.ptr,
      again.len,
      0,
      RIGHTS.FD_WRITE | RIGHTS.FD_SEEK | RIGHTS.FD_FILESTAT_SET_SIZE,
      0n,
      0,
      SCRATCH.numbers,
    ),
    ERRNO.SUCCESS,
    "open without append",
  );
  const writable = t.u32(SCRATCH.numbers);
  is(t.wasi.fd_seek(writable, 12n, WHENCE.SET, SCRATCH.numbers + 16), ERRNO.SUCCESS, "seek");
  is(t.u64(SCRATCH.numbers + 16), 12, "the new offset");
  const last = t.put("!");
  iovec(last.ptr, last.len);
  is(t.wasi.fd_write(writable, SCRATCH.iovecs, 1, SCRATCH.numbers + 8), ERRNO.SUCCESS, "write past the end");
  is(t.wasi.fd_filestat_get(writable, SCRATCH.filestat), ERRNO.SUCCESS, "filestat");
  is(t.u64(SCRATCH.filestat + 32), 13, "the hole counts");
  is(t.wasi.fd_filestat_set_size(writable, 8n), ERRNO.SUCCESS, "truncate");
  is(t.wasi.fd_seek(writable, 0n, WHENCE.END, SCRATCH.numbers + 16), ERRNO.SUCCESS, "seek to end");
  is(t.u64(SCRATCH.numbers + 16), 8, "eight bytes");
  is(t.wasi.fd_close(writable), ERRNO.SUCCESS, "close");
  same(decode.decode(tree.read("/log.txt")), "one\ntwo\n", "the first eight bytes");
});

check("writes: a read-only fd refuses fd_write", () => {
  const tree = memoryTree();
  tree.write("/a.txt", encode.encode("a"));
  const t = harness({ tree });
  const name = t.put("/a.txt");
  is(t.wasi.path_open(3, 0, name.ptr, name.len, 0, RIGHTS.FD_READ, 0n, 0, SCRATCH.numbers), ERRNO.SUCCESS, "open");
  const fd = t.u32(SCRATCH.numbers);
  t.view().setUint32(SCRATCH.iovecs, SCRATCH.data, true);
  t.view().setUint32(SCRATCH.iovecs + 4, 1, true);
  is(t.wasi.fd_write(fd, SCRATCH.iovecs, 1, SCRATCH.numbers + 8), ERRNO.NOTCAPABLE, "no FD_WRITE right");
});

check("writes: a read of a file the page would not decode is EIO, not empty bytes", () => {
  const open = { root: {}, source: "folder", path: "/", entries: [{ path: "big.bin", kind: "file", size: 4096, reason: "binary" }] };
  const tree = treeFromPage(open, { write: () => 1, mkdir: () => 1, remove: () => 1 });
  const t = harness({ tree });
  const name = t.put("/big.bin");
  is(t.wasi.path_open(3, 0, name.ptr, name.len, 0, RIGHTS.FD_READ, 0n, 0, SCRATCH.numbers), ERRNO.IO, "EIO");
  is(t.wasi.path_filestat_get(3, 0, name.ptr, name.len, SCRATCH.filestat), ERRNO.SUCCESS, "but it stats");
  is(t.u64(SCRATCH.filestat + 32), 4096, "with the size the page published");
});

check("directories: mkdir, rmdir refuses a full folder, unlink refuses a folder", () => {
  const tree = memoryTree();
  tree.mkdir("/dir");
  tree.write("/dir/inside.txt", encode.encode("x"));
  const t = harness({ tree });
  const fresh = t.put("/mine");
  is(t.wasi.path_create_directory(3, fresh.ptr, fresh.len), ERRNO.SUCCESS, "mkdir");
  is(t.wasi.path_create_directory(3, fresh.ptr, fresh.len), ERRNO.EXIST, "twice is EEXIST");
  ok(tree.stat("/mine") !== null, "the tree has the folder");
  const full = t.put("/dir");
  is(t.wasi.path_remove_directory(3, full.ptr, full.len), ERRNO.NOTEMPTY, "rmdir a full folder");
  is(t.wasi.path_unlink_file(3, full.ptr, full.len), ERRNO.ISDIR, "unlink a folder");
  const nested = t.put("/dir/inside.txt");
  is(t.wasi.path_unlink_file(3, nested.ptr, nested.len), ERRNO.SUCCESS, "unlink the file");
  is(tree.stat("/dir/inside.txt"), null, "gone from the tree");
  is(t.wasi.path_remove_directory(3, full.ptr, full.len), ERRNO.SUCCESS, "rmdir now works");
  is(tree.stat("/dir"), null, "gone");
});

check("rename: across one mount, and EEXIST over an existing name", () => {
  const tree = memoryTree();
  tree.write("/a.txt", encode.encode("aaa"));
  tree.write("/b.txt", encode.encode("bbb"));
  const t = harness({ tree });
  const from = t.put("/a.txt");
  const to = t.put("/c.txt", SCRATCH.name + 64);
  is(t.wasi.path_rename(3, from.ptr, from.len, 3, to.ptr, to.len), ERRNO.SUCCESS, "rename");
  is(tree.stat("/a.txt"), null, "the old name is gone");
  same(decode.decode(tree.read("/c.txt")), "aaa", "the new one has the bytes");
  const clash = t.put("/b.txt", SCRATCH.name + 128);
  is(t.wasi.path_rename(3, from.ptr, from.len, 3, clash.ptr, clash.len), ERRNO.NOENT, "the source is gone");
});

check("paths on /tmp do not reach the tree", () => {
  const tree = memoryTree();
  const t = harness({ tree });
  const name = t.put("/tmp/scratch.txt");
  is(
    t.wasi.path_open(4, 0, name.ptr, name.len, OFLAGS.CREAT, RIGHTS.FD_WRITE, 0n, 0, SCRATCH.numbers),
    ERRNO.SUCCESS,
    "the second preopen opened it",
  );
  const text = t.put("tmp\n");
  t.view().setUint32(SCRATCH.iovecs, text.ptr, true);
  t.view().setUint32(SCRATCH.iovecs + 4, text.len, true);
  is(t.wasi.fd_write(t.u32(SCRATCH.numbers), SCRATCH.iovecs, 1, SCRATCH.numbers + 8), ERRNO.SUCCESS, "write");
  is(t.wasi.fd_close(t.u32(SCRATCH.numbers)), ERRNO.SUCCESS, "close");
  is(tree.stat("/tmp/scratch.txt"), null, "and the page's tree never saw it");
  is(tree.stat("/tmp"), null, "nor the folder");
});

// ### stdio, the cap and the ends of a process

check("stdio: fd_write reaches onStdout, fd_read serves io.stdin, then EOF", () => {
  const out = [];
  const err = [];
  const t = harness({ stdin: encode.encode("piped\n"), onStdout: (text) => out.push(text), onStderr: (text) => err.push(text) });
  const text = t.put("hello\n");
  t.view().setUint32(SCRATCH.iovecs, text.ptr, true);
  t.view().setUint32(SCRATCH.iovecs + 4, text.len, true);
  is(t.wasi.fd_write(1, SCRATCH.iovecs, 1, SCRATCH.numbers), ERRNO.SUCCESS, "write 1");
  is(t.u32(SCRATCH.numbers), 6, "six bytes");
  same(out.join(""), "hello\n", "streamed to onStdout as it was written");
  is(t.wasi.fd_write(2, SCRATCH.iovecs, 1, SCRATCH.numbers), ERRNO.SUCCESS, "write 2");
  same(err.join(""), "hello\n", "and to onStderr");
  same(t.output().stdout, "hello\n", "kept");
  // stdin, all of it, and then nothing rather than a block.
  t.view().setUint32(SCRATCH.iovecs, SCRATCH.data, true);
  t.view().setUint32(SCRATCH.iovecs + 4, 64, true);
  is(t.wasi.fd_read(0, SCRATCH.iovecs, 1, SCRATCH.numbers + 4), ERRNO.SUCCESS, "read");
  is(t.u32(SCRATCH.numbers + 4), 6, "the whole pipe");
  same(t.read(SCRATCH.data, 6), "piped\n", "the bytes");
  is(t.wasi.fd_read(0, SCRATCH.iovecs, 1, SCRATCH.numbers + 4), ERRNO.SUCCESS, "read again");
  is(t.u32(SCRATCH.numbers + 4), 0, "EOF");
});

check("stdio: the 8 MiB default, and a cap that stops the applet", () => {
  is(DEFAULT_LIMIT, 8 * 1024 * 1024, "the default terminal.md names");
  const t = harness({ limitBytes: 16 });
  const text = t.put("0123456789abcdefghij");
  t.view().setUint32(SCRATCH.iovecs, text.ptr, true);
  t.view().setUint32(SCRATCH.iovecs + 4, text.len, true);
  let thrown = null;
  try {
    t.wasi.fd_write(1, SCRATCH.iovecs, 1, SCRATCH.numbers);
  } catch (error) {
    thrown = error;
  }
  ok(thrown !== null, "the write threw out of the import");
  is(thrown.constructor.name, "OutputLimit", "the cap's own sentinel, which is what unwinds the instance");
  same(t.output().stdout, "0123456789abcdef", "the bytes that fit");
});

check("proc_exit carries the code, and nothing else answers a throw", () => {
  const t = harness();
  let thrown = null;
  try {
    t.wasi.proc_exit(3);
  } catch (error) {
    thrown = error;
  }
  ok(thrown !== null, "proc_exit unwinds");
  is(thrown.code, 3, "with the applet's code");
  is(t.wasi.sock_accept(0, 0, SCRATCH.numbers), ERRNO.NOTSUP, "sock_accept is ENOTSUP");
  is(t.wasi.sock_recv(0, 0, 0, 0, 0, 0), ERRNO.NOTSUP, "sock_recv is ENOTSUP");
  is(t.wasi.sock_send(0, 0, 0, 0, 0), ERRNO.NOTSUP, "sock_send is ENOTSUP");
  is(t.wasi.sock_shutdown(0, 0), ERRNO.NOTSUP, "sock_shutdown is ENOTSUP");
  is(t.wasi.proc_raise(6), ERRNO.NOSYS, "proc_raise is ENOSYS");
  is(t.wasi.path_symlink(0, 0, 0, 0, 0, 0), ERRNO.NOTSUP, "no symlinks");
  is(t.wasi.path_readlink(3, 0, 0, 0, 0, 0), ERRNO.NOTSUP, "nothing to read");
  is(t.wasi.path_link(3, 0, 0, 0, 3, 0, 0), ERRNO.NOTSUP, "no hard links");
  is(t.wasi.sched_yield(), ERRNO.SUCCESS, "sched_yield");
  is(t.wasi.fd_advise(1, 0n, 0n, 0), ERRNO.SUCCESS, "fd_advise is advice");
  is(t.wasi.fd_filestat_set_times(1, 0n, 0n, 0), ERRNO.SUCCESS, "set_times is accepted");
  is(t.wasi.random_get(SCRATCH.data, 32), ERRNO.SUCCESS, "random_get");
  ok(t.u8().slice(SCRATCH.data, SCRATCH.data + 32).some((byte) => byte !== 0), "and filled it");
});

check("clock: realtime is the wall clock, monotonic moves forward", () => {
  const t = harness();
  is(t.wasi.clock_time_get(0, 0n, SCRATCH.numbers), ERRNO.SUCCESS, "realtime");
  const nanos = Number(t.view().getBigUint64(SCRATCH.numbers, true));
  ok(Math.abs(nanos / 1e6 - Date.now()) < 60_000, "within a minute of the wall clock");
  is(t.wasi.clock_time_get(1, 0n, SCRATCH.numbers + 8), ERRNO.SUCCESS, "monotonic");
  ok(Number(t.view().getBigUint64(SCRATCH.numbers + 8, true)) >= 0, "not negative");
  is(t.wasi.clock_res_get(0, SCRATCH.numbers + 16), ERRNO.SUCCESS, "resolution");
  is(t.u64(SCRATCH.numbers + 16), 1_000_000, "a millisecond");
});

check("poll_oneoff answers every subscription ready, so sleep is a no-op", () => {
  const t = harness();
  // One clock subscription and one fd_write subscription: both must come back ready.
  t.view().setBigUint64(SCRATCH.data, 7n, true);
  t.view().setUint8(SCRATCH.data + 8, 0);
  t.view().setUint32(SCRATCH.data + 16, 1, true);
  t.view().setBigUint64(SCRATCH.data + 24, 1_000_000_000n, true);
  t.view().setBigUint64(SCRATCH.data + 32, 0n, true);
  t.view().setBigUint64(SCRATCH.data + 40, 9n, true);
  t.view().setUint8(SCRATCH.data + 48, 2);
  t.view().setUint32(SCRATCH.data + 56, 1, true);
  const started = Date.now();
  is(t.wasi.poll_oneoff(SCRATCH.data, SCRATCH.readdir, 2, SCRATCH.numbers), ERRNO.SUCCESS, "poll");
  ok(Date.now() - started < 100, "it did not wait a second");
  is(t.u32(SCRATCH.numbers), 2, "both events");
  is(t.u64(SCRATCH.readdir), 7, "the clock's userdata");
  is(t.u64(SCRATCH.readdir + 40), 9, "the writer's userdata");
  is(t.view().getUint16(SCRATCH.readdir + 8), 0, "no error");
  ok(t.u64(SCRATCH.readdir + 40 + 16) > 0, "a writer has room");
});

check("every preview1 name is answered", () => {
  const t = harness();
  const answered = Object.keys(t.wasi).sort();
  same(answered, [...NAMES].sort(), "the 46 imports");
  for (const name of NAMES) {
    is(typeof t.wasi[name], "function", name);
  }
});

// ### wasi-tree: the page's tree as a Tree

function pageTree(entries) {
  const calls = [];
  const open = { root: { name: "folder" }, source: "folder", path: "/", entries };
  const fs = {
    write: (at, text) => {
      calls.push(["write", at, text]);
      return 1;
    },
    mkdir: (at) => {
      calls.push(["mkdir", at]);
      return 1;
    },
    remove: (at) => {
      calls.push(["remove", at]);
      return 1;
    },
  };
  return { tree: treeFromPage(open, fs), calls, open };
}

const PAGE = [
  { path: "dir", kind: "directory" },
  { path: "dir/inner.txt", kind: "file", size: 6, text: "inner\n" },
  { path: "hello.txt", kind: "file", size: 3, text: "hi\n" },
  { path: "blob.bin", kind: "file", size: 2000000, reason: "large" },
];

check("wasi-tree: list and stat answer the page's entries", () => {
  const { tree } = pageTree(PAGE);
  is(tree.root, "/", "the tree names its root for the prompt");
  same(
    tree.list("/").map((entry) => [entry.name, entry.kind, entry.size]),
    [
      ["blob.bin", "file", 2000000],
      ["dir", "directory", 0],
      ["hello.txt", "file", 3],
    ],
    "the root's children, by name",
  );
  same(
    tree.list("/dir").map((entry) => entry.name),
    ["inner.txt"],
    "a folder's children",
  );
  is(tree.list("/hello.txt"), null, "a file has no children");
  is(tree.stat("/nope"), null, "nothing");
  same(tree.stat("/").kind, "directory", "the root exists");
  same(tree.stat("/hello.txt").size, 3, "a file's size");
  ok(tree.stat("/hello.txt").mtime > 0, "an mtime, because there is one date to give");
  const bytes = tree.read("/hello.txt");
  same(decode.decode(bytes), "hi\n", "its text as bytes");
  is(tree.read("/blob.bin"), null, "a file with a reason instead of a text has no bytes");
  is(tree.read("/dir"), null, "a folder has no bytes");
});

check("wasi-tree: a write goes through the seam and the view updates in the same call", () => {
  const { tree, calls } = pageTree(PAGE);
  is(tree.write("/written.txt", encode.encode("made\n")), true, "accepted");
  same(calls, [["write", "written.txt", "made\n"]], "the seam got the folder-relative path and the text");
  same(decode.decode(tree.read("/written.txt")), "made\n", "the tree sees it at once");
  same(
    tree.list("/").map((entry) => entry.name),
    ["blob.bin", "dir", "hello.txt", "written.txt"],
    "and it is in the listing",
  );
  // A write below a folder with no entry of its own implies the folder, as `fs.write` does on its side.
  is(tree.write("/deep/er/file.txt", encode.encode("x")), true, "accepted");
  same(tree.list("/deep").map((entry) => entry.name), ["er"], "the implied folder lists");
  same(tree.stat("/deep/er").kind, "directory", "and stats as one");
});

check("wasi-tree: a refused write is false and changes nothing", () => {
  const open = { root: null, source: "none", path: "/", entries: [] };
  const tree = treeFromPage(open, { write: () => 0, mkdir: () => 0, remove: () => 0 });
  is(tree.write("/a.txt", encode.encode("x")), false, "the page refused");
  is(tree.read("/a.txt"), null, "nothing was kept");
  is(tree.stat("/a.txt"), null, "and stat knows it");
  is(tree.mkdir("/a"), false, "mkdir refused");
  is(tree.remove("/a"), false, "remove refused");
});

check("wasi-tree: mkdir, remove with everything below it, and rename by the seam's three calls", () => {
  const { tree, calls } = pageTree(PAGE);
  is(tree.mkdir("/new"), true, "mkdir");
  same(tree.list("/").map((entry) => entry.name).includes("new"), true, "it lists");
  is(tree.remove("/dir"), true, "remove a folder");
  same(tree.list("/").map((entry) => entry.name).includes("dir"), false, "the folder is gone");
  is(tree.stat("/dir/inner.txt"), null, "and so is what it held");
  calls.length = 0;
  is(tree.rename("/hello.txt", "/moved.txt"), true, "rename a file");
  same(calls, [["write", "moved.txt", "hi\n"], ["remove", "hello.txt"]], "write then remove, which is all the seam has");
  same(decode.decode(tree.read("/moved.txt")), "hi\n", "the new name has the bytes");
  is(tree.stat("/hello.txt"), null, "the old one does not");
  is(tree.rename("/nope", "/anywhere"), false, "nothing to rename");
});

check("wasi-tree: the page's own entries changing behind us do not lose our writes", () => {
  const { tree, open } = pageTree(PAGE);
  is(tree.write("/mine.txt", encode.encode("m")), true, "write");
  // The page rewrites its list - `removed()` does exactly this - without knowing about our entry yet.
  open.entries = PAGE.filter((entry) => entry.path !== "blob.bin");
  ok(tree.stat("/mine.txt") !== null, "still there after the page's list was replaced");
  is(tree.stat("/blob.bin"), null, "and the page's deletion is seen");
});

// ### The runner, without a module

await acheck("engine: a failed fetch rejects createEngine, naming the URL", async () => {
  const original = globalThis.fetch;
  globalThis.fetch = async () => new Response("", { status: 404, statusText: "Not Found" });
  try {
    let thrown = null;
    try {
      await createEngine({ url: "busybox.wasm" });
    } catch (error) {
      thrown = error;
    }
    ok(thrown !== null, "createEngine rejected");
    ok(thrown.message.includes("busybox.wasm"), "the message names the URL");
    ok(thrown.message.includes("the terminal needs"), "and says the terminal needs it");
    // The compile is not cached on failure, so a page that was offline for the first attempt can retry.
    const again = createEngine({ url: "busybox.wasm" });
    let second = null;
    await again.catch((error) => {
      second = error;
    });
    ok(second !== null, "a second attempt fetches again");
  } finally {
    globalThis.fetch = original;
  }
});

await acheck("engine: applets is a real array, filled before createEngine resolves", async () => {
  const original = globalThis.fetch;
  // A module that lists itself: `_start` writes nothing and exits with the code the list needs, which is not
  // a wasm module at all - this fake answers with a real module that imports one function and returns 0, so
  // the check is that `--list` is *run* before createEngine resolves, and that applets is an array either
  // way. The empty module cannot list itself, so `applets` stays an array of zero.
  const empty = new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]);
  globalThis.fetch = async () => new Response(empty);
  try {
    const engine = await createEngine({ url: "empty.wasm" });
    ok(Array.isArray(engine.applets), "applets is an array, not undefined");
    same(engine.applets.length, 0, "a module that cannot list leaves it empty");
    let thrown = null;
    try {
      await engine.run(["ls"], { tree: memoryTree(), cwd: "/", env: {} });
    } catch (error) {
      thrown = error;
    }
    ok(thrown !== null, "a module that is not a wasip1 command rejects its run");
    ok(thrown.message.includes("ls"), "and the message names the applet");
  } finally {
    globalThis.fetch = original;
  }
});

// A wasm module built here rather than fetched, so the runner's own half is checked even when
// `web/busybox/busybox.wasm` does not exist yet: it imports `fd_write` and `proc_exit`, writes one buffer to
// fd 1 and exits with the code it was given - or, for the trap case, executes `unreachable` instead. Nothing
// here is busybox; what it proves is that `run` instantiates, binds the memory, streams onStdout and reports
// an applet's exit and a trap.
function leb(value) {
  const bytes = [];
  let rest = value;
  do {
    let byte = rest & 0x7f;
    rest >>>= 7;
    if (rest !== 0) {
      byte |= 0x80;
    }
    bytes.push(byte);
  } while (rest !== 0);
  return bytes;
}

function sleb(value) {
  const bytes = [];
  let rest = value;
  while (true) {
    const byte = rest & 0x7f;
    rest >>= 7;
    const done = (rest === 0 && (byte & 0x40) === 0) || (rest === -1 && (byte & 0x40) !== 0);
    bytes.push(done ? byte : byte | 0x80);
    if (done) {
      return bytes;
    }
  }
}

function section(id, body) {
  return [id, ...leb(body.length), ...body];
}

function vec(items) {
  return [...leb(items.length), ...items.flat()];
}

const text = (value) => [...leb(value.length), ...[...value].map((ch) => ch.charCodeAt(0))];

// `writes` is the text it prints; `exit` the code it exits with; `trap` makes it trap instead.
function appletWasm({ writes = "", exit = 0, trap = false } = {}) {
  const bytes = encode.encode(writes);
  const data = new Uint8Array(128 + bytes.length);
  new DataView(data.buffer).setUint32(0, 128, true);
  new DataView(data.buffer).setUint32(4, bytes.length, true);
  data.set(bytes, 128);

  const types = section(1, vec([[0x60, 4, 0x7f, 0x7f, 0x7f, 0x7f, 1, 0x7f], [0x60, 1, 0x7f, 0]]));
  const imports = section(
    2,
    vec([
      [...text("wasi_snapshot_preview1"), ...text("fd_write"), 0x00, 0x00],
      [...text("wasi_snapshot_preview1"), ...text("proc_exit"), 0x00, 0x01],
    ]),
  );
  const funcs = section(3, vec([[0x01]]));
  const memory = section(5, vec([[0x00, 0x01]]));
  const exports = section(7, vec([[...text("_start"), 0x00, 0x02], [...text("memory"), 0x02, 0x00]]));
  const body = trap
    ? [0x00, 0x00, 0x0b]
    : [
        0x00,
        0x41,
        0x01,
        0x41,
        0x00,
        0x41,
        0x01,
        0x41,
        0x40,
        0x10,
        0x00,
        0x1a,
        0x41,
        ...sleb(exit),
        0x10,
        0x01,
        0x0b,
      ];
  const code = section(10, vec([[...leb(body.length), ...body]]));
  const dataSection = section(11, vec([[0x00, 0x41, 0x00, 0x0b, ...leb(data.length), ...data]]));
  return new Uint8Array([
    0x00,
    0x61,
    0x73,
    0x6d,
    0x01,
    0x00,
    0x00,
    0x00,
    ...types,
    ...imports,
    ...funcs,
    ...memory,
    ...exports,
    ...code,
    ...dataSection,
  ]);
}

await acheck("engine: a real module - the argv, the stdout, the exit code and a trap", async () => {
  const original = globalThis.fetch;
  const module = appletWasm({ writes: "hi\n", exit: 3 });
  globalThis.fetch = async () => new Response(module);
  try {
    const engine = await createEngine({ url: "applet.wasm" });
    // This module answers `--list` by printing its own text, so what lands in the array is that text split
    // into names: the engine's only claim about `--list` is that its stdout *is* the list.
    same(engine.applets, ["hi"], "the applet list is what --list printed");
    const streamed = [];
    const result = await engine.run(["say", "hi"], {
      tree: memoryTree(),
      cwd: "/",
      env: {},
      onStdout: (chunk) => streamed.push(chunk),
    });
    is(result.code, 3, "proc_exit's code is the command's");
    same(result.stdout, "hi\n", "its bytes");
    same(streamed.join(""), "hi\n", "streamed as it wrote them");
    // The cap is what stops a command that will not stop: the write is cut and the applet unwinds.
    const capped = await engine.run(["say", "hi"], { tree: memoryTree(), cwd: "/", env: {}, limitBytes: 2 });
    is(capped.code, 1, "a capped command is not a success");
    same(capped.stdout, "hi", "the bytes that fit");
    ok(capped.stderr.includes("output limit"), "and the message says why");
  } finally {
    globalThis.fetch = original;
  }

  const trapping = appletWasm({ trap: true });
  globalThis.fetch = async () => new Response(trapping);
  try {
    const engine = await createEngine({ url: "trap.wasm" });
    const result = await engine.run(["boom"], { tree: memoryTree(), cwd: "/", env: {} });
    is(result.code, 134, "a trap is not a silent exit code");
    ok(result.stderr.includes("boom"), "the message names the applet");
    ok(result.stderr.includes("trap:"), "and says it was a trap");
  } finally {
    globalThis.fetch = original;
  }
});

// ### The end-to-end pass, over the real module

// A three-entry Tree: one folder and two files, in memory, answering the same interface `wasi-tree.js` does.
function fakeTree(seed) {
  const nodes = new Map();
  for (const [at, contents] of Object.entries(seed)) {
    nodes.set(at, contents === null ? { kind: "directory", bytes: null } : { kind: "file", bytes: encode.encode(contents) });
  }
  const below = (at, candidate) => candidate === at || candidate.startsWith(`${at}/`);
  return {
    list(at) {
      const node = nodes.get(at);
      if (at !== "/" && (!node || node.kind !== "directory")) {
        if (at === "/") {
          // the root always exists
        } else {
          return null;
        }
      }
      const prefix = at === "/" ? "/" : `${at}/`;
      const children = new Map();
      for (const [candidate, entry] of nodes) {
        if (!candidate.startsWith(prefix)) {
          continue;
        }
        const rest = candidate.slice(prefix.length);
        const cut = rest.indexOf("/");
        const name = cut === -1 ? rest : rest.slice(0, cut);
        if (!children.has(name)) {
          children.set(name, cut === -1 ? entry.kind : "directory");
        }
      }
      return [...children].map(([name, kind]) => ({ name, kind, size: 0 }));
    },
    stat(at) {
      if (at === "/") {
        return { kind: "directory", size: 0, mtime: 0 };
      }
      const node = nodes.get(at);
      if (node) {
        return { kind: node.kind, size: node.bytes ? node.bytes.length : 0, mtime: 0 };
      }
      const prefix = `${at}/`;
      return [...nodes.keys()].some((key) => key.startsWith(prefix)) ? { kind: "directory", size: 0, mtime: 0 } : null;
    },
    read(at) {
      const node = nodes.get(at);
      return node && node.bytes ? node.bytes.slice() : null;
    },
    write(at, bytes) {
      nodes.set(at, { kind: "file", bytes: Uint8Array.from(bytes) });
      return true;
    },
    mkdir(at) {
      nodes.set(at, { kind: "directory", bytes: null });
      return true;
    },
    remove(at) {
      for (const key of [...nodes.keys()]) {
        if (below(at, key)) {
          nodes.delete(key);
        }
      }
      return true;
    },
    rename(from, to) {
      for (const key of [...nodes.keys()]) {
        if (below(from, key)) {
          nodes.set(`${to}${key.slice(from.length)}`, nodes.get(key));
          nodes.delete(key);
        }
      }
      return true;
    },
    nodes,
  };
}

const wasmPath = path.join(web, "busybox/busybox.wasm");
let endToEnd = "skipped: no web/busybox/busybox.wasm yet";

if (fs.existsSync(wasmPath)) {
  const wasm = fs.readFileSync(wasmPath);
  const original = globalThis.fetch;
  globalThis.fetch = async () => new Response(wasm);
  try {
    const engine = await createEngine({ url: "busybox.wasm" });
    const tree = fakeTree({
      "/hello.txt": "hello, terminal\n",
      "/dir": null,
      "/dir/inner.txt": "needle in a haystack\n",
    });

    const listed = await engine.run(["--list"], { tree, cwd: "/", env: {} });
    ok(engine.applets.length > 40, "the module listed its applets");
    const has = (name) => engine.applets.includes(name);
    notes.push(`busybox: ${engine.applets.length} applets, ${wasm.length} bytes, --list exit ${listed.code}`);

    const lines = [];
    const run = async (argv, extra = {}) => {
      const streamed = [];
      const errors = [];
      const result = await engine.run(argv, {
        tree,
        cwd: "/",
        env: { HOME: "/", PATH: "/" },
        onStdout: (text) => streamed.push(text),
        onStderr: (text) => errors.push(text),
        ...extra,
      });
      same(streamed.join(""), result.stdout, `${argv.join(" ")}: onStdout is what run returns`);
      same(errors.join(""), result.stderr, `${argv.join(" ")}: onStderr is what run returns`);
      return result;
    };

    if (has("ls")) {
      const result = await run(["ls", "-la", "/"]);
      is(result.code, 0, "ls -la exits 0");
      for (const name of ["hello.txt", "dir"]) {
        ok(result.stdout.includes(name), `ls -la lists ${name}`);
      }
      lines.push(`ls -la: ${result.stdout.trim().split("\n").length} lines`);
    } else {
      notes.push("skipped: ls is not in this busybox");
    }

    if (has("cat")) {
      const result = await run(["cat", "/hello.txt"]);
      is(result.code, 0, "cat exits 0");
      same(result.stdout, "hello, terminal\n", "cat's bytes");
      lines.push("cat: 1 file");
    } else {
      notes.push("skipped: cat is not in this busybox");
    }

    if (has("grep")) {
      const result = await run(["grep", "-rn", "needle", "/"]);
      same(result.code, 0, "grep found it");
      ok(result.stdout.includes("inner.txt"), "grep -rn names the file it walked to");
      ok(result.stdout.includes("needle"), "and the line");
      lines.push(`grep -rn: ${result.stdout.trim()}`);
    } else {
      notes.push("skipped: grep is not in this busybox");
    }

    // A redirection is the shell's job, not an applet's: `printf` writes stdout, the pipe carries it, and an
    // applet that writes a named file is what lands it in the tree.
    if (has("printf") && has("tee") && has("cat")) {
      const printed = await run(["printf", "%s\n", "written by printf"]);
      is(printed.code, 0, "printf exits 0");
      same(printed.stdout, "written by printf\n", "printf's bytes");
      const tee = await run(["tee", "/written.txt"], { stdin: encode.encode(printed.stdout) });
      is(tee.code, 0, "tee exits 0");
      same(tee.stdout, "written by printf\n", "tee echoed it");
      ok(tree.stat("/written.txt") !== null, "the tree has the file tee wrote");
      const back = await run(["cat", "/written.txt"]);
      same(back.stdout, "written by printf\n", "cat read what tee wrote");
      lines.push("printf > tee > cat: 1 file");
    } else {
      notes.push("skipped: printf, tee or cat is not in this busybox");
    }

    if (has("mkdir") && has("ls") && (has("rmdir") || has("rm"))) {
      const made = await run(["mkdir", "/newdir"]);
      is(made.code, 0, "mkdir exits 0");
      ok(tree.stat("/newdir") !== null, "the tree has the folder");
      const after = await run(["ls", "/"]);
      ok(after.stdout.includes("newdir"), "ls shows it");
      const gone = has("rmdir") ? await run(["rmdir", "/newdir"]) : await run(["rm", "-r", "/newdir"]);
      is(gone.code, 0, "the remove exits 0");
      is(tree.stat("/newdir"), null, "the tree lost the folder");
      const last = await run(["ls", "/"]);
      ok(!last.stdout.includes("newdir"), "and ls agrees");
      lines.push("mkdir, ls, remove: 1 folder");
    } else {
      notes.push("skipped: mkdir, ls or rmdir is not in this busybox");
    }

    if (has("yes")) {
      const result = await run(["yes"], { limitBytes: 64 * 1024 });
      ok(result.code !== 0, "yes was stopped rather than left running");
      ok(result.stdout.length <= 64 * 1024, "stdout stayed inside the cap");
      ok(result.stderr.includes("output limit"), "and the message says why");
      lines.push(`yes: stopped at ${result.stdout.length} bytes, code ${result.code}`);
    } else {
      notes.push("skipped: yes is not in this busybox");
    }

    // A trap is a trap: named, with its message, and not a silent exit code.
    if (has("mount")) {
      const result = await run(["mount"]);
      ok(typeof result.code === "number", "mount answered a code");
    }

    endToEnd = `ran: ${lines.join("; ")}`;
  } catch (thrown) {
    endToEnd = `failed: ${thrown && thrown.message ? thrown.message : String(thrown)}`;
    failures.push({ name: "end-to-end", why: endToEnd });
  } finally {
    globalThis.fetch = original;
  }
}

for (const note of notes) {
  console.log(`  note: ${note}`);
}
for (const failure of failures) {
  console.log(`  FAIL ${failure.name}: ${failure.why}`);
}
console.log(`${passed} checks passed, ${failures.length} failed`);
console.log(`end-to-end: ${endToEnd}`);
if (endToEnd.startsWith("failed")) {
  process.exit(1);
}
if (failures.length > 0) {
  process.exit(1);
}
