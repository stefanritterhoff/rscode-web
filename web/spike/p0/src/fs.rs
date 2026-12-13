//! File access for the p0 spike: a real folder in, a real folder out.
//!
//! All of the asynchronous work stays in JavaScript. `index.html` opens the folder (a
//! `FileSystemDirectoryHandle` from `showDirectoryPicker()` where the browser has one,
//! otherwise the origin private file system from `navigator.storage.getDirectory()`),
//! reads every file in it, and publishes the snapshot as `globalThis.__rscodeFs` before
//! it calls `init()`. This module only reads that snapshot as strings and hands edits
//! back; the write itself is a promise the page owns. Nothing here is `async`, so the
//! spike still needs no executor and no future on the Rust side.
//!
//! The bridge is `inline_js` rather than a checked-in `.js` file so the whole boundary
//! is one `extern` block next to the types it serves, and so the spike needs no new
//! dependency (`js-sys`, `web-sys` features) to reach the page.

use std::cell::RefCell;

use wasm_bindgen::prelude::*;

// The page owns every handle and every promise; these are synchronous reads of the
// snapshot it published before `init()` plus one fire-and-forget write. Index-based
// accessors keep the Rust side free of a JSON parser.
#[wasm_bindgen(inline_js = r#"
const workspace = () => globalThis.__rscodeFs ?? null;
export function rscodePresent() { return workspace() ? 1 : 0; }
export function rscodeKind() { const fs = workspace(); return fs ? fs.kind : ""; }
export function rscodeFolder() { const fs = workspace(); return fs ? fs.folder : ""; }
export function rscodeCount() { const fs = workspace(); return fs ? fs.entries.length : 0; }
export function rscodeName(index) { const fs = workspace(); const entry = fs ? fs.entries[index] : null; return entry ? entry.name : ""; }
export function rscodeHas(name) { const fs = workspace(); return fs && fs.entries.some((entry) => entry.name === name) ? 1 : 0; }
export function rscodeText(name) { const fs = workspace(); const entry = fs ? fs.entries.find((candidate) => candidate.name === name) : null; return entry ? entry.text : ""; }
export function rscodeWrite(name, text) { const fs = workspace(); if (fs) { fs.write(name, text); } }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePresent)]
    fn rscode_present() -> u32;
    #[wasm_bindgen(js_name = rscodeKind)]
    fn rscode_kind() -> String;
    #[wasm_bindgen(js_name = rscodeFolder)]
    fn rscode_folder() -> String;
    #[wasm_bindgen(js_name = rscodeCount)]
    fn rscode_count() -> usize;
    #[wasm_bindgen(js_name = rscodeName)]
    fn rscode_name(index: usize) -> String;
    #[wasm_bindgen(js_name = rscodeHas)]
    fn rscode_has(name: &str) -> u32;
    #[wasm_bindgen(js_name = rscodeText)]
    fn rscode_text(name: &str) -> String;
    #[wasm_bindgen(js_name = rscodeWrite)]
    fn rscode_write(name: &str, text: &str);
}

/// Where the open files live.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A folder the user picked with `showDirectoryPicker()`. New files are not created
    /// there: the spike lists and writes back what the folder already holds.
    Folder,
    /// The origin private file system, the fallback when the browser has no picker. The
    /// spike owns it, so a name that is not in the listing is created on the first write.
    Browser,
    /// Files or a folder dropped onto the page from the operating system. A dropped folder is
    /// a `Folder`; this is the loose files, which are read through the same seam and written
    /// back through their own handles where the browser grants the write.
    Files,
}

impl Kind {
    fn named(value: &str) -> Self {
        match value {
            "folder" => Kind::Folder,
            "files" => Kind::Files,
            _ => Kind::Browser,
        }
    }

    /// The name the status bar shows, as in VS Code's own wording for the source.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Folder => "folder",
            Kind::Browser => "opfs",
            Kind::Files => "files",
        }
    }
}

thread_local! {
    // The page changes these only when it opens something else - a pick at the start screen,
    // a folder dropped on the page (`drop.rs`'s `open_dropped` calls `refresh` first) - so a
    // read is remembered and the render loop can ask for the folder name without crossing
    // into JavaScript on every frame.
    static KIND: RefCell<Option<Kind>> = const { RefCell::new(None) };
    static FOLDER: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Forgets the cached kind and folder name, because the page replaced its listing: the next
/// read asks it again. Called by `Workbench::reload_folder` after a drop.
pub fn refresh() {
    KIND.with(|cell| cell.borrow_mut().take());
    FOLDER.with(|cell| cell.borrow_mut().take());
}

/// Whether the page prepared a folder at all. False means it handed over nothing and the
/// spike runs on its compiled-in buffers.
pub fn present() -> bool {
    rscode_present() == 1
}

/// The kind of storage behind the open files.
pub fn kind() -> Kind {
    KIND.with(|cell| cell.borrow_mut().get_or_insert_with(|| Kind::named(&rscode_kind())).to_owned())
}

/// The folder's display name: the picked directory's name, or `browser storage`.
pub fn folder() -> String {
    FOLDER.with(|cell| {
        let mut cached = cell.borrow_mut();
        cached.get_or_insert_with(rscode_folder).clone()
    })
}

/// `folder · my-project`, for the status bar.
pub fn describe() -> String {
    format!("{} · {}", kind().label(), folder())
}

/// The folder's files in listing order, or `None` when it holds none, so the caller can
/// fall back to its compiled-in buffers instead of rendering an empty workbench.
pub fn names() -> Option<Vec<String>> {
    if !present() {
        return None;
    }
    let count = rscode_count();
    if count == 0 {
        return None;
    }
    Some((0..count).map(rscode_name).collect())
}

/// The text of one file in the folder, as it was when the page read it.
pub fn read(name: &str) -> Option<String> {
    if rscode_has(name) == 1 {
        Some(rscode_text(name))
    } else {
        None
    }
}

/// Writes one file back through its `FileSystemFileHandle`. The write is asynchronous in
/// the page, which tracks the promise and exposes `globalThis.__rscodeFs.flush()` for a
/// caller that has to wait for it; a failure there is logged to the console rather than
/// reported here, because a key handler cannot await it.
pub fn write(name: &str, text: &str) {
    if present() {
        rscode_write(name, text);
    }
}
