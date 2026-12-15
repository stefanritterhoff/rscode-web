//! The page's file system, as a cache a synchronous trait can answer from.
//!
//! A browser hands a page a *handle*, never a path, and every call on the handle is a promise;
//! `files::FileSystem` is upstream's `IFileSystemProvider`, which is synchronous. The split follows the
//! spike that proved the seam (`src/fs.rs` on the `feasibility` branch): `web/app/index.html` owns the browser file
//! system - it opens the folder with `showDirectoryPicker()` where the browser has it and the origin
//! private file system otherwise, walks it once before it calls `init()`, and publishes the tree as JSON
//! on `globalThis.rscode.fs` - and this module reads that tree once, answers every `FileSystem` call from
//! memory, and hands edits back to the page, which keeps the handles and the promises.
//!
//! What that costs is named where it bites: a save is queued in the page and fire-and-forget here (an
//! editor's save cannot await a promise), so a write the page knows it cannot perform answers `0` at once
//! and becomes an `Err` with the reason, while one the browser later rejects is logged to the console; the
//! cache is *text*, so a file that is not UTF-8 is listed with its size and cannot be read; and there is
//! no `move()` the port can rely on, so `rename` and `copy` answer `Unavailable` rather than pretending
//! (`web/plan.md` N2, `web/decisions.md` "The page owns the file system, and Rust holds a cache of it").
//!
//! Nothing here is `unsafe` in the sense `docs/memory-safety.md` means: the one `unsafe extern` block is
//! edition 2024's spelling for *every* foreign declaration, and it declares no pointer, no `Send`/`Sync`
//! impl and no `unsafe fn`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use wasm_bindgen::prelude::wasm_bindgen;

use crate::{DIRECTORY, FILE, FILE_EXISTS, FILE_IS_A_DIRECTORY, FILE_NOT_FOUND, FILE_TOO_LARGE, NO_PERMISSIONS, Resource, Result, Stat, UNAVAILABLE, UNKNOWN, provider_error};

/// `FileSystemProviderCapabilities` of a page's folder: `FileReadWrite`, `FileOpenReadWriteClose` and
/// `PathCaseSensitive`, and nothing else.
///
/// Every missing bit is a browser fact rather than an omission. `Trash` is absent because a browser has no
/// Trash and nothing to move a file into (`disk::trash_delete`); `FileFolderCopy` is absent because the
/// File System Access API copies nothing, which is what makes `files::move_or_copy` fall back to its own
/// `read_file` + `write_file` walk (`copy_across`) - so a copy of a folder *works* through the cache while
/// `FileSystem::copy` itself answers `Unavailable`. `PathCaseSensitive` is answered for the origin private
/// file system, which is case-sensitive; a folder picked on a case-insensitive disk (macOS, Windows) is
/// then treated as case-sensitive too, which can only make the tree refuse a case variant a disk would have
/// folded, never the other way round.
pub const CAPABILITIES: u32 = 2 | 4 | 1 << 10;

/// The page's half of the seam, as `web/app/index.html` defines it. Every one of these is synchronous on
/// this side: the page has already read the folder, and it keeps the handles and the promises.
///
/// - `pick()` answers the tree as JSON, or `""` when the page opened nothing. It is read once (see
///   `ensure_loaded`), except while it answers `""`: a page that opens a folder after its first frame is
///   then still noticed, at the cost of one call per lookup until it does.
/// - `write`, `mkdir` and `remove` answer `1` when the page has queued the work through a handle and `0`
///   when it knows it cannot, which is the only case this side can report as an error.
#[wasm_bindgen]
unsafe extern "C" {
    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "fs"], js_name = pick)]
    fn page_pick() -> String;

    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "fs"], js_name = write)]
    fn page_write(path: &str, text: &str) -> u32;

    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "fs"], js_name = mkdir)]
    fn page_mkdir(path: &str) -> u32;

    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "fs"], js_name = remove)]
    fn page_remove(path: &str) -> u32;
}

/// The tree the page published, as JSON: `{"root":"/my-project","source":"folder","entries":[…]}` with
/// entries sorted by path, each `{"path":"src/main.rs","kind":"file","size":12,"text":"…"}` or
/// `{"path":"src","kind":"directory"}`, and `{"…","reason":"binary"|"large"}` instead of `text` for a file
/// the page could not hand over as text.
#[derive(serde::Deserialize)]
struct Wire {
    root: String,
    source: String,
    entries: Vec<WireEntry>,
}

#[derive(serde::Deserialize)]
struct WireEntry {
    /// Relative to `root`, `/`-separated, no leading or trailing slash.
    path: String,
    kind: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    text: Option<String>,
    /// Why `text` is missing: `binary` (not UTF-8) or `large` (over the page's per-file text limit).
    #[serde(default)]
    reason: Option<String>,
}

struct Entry {
    directory: bool,
    size: u64,
    text: Option<String>,
    reason: Option<String>,
}

impl Entry {
    fn file_type(&self) -> u32 {
        match self.directory {
            true => DIRECTORY,
            false => FILE,
        }
    }
}

/// The page's folder: the root's path and every entry below it, keyed by its path relative to the root, so
/// that a folder's children are the key range its path prefixes.
struct Tree {
    root: PathBuf,
    source: String,
    entries: BTreeMap<String, Entry>,
}

impl Tree {
    fn from_wire(wire: Wire) -> Self {
        let mut entries = BTreeMap::new();
        for entry in wire.entries {
            let directory = entry.kind == "directory";
            entries.insert(entry.path, Entry { directory, size: entry.size, text: entry.text, reason: entry.reason });
        }
        Tree { root: PathBuf::from(wire.root), source: wire.source, entries }
    }

    /// The entry at a relative path, and for `""` the root folder itself, which holds no entry of its own.
    fn entry(&self, relative: &str) -> Option<&Entry> {
        self.entries.get(relative)
    }

    fn is_directory(&self, relative: &str) -> bool {
        match self.entry(relative) {
            Some(entry) => entry.directory,
            None => relative.is_empty(),
        }
    }

    /// The names directly below `relative`, in path order: the keys prefixed by it and holding no further
    /// `/` of their own.
    fn children(&self, relative: &str) -> Vec<(String, u32)> {
        let prefix = match relative.is_empty() {
            true => String::new(),
            false => format!("{relative}/"),
        };
        let mut children = Vec::new();
        for (path, entry) in self.entries.range(prefix.clone()..).take_while(|(path, _)| path.starts_with(&prefix)) {
            if let Some(name) = path.strip_prefix(&prefix)
                && !name.contains('/')
            {
                children.push((name.to_owned(), entry.file_type()));
            }
        }
        children
    }

    /// The entry a write or a new folder creates: a file's text and size, a folder's emptiness.
    fn put(&mut self, relative: String, entry: Entry) {
        let mut parent = relative.as_str();
        while let Some(index) = parent.rfind('/') {
            let (folder, _) = parent.split_at(index);
            self.entries.entry(folder.to_owned()).or_insert(Entry { directory: true, size: 0, text: None, reason: None });
            parent = folder;
        }
        self.entries.insert(relative, entry);
    }

    fn remove(&mut self, relative: String) {
        self.entries.remove(&relative);
        let prefix = format!("{relative}/");
        let below: Vec<String> = self.entries.range(prefix.clone()..).take_while(|(path, _)| path.starts_with(&prefix)).map(|(path, _)| path.clone()).collect();
        for path in below {
            self.entries.remove(&path);
        }
    }
}

/// What the page answered, kept so a lookup does not cross into JavaScript again.
enum Loaded {
    Tree(Tree),
    /// The page opened nothing: every call answers `Unavailable` with that reason.
    Absent,
    /// The page's JSON did not parse. Kept as the message so the answer names it instead of pretending the
    /// folder is empty.
    Broken(String),
}

thread_local! {
    static TREE: RefCell<Option<Loaded>> = const { RefCell::new(None) };
}

/// `Unavailable`, the code the file service shows as "provider does not support it", for the calls a page
/// answers with what it cannot do.
fn unavailable(message: String) -> crate::FileError {
    provider_error(UNAVAILABLE, message)
}

fn no_folder() -> crate::FileError {
    unavailable("a browser has no folder open: the page's `rscode.fs.pick()` answered nothing".to_owned())
}

fn read_tree<T>(read: impl FnOnce(&Tree) -> Result<T>) -> Result<T> {
    ensure_loaded();
    TREE.with(|cell| match cell.borrow().as_ref() {
        Some(Loaded::Tree(tree)) => read(tree),
        Some(Loaded::Broken(error)) => Err(unavailable(format!("the page's `rscode.fs.pick()` answered a tree that did not parse: {error}"))),
        Some(Loaded::Absent) | None => Err(no_folder()),
    })
}

fn write_tree<T>(write: impl FnOnce(&mut Tree) -> Result<T>) -> Result<T> {
    ensure_loaded();
    TREE.with(|cell| match cell.borrow_mut().as_mut() {
        Some(Loaded::Tree(tree)) => write(tree),
        Some(Loaded::Broken(error)) => Err(unavailable(format!("the page's `rscode.fs.pick()` answered a tree that did not parse: {error}"))),
        Some(Loaded::Absent) | None => Err(no_folder()),
    })
}

/// Reads the page's tree, once: a page that answered `""` is asked again on the next call, because a
/// folder opened after the first frame (a pick, a drop) must not leave the workbench with no folder for
/// the rest of the session.
fn ensure_loaded() {
    TREE.with(|cell| {
        let answered = match cell.borrow().as_ref() {
            Some(Loaded::Absent) | None => true,
            Some(Loaded::Tree(_)) | Some(Loaded::Broken(_)) => false,
        };
        if !answered {
            return;
        }
        let json = page_pick();
        let loaded = match json.is_empty() {
            true => Loaded::Absent,
            false => match serde_json::from_str::<Wire>(&json) {
                Ok(wire) => Loaded::Tree(Tree::from_wire(wire)),
                Err(error) => Loaded::Broken(error.to_string()),
            },
        };
        *cell.borrow_mut() = Some(loaded);
    });
}

/// Forgets the tree, so the next call asks the page again: what a page that opened another folder calls
/// through `files::browser::forget` before it re-reads (`web/app/index.html` reloads instead today).
pub fn forget() {
    TREE.with(|cell| *cell.borrow_mut() = None);
}

/// Whether the page has a folder at all, and where it is: the window's workspace root on the page
/// (`crates/app/src/main.rs`'s wasm arm opens it, so the explorer has something to list).
pub fn root() -> Option<PathBuf> {
    read_tree(|tree| Ok(Some(tree.root.clone()))).unwrap_or_default()
}

/// Whether the page handed over a folder.
pub fn present() -> bool {
    root().is_some()
}

/// `folder · my-project` / `opfs · /` for the status bar, in the spike's wording for the source.
pub fn describe() -> String {
    read_tree(|tree| Ok(format!("{} · {}", tree.source, tree.root.display()))).unwrap_or_default()
}

/// The path of a resource relative to the page's root, `""` for the root itself.
///
/// A resource outside the root is `FILE_NOT_FOUND`, not `Unavailable`: the page holds one folder, and what
/// is outside it is not there to be read. The message names that, because a page that reports "not found"
/// for `/etc/passwd` without saying why reads like a bug.
fn relative(tree: &Tree, resource: &Resource) -> Result<String> {
    if resource.scheme != "file" {
        return Err(unavailable(format!("a browser serves the `file` scheme only; '{}' belongs to another provider", resource.for_error())));
    }
    let root = tree.root.to_string_lossy().trim_end_matches('/').to_owned();
    let path = resource.path.trim_end_matches('/');
    if path == root {
        return Ok(String::new());
    }
    match path.strip_prefix(&root).filter(|rest| rest.starts_with('/')) {
        Some(rest) => Ok(rest.trim_start_matches('/').to_owned()),
        None => Err(provider_error(
            FILE_NOT_FOUND,
            format!("ENOENT: no such file or directory, lstat '{}' (the page holds only '{root}')", resource.for_error()),
        )),
    }
}

fn not_found(resource: &Resource) -> crate::FileError {
    provider_error(FILE_NOT_FOUND, format!("ENOENT: no such file or directory, lstat '{}'", resource.for_error()))
}

/// `DiskFileSystemProvider.stat` over the page's tree: the type and the size, and no times.
///
/// `ctime` and `mtime` are `0` because the cache has no clock: `std::time::SystemTime::now()` traps on
/// `wasm32-unknown-unknown`, and a timestamp the port made up would be read as a real one by the file
/// conflict check and the explorer's mtime cache. The page's `File.lastModified` is a real number, but the
/// moment a write lands is the browser's, so half the readings would be stale; the honest answer is "unknown",
/// which is what `0` means to upstream's `IStat` too.
pub fn stat(resource: &Resource) -> Result<Stat> {
    read_tree(|tree| {
        let relative = relative(tree, resource)?;
        let Some(entry) = tree.entry(&relative) else {
            return match tree.is_directory(&relative) {
                true => Ok(Stat { file_type: DIRECTORY, ctime: 0, mtime: 0, size: 0, permissions: None }),
                false => Err(not_found(resource)),
            };
        };
        Ok(Stat { file_type: entry.file_type(), ctime: 0, mtime: 0, size: entry.size, permissions: None })
    })
}

/// `DiskFileSystemProvider.readdir`: the names below a folder, a file refused as `EntryNotADirectory`.
pub fn read_dir(resource: &Resource) -> Result<Vec<(String, u32)>> {
    read_tree(|tree| {
        let relative = relative(tree, resource)?;
        match tree.is_directory(&relative) {
            true => Ok(tree.children(&relative)),
            false => Err(provider_error(crate::FILE_NOT_A_DIRECTORY, format!("ENOTDIR: not a directory, scandir '{}'", resource.for_error()))),
        }
    })
}

/// `DiskFileSystemProvider.readFile` over the cache. A file the page listed without its text - not UTF-8,
/// or over its per-file limit - answers with the reason it gave, because a browser gives this side no bytes
/// to fall back on: the page would have to read the handle again, and that is a promise.
pub fn read_file(resource: &Resource) -> Result<Vec<u8>> {
    read_tree(|tree| {
        let relative = relative(tree, resource)?;
        let Some(entry) = tree.entry(&relative) else {
            if tree.is_directory(&relative) {
                return Err(provider_error(FILE_IS_A_DIRECTORY, "File is a directory"));
            }
            return Err(not_found(resource));
        };
        if entry.directory {
            return Err(provider_error(FILE_IS_A_DIRECTORY, "File is a directory"));
        }
        match &entry.text {
            Some(text) => Ok(text.clone().into_bytes()),
            None => Err(match entry.reason.as_deref() {
                Some("large") => provider_error(FILE_TOO_LARGE, format!("'{}' is larger than the page keeps in its cache, so it has no text to read", resource.for_error())),
                _ => unavailable(format!("'{}' is not UTF-8 text; a browser reads a folder as text once, and the page kept only its size", resource.for_error())),
            }),
        }
    })
}

/// `DiskFileSystemProvider.writeFile`: the page writes the text through its handle and this side records it,
/// so a read after a write answers what the page has.
///
/// The bytes are decoded as UTF-8 first: the page writes a JS string, and passing it the lossy decoding of a
/// binary buffer would silently rewrite the file's bytes.
pub fn write_file(resource: &Resource, content: &[u8], create: bool, overwrite: bool) -> Result<()> {
    let Ok(text) = std::str::from_utf8(content) else {
        return Err(unavailable(format!(
            "'{}' is not UTF-8 text, and a browser writes a file through the page as a string",
            resource.for_error()
        )));
    };
    let text = text.to_owned();
    write_tree(|tree| {
        let relative = relative(tree, resource)?;
        match tree.entry(&relative) {
            Some(entry) if entry.directory => return Err(provider_error(FILE_IS_A_DIRECTORY, "File is a directory")),
            Some(_) if !overwrite => return Err(provider_error(FILE_EXISTS, "File already exists")),
            None if !create => return Err(provider_error(FILE_NOT_FOUND, "File does not exist")),
            _ => {}
        }
        if page_write(&relative, &text) == 0 {
            return Err(provider_error(NO_PERMISSIONS, format!("Unable to write '{}': the page has no writable handle for it", resource.for_error())));
        }
        let size = content.len() as u64;
        tree.put(relative, Entry { directory: false, size, text: Some(text), reason: None });
        Ok(())
    })
}

/// `DiskFileSystemProvider.mkdir`: one folder, as `std::fs::create_dir`, whose missing parents
/// `files::create_folder`'s `mkdirp` walks.
pub fn mkdir(resource: &Resource) -> Result<()> {
    write_tree(|tree| {
        let relative = relative(tree, resource)?;
        if relative.is_empty() {
            return Err(provider_error(FILE_EXISTS, "File already exists"));
        }
        if tree.entry(&relative).is_some() {
            return Err(provider_error(FILE_EXISTS, "File already exists"));
        }
        if page_mkdir(&relative) == 0 {
            return Err(provider_error(NO_PERMISSIONS, format!("Unable to create folder '{}': the page has no writable handle for it", resource.for_error())));
        }
        tree.put(relative, Entry { directory: true, size: 0, text: None, reason: None });
        Ok(())
    })
}

/// `DiskFileSystemProvider.delete`. `use_trash` answers `Unavailable` rather than deleting what the caller
/// asked to keep recoverable - the same answer `disk::trash_delete` gives, and the reason
/// `WorkingCopyFiles::enable_trash` is false here.
pub fn delete(resource: &Resource, recursive: bool, use_trash: bool) -> Result<()> {
    if use_trash {
        return Err(unavailable(format!("Unable to move '{}' to the Trash: a browser has no Trash", resource.for_error())));
    }
    write_tree(|tree| {
        let relative = relative(tree, resource)?;
        if relative.is_empty() {
            return Err(unavailable("a browser cannot delete the folder it opened, which is the page's whole file system".to_owned()));
        }
        let Some(entry) = tree.entry(&relative) else { return Err(not_found(resource)) };
        if entry.directory && !recursive && !tree.children(&relative).is_empty() {
            return Err(provider_error(UNKNOWN, format!("ENOTEMPTY: directory not empty, rmdir '{}'", resource.for_error())));
        }
        if page_remove(&relative) == 0 {
            return Err(provider_error(NO_PERMISSIONS, format!("Unable to delete '{}': the page has no writable handle for it", resource.for_error())));
        }
        tree.remove(relative);
        Ok(())
    })
}

/// A browser has no `rename`: `FileSystemHandle.move()` is Chromium-only and absent from the origin private
/// file system in several of its releases, so a rename the port depended on would work on one browser and
/// silently fail on the next. It answers `Unavailable` with the reason instead.
///
/// The same call keeps `files::move_or_copy`'s copy arm working for folders: `CAPABILITIES` has no
/// `FileFolderCopy`, so a copy is done there as `read_file` + `write_file`, which this provider serves.
pub fn rename(_from: &Resource, to: &Resource) -> Result<()> {
    Err(unavailable(format!(
        "Unable to rename '{}': the File System Access API has no `move()` in every browser this page runs in, and the origin private file system has none at all",
        to.for_error()
    )))
}

/// `copy` is off for the same reason `CAPABILITIES` has no `FileFolderCopy`: with the bit absent, the file
/// service copies through `read_file` and `write_file`, which the cache answers. A direct caller gets the
/// honest `Unavailable` rather than a half-copy.
pub fn copy(from: &Resource, to: &Resource) -> Result<()> {
    Err(unavailable(format!(
        "Unable to copy '{}' to '{}': a browser's folders are handed over as handles and copied by reading and writing each file, which the file service does when the provider has no FileFolderCopy",
        from.for_error(),
        to.for_error()
    )))
}

/// The `files::fs` façade's view of one entry: the type and the size, and a `modified` that answers
/// `Unsupported` (see `stat`, and `files::fs::Metadata`).
pub fn metadata(resource: &Resource) -> Result<Stat> {
    stat(resource)
}
