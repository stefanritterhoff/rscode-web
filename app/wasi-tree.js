// The Tree the shim runs over: the folder the page published, in the shape `web/terminal.md` freezes.
//
// `web/app/index.html` walks the opened folder once at boot and publishes it as JSON on
// `globalThis.rscode.fs` - `open` is `{ root, source, path, entries }` and `entries` is
// `[{ path, kind, size, text?, reason? }]` with paths relative to the folder's root and no leading slash -
// and it publishes the seam it writes through: `write(path, text)`, `mkdir(path)`, `remove(path)`, all
// synchronous, all queued as promises on the page's side. This file is the join: absolute preview1 paths in,
// the page's own entries and seam out.
//
// Two shapes of the page's model decide the code:
//
// - **A file's text is what the browser could decode.** A file over `MAX_TEXT` or not valid UTF-8 is
//   published with a `reason` instead of a `text`, so `read` answers `null` for it and the shim answers an
//   errno - `cat` says "I/O error" rather than printing an empty file that looks truncated.
// - **The page owns the writes.** `fs.write` queues a `FileSystemAccess` write and returns `1` at once, so a
//   write here is "the page accepted it", not "the disk has it". The tree's own view is updated in the same
//   call, because a pipeline's next command runs before that queue settles and must see the file the
//   previous one wrote - including the folders a path implies and the trees a delete removed.
//
// A third shape is a limit stated rather than worked around: the seam writes *text*, so bytes that are not
// UTF-8 become U+FFFD on the way to the page, and a rename is composed of the three calls the seam has
// (`write`, `mkdir`, `remove`) because the page has no rename.

const encode = new TextEncoder();
const decodeText = new TextDecoder();

// The page publishes no timestamps, so every entry carries the moment the tree was built. A page's `ls -l`
// shows one date for the folder it opened, which is honest: nothing in the browser knows when a file changed.
const snapshot = Date.now();

// A Tree's paths are absolute (`/`, `/a/b`); the page's are relative to the folder's root (`a/b`). One
// conversion, used by everything below.
function keyOf(path) {
    if (typeof path !== "string") {
        return "";
    }
    return path.replace(/^\/+/, "").replace(/\/+$/, "");
}

const parentOf = (key) => (key.includes("/") ? key.slice(0, key.lastIndexOf("/")) : "");
const nameOf = (key) => key.slice(key.lastIndexOf("/") + 1);
const byName = (left, right) => (left.path < right.path ? -1 : left.path > right.path ? 1 : 0);
const below = (key, candidate) => candidate === key || candidate.startsWith(`${key}/`);

export function treeFromPage(open, fs) {
    // What the page gave us, if anything: a page with no folder open publishes `entries: []`, and a tree
    // built before `rscode.fs` exists is still a tree that answers "nothing here".
    const source = () => (open && Array.isArray(open.entries) ? open.entries : []);

    // Our own writes and deletes, kept apart from the page's entries so a re-read of the page's list - which
    // it rewrites behind us - cannot lose a file this tree wrote or resurrect one it removed.
    const ours = new Map();
    const gone = new Set();

    let cache = null;

    const hidden = (key) => {
        for (const removed of gone) {
            if (below(removed, key)) {
                return true;
            }
        }
        return false;
    };

    function build() {
        const entries = source();
        const paths = new Map();
        for (const entry of entries) {
            const key = keyOf(entry && entry.path);
            if (key !== "" && !hidden(key)) {
                paths.set(key, entry);
            }
        }
        for (const [key, entry] of ours) {
            if (!hidden(key)) {
                paths.set(key, entry);
            }
        }
        // The page publishes a folder before what it holds, so a path's parent is normally there; a path
        // whose parent is only implied (a file written below a folder with no entry of its own) still lists.
        for (const key of [...paths.keys()]) {
            let parent = parentOf(key);
            while (parent !== "" && !paths.has(parent)) {
                paths.set(parent, { path: parent, kind: "directory", size: 0 });
                parent = parentOf(parent);
            }
        }
        const children = new Map();
        for (const [key, entry] of paths) {
            const list = children.get(parentOf(key)) ?? [];
            list.push(entry);
            children.set(parentOf(key), list);
        }
        for (const list of children.values()) {
            list.sort(byName);
        }
        return { source: entries, count: entries.length, paths, children };
    }

    function index() {
        const entries = source();
        if (cache === null || cache.source !== entries || cache.count !== entries.length) {
            cache = build();
        }
        return cache;
    }

    // The page's seam, answering whether it accepted the call: a page with no folder open answers `0`, and a
    // call that throws is a call that did not happen.
    function seam(name, ...args) {
        if (!fs || typeof fs[name] !== "function") {
            return false;
        }
        try {
            return Boolean(fs[name](...args));
        } catch (thrown) {
            console.warn(`wasi-tree: the page refused ${name}`, thrown);
            return false;
        }
    }

    function put(entry) {
        const index_ = index();
        const key = keyOf(entry.path);
        index_.paths.set(key, entry);
        const parent = parentOf(key);
        const list = index_.children.get(parent) ?? [];
        const at = list.findIndex((child) => keyOf(child.path) === key);
        if (at === -1) {
            list.push(entry);
        } else {
            list[at] = entry;
        }
        list.sort(byName);
        index_.children.set(parent, list);
        // A file the page's seam created below folders that have no entry of their own implies them, which is
        // what `fs.write` does on its side (`getDirectoryHandle(name, { create: true })`).
        let up = parent;
        while (up !== "" && !index_.paths.has(up)) {
            const implied = { path: up, kind: "directory", size: 0 };
            index_.paths.set(up, implied);
            put(implied);
            up = parentOf(up);
        }
    }

    function drop(key) {
        const index_ = index();
        for (const candidate of [...index_.paths.keys()]) {
            if (below(key, candidate)) {
                index_.paths.delete(candidate);
            }
        }
        for (const [parent, list] of [...index_.children]) {
            index_.children.set(
                parent,
                list.filter((child) => !below(key, keyOf(child.path))),
            );
        }
    }

    function putFile(key, text) {
        const entry = { path: key, kind: "file", size: encode.encode(text).length, text };
        ours.set(key, entry);
        gone.delete(key);
        put(entry);
    }

    function putDirectory(key) {
        const entry = { path: key, kind: "directory", size: 0 };
        ours.set(key, entry);
        gone.delete(key);
        put(entry);
    }

    function forget(key) {
        for (const candidate of [...ours.keys()]) {
            if (below(key, candidate)) {
                ours.delete(candidate);
            }
        }
        gone.add(key);
        drop(key);
    }

    function statAt(path) {
        const key = keyOf(path);
        if (key === "") {
            return { kind: "directory", size: 0, mtime: snapshot };
        }
        const entry = hidden(key) ? null : index().paths.get(key);
        if (!entry) {
            return null;
        }
        return {
            kind: entry.kind === "directory" ? "directory" : "file",
            size: entry.kind === "directory" ? 0 : (entry.size ?? 0),
            mtime: snapshot,
        };
    }

    // A file's bytes, or `null` for the three ways there are none: no such file, a directory, a body the
    // browser could not decode.
    function readAt(path) {
        const entry = index().paths.get(keyOf(path));
        if (!entry || entry.kind === "directory" || entry.reason || typeof entry.text !== "string") {
            return null;
        }
        return encode.encode(entry.text);
    }

    return {
        // The panel strips a tree's root off the prompt so a folder the page opened as `/opfs` reads as `/` at
        // its own root (`promptPath` of `web/app/terminal.js`). This tree's root is `/`: preview1 paths are
        // the folder's paths, and there is no host path in the page that means anything to a prompt.
        root: "/",

        list(path) {
            const key = keyOf(path);
            const node = key === "" ? { kind: "directory" } : index().paths.get(key);
            if (!node || node.kind !== "directory" || hidden(key)) {
                return null;
            }
            return (index().children.get(key) ?? []).map((entry) => ({
                name: nameOf(keyOf(entry.path)),
                kind: entry.kind === "directory" ? "directory" : "file",
                size: entry.kind === "directory" ? 0 : (entry.size ?? 0),
            }));
        },

        stat: statAt,
        read: readAt,

        write(path, bytes) {
            const key = keyOf(path);
            if (key === "") {
                return false;
            }
            const text = decodeText.decode(bytes);
            if (!seam("write", key, text)) {
                return false;
            }
            putFile(key, text);
            return true;
        },

        mkdir(path) {
            const key = keyOf(path);
            if (key === "") {
                return false;
            }
            if (!seam("mkdir", key)) {
                return false;
            }
            putDirectory(key);
            return true;
        },

        remove(path) {
            const key = keyOf(path);
            if (key === "") {
                return false;
            }
            if (!seam("remove", key)) {
                return false;
            }
            forget(key);
            return true;
        },

        // The page has no rename, so a rename is its three calls: a file is read, written and removed, and a
        // folder is every file below it written at the new prefix and then removed with the old tree. A page
        // that grows a `rename` later is used as it is.
        rename(from, to) {
            const source = keyOf(from);
            const target = keyOf(to);
            if (source === "" || target === "" || source === target) {
                return false;
            }
            if (gone.has(source) || statAt(from) === null || statAt(to) !== null) {
                return false;
            }
            const node = statAt(from);
            if (fs && typeof fs.rename === "function") {
                if (!seam("rename", source, target)) {
                    return false;
                }
                const contents = node.kind === "file" ? readAt(from) : null;
                forget(source);
                if (node.kind === "file" && contents !== null) {
                    putFile(target, decodeText.decode(contents));
                } else if (node.kind === "directory") {
                    putDirectory(target);
                }
                return true;
            }
            if (node.kind === "file") {
                const contents = readAt(from);
                const text = contents === null ? null : decodeText.decode(contents);
                if (text === null || !seam("write", target, text) || !seam("remove", source)) {
                    return false;
                }
                putFile(target, text);
                forget(source);
                return true;
            }
            // A folder: everything below it, shallowest first, so a file's new folder exists before the file
            // is written.
            const index_ = index();
            const inner = [...index_.paths.keys()]
                .filter((key) => key.startsWith(`${source}/`))
                .sort((left, right) => left.split("/").length - right.split("/").length);
            const written = [];
            for (const key of inner) {
                const entry = index_.paths.get(key);
                const moved = `${target}${key.slice(source.length)}`;
                if (entry.kind === "directory") {
                    if (!seam("mkdir", moved)) {
                        return false;
                    }
                    written.push({ key: moved, kind: "directory", text: "" });
                    continue;
                }
                const contents = readAt(`/${key}`);
                const text = contents === null ? null : decodeText.decode(contents);
                if (text === null || !seam("write", moved, text)) {
                    return false;
                }
                written.push({ key: moved, kind: "file", text });
            }
            if (!seam("remove", source)) {
                return false;
            }
            forget(source);
            for (const entry of written) {
                if (entry.kind === "directory") {
                    putDirectory(entry.key);
                } else {
                    putFile(entry.key, entry.text);
                }
            }
            return true;
        },
    };
}
