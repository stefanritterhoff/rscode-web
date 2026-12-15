//! Project-wide search: the sidebar's Search view, the query and its two toggles, the results the
//! folder's files hold, and the tree the view draws.
//!
//! The engine is the port's own `native/crates/search` (upstream's `search/`), linked here the way
//! `diff_view.rs` links `native/crates/diff`:
//!
//! - `search::query::text_query` is upstream's `QueryBuilder.text`, so the toggles reach the matcher
//!   in the shape the search widget sends them - `{ pattern, isRegExp, isWordMatch, isCaseSensitive }`
//!   becomes a `Query` whose `PatternInfo` decides the case fold, the word boundary and whether the
//!   text is a regular expression. The query's `maxResults` and `disregardIgnoreFiles` are read back
//!   out of it, so the crate's answer governs what this file does.
//! - `search::ignore_file::IgnoreFile` is upstream's `ignoreFile.ts`: the folder's `.gitignore` (and
//!   `.ignore`, which ripgrep reads after it) is turned into globs by the crate, and a file it
//!   excludes contributes no hits.
//! - `search::text_search::SearchRange` is the range type of a hit, 0-based lines and UTF-16 columns,
//!   exactly as `native/crates/app/src/search_model.rs` stores it.
//!
//! What is *not* the crate's is the walk: `text_search::search` runs the `rg` binary, and a page has
//! no processes. So the page scans the files it already holds in memory - every file of the folder is
//! read once at boot through the `fs` seam - and matches with the `regex` crate, which is the engine
//! ripgrep itself wraps: `--fixed-strings` is `regex::escape`, `--word-regexp` is `\b(?:…)\b` and
//! `--ignore-case` is `(?i)`. Files over `MAX_FILE_BYTES` are skipped rather than scanned on every
//! keystroke.
//!
//! The page cannot see a canvas, so [`publish`] mirrors the view into `globalThis.__rscodeSearch` for
//! a probe to read - the same `inline_js` bridge `fs.rs`, `menu.rs` and `find.rs` use.

use std::path::Path;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, Context, MouseButton, div, px, rgb};
use regex::Regex;
use search::ignore_file::IgnoreFile;
use search::query::{text_query, PatternInfo};
use search::text_search::SearchRange;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

use crate::editor::Buffer;
use crate::icons;
use crate::json::quoted;
use crate::selection::Selection;
use crate::theme::*;
use crate::workbench::{Sidebar, Workbench};

/// The view's text is 12px UI text, like the explorer's rows.
const TEXT: f32 = 12.0;
/// `searchview.css`: a file row and a match row are both 22px tall.
const ROW: f32 = 22.0;
/// The "SEARCH" band above the query box, the height the explorer's own title has.
const HEADER: f32 = 26.0;
/// The band the query box sits in: the input is 22px, centred in 26.
const INPUT_ROW: f32 = 26.0;
/// The sidebar's own padding, `px_3` - the width the explorer's rows are inset by.
const PAD: f32 = 12.0;
/// One step of the results tree: a hit row sits this far right of its file's row.
const INDENT: f32 = 12.0;
/// The line-number column of a hit row: `matchLineNum` is `margin-left: 7; margin-right: 4` wide in
/// its own font, which is one digit of 11px text plus those two margins here.
const LINE_NUM: f32 = 16.0;
const LINE_NUM_GAP: f32 = 4.0;
/// The two toggles are the find widget's: an 11px-text box in the accent colour while it is on
/// (`inputOption.activeBorder`'s blue, which is what the find widget's `Aa` uses here). 22px rather
/// than the find widget's 20, so `ab|` - three characters of the sidebar font - fits its own box.
const TOGGLE: f32 = 22.0;
/// `searchview.css` `.messages`, the count line, in `search.resultsInfoForeground`.
const MESSAGE: f32 = 22.0;

/// Files larger than this are skipped. Upstream's own limit is the platform's - 16 GB, the point at
/// which ripgrep cannot open the file at all (`rawSearchService.ts` `getPlatformFileLimits`) - but a
/// page holds every file's text in memory and rescans it on each keystroke, so the spike stops well
/// before a paste-sized buffer. No source file of a repository comes near it.
const MAX_FILE_BYTES: usize = 2 * 1024 * 1024;

/// `DEFAULT_MAX_SEARCH_RESULTS`, passed to the query as `maxResults` so the crate's own limit decides.
const MAX_RESULTS: u64 = 20_000;

/// `MatchImpl.preview`'s cut of the text before a match: at most 26 characters, ellipsised.
const BEFORE_CHARS: usize = 26;
/// `MatchImpl.preview`'s ceiling on the whole preview.
const MAX_PREVIEW_CHARS: usize = 250;

/// One hit of the query: where it is, and the preview the row draws.
#[derive(Clone, Debug)]
pub(crate) struct Hit {
    /// The crate's range type: 0-based lines, 0-based UTF-16 columns. VS Code's `range()` is 1-based,
    /// so the seam publishes these plus one.
    pub(crate) range: SearchRange,
    /// The hit's byte range in the file, which is what selecting it needs: an editor selection is a
    /// pair of byte offsets in the buffer.
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// `MatchImpl.preview`: the run before the match (cut to its last 26 characters), the match and
    /// what follows it on the line.
    pub(crate) before: String,
    pub(crate) inside: String,
    pub(crate) after: String,
}

/// `FileMatchImpl`: one file's hits, in the order they were found.
#[derive(Clone, Debug)]
pub(crate) struct FileHits {
    /// The index into `Workbench::files`; the model keeps no path of its own.
    pub(crate) file: usize,
    pub(crate) hits: Vec<Hit>,
}

/// A row of the tree: a file header or one of its hits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    File(usize),
    Hit(usize, usize),
}

/// The Search view: the query, the two toggles, whether the query box has the keyboard, and what the
/// last search found.
pub(crate) struct SearchView {
    pub(crate) query: String,
    /// VS Code's `matchCase`, off by default: the `Aa` toggle.
    pub(crate) match_case: bool,
    /// VS Code's `matchWholeWord`, off by default: the `ab|` toggle.
    pub(crate) whole_word: bool,
    /// Whether a keystroke is the query's. The workbench owns one focus handle, so a sidebar input
    /// is a flag rather than a second handle, the way the find widget's `Field` is.
    pub(crate) focused: bool,
    pub(crate) results: Vec<FileHits>,
    /// The files the ignore file kept out: what the folder holds but the query never saw.
    pub(crate) ignored: Vec<String>,
}

impl SearchView {
    pub(crate) fn new() -> Self {
        Self { query: String::new(), match_case: false, whole_word: false, focused: false, results: Vec::new(), ignored: Vec::new() }
    }

    /// The hits of every file, summed - what the count message calls the results.
    pub(crate) fn count(&self) -> usize {
        self.results.iter().map(|found| found.hits.len()).sum()
    }

    /// The tree's rows: a file header, then its hits, in listing order.
    pub(crate) fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for (file, found) in self.results.iter().enumerate() {
            rows.push(Row::File(file));
            rows.extend((0..found.hits.len()).map(|hit| Row::Hit(file, hit)));
        }
        rows
    }

    /// `SearchView.buildResultCountMessage`, all four of its forms, and `noResultsFound` when there
    /// is nothing to count. An empty query says nothing at all: VS Code hides the message element.
    pub(crate) fn message(&self) -> String {
        if self.query.is_empty() {
            return String::new();
        }
        let (results, files) = (self.count(), self.results.len());
        if results == 0 {
            return "No results found. Review your configured exclusions and check your gitignore files.".to_string();
        }
        let result = if results == 1 { "result" } else { "results" };
        let file = if files == 1 { "file" } else { "files" };
        format!("{results} {result} in {files} {file}")
    }

    /// Runs the query over the folder's files, from scratch: the view keeps no per-file index, so an
    /// edit to a buffer cannot leave a hit behind that the text no longer holds.
    pub(crate) fn refresh(&mut self, files: &[Buffer]) {
        self.results.clear();
        self.ignored.clear();
        let Some(query) = self.query() else { return };
        let Some(pattern) = &query.content_pattern else { return };
        let Some(matcher) = matcher(pattern) else { return };
        let limit = query.max_results.unwrap_or(MAX_RESULTS as usize);
        // `search.useIgnoreFiles` (upstream's default) reaches the query as `disregardIgnoreFiles`
        // through `folderQueryForRoot`; the crate's answer decides whether the ignore files are read.
        let reads_ignores = query.folder_queries.first().is_none_or(|folder| !folder.disregard_ignore_files);
        let ignore = reads_ignores.then(|| ignore_files(files)).flatten();
        let mut found = 0;
        for (index, file) in files.iter().enumerate() {
            if found >= limit {
                break;
            }
            // A page holds every file's text already, so the size of it is what a keystroke pays.
            if file.text.len() > MAX_FILE_BYTES {
                continue;
            }
            if ignore.as_ref().is_some_and(|ignore| ignore.is_arbitrary_path_ignored(&format!("/{}", file.name), false)) {
                self.ignored.push(file.name.clone());
                continue;
            }
            let hits = hits_in(&file.text, &matcher, limit - found);
            if hits.is_empty() {
                continue;
            }
            found += hits.len();
            self.results.push(FileHits { file: index, hits });
        }
    }

    /// The query as the crate's `QueryBuilder.text` builds it: the box's text and the two toggles in
    /// the shape the search widget sends them. `None` while the box is empty, which is VS Code's own
    /// early return - an empty pattern is no search, not a search for everything.
    ///
    /// The folder is not a path on disk: the `fs` seam answers in names, so the root is `/` and every
    /// file is `/name`, which is also the form `IgnoreFile` asserts on.
    fn query(&self) -> Option<search::query::Query> {
        if self.query.is_empty() {
            return None;
        }
        let input = json!({
            "pattern": self.query,
            "isRegExp": false,
            "isWordMatch": self.whole_word,
            "isCaseSensitive": self.match_case,
        });
        // The search view has no smart case - its `Aa` toggle is the only case switch - and its result
        // limit is `DEFAULT_MAX_SEARCH_RESULTS`, passed in so the crate's `maxResults` governs.
        let options = json!({ "isSmartCase": false, "maxResults": MAX_RESULTS });
        Some(text_query(&input, &["/".into()], &options, &SETTING))
    }
}

/// The settings a folder's query is built from. The spike's settings registry carries neither
/// `files.exclude` nor `search.exclude`, so the query has no excludes, and `search.useIgnoreFiles` is
/// upstream's default `true`, so the ignore files are read. Everything else is unset.
static SETTING: fn(&Path, &str) -> Value = |_folder, key| match key {
    "search.useIgnoreFiles" => Value::Bool(true),
    _ => Value::Null,
};

/// The pattern ripgrep would run: a literal query is escaped (rg's `--fixed-strings`), `--word-regexp`
/// puts a word boundary either side and `--ignore-case` is a `(?i)` prefix - so the crate decides
/// *what* to match and the engine ripgrep wraps does the matching.
fn matcher(pattern: &PatternInfo) -> Option<Regex> {
    let mut source = if pattern.is_reg_exp { pattern.pattern.clone() } else { regex::escape(&pattern.pattern) };
    if pattern.is_word_match {
        source = format!(r"\b(?:{source})\b");
    }
    if !pattern.is_case_sensitive {
        source = format!("(?i){source}");
    }
    Regex::new(&source).ok()
}

/// The folder's `.gitignore`, with `.ignore` chained under it - ripgrep reads both and the later file
/// wins a contradiction, which is what `IgnoreFile`'s `parent` is for. One folder, so one location.
fn ignore_files(files: &[Buffer]) -> Option<IgnoreFile> {
    let contents = |name: &str| files.iter().find(|file| file.name == name).map(|file| file.text.clone());
    let mut ignore: Option<IgnoreFile> = None;
    for name in [".gitignore", ".ignore"] {
        let Some(text) = contents(name) else { continue };
        let parent = ignore.map(Arc::new);
        ignore = Some(IgnoreFile::new(&text, "/", parent, false));
    }
    ignore
}

/// Every match of `matcher` in `text`, in file order: one hit per range, the way a ripgrep result
/// carries several ranges for a line with several matches.
fn hits_in(text: &str, matcher: &Regex, limit: usize) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut offset = 0;
    for (line_index, raw) in text.split('\n').enumerate() {
        // A `\r` before the newline is not part of the line's text, and a hit never ends on it.
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        for found in matcher.find_iter(line) {
            if hits.len() >= limit {
                return hits;
            }
            let preview = preview(line, found.start(), found.end());
            hits.push(Hit {
                range: SearchRange {
                    start_line: line_index,
                    start_column: utf16_count(&line[..found.start()]),
                    end_line: line_index,
                    end_column: utf16_count(&line[..found.end()]),
                },
                start: offset + found.start(),
                end: offset + found.end(),
                before: preview.0,
                inside: preview.1,
                after: preview.2,
            });
        }
        offset += raw.len() + 1;
    }
    hits
}

/// `MatchImpl.preview`: what precedes the match cut to its last 26 characters, the match, and what
/// follows within the preview's character budget.
fn preview(line: &str, start: usize, end: usize) -> (String, String, String) {
    let before = lcut(&line[..start], BEFORE_CHARS, "…");
    let mut remaining = MAX_PREVIEW_CHARS.saturating_sub(before.chars().count());
    let inside: String = line[start..end].chars().take(remaining).collect();
    remaining = remaining.saturating_sub(inside.chars().count());
    let after: String = line[end..].chars().take(remaining).collect();
    (before, inside, after)
}

/// `lcut`: the last `max` characters of `text`, with an ellipsis in front of them when it was cut.
fn lcut(text: &str, max: usize, ellipsis: &str) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let kept: String = text.chars().skip(count - max).collect();
    format!("{ellipsis}{kept}")
}

fn utf16_count(text: &str) -> usize {
    text.encode_utf16().count()
}

// The view's seam, and the only reason it exists: a canvas has no DOM, so a browser test has no tree
// to read the results from. `rscodePublishSearch` hands the state to the page, which keeps it only
// when it parses it - the same bridge `editor.rs`'s rows use.
#[wasm_bindgen(inline_js = r#"
export function rscodePublishSearch(json) { globalThis.__rscodeSearch = JSON.parse(json); }
"#)]
unsafe extern "C" {
    #[wasm_bindgen(js_name = rscodePublishSearch)]
    fn rscode_publish_search(json: &str);
}

thread_local! {
    /// The last payload handed to the page, so a frame that changed nothing does not cross into
    /// JavaScript - a blink redraws twice a second.
    static PUBLISHED: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Mirrors the view into `globalThis.__rscodeSearch`: which view the sidebar shows, the query, the two
/// toggles, whether the query box has the keyboard, the count message, the ignored files and one entry
/// per file with its hits.
pub(crate) fn publish(search: &SearchView, sidebar: Sidebar, files: &[Buffer]) {
    let name = |file: usize| quoted(files.get(file).map(|file| file.name.as_str()).unwrap_or_default());
    let results: Vec<String> = search
        .results
        .iter()
        .map(|found| {
            let hits: Vec<String> = found
                .hits
                .iter()
                .map(|hit| {
                    format!(
                        "{{\"line\":{},\"column\":{},\"endColumn\":{},\"inside\":{},\"before\":{},\"after\":{}}}",
                        hit.range.start_line + 1,
                        hit.range.start_column + 1,
                        hit.range.end_column + 1,
                        quoted(&hit.inside),
                        quoted(&hit.before),
                        quoted(&hit.after),
                    )
                })
                .collect();
            format!("{{\"name\":{},\"count\":{},\"hits\":[{}]}}", name(found.file), found.hits.len(), hits.join(","))
        })
        .collect();
    let ignored: Vec<String> = search.ignored.iter().map(|file| quoted(file)).collect();
    let payload = format!(
        "{{\"sidebar\":{},\"focused\":{},\"query\":{},\"matchCase\":{},\"wholeWord\":{},\"count\":{},\"files\":{},\"message\":{},\"searched\":{},\"ignored\":[{}],\"results\":[{}]}}",
        quoted(sidebar.name()),
        search.focused,
        quoted(&search.query),
        search.match_case,
        search.whole_word,
        search.count(),
        search.results.len(),
        quoted(&search.message()),
        files.len(),
        ignored.join(","),
        results.join(","),
    );
    let changed = PUBLISHED.with(|last| {
        let mut last = last.borrow_mut();
        if last.as_deref() == Some(payload.as_str()) {
            return false;
        }
        *last = Some(payload.clone());
        true
    });
    if changed {
        rscode_publish_search(&payload);
    }
}

impl Workbench {
    /// `workbench.action.findInFiles` and the activity bar's search icon: the sidebar shows the Search
    /// view and the keyboard goes to its query box, which is what `findInFilesCommand` leaves behind
    /// (`openSearchView` then `searchAndReplaceWidget.focus`).
    pub(crate) fn open_search(&mut self, cx: &mut Context<Self>) {
        self.sidebar = Sidebar::Search;
        self.sidebar_visible = true;
        self.search.focused = true;
        cx.notify();
    }

    /// The activity bar's explorer icon: the sidebar is the explorer's again, with the folder it was
    /// listing and the file the editor has open untouched - the drawer is not rebuilt.
    pub(crate) fn open_explorer(&mut self, cx: &mut Context<Self>) {
        self.sidebar = Sidebar::Explorer;
        // Opening a container reveals the part, which is what makes a press on a different icon
        // bring a hidden sidebar back (`layoutActions.ts`, `toggleSidebarVisibility`'s counterpart).
        self.sidebar_visible = true;
        self.search.focused = false;
        cx.notify();
    }

    /// `workbench.action.toggleSidebarVisibility`: the sidebar's column comes and goes and the
    /// activity bar stays, so its 48px is the way back. The editor column takes the width either
    /// way, because the row is a flex row.
    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_visible = !self.sidebar_visible;
        cx.notify();
    }

    /// Where the editor's column starts in the window: `theme::EDITOR_X` while the sidebar is drawn,
    /// and the activity bar's width alone while it is not. Every window-absolute x is derived from
    /// this rather than from the constant, because hiding the part moves them.
    pub(crate) fn editor_x(&self) -> f32 {
        crate::metrics::METRICS.editor_x_with(self.sidebar_visible)
    }

    /// The `Aa` toggle: `matchCase`, and the results are the query's again.
    pub(crate) fn toggle_search_case(&mut self, cx: &mut Context<Self>) {
        self.search.match_case = !self.search.match_case;
        self.search.refresh(&self.files);
        cx.notify();
    }

    /// The `ab|` toggle: `matchWholeWord`.
    pub(crate) fn toggle_search_word(&mut self, cx: &mut Context<Self>) {
        self.search.whole_word = !self.search.whole_word;
        self.search.refresh(&self.files);
        cx.notify();
    }

    /// A keystroke into the query box, from `keys.rs`: the query grows and the search runs again, which
    /// is `search.searchOnType` (on by default).
    pub(crate) fn search_type(&mut self, text: &str, cx: &mut Context<Self>) {
        self.search.query.push_str(text);
        self.search.refresh(&self.files);
        cx.notify();
    }

    pub(crate) fn search_backspace(&mut self, cx: &mut Context<Self>) {
        self.search.query.pop();
        self.search.refresh(&self.files);
        cx.notify();
    }

    /// Escape in the query box: the keyboard is the editor's again. The workbench's focus handle never
    /// moved, so nothing has to be handed back and the next keystroke edits the buffer.
    pub(crate) fn blur_search(&mut self, cx: &mut Context<Self>) {
        self.search.focused = false;
        cx.notify();
    }

    /// A click on a hit, or Enter on it: the file opens and the hit is the selection, with the caret at
    /// its end - exactly what the find widget's `land` leaves, so the editor scrolls it into view and
    /// the next key types over it. `open` closes the query box's focus on the way, because the file is
    /// what the keyboard is for now.
    pub(crate) fn search_open_hit(&mut self, file: usize, hit: usize, cx: &mut Context<Self>) {
        let Some(found) = self.search.results.get(file).and_then(|found| found.hits.get(hit).map(|hit| (found.file, hit.clone()))) else {
            return;
        };
        let (target, hit) = found;
        self.open(target, cx);
        self.selection = Some(Selection::new(hit.start, hit.end));
        self.buffer_mut().cursor = hit.end;
        cx.notify();
    }

    /// The Search view's body: the title, the query box with its toggles, the count message and the
    /// result tree. It draws inside the same 190px drawer the explorer does.
    pub(crate) fn search_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.search.rows();
        let mut children: Vec<AnyElement> = vec![
            div()
                .h(px(HEADER))
                .px_3()
                .flex()
                .items_center()
                .text_xs()
                .text_color(rgb(FG_DIM))
                .child("SEARCH")
                .into_any_element(),
            self.search_query(cx),
        ];
        // `showEmptyStage`: the message element is hidden while there is nothing to say.
        if !self.search.query.is_empty() {
            children.push(
                div()
                    .h(px(MESSAGE))
                    .px_3()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(TEXT))
                    .text_color(rgb(RESULTS_INFO))
                    .child(self.search.message())
                    .into_any_element(),
            );
        }
        for row in rows {
            children.push(self.search_row(row, cx));
        }
        div().h_full().flex().flex_col().children(children).into_any_element()
    }

    /// The query box: a 22px input in the sidebar's 26px band, its border in the accent colour while it
    /// has the keyboard (`inputBox`'s `focusBorder`), and the two toggles inside it at the right - the
    /// shape VS Code's search widget has.
    fn search_query(&self, cx: &mut Context<Self>) -> AnyElement {
        let empty = self.search.query.is_empty();
        div()
            .h(px(INPUT_ROW))
            .px(px(8.))
            .flex()
            .items_center()
            .child(
                div()
                    .id("search-query")
                    .flex_1()
                    .h(px(22.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .bg(rgb(BG_INPUT))
                    .border_1()
                    .border_color(rgb(if self.search.focused { ACCENT } else { BORDER }))
                    .cursor_text()
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_size(px(TEXT))
                            .text_color(rgb(if empty { FG_DIM } else { FG }))
                            // VS Code's placeholder for the view is the view's own name.
                            .child(if empty { "Search".to_string() } else { self.search.query.clone() }),
                    )
                    .child(self.search_toggle("Aa", "search-case", self.search.match_case, |workbench, cx| {
                        workbench.toggle_search_case(cx)
                    }, cx))
                    .child(self.search_toggle("ab|", "search-word", self.search.whole_word, |workbench, cx| {
                        workbench.toggle_search_word(cx)
                    }, cx))
                    .on_mouse_down(MouseButton::Left, cx.listener(|workbench, _event, _window, cx| {
                        workbench.search.focused = true;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    /// One toggle, drawn the way the find widget's `Aa` is: a 20px box, 11px text, the accent colour
    /// while it is on and the dim foreground while it is off.
    fn search_toggle(
        &self,
        label: &'static str,
        id: &'static str,
        on: bool,
        run: fn(&mut Self, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .flex_shrink_0()
            .w(px(TOGGLE))
            .h(px(TOGGLE))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(11.))
            .text_color(rgb(if on { ACCENT } else { FG_DIM }))
            .cursor_pointer()
            .child(label)
            .on_click(cx.listener(move |workbench, _event, _window, cx| run(workbench, cx)))
            .into_any_element()
    }

    fn search_row(&self, row: Row, cx: &mut Context<Self>) -> AnyElement {
        match row {
            Row::File(file) => self.search_file_row(file),
            Row::Hit(file, hit) => self.search_hit_row(file, hit, cx),
        }
    }

    /// `FileMatchRenderer`: the file icon, its name and its count badge at the row's right edge
    /// (`monaco-count-badge`). The hits are always drawn under it - collapse is not implemented.
    fn search_file_row(&self, file: usize) -> AnyElement {
        let found = &self.search.results[file];
        let name = self.files[found.file].name.clone();
        let count = found.hits.len();
        div()
            .id(("search-file", file))
            .h(px(ROW))
            .pl(px(PAD))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(TEXT))
            .text_color(rgb(FG))
            // list.css: a row of a list with mouse support is `cursor: pointer`.
            .cursor_pointer()
            .hover(|element| element.bg(rgb(BG_ACTIVE_ROW)))
            .child(icons::codicon(icons::FILE, 14., FG))
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().child(name))
            .child(
                div()
                    .flex_shrink_0()
                    .h(px(16.))
                    .px(px(5.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(rgb(BADGE_BG))
                    .text_size(px(11.))
                    .text_color(rgb(BADGE_FG))
                    .child(count.to_string()),
            )
            .into_any_element()
    }

    /// `MatchRenderer`: the line number and the preview, with the matched run drawn in
    /// `editor.findMatchHighlightBackground` over the sidebar - VS Code's `.findInFileMatch`.
    fn search_hit_row(&self, file: usize, hit: usize, cx: &mut Context<Self>) -> AnyElement {
        let found = &self.search.results[file].hits[hit];
        let line = found.range.start_line;
        div()
            .id(("search-hit", file * 1000 + hit))
            .h(px(ROW))
            .pl(px(PAD + INDENT))
            .pr(px(8.))
            .flex()
            .items_center()
            .cursor_pointer()
            .hover(|element| element.bg(rgb(BG_ACTIVE_ROW)))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(LINE_NUM))
                    .mr(px(LINE_NUM_GAP))
                    .text_size(px(11.))
                    .text_color(rgb(FG))
                    .opacity(0.7)
                    .child(format!("{}:", line + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(TEXT))
                    .text_color(rgb(FG))
                    // The three runs are inline children of one line, so the row shows `before` then
                    // the match then `after` across, not stacked - what `.linematch > .match` is.
                    .child(div().flex_none().child(found.before.clone()))
                    .child(div().flex_none().bg(rgb(SEARCH_MATCH)).child(found.inside.clone()))
                    .child(div().flex_none().overflow_hidden().child(found.after.clone())),
            )
            .on_click(cx.listener(move |workbench, _event, _window, cx| {
                workbench.search_open_hit(file, hit, cx);
            }))
            .into_any_element()
    }
}
