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
//! The seam has two halves. The first is the boot tree - what the page opened and walked before `init()` - and it
//! answers the window's workspace root (`root`). The second is what a *dialog* takes: the File menu's Open Folder
//! and Open File are the browser's own pickers, and what one answers is a handle the page keeps, so the page walks
//! it (a folder) or reads it (a file, the root being the file itself) and hands the roots over through
//! `register`; this module is the file service that takes ownership of them, as upstream's
//! `registerDirectoryHandle`/`registerFileHandle` does. Every call finds the root that holds its resource, which is
//! why a pick needs neither a reload nor a second provider - `files::fs` already asked this module for every path.
//!
//! One export goes the other way: the page answers a pick with `rscode_open_dialog`, the single function this
//! module exports, which registers the roots and resolves the dialog that asked (`wait_for_pick`). It lives here
//! because this is the seam the page owns and the only crate on the path that depends on `wasm-bindgen`: `app` does
//! not, so an export from `main.rs` would have needed a coordinator change to `crates/app/Cargo.toml`.
//!
//! The device the browser says it runs on comes back the same way, as a getter: `hardware` reads
//! `globalThis.rscode.hardware` - the page publishes what `navigator` reports - and answers `None` where the page has
//! nothing, which is what lets the status bar hide instead of showing a number nobody measured.
//!
//! Nothing here is `unsafe` in the sense `docs/memory-safety.md` means: the one `unsafe extern` block is
//! edition 2024's spelling for *every* foreign declaration, and it declares no pointer, no `Send`/`Sync`
//! impl and no `unsafe fn`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use wasm_bindgen::JsValue;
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
/// - `dialogs()` and `openDialog(files, folders, multiple)` are the dialog half: whether the browser has a picker,
///   and the picker itself. Both are declared `catch`, so a page shell without them reads as "no dialog" instead of
///   trapping - which is what keeps a seam change from having to land with the page in one commit.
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

    /// `WebFileSystemAccess.supported()`: `1` when the page has the File System Access API, `0` when it does not.
    /// A page whose shell predates the dialog seam answers nothing, and `catch` turns that missing function into the
    /// `0` this side reads as "no dialog", rather than a trap in the middle of a menu.
    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "fs"], js_name = dialogs, catch)]
    fn page_dialogs() -> std::result::Result<u32, JsValue>;

    /// `showOpenDialog`'s picker: `1` when the page started the browser's own (`showOpenFilePicker` for `files`,
    /// `showDirectoryPicker` for `folders`), which registers what the user chose (`register`) and answers the waiting
    /// dialog (`rscode_open_dialog`); `0` when the browser has no picker at all.
    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "fs"], js_name = openDialog, catch)]
    fn page_open_dialog(files: bool, folders: bool, multiple: bool) -> std::result::Result<u32, JsValue>;

    /// A write into a root a dialog registered: the same three calls as `write`, `mkdir` and `remove`, with the root
    /// they belong to - two roots can hold the same relative path, and the boot root's plain `write` cannot name the
    /// other one. `catch` because a page shell that predates a picked root has none of these, and a write that cannot
    /// be done must answer `0` rather than trap.
    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "fs"], js_name = writeIn, catch)]
    fn page_write_in_root(root: &str, path: &str, text: &str) -> std::result::Result<u32, JsValue>;

    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "fs"], js_name = mkdirIn, catch)]
    fn page_mkdir_in_root(root: &str, path: &str) -> std::result::Result<u32, JsValue>;

    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "fs"], js_name = removeIn, catch)]
    fn page_remove_in_root(root: &str, path: &str) -> std::result::Result<u32, JsValue>;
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
            // `""` is the root's own entry, which a file root has: it is the folder, not a child of it.
            if let Some(name) = path.strip_prefix(&prefix).filter(|name| !name.is_empty())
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

/// What `pick()` answered, kept so a lookup does not cross into JavaScript again.
enum Loaded {
    Tree(Tree),
    /// The page opened nothing: every call answers `Unavailable` with that reason.
    Absent,
    /// The page's JSON did not parse. Kept as the message so the answer names it instead of pretending the
    /// folder is empty.
    Broken(String),
}

/// Everything the page has handed over: the tree it published before the module ran, and the roots it
/// registered afterwards.
///
/// One folder was all the seam had until the menus could pick: a page's dialog is the browser's own picker, and
/// what it answers is a *handle* the page takes ownership of (`registerDirectoryHandle`/`registerFileHandle` of
/// upstream's `htmlFileSystemProvider`). Each of those is a root here, and a lookup finds the root that holds the
/// resource, so a folder picked after boot is served without a reload and without a second provider.
struct Held {
    /// The tree `pick()` answered: the page's own folder, which is the window's workspace root (`root`), and
    /// `None` until asked - or after an answer of `""`, which is asked again (`ensure_loaded`).
    boot: Option<Loaded>,
    /// The roots a pick registered (`register`), searched after the boot tree's.
    picked: Vec<Tree>,
}

thread_local! {
    static HELD: RefCell<Held> = const { RefCell::new(Held { boot: None, picked: Vec::new() }) };
}

/// `Unavailable`, the code the file service shows as "provider does not support it", for the calls a page
/// answers with what it cannot do.
fn unavailable(message: String) -> crate::FileError {
    provider_error(UNAVAILABLE, message)
}

fn no_folder() -> crate::FileError {
    unavailable("a browser has no folder open: the page's `rscode.fs.pick()` answered nothing".to_owned())
}

fn broken(error: &str) -> crate::FileError {
    unavailable(format!("the page's `rscode.fs.pick()` answered a tree that did not parse: {error}"))
}

/// A resource outside every root the page holds: `FILE_NOT_FOUND`, not `Unavailable`, because the page's file
/// system is exactly what it handed over and what is outside it is not there to be read. The message names the
/// roots, because a page that answers "not found" for `/etc/passwd` without saying why reads like a bug.
fn outside(resource: &Resource) -> crate::FileError {
    if resource.scheme != "file" {
        return unavailable(format!("a browser serves the `file` scheme only; '{}' belongs to another provider", resource.for_error()));
    }
    let roots: Vec<String> = HELD.with(|cell| cell.borrow().roots().map(|tree| format!("'{}'", tree.root.display())).collect());
    match roots.is_empty() {
        true => no_folder(),
        false => provider_error(
            FILE_NOT_FOUND,
            format!("ENOENT: no such file or directory, lstat '{}' (the page holds only {})", resource.for_error(), roots.join(", ")),
        ),
    }
}

impl Held {
    /// The boot tree and then the registered roots, in the order a lookup asks them.
    fn roots(&self) -> impl Iterator<Item = &Tree> {
        self.boot.iter().filter_map(|loaded| match loaded {
            Loaded::Tree(tree) => Some(tree),
            _ => None,
        }).chain(self.picked.iter())
    }
}

/// The path of `resource` relative to a tree's root - `""` for the root itself - and `None` when the resource is
/// not under that root. A root and a resource that share a prefix without a `/` between them do not match.
fn in_tree(tree: &Tree, resource: &Resource) -> Option<String> {
    let root = tree.root.to_string_lossy().trim_end_matches('/').to_owned();
    let path = resource.path.trim_end_matches('/');
    if path == root {
        return Some(String::new());
    }
    path.strip_prefix(&root).filter(|rest| rest.starts_with('/')).map(|rest| rest.trim_start_matches('/').to_owned())
}

fn read_tree<T>(resource: &Resource, read: impl FnOnce(&Tree, String) -> Result<T>) -> Result<T> {
    ensure_loaded();
    HELD.with(|cell| {
        let held = cell.borrow();
        match held.boot.as_ref() {
            Some(Loaded::Broken(error)) => return Err(broken(error)),
            Some(Loaded::Tree(tree)) => {
                if let Some(relative) = in_tree(tree, resource) {
                    return read(tree, relative);
                }
            }
            Some(Loaded::Absent) | None => {}
        }
        for tree in &held.picked {
            if let Some(relative) = in_tree(tree, resource) {
                return read(tree, relative);
            }
        }
        Err(outside(resource))
    })
}

fn write_tree<T>(resource: &Resource, write: impl FnOnce(&mut Tree, String, bool) -> Result<T>) -> Result<T> {
    ensure_loaded();
    let answer = HELD.with(|cell| {
        let mut held = cell.borrow_mut();
        let Held { boot, picked } = &mut *held;
        if let Some(Loaded::Broken(error)) = boot.as_ref() {
            return Some(Err(broken(error)));
        }
        if let Some(Loaded::Tree(tree)) = boot.as_mut()
            && let Some(relative) = in_tree(tree, resource)
        {
            return Some(write(tree, relative, true));
        }
        // The registered roots, through the same borrow so the write lands in the tree it was found in.
        let index = picked.iter().position(|tree| in_tree(tree, resource).is_some())?;
        let relative = in_tree(&picked[index], resource).expect("found just above");
        Some(write(&mut picked[index], relative, false))
    });
    match answer {
        Some(answer) => answer,
        None => Err(outside(resource)),
    }
}

/// Reads the page's tree, once: a page that answered `""` is asked again on the next call, because a
/// folder opened after the first frame (a drop) must not leave the workbench with no folder for the rest of
/// the session. A root a pick registered is not asked for again: the page handed it over (`register`).
fn ensure_loaded() {
    let ask = HELD.with(|cell| match cell.borrow().boot.as_ref() {
        Some(Loaded::Absent) | None => true,
        Some(Loaded::Tree(_)) | Some(Loaded::Broken(_)) => false,
    });
    if !ask {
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
    HELD.with(|cell| cell.borrow_mut().boot = Some(loaded));
}

/// Forgets the tree the page published, so the next call asks the page again: what a page that opened another
/// folder calls through `files::browser::forget` before it re-reads. The roots a pick registered stay - the page
/// already handed those over.
pub fn forget() {
    HELD.with(|cell| cell.borrow_mut().boot = None);
}

/// The wire of a registered root: `{"roots":[{"root":"/my-project","source":"folder","entries":[…]}]}`, each root
/// the shape `pick()` answers.
#[derive(serde::Deserialize)]
struct Registered {
    roots: Vec<Wire>,
}

/// `registerDirectoryHandle` and `registerFileHandle` (`htmlFileSystemProvider`, `WebFileSystemAccess`): the page
/// hands over a root it has already walked (a folder) or read (a file), and this cache answers for it from now on.
/// Answers the paths, which is what the dialog service resolves a pick with - upstream's URIs.
///
/// A file is a root of its own whose single entry sits at `""`, so the root is the file: `stat`, `read_file` and
/// `write_file` on its path are the file's, and it has no children. Registering a root whose path is already held
/// replaces it, which is what a page that read the same folder again answers with.
pub fn register(json: &str) -> std::result::Result<Vec<PathBuf>, String> {
    let registered: Registered = serde_json::from_str(json).map_err(|error| error.to_string())?;
    let mut paths = Vec::new();
    for wire in registered.roots {
        let tree = Tree::from_wire(wire);
        let path = tree.root.clone();
        HELD.with(|cell| {
            let mut held = cell.borrow_mut();
            match held.boot.as_mut() {
                Some(Loaded::Tree(boot)) if boot.root == path => *boot = tree,
                _ => match held.picked.iter_mut().find(|existing| existing.root == path) {
                    Some(existing) => *existing = tree,
                    None => held.picked.push(tree),
                },
            }
        });
        paths.push(path);
    }
    Ok(paths)
}

/// `WebFileSystemAccess.supported(mainWindow)`: whether the page has the File System Access API at all, which is
/// what decides between the browser's picker and upstream's unsupported-browser warning. `false` where the page
/// publishes no such answer, which is a page whose shell predates the dialog seam.
pub fn dialogs() -> bool {
    page_dialogs().unwrap_or(0) != 0
}

/// `showOpenDialog`'s picker: the page shows the browser's own, for `files` or for `folders`
/// (`showOpenFilePicker`/`showDirectoryPicker`), and calls `rscode_open_dialog` with the roots it registered when
/// the user settles it. Answers whether a picker started: `false` where the page has none, or no dialog seam.
///
/// The answer itself goes to `wait_for_pick`'s function, because the only party that can answer a dialog is the
/// dialog service and it is the app's; the roots are this module's, and they land here (`rscode_open_dialog`).
pub fn open_dialog(files: bool, folders: bool, multiple: bool) -> bool {
    page_open_dialog(files, folders, multiple).unwrap_or(0) != 0
}

thread_local! {
    /// The dialog waiting on a picker: what `rscode_open_dialog` resolves, once, with the paths it registered.
    static WAITING: RefCell<Option<Box<dyn FnOnce(Vec<PathBuf>)>>> = const { RefCell::new(None) };
}

/// Arms the answer to the picker `open_dialog` is about to show: `answer` takes the paths the page registered, and
/// none when the user cancelled. Answers `false` when a picker is already showing, which is upstream's
/// `FileDialogLock` - the request it belongs to answers nothing rather than stacking a second picker on the first.
pub fn wait_for_pick(answer: Box<dyn FnOnce(Vec<PathBuf>)>) -> bool {
    WAITING.with(|waiting| {
        let mut waiting = waiting.borrow_mut();
        if waiting.is_some() {
            // The dialog already showing keeps its place: the new request answers nothing, as `FileDialogLock` does.
            return false;
        }
        *waiting = Some(answer);
        true
    })
}

/// Drops the answer waiting on a picker that will not show, so the next dialog is not turned away by a pick that
/// never started: what `open_dialog` answering `false` leaves behind.
pub fn forget_pick() {
    WAITING.with(|waiting| waiting.borrow_mut().take());
}

/// The page's answer to the picker it was asked for: the roots it has already walked or read, shaped as `register`
/// takes them, or `""` for a cancelled pick. The one function this module exports for the page
/// (`web/app/index.html` imports it as `rscode_open_dialog`), because it is the one place a page's answer and this
/// cache's ownership of the handle meet: upstream's `registerDirectoryHandle`/`registerFileHandle` returning the
/// URI the dialog resolves with.
#[wasm_bindgen]
pub fn rscode_open_dialog(answer: &str) {
    let Some(resolve) = WAITING.with(|waiting| waiting.borrow_mut().take()) else { return };
    let paths = match answer.is_empty() {
        true => Vec::new(),
        false => register(answer).unwrap_or_else(|error| {
            crate::browser::page_log(&format!("[DialogMainService]: the page's answer to a pick did not parse: {error}"));
            Vec::new()
        }),
    };
    resolve(paths);
}

/// The tree the page published at boot, or `None` when it opened nothing: the window's workspace root on the page
/// (`crates/app/src/main.rs`'s wasm arm opens it, so the explorer has something to list). A root a pick registered
/// is not answered here - it is not a workspace, it is a folder or a file the workbench is about to open.
pub fn root() -> Option<PathBuf> {
    read_boot(|tree| tree.root.clone()).filter(|path| !path.as_os_str().is_empty())
}

/// Whether the page handed over a folder.
pub fn present() -> bool {
    root().is_some()
}

/// `folder · my-project` / `opfs · /` for the status bar, in the spike's wording for the source.
pub fn describe() -> String {
    read_boot(|tree| format!("{} · {}", tree.source, tree.root.display())).unwrap_or_default()
}

/// What the browser says this device is: `navigator.hardwareConcurrency` cores, and `navigator.deviceMemory`
/// gigabytes where the browser publishes it.
///
/// Neither number is exact and this is the reason the workbench *shows* them and acts on nothing: a browser is free
/// to clamp `hardwareConcurrency` under fingerprinting protection, `deviceMemory` is Chromium's alone and rounded to
/// 0.25/0.5/1/2/4/8, and either can be absent (`web/decisions.md`, "The device numbers are the page's, and the page's
/// to clamp").
#[derive(Clone, Copy, Debug)]
pub struct Hardware {
    pub cores: u32,
    /// `navigator.deviceMemory` in gigabytes, `None` where the browser has none to report.
    pub memory: Option<f64>,
}

impl Hardware {
    /// `8 cores · 8 GB` for the status bar, and `8 cores` where the browser reports no memory: a figure the page
    /// did not publish is left out, never guessed.
    pub fn describe(&self) -> String {
        match self.memory {
            Some(memory) => format!("{} cores · {memory} GB", self.cores),
            None => format!("{} cores", self.cores),
        }
    }
}

/// The device the page reports, or `None` where it publishes none: the page shell puts
/// `globalThis.rscode.hardware = { cores, memory }` beside `fs` and `metrics` (`web/app/index.html`), and a page whose
/// shell predates that object - the coordinator applies that half of this change - answers nothing, which the bar
/// shows as no item rather than as a zero (`web/plan.md`: hide, do not stub).
///
/// A getter, not an export the page calls as `rscode_open_dialog` is one: the values are *properties* of the page's
/// object, and wasm-bindgen's own imports are function calls, so they are read through `Reflect` here. Every piece is
/// asked for on its own, so a missing `memory` costs the cores nothing.
pub fn hardware() -> Option<Hardware> {
    let rscode = read(&js_sys::global(), "rscode")?;
    let hardware = read(&rscode, "hardware")?;
    let cores = read(&hardware, "cores")?.as_f64()?;
    let memory = read(&hardware, "memory").and_then(|memory| memory.as_f64());
    Some(Hardware { cores: cores as u32, memory })
}

/// One property of a page object, or `None` where the name is absent, `undefined` or `null` - the three the page's
/// own optional figures answer with.
fn read(object: &JsValue, name: &str) -> Option<JsValue> {
    js_sys::Reflect::get(object, &JsValue::from_str(name)).ok().filter(|value| !value.is_undefined() && !value.is_null())
}

fn read_boot<T>(read: impl FnOnce(&Tree) -> T) -> Option<T> {
    ensure_loaded();
    HELD.with(|cell| match cell.borrow().boot.as_ref() {
        Some(Loaded::Tree(tree)) => Some(read(tree)),
        _ => None,
    })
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
    read_tree(resource, |tree, relative| {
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
    read_tree(resource, |tree, relative| {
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
    read_tree(resource, |tree, relative| {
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

/// The page's write of one file, into the root its tree is.
///
/// The boot root keeps `write(path, text)`, which is what the seam has always meant by a path; a root a dialog
/// registered is named (`writeIn(root, path, text)`), because two roots can hold the same relative path and the plain
/// call cannot say which. A page shell without the second pair answers `Err` for it, which reads as `0` here - the
/// honest "no writable handle" rather than a write into the wrong root.
fn page_write_tree(boot: bool, tree: &Tree, relative: &str, text: &str) -> u32 {
    match boot {
        true => page_write(relative, text),
        false => page_write_in_root(&tree.root.to_string_lossy(), relative, text).unwrap_or(0),
    }
}

/// `page_write_tree`'s folder and deletion halves, on the same rule.
fn page_mkdir_tree(boot: bool, tree: &Tree, relative: &str) -> u32 {
    match boot {
        true => page_mkdir(relative),
        false => page_mkdir_in_root(&tree.root.to_string_lossy(), relative).unwrap_or(0),
    }
}

fn page_remove_tree(boot: bool, tree: &Tree, relative: &str) -> u32 {
    match boot {
        true => page_remove(relative),
        false => page_remove_in_root(&tree.root.to_string_lossy(), relative).unwrap_or(0),
    }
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
    write_tree(resource, |tree, relative, boot| {
        match tree.entry(&relative) {
            Some(entry) if entry.directory => return Err(provider_error(FILE_IS_A_DIRECTORY, "File is a directory")),
            Some(_) if !overwrite => return Err(provider_error(FILE_EXISTS, "File already exists")),
            None if !create => return Err(provider_error(FILE_NOT_FOUND, "File does not exist")),
            _ => {}
        }
        if page_write_tree(boot, tree, &relative, &text) == 0 {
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
    write_tree(resource, |tree, relative, boot| {
        if relative.is_empty() {
            return Err(provider_error(FILE_EXISTS, "File already exists"));
        }
        if tree.entry(&relative).is_some() {
            return Err(provider_error(FILE_EXISTS, "File already exists"));
        }
        if page_mkdir_tree(boot, tree, &relative) == 0 {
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
    write_tree(resource, |tree, relative, boot| {
        if relative.is_empty() {
            return Err(unavailable("a browser cannot delete the folder it opened, which is the page's whole file system".to_owned()));
        }
        let Some(entry) = tree.entry(&relative) else { return Err(not_found(resource)) };
        if entry.directory && !recursive && !tree.children(&relative).is_empty() {
            return Err(provider_error(UNKNOWN, format!("ENOTEMPTY: directory not empty, rmdir '{}'", resource.for_error())));
        }
        if page_remove_tree(boot, tree, &relative) == 0 {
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

/// A line in the page's console.
///
/// `eprintln!` writes into nothing on `wasm32-unknown-unknown`: there is no stderr to write to, so a diagnostic its
/// reader is meant to see in a browser has to be a console call.
pub fn page_log(text: &str) {
    use wasm_bindgen::JsCast as _;
    let Ok(console) = js_sys::Reflect::get(&js_sys::global(), &JsValue::from_str("console")) else {
        return;
    };
    let Ok(log) = js_sys::Reflect::get(&console, &JsValue::from_str("log")) else {
        return;
    };
    let Ok(log) = log.dyn_into::<js_sys::Function>() else {
        return;
    };
    let _ = log.call1(&console, &JsValue::from_str(text));
}
