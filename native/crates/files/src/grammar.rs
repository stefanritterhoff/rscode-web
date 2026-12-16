//! The page's grammar files: upstream's `TMGrammarFactory` reads a grammar with its host's `readFile`
//! (`textMateTokenizationFeature.ts` `_readFile`, `ITMGrammarFactoryHost`), a file read like any other - on a desktop
//! out of the extension's folder, in `vscode.dev` over HTTP from the extension's own resource. A page has no
//! extension folder, so `web/app/index.html` publishes `globalThis.rscode.grammar`, fetches
//! `grammars/<extension>/<path>` from its own origin the first time a language is opened, and keeps the bodies in a
//! `Map`. This module is both directions of that seam.
//!
//! Out, synchronously, as `browser.rs` reads the file tree:
//!
//! - `text(path)` - the body of one grammar file, by the key `textmate::Registry::register` composes for it
//!   (`/extensions/<extension>/<path>`), `""` while it has not been fetched.
//! - `ready(language)` - `1` when every file that language needs is in the page's cache, so the caller can register
//!   the grammar and re-tokenize without a second round trip.
//! - `request(language)` - `1` when a fetch started (or the files were already there), `0` when the page has no files
//!   for that language at all: absent from `grammars/manifest.json`, or a page shell without this seam. `0` is what
//!   makes "this language has no grammar" a fact the caller records once rather than a 404 per keystroke.
//!
//! In, once per language: `rscode_grammar_ready`, which the page calls after the last file of a language settles.
//! The handler is armed by `crate::workbench` and wakes the task that re-tokenizes the documents of that language
//! (`web/plan.md`, N17).

use std::cell::RefCell;
use std::path::Path;

use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

/// The page's half of the seam, as `web/app/index.html` defines it. All three are declared `catch`, so a page shell
/// that predates them reads as "no grammar in this page" - every file in the default foreground, as a language without
/// a grammar always draws - instead of trapping in the middle of opening a file.
#[wasm_bindgen]
unsafe extern "C" {
    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "grammar"], js_name = text, catch)]
    fn page_text(path: &str) -> std::result::Result<String, JsValue>;

    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "grammar"], js_name = ready, catch)]
    fn page_ready(language: &str) -> std::result::Result<u32, JsValue>;

    #[wasm_bindgen(js_namespace = ["globalThis", "rscode", "grammar"], js_name = request, catch)]
    fn page_request(language: &str) -> std::result::Result<u32, JsValue>;
}

/// The text of a grammar file the page keeps, by the key `textmate::Registry` composes for it, or `None` where the page
/// has no body - every language whose fetch has not landed, and every page without this seam.
pub fn text(path: &Path) -> Option<String> {
    page_text(path.to_str()?).ok().filter(|text| !text.is_empty())
}

/// Whether every file `language` needs is in the page's cache: two lookups in the page and no fetch.
pub fn ready(language: &str) -> bool {
    page_ready(language).unwrap_or(0) != 0
}

/// Starts the fetch of `language`'s files, or reports that the page already has them. `false` where the page has none
/// to fetch - the language is absent from `grammars/manifest.json` - and where this page publishes no `rscode.grammar`.
pub fn request(language: &str) -> bool {
    page_request(language).unwrap_or(0) != 0
}

thread_local! {
    /// The handlers a language's arrival wakes: `Workbench::new` adds one per window, `rscode_grammar_ready` calls
    /// them all - a second window must not take the first one's wake-up with it, and a dropped workbench's handler
    /// stays harmless because it only sends into a channel nobody reads.
    static ARRIVED: RefCell<Vec<Box<dyn Fn(&str)>>> = const { RefCell::new(Vec::new()) };
}

/// Adds the answer to a fetch that landed: `handler` is called once per language, with the language, on the page's
/// thread. One handler per window, and each re-tokenizes the documents of that language.
pub fn on_arrival(handler: Box<dyn Fn(&str)>) {
    ARRIVED.with(|arrived| arrived.borrow_mut().push(handler));
}

/// The page's word that a language's files are all in its cache - the one function this module exports for the page
/// (`web/app/index.html` calls it after the last file of a language settles), because the fetch is a promise in the page
/// and the registry is synchronous here: the page owns the wait, Rust reads the answer.
#[wasm_bindgen]
pub fn rscode_grammar_ready(language: &str) {
    ARRIVED.with(|arrived| {
        for handler in arrived.borrow().iter() {
            handler(language);
        }
    });
}
