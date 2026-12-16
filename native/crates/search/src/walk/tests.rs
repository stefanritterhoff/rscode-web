//! The walk, over a folder on disk and over a page's tree as `files::browser` holds it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};

use super::*;

/// An empty folder of its own, so the tests of two runs cannot see each other.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("search-walk-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn write(folder: &Path, path: &str, text: &str) {
    write_bytes(folder, path, text.as_bytes());
}

fn write_bytes(folder: &Path, path: &str, bytes: &[u8]) {
    let path = folder.join(path);
    std::fs::create_dir_all(path.parent().expect("a file has a folder")).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn text_query(folder: &Path, pattern: &str, is_reg_exp: bool) -> Query {
    Query {
        // A test reads the folder it made; the ignore files it asserts on are the folder's own.
        folder_queries: vec![FolderQuery { folder: folder.to_path_buf(), ..FolderQuery::default() }],
        content_pattern: Some(PatternInfo { pattern: pattern.to_string(), is_reg_exp, ..PatternInfo::default() }),
        ..Query::default()
    }
}

/// The walk of a query over the file system, as the page's arm of `spawn_text_search` drives it.
fn walked(query: &Query) -> Vec<(PathBuf, Vec<Value>)> {
    let mut walk = Walk::new(query).unwrap();
    let mut files = Vec::new();
    while walk.step(&Cancellation::default(), &mut |path, results| files.push((path.to_path_buf(), results))) {}
    files
}

fn paths(files: &[(PathBuf, Vec<Value>)]) -> Vec<String> {
    files.iter().map(|(path, _)| path.to_string_lossy().into_owned()).collect()
}

#[test]
fn a_folder_is_walked_through_its_nested_folders_in_path_order() {
    let folder = folder("nested");
    write(&folder, "a.txt", "one TODO here\n");
    write(&folder, "src/b.txt", "nothing\n");
    write(&folder, "src/nested/c.txt", "two TODOs: TODO TODO\n");
    write(&folder, "src/nested/c.md", "TODO in markdown\n");
    let files = walked(&text_query(&folder, "TODO", false));
    let relative: Vec<String> = paths(&files).into_iter().map(|path| path.strip_prefix(&folder.to_string_lossy().into_owned()).unwrap().trim_start_matches('/').to_string()).collect();
    assert_eq!(relative, ["a.txt", "src/nested/c.md", "src/nested/c.txt"]);
    // `c.txt`'s one line holds three matches ("TODO", and twice more inside "TODOs"), which is one
    // `ITextSearchMatch` with three range locations, as one ripgrep line gives them.
    assert_eq!(files[2].1.len(), 1);
    assert_eq!(files[2].1[0]["rangeLocations"].as_array().unwrap().len(), 3);
}

#[test]
fn a_file_match_is_the_value_the_ripgrep_path_produces() {
    let folder = folder("shape");
    write(&folder, "a.txt", "foo bar\nsecond bar\n");
    let files = walked(&text_query(&folder, "bar", false));
    assert_eq!(files.len(), 1);
    let range = |start_line: usize, start_column: usize, end_line: usize, end_column: usize| {
        json!({ "startLineNumber": start_line, "startColumn": start_column, "endLineNumber": end_line, "endColumn": end_column })
    };
    // `extensionResultToFrontendResult`: `ITextSearchMatch` per line, and the preview range the view highlights.
    assert_eq!(
        files[0].1,
        [
            json!({ "previewText": "foo bar", "rangeLocations": [{ "preview": range(0, 4, 0, 7), "source": range(0, 4, 0, 7) }] }),
            json!({ "previewText": "second bar", "rangeLocations": [{ "preview": range(0, 7, 0, 10), "source": range(1, 7, 1, 10) }] }),
        ]
    );
}

#[test]
fn a_binary_file_is_skipped() {
    let folder = folder("binary");
    write_bytes(&folder, "text.txt", b"a TODO in text\n");
    // Not UTF-8: the byte a browser's decode refuses, and what ripgrep calls a binary file.
    write_bytes(&folder, "image.png", b"\x89PNG\r\n\x1a\nTODO\x00\xff\xfe");
    let files = walked(&text_query(&folder, "TODO", false));
    assert_eq!(paths(&files), [folder.join("text.txt").to_string_lossy().into_owned()]);
}

#[test]
fn a_file_the_page_kept_no_text_for_is_skipped() {
    // The page's tree, as `files::browser` holds it: a file over the page's per-file limit and a binary one are
    // listed with their size and no text, which is the half a disk cannot show a test on this machine.
    let page = Page::new("/page")
        .file("small.txt", 8, Some("a TODO b"))
        .file("over-the-limit.txt", 1 << 20 | 1, None)
        .file("image.png", 4, None);
    let query = text_query(Path::new("/page"), "TODO", false);
    let mut walk = Walk::with_source(&query, &page).unwrap();
    let mut files = Vec::new();
    while walk.step(&Cancellation::default(), &mut |path, results| files.push((path.to_path_buf(), results))) {}
    assert_eq!(paths(&files), ["/page/small.txt"]);
}

#[test]
fn a_file_filter_keeps_only_the_files_it_names() {
    let folder = folder("filter");
    write(&folder, "a.rs", "TODO rust\n");
    write(&folder, "src/b.rs", "TODO nested rust\n");
    write(&folder, "src/c.md", "TODO markdown\n");
    let mut query = text_query(&folder, "TODO", false);
    query.include_pattern = Some(json!({ "**/*.rs": true }).as_object().unwrap().clone());
    let relative: Vec<String> = walked(&query).into_iter().map(|(path, _)| path.strip_prefix(&folder).unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(relative, ["a.rs", "src/b.rs"]);
    // The same in the exclude input: a `file:` filter the view's "files to exclude" field writes.
    let mut query = text_query(&folder, "TODO", false);
    query.exclude_pattern = Some(json!({ "**/src/**": true }).as_object().unwrap().clone());
    let relative: Vec<String> = walked(&query).into_iter().map(|(path, _)| path.strip_prefix(&folder).unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(relative, ["a.rs"]);
}

#[test]
fn an_excluded_folder_is_not_listed_at_all() {
    let page = Page::new("/page").file("a.rs", 6, Some("a TODO")).file("node_modules/pkg/b.rs", 6, Some("a TODO")).file("src/c.rs", 6, Some("a TODO"));
    let mut query = text_query(Path::new("/page"), "TODO", false);
    query.exclude_pattern = Some(json!({ "**/node_modules": true }).as_object().unwrap().clone());
    let mut walk = Walk::with_source(&query, &page).unwrap();
    while walk.step(&Cancellation::default(), &mut |_, _| {}) {}
    assert_eq!(page.listed(), ["/page", "/page/src"]);
}

#[test]
fn an_exception_below_an_excluded_folder_is_walked() {
    let page = Page::new("/page").file("node_modules/pkg/a.rs", 6, Some("a TODO")).file("node_modules/other/b.rs", 6, Some("a TODO"));
    let mut query = text_query(Path::new("/page"), "TODO", false);
    // `files.exclude`'s shape: `node_modules` out, `@types` back in (`couldExceptionMatchBelowFolder`), and a `!`
    // key is how a settings expression writes an exception (`getExcludeExceptions`).
    query.exclude_pattern = Some(json!({ "**/node_modules": true, "!**/node_modules/@types": true }).as_object().unwrap().clone());
    let mut walk = Walk::with_source(&query, &page).unwrap();
    let mut files = Vec::new();
    while walk.step(&Cancellation::default(), &mut |path, _| files.push(path.to_string_lossy().into_owned())) {}
    assert!(files.is_empty(), "{files:?}");
    assert!(page.listed().contains(&"/page/node_modules".to_string()));
}

#[test]
fn an_exception_takes_one_file_back_from_an_excluded_folder() {
    let page = Page::new("/page").file("node_modules/pkg/a.rs", 6, Some("a TODO")).file("node_modules/pkg/b.rs", 6, Some("a TODO"));
    let mut query = text_query(Path::new("/page"), "TODO", false);
    query.exclude_pattern = Some(json!({ "**/node_modules": true, "!**/node_modules/pkg/a.rs": true }).as_object().unwrap().clone());
    let mut walk = Walk::with_source(&query, &page).unwrap();
    let mut files = Vec::new();
    while walk.step(&Cancellation::default(), &mut |path, _| files.push(path.to_string_lossy().into_owned())) {}
    // The folder is walked because the exception is beneath it, and only the path it names comes back
    // (`isExcepted` inside `evaluateExcludeTreeEntry`).
    assert_eq!(files, ["/page/node_modules/pkg/a.rs"]);
}

#[test]
fn an_exclude_with_a_when_clause_asks_the_folder_for_its_names() {
    let folder = folder("sibling");
    write(&folder, "a.ts", "a TODO\n");
    write(&folder, "a.js", "a TODO\n");
    write(&folder, "b.ts", "a TODO\n");
    let mut query = text_query(&folder, "TODO", false);
    // `files.exclude`'s `when` clause: `a.ts` is out because `a.js` is beside it, and `b.ts` is not out because it has
    // no sibling of its own (glob.ts, `hasSibling`).
    query.exclude_pattern = Some(json!({ "**/*.ts": { "when": "$(basename).js" } }).as_object().unwrap().clone());
    let relative: Vec<String> = walked(&query).into_iter().map(|(path, _)| path.strip_prefix(&folder).unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(relative, ["a.js", "b.ts"]);
}

#[test]
fn the_folders_gitignore_is_honoured_and_an_ignored_folder_is_not_listed() {
    let folder = folder("gitignore");
    write(&folder, ".gitignore", "target/\n*.log\n");
    write(&folder, "a.rs", "a TODO\n");
    write(&folder, "build.log", "a TODO\n");
    write(&folder, "target/debug/b.rs", "a TODO\n");
    let relative: Vec<String> = walked(&text_query(&folder, "TODO", false)).into_iter().map(|(path, _)| path.strip_prefix(&folder).unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(relative, ["a.rs"]);
    // `search.useIgnoreFiles` off: `rg_args` passes `--no-ignore`, and so does the walk.
    let mut query = text_query(&folder, "TODO", false);
    query.folder_queries[0].disregard_ignore_files = true;
    let relative: Vec<String> = walked(&query).into_iter().map(|(path, _)| path.strip_prefix(&folder).unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(relative, ["a.rs", "build.log", "target/debug/b.rs"]);
}

#[test]
fn a_folder_streams_one_slice_at_a_time() {
    let folder = folder("slices");
    for name in ["a.txt", "b.txt", "c.txt"] {
        write(&folder, name, "a TODO\n");
    }
    let query = text_query(&folder, "TODO", false);
    let mut walk = Walk::new(&query).unwrap();
    let mut per_slice = Vec::new();
    loop {
        let mut found = 0;
        let more = walk.step_with(&Cancellation::default(), 1, u64::MAX, &mut |_, results| found += results.len());
        per_slice.push(found);
        if !more {
            break;
        }
        assert!(per_slice.len() < 10, "the walk never finished");
    }
    // One file a slice, and the slice that finds the folder walked answers nothing: the frame loop gets the thread
    // back between the files, which is what a page needs.
    assert_eq!(per_slice, [1, 1, 1, 0]);
    assert!(!walk.complete().limit_hit);
    assert!(walk.is_finished());
}

#[test]
fn a_cancelled_walk_stops_at_its_slice() {
    let folder = folder("cancelled");
    for name in ["a.txt", "b.txt", "c.txt"] {
        write(&folder, name, "a TODO\n");
    }
    let query = text_query(&folder, "TODO", false);
    let cancellation = Cancellation::default();
    let mut walk = Walk::new(&query).unwrap();
    let mut found = 0;
    let more = walk.step_with(&cancellation, 1, u64::MAX, &mut |_, results| found += results.len());
    assert!(more);
    cancellation.cancel();
    assert!(!walk.step(&cancellation, &mut |_, results| found += results.len()));
    assert_eq!(found, 1);
}

#[test]
fn the_result_limit_truncates_the_last_line_and_says_so() {
    let folder = folder("limit");
    write(&folder, "a.txt", "TODO TODO TODO\n");
    write(&folder, "b.txt", "TODO\n");
    let mut query = text_query(&folder, "TODO", false);
    query.max_results = Some(2);
    let mut walk = Walk::new(&query).unwrap();
    let mut files = Vec::new();
    while walk.step(&Cancellation::default(), &mut |path, results| files.push((path.to_path_buf(), results))) {}
    // `max_results` ranges, the second line cut at the limit, and `ITextSearchComplete.limitHit` for the warning.
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].1[0]["rangeLocations"].as_array().unwrap().len(), 2);
    assert!(walk.complete().limit_hit);
}

#[test]
fn a_regex_that_cannot_cross_a_line_matches_line_by_line_and_anchors_at_its_ends() {
    let folder = folder("regex");
    write(&folder, "a.txt", "foo bar\nbar foo\n");
    // `^` and `$` are one line's ends, as one ripgrep line has them.
    let files = walked(&text_query(&folder, "^bar", true));
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].1[0]["rangeLocations"][0]["source"], json!({ "startLineNumber": 1, "startColumn": 0, "endLineNumber": 1, "endColumn": 3 }));
    // `\b` on each side of a word match, as `createRegExp(..., { wholeWord: true })` writes it.
    let mut query = text_query(&folder, "foo", false);
    query.content_pattern.as_mut().unwrap().is_word_match = true;
    let files = walked(&query);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].1.len(), 2);
}

#[test]
fn a_multiline_pattern_matches_across_lines() {
    let folder = folder("multiline");
    write(&folder, "a.txt", "foo\nbar\nbaz\n");
    // `isMultilineRegexSource`: a `\n` in the source is a pattern that crosses a line, which `query.rs` sets and the
    // walk follows rather than guessing.
    let mut query = text_query(&folder, "foo\\nbar", true);
    query.content_pattern.as_mut().unwrap().is_multiline = true;
    let files = walked(&query);
    assert_eq!(files.len(), 1);
    let locations = files[0].1[0]["rangeLocations"].as_array().unwrap();
    assert_eq!(locations.len(), 1);
    assert_eq!(locations[0]["source"], json!({ "startLineNumber": 0, "startColumn": 0, "endLineNumber": 1, "endColumn": 3 }));
}

#[test]
fn a_pattern_the_engine_cannot_run_is_refused_by_name() {
    let folder = folder("refused");
    let error = Walk::new(&text_query(&folder, "(?<=foo)bar", true)).err().unwrap_or_default();
    assert!(error.starts_with("Regex parse error:"), "{error}");
}

#[test]
fn the_lines_around_a_match_are_context_with_one_based_numbers() {
    let folder = folder("context");
    write(&folder, "a.txt", "one\ntwo\nTODO\nfour\nfive\n");
    let mut query = text_query(&folder, "TODO", false);
    query.surrounding_context = 1;
    let files = walked(&query);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].1.len(), 3);
    // The context lines come in file order around the match, and the match is the `ITextSearchMatch`.
    assert_eq!(files[0].1[0], json!({ "text": "two", "lineNumber": 2 }));
    assert_eq!(files[0].1[1]["previewText"], json!("TODO"));
    assert_eq!(files[0].1[2], json!({ "text": "four", "lineNumber": 4 }));
}

#[test]
fn case_follows_the_pattern() {
    let folder = folder("case");
    write(&folder, "a.txt", "Foo foo FOO\n");
    assert_eq!(walked(&text_query(&folder, "foo", false))[0].1[0]["rangeLocations"].as_array().unwrap().len(), 3);
    let mut query = text_query(&folder, "foo", false);
    query.content_pattern.as_mut().unwrap().is_case_sensitive = true;
    assert_eq!(walked(&query)[0].1[0]["rangeLocations"].as_array().unwrap().len(), 1);
}

#[test]
fn an_empty_pattern_searches_nothing() {
    let folder = folder("empty");
    write(&folder, "a.txt", "anything\n");
    assert!(walked(&text_query(&folder, "", false)).is_empty());
}

/// The page's tree, shaped as `files::browser` holds it: a flat map of paths, each file with its text or with the
/// reason the page kept none (`binary`, `large`), and every folder the map implies.
struct Page {
    root: PathBuf,
    entries: BTreeMap<String, (bool, u64, Option<String>)>,
    /// The folders the walk asked for, so a test can say that an excluded one was never listed.
    listed: Mutex<Vec<String>>,
}

impl Page {
    fn new(root: &str) -> Self {
        Page { root: PathBuf::from(root), entries: BTreeMap::new(), listed: Mutex::new(Vec::new()) }
    }

    fn file(self, path: &str, size: u64, text: Option<&str>) -> Self {
        let mut page = self;
        page.entries.insert(path.to_string(), (false, size, text.map(str::to_string)));
        page
    }

    fn listed(&self) -> Vec<String> {
        self.listed.lock().unwrap().clone()
    }
}

impl TextSource for Page {
    fn entries(&self, folder: &Path) -> Option<Vec<Entry>> {
        self.listed.lock().unwrap().push(folder.to_string_lossy().into_owned());
        let relative = folder.strip_prefix(&self.root).ok()?.to_string_lossy().into_owned();
        let prefix = match relative.is_empty() {
            true => String::new(),
            false => format!("{relative}/"),
        };
        let mut children: BTreeMap<String, Entry> = BTreeMap::new();
        for (path, (directory, size, _)) in &self.entries {
            let Some(rest) = path.strip_prefix(&prefix) else { continue };
            if rest.is_empty() {
                continue;
            }
            let child = match rest.split_once('/') {
                // A file below a folder the map does not list: the folder is the entry of this one, as `children`
                // answers it.
                Some((name, _)) => Entry { name: name.to_string(), directory: true, size: 0 },
                None => Entry { name: rest.to_string(), directory: *directory, size: *size },
            };
            children.insert(child.name.clone(), child);
        }
        Some(children.into_values().collect())
    }

    fn text(&self, path: &Path) -> Option<String> {
        let relative = path.strip_prefix(&self.root).ok()?.to_string_lossy().into_owned();
        self.entries.get(&relative).and_then(|(_, _, text)| text.clone())
    }
}
