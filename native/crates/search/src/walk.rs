//! The text search of a folder the port already holds in memory, in place of the ripgrep a page cannot spawn.
//!
//! Upstream's text search *is* ripgrep, run as a child process (`search/node/ripgrepTextSearchEngine.ts`,
//! `RipgrepTextSearchEngine.provideTextSearchResultsWithRgOptions`), which is `std::process::Command` and answers
//! `Unsupported` on `wasm32-unknown-unknown`. This module replaces none of the query and none of the results: the
//! pattern is `search::query`'s (`QueryBuilder.text` of `search/common/queryBuilder.ts`), which files are walked and
//! which matches are kept is `text_search.rs`'s (`QueryGlobTester.includedInQuery`, `search/common/search.ts`), the
//! grouping per file is `TextSearchResultsCollector`'s, and every `IFileMatch` value is
//! `extensionResultToFrontendResult`'s - the same `Vec<Value>` the ripgrep path hands the view. What is new is only
//! the *walk*: which files exist, which of them is text, and which lines match.
//!
//! The shape of that walk is a state machine, not a loop, because a page has one thread: `Walk::step` searches a
//! slice of the folder and hands the frame loop back, so a folder of ten thousand files streams its results into
//! the view instead of freezing it. `step_with` is what a test drives one file at a time; `step` is what the page's
//! arm of `spawn_text_search` awaits between slices. The host keeps ripgrep and does not come through here.
//!
//! The differences from ripgrep are decisions rather than omissions, and `web/decisions.md` records them together with
//! what each costs: the engine is `regex`, so a construct it refuses (lookaround, a backreference) fails the search with
//! `Regex parse error` instead of matching; a pattern `isMultilineRegexSource` calls multiline is matched over the file,
//! so `^` and `$` are its ends, as `--multiline` has them; a file the file system gives no text for - not UTF-8, or over
//! the page's per-file limit - is skipped, as ripgrep skips a binary file; the ignore files are the folder's own
//! `.gitignore` and `.ignore`, since a page has no git config and no folder above the one it opened; and symbolic links
//! are followed as `files::fs` follows them, with no loop detector, because the tree a page walked is a flat map and a
//! walk over it cannot loop.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use files::glob::{self, ExcludeTreeEntry};
use serde_json::Value;

use crate::ignore_file::IgnoreFile;
use crate::query::{DEFAULT_PREVIEW_OPTIONS, FolderQuery, PatternInfo, PreviewOptions, Query};
use crate::ripgrep::Cancellation;
use crate::text_search::{
    Collector, Complete, DEFAULT_MAX_SEARCH_RESULTS, FolderOptions, QueryGlobTester, SearchRange, TextSearchResult, escape_reg_exp_characters, fix_newline, fix_regex_newline,
    text_search_match, unicode_escapes_to_pcre2, utf16_len, whole_word_regexp,
};

/// How much of a folder one step reads: this many files, or this much of their text, whichever comes first. A page
/// has one thread and one slice is one frame's work: 64 files keeps a folder of small files from paying a timer per
/// file, and 256 KiB of text bounds what a folder of large ones does before the frame loop is handed back. Neither
/// number is measured in a browser - the owner's look at a big folder is what would move them.
pub const STEP_FILES: usize = 64;
pub const STEP_BYTES: u64 = 256 << 10;

/// One entry of a folder, as a walk asks the file system for it.
pub struct Entry {
    pub name: String,
    pub directory: bool,
    /// In bytes, as `Stat.size` has it: `--max-filesize` is a size the walk can answer without reading.
    pub size: u64,
}

/// Where a walk reads. The one implementation the port uses is `Files`, which is `std::fs` on a host and the page's
/// own cache in a browser (`files::fs`, `files::browser`); a test supplies the page's *refusals* instead - a file
/// larger than the page keeps, whose text it never had - which is the half no disk can show.
pub trait TextSource: Send + Sync {
    /// The entries directly below a folder, or `None` when it cannot be listed.
    fn entries(&self, folder: &Path) -> Option<Vec<Entry>>;
    /// A file's text, or `None` where the source has none to give: a page's binary file, a file over its per-file
    /// limit, a disk's bytes that are not UTF-8.
    fn text(&self, path: &Path) -> Option<String>;
}

/// `files::fs`: `std::fs` on a host, the tree the page published in a browser.
pub struct Files;

impl TextSource for Files {
    fn entries(&self, folder: &Path) -> Option<Vec<Entry>> {
        let entries = files::fs::read_dir(folder).ok()?;
        let mut listed = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            // `DirEntry::file_type` is the standard library's, which the page's shim does not answer; `metadata` is
            // the call both targets have, and it has the size `--max-filesize` is checked against.
            match files::fs::metadata(&path) {
                Ok(metadata) => listed.push(Entry { name, directory: metadata.is_dir(), size: metadata.len() }),
                // A dangling symbolic link, or an entry the page listed without a stat: not a file to search.
                Err(_) => {}
            }
        }
        Some(listed)
    }

    fn text(&self, path: &Path) -> Option<String> {
        String::from_utf8(files::fs::read(path).ok()?).ok()
    }
}

static FILES: Files = Files;

/// The text search of one query over the folders it names, a slice at a time.
pub struct Walk<'a> {
    source: &'a dyn TextSource,
    query: Query,
    searcher: Searcher,
    max_file_size: Option<u64>,
    /// The folder query being walked, and its folder's path.
    folder_index: usize,
    folder: PathBuf,
    current: Option<Folder>,
    finished: bool,
}

impl<'a> Walk<'a> {
    /// The query's walk over the file system the workbench uses.
    pub fn new(query: &Query) -> Result<Walk<'static>, String> {
        Walk::with_source(query, &FILES)
    }

    pub fn with_source(query: &Query, source: &'a dyn TextSource) -> Result<Walk<'a>, String> {
        let searcher = Searcher::new(query)?;
        // `searchWithRipgrep` answers nothing at all for an empty pattern, rather than matching every line.
        let finished = query.content_pattern.as_ref().is_none_or(|pattern| pattern.pattern.is_empty());
        Ok(Walk { source, query: query.clone(), searcher, max_file_size: query.max_file_size, folder_index: 0, folder: PathBuf::new(), current: None, finished })
    }

    /// Searches the next slice of the folders, handing each file's `IFileMatch` to `on_file_match` as it is found.
    /// Answers whether there is more to do.
    pub fn step(&mut self, cancellation: &Cancellation, on_file_match: &mut dyn FnMut(&Path, Vec<Value>)) -> bool {
        self.step_with(cancellation, STEP_FILES, STEP_BYTES, on_file_match)
    }

    /// `step` with the slice named, which is what a test walks one file at a time with.
    pub fn step_with(&mut self, cancellation: &Cancellation, files: usize, bytes: u64, on_file_match: &mut dyn FnMut(&Path, Vec<Value>)) -> bool {
        let Walk { source, query, searcher, max_file_size, folder_index, folder, current, finished } = self;
        let mut searched = 0;
        let mut read = 0;
        while searched < files && read < bytes {
            if *finished {
                break;
            }
            // Cancellation and the result limit end the walk the way `TextSearchManager.search` ends it: the results
            // so far are the results, and `Complete` says so.
            if cancellation.is_cancelled() || searcher.hit_limit {
                *finished = true;
                break;
            }
            let Some(walking) = current.as_mut() else {
                match query.folder_queries.get(*folder_index) {
                    Some(folder_query) => {
                        *folder = folder_query.folder.clone();
                        *current = Some(Folder::start(*source, query, folder_query));
                        *folder_index += 1;
                    }
                    None => *finished = true,
                }
                continue;
            };
            let Some(candidate) = walking.next_file(*source, *max_file_size) else {
                // This folder is walked; the next iteration starts the one after it.
                *current = None;
                continue;
            };
            searched += 1;
            read += candidate.size;
            let path = folder.join(&candidate.relative);
            let Some(text) = source.text(&path) else { continue };
            let results = searcher.results(&candidate.relative, &text);
            if results.is_empty() {
                continue;
            }
            // `TextSearchResultsCollector`: one `IFileMatch` per file, and the view's own model takes them as they
            // come (`SearchResult.add`), so a page's results arrive in the shape the ripgrep path's do.
            let mut collector = Collector::default();
            for result in results {
                collector.add(folder, result, &mut *on_file_match);
                if searcher.hit_limit {
                    break;
                }
            }
            collector.flush(&mut *on_file_match);
        }
        !*finished
    }

    /// `ITextSearchComplete` of the slices searched so far: the limit, and no warnings, which are ripgrep's to report.
    pub fn complete(&self) -> Complete {
        Complete { limit_hit: self.searcher.hit_limit, messages: Vec::new() }
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }
}

/// The folder query being walked: the query's own decision about this folder (`FolderOptions`), the test each result
/// passes (`QueryGlobTester`), and the folders listed so far.
struct Folder {
    folder: PathBuf,
    tester: QueryGlobTester,
    options: FolderOptions,
    levels: Vec<Level>,
}

/// A folder on the way down: what is left to visit in it, and the ignore files that apply inside it.
struct Level {
    entries: std::vec::IntoIter<Entry>,
    /// Relative to the walk's folder, `/`-separated; `""` for the folder itself.
    relative: String,
    ignore: Option<Arc<IgnoreFile>>,
    /// This folder, or one above it, matches an exclude pattern of the query: ripgrep does not report a file under
    /// such a folder, so the walk does not either, except for the paths an exception takes back.
    excluded: bool,
    /// The folder's names when an exclude pattern asks for them (`hasSiblingExcludeClauses`), so each entry's
    /// evaluation has its siblings without a second listing.
    siblings: Option<Arc<HashSet<String>>>,
}

/// The file the walk searches next.
struct Candidate {
    relative: String,
    size: u64,
}

impl Folder {
    fn start(source: &dyn TextSource, query: &Query, folder_query: &FolderQuery) -> Self {
        let mut folder =
            Folder { folder: folder_query.folder.clone(), tester: QueryGlobTester::new(query, folder_query), options: FolderOptions::new(query, folder_query), levels: Vec::new() };
        folder.descend(source, "", None, false);
        folder
    }

    /// Lists `relative` and pushes it, with the ignore files it adds to the chain above it. A folder that cannot be
    /// listed is pushed empty, so the walk visits it and moves on rather than failing the search.
    fn descend(&mut self, source: &dyn TextSource, relative: &str, parent: Option<Arc<IgnoreFile>>, excluded: bool) {
        let path = match relative.is_empty() {
            true => self.folder.clone(),
            false => self.folder.join(relative),
        };
        let ignore = match self.options.use_ignore_files_local {
            true => ignore_chain(source, &path, relative, parent, self.options.ignore_glob_case),
            false => None,
        };
        let mut entries = source.entries(&path).unwrap_or_default();
        // Path order, so a page streams its results in the order the view lists them, and a test reads them back.
        entries.sort_by(|one, other| one.name.cmp(&other.name));
        let siblings = self.tester.needs_siblings().then(|| Arc::new(entries.iter().map(|entry| entry.name.clone()).collect()));
        self.levels.push(Level { entries: entries.into_iter(), relative: relative.to_owned(), ignore, excluded, siblings });
    }

    /// The next file to search, descending into the folders on the way and leaving out the ones the query excludes,
    /// the ones `.gitignore` ignores and the ones over `--max-filesize`.
    fn next_file(&mut self, source: &dyn TextSource, max_file_size: Option<u64>) -> Option<Candidate> {
        loop {
            let next = match self.levels.last_mut() {
                Some(level) => level.entries.next().map(|entry| (level.relative.clone(), level.ignore.clone(), level.excluded, level.siblings.clone(), entry)),
                None => return None,
            };
            let Some((in_folder, ignore, is_parent_excluded, siblings, entry)) = next else {
                self.levels.pop();
                continue;
            };
            let relative = match in_folder.is_empty() {
                true => entry.name.clone(),
                false => format!("{in_folder}/{}", entry.name),
            };
            // `evaluateExcludeTreeEntry`: excluded when the entry or the folder above it is excluded and no exception
            // takes it back, and visited when it is not excluded or is a folder an exception could match beneath. An
            // ignore file's answer arrives as `isHidden`, which an exception overrides too.
            let is_hidden = ignore.as_ref().is_some_and(|ignore| !ignore.is_path_included_in_traversal(&format!("/{relative}"), entry.directory));
            let has_sibling = |name: &str| siblings.as_ref().is_some_and(|siblings| siblings.contains(name));
            let has_sibling: Option<&dyn Fn(&str) -> bool> = siblings.as_ref().map(|_| &has_sibling as &dyn Fn(&str) -> bool);
            let evaluation = glob::evaluate_exclude_tree_entry(
                &self.tester,
                &ExcludeTreeEntry { path: &relative, basename: Some(&entry.name), is_directory: entry.directory, is_parent_excluded, is_hidden, has_sibling },
            );
            if !evaluation.is_visited {
                continue;
            }
            if entry.directory {
                self.descend(source, &relative, ignore, evaluation.is_excluded);
                continue;
            }
            // `includedInQuerySync` over the entry: the name's own include and exclude patterns, the sibling clauses
            // asked of this folder's names rather than of another listing.
            if evaluation.is_excluded || !self.tester.included_in_query(&self.folder, &relative) {
                continue;
            }
            if max_file_size.is_some_and(|max| entry.size > max) {
                continue;
            }
            return Some(Candidate { relative, size: entry.size });
        }
    }
}

/// The ignore files of one folder, over the chain above it. ripgrep reads `.gitignore` even outside a repository
/// (`rg_args` passes `--no-require-git`), so the tree a page holds is searched by the rules it carries: the two files
/// a folder can name itself are `.gitignore` and `.ignore`. A folder's `parent` chain is `IgnoreFile`'s own, so a line
/// in a folder's file overrides the one above it, as in git.
fn ignore_chain(source: &dyn TextSource, folder: &Path, relative: &str, parent: Option<Arc<IgnoreFile>>, ignore_case: bool) -> Option<Arc<IgnoreFile>> {
    let mut chain = parent;
    for name in [".gitignore", ".ignore"] {
        let Some(contents) = source.text(&folder.join(name)) else { continue };
        // `IgnoreFile`'s paths begin with a slash and its location ends with one: the folder, relative to the root.
        let location = match relative.is_empty() {
            true => "/".to_string(),
            false => format!("/{relative}/"),
        };
        chain = Some(Arc::new(IgnoreFile::new(&contents, &location, chain, ignore_case)));
    }
    chain
}

/// The query's pattern as the engine searches it: the source `rg_args` would hand `--regexp`, or the escaped text it
/// would hand `--fixed-strings`, and the case the pattern asks for.
struct Searcher {
    matcher: regex::Regex,
    /// `is_multiline`: the pattern can match across lines (`\n`, `\r` or `\W` in its source, `isMultilineRegexSource`),
    /// so it is matched over the file rather than line by line.
    multiline: bool,
    preview: PreviewOptions,
    surrounding_context: usize,
    max_results: usize,
    /// The ranges reported so far, and whether `max_results` stopped the search (`RipgrepParser`'s `num_results` and
    /// `hit_limit`).
    count: usize,
    hit_limit: bool,
}

/// One line of matches, or one match that spans lines: the source ranges and the text the preview is cut from.
struct Found {
    /// The first and last line of the file the match is on, 0-based.
    first: usize,
    last: usize,
    ranges: Vec<SearchRange>,
    preview: String,
}

impl Searcher {
    fn new(query: &Query) -> Result<Self, String> {
        let pattern = query.content_pattern.clone().unwrap_or_default();
        let source = regex_source(&pattern);
        let matcher = regex::RegexBuilder::new(&source).case_insensitive(!pattern.is_case_sensitive).build().map_err(|error| {
            // `rgErrorMsgForDisplay` shows ripgrep's own first line, `Regex parse error: …`; the engine here is
            // `regex`, so the sentence after the colon is its own. A construct `regex` refuses - lookaround, a
            // backreference - is refused here too, by name, rather than translated into a wrong match.
            let message = error.to_string();
            match message.lines().next() {
                Some(first) => format!("Regex parse error: {first}"),
                None => "Regex parse error".to_string(),
            }
        })?;
        Ok(Searcher {
            matcher,
            multiline: pattern.is_multiline,
            preview: query.preview_options.unwrap_or(DEFAULT_PREVIEW_OPTIONS),
            surrounding_context: query.surrounding_context,
            max_results: query.max_results.unwrap_or(DEFAULT_MAX_SEARCH_RESULTS),
            count: 0,
            hit_limit: false,
        })
    }

    /// One file's results: a `Match` per line of matches (or per match across lines), the context lines around them,
    /// and the previews `text_search_match` cuts.
    fn results(&mut self, relative_path: &str, text: &str) -> Vec<TextSearchResult> {
        let found = match self.multiline {
            true => self.text_matches(text),
            false => self.line_matches(text),
        };
        let mut results: Vec<(usize, TextSearchResult)> = Vec::new();
        if self.surrounding_context > 0 {
            // `--before-context` and `--after-context`: the lines around each match that are not a match's own, in
            // file order, as `Context` results (`RipgrepParser`'s `handle_line`), 1-based line numbers.
            let lines: Vec<&str> = text.lines().collect();
            let mut matched = vec![false; lines.len()];
            for found in &found {
                for line in found.first..=found.last.min(lines.len().saturating_sub(1)) {
                    if let Some(slot) = matched.get_mut(line) {
                        *slot = true;
                    }
                }
            }
            let mut context = BTreeSet::new();
            for found in &found {
                let before = found.first.saturating_sub(self.surrounding_context)..found.first;
                let after = found.last + 1..=(found.last + self.surrounding_context).min(lines.len().saturating_sub(1));
                for line in before.chain(after) {
                    if !matched.get(line).copied().unwrap_or(true) {
                        context.insert(line);
                    }
                }
            }
            for line in context {
                let text = lines.get(line).copied().unwrap_or_default().to_string();
                results.push((line, TextSearchResult::Context { relative_path: relative_path.to_string(), text, line_number: line + 1 }));
            }
        }
        for found in found {
            let mut ranges = found.ranges;
            if self.count + ranges.len() > self.max_results {
                self.hit_limit = true;
                ranges.truncate(self.max_results - self.count);
            }
            self.count += ranges.len();
            if ranges.is_empty() {
                break;
            }
            let (preview_text, ranges) = text_search_match(&found.preview, &ranges, self.preview);
            results.push((found.first, TextSearchResult::Match { relative_path: relative_path.to_string(), preview_text, ranges }));
        }
        results.sort_by_key(|(line, _)| *line);
        results.into_iter().map(|(_, result)| result).collect()
    }

    /// The matches of a pattern that cannot cross a line: each line is its own haystack, so `^` and `$` are its ends,
    /// which is what one ripgrep line is.
    fn line_matches(&self, text: &str) -> Vec<Found> {
        let mut found = Vec::new();
        for (line_number, line) in text.lines().enumerate() {
            let ranges: Vec<SearchRange> = self
                .matcher
                .find_iter(line)
                .map(|matched| SearchRange {
                    start_line: line_number,
                    start_column: utf16_len(&line[..matched.start()]),
                    end_line: line_number,
                    end_column: utf16_len(&line[..matched.end()]),
                })
                .collect();
            if !ranges.is_empty() {
                found.push(Found { first: line_number, last: line_number, ranges, preview: line.to_string() });
            }
        }
        found
    }

    /// The matches of a pattern that can cross a line: the file is one haystack, so `^` and `$` are its ends, as
    /// `--multiline` has them, and each match is one result over the lines it spans.
    fn text_matches(&self, text: &str) -> Vec<Found> {
        let starts = line_starts(text);
        let mut found = Vec::new();
        for matched in self.matcher.find_iter(text) {
            let (first, start_column) = position(&starts, text, matched.start());
            let (last, end_column) = position(&starts, text, matched.end());
            let preview = lines_between(text, &starts, first, last);
            found.push(Found { first, last, ranges: vec![SearchRange { start_line: first, start_column, end_line: last, end_column }], preview });
        }
        found
    }
}

/// `rg_args`' pattern, without ripgrep.
fn regex_source(pattern: &PatternInfo) -> String {
    let mut source = pattern.pattern.clone();
    let mut is_reg_exp = pattern.is_reg_exp;
    if pattern.is_multiline && !is_reg_exp {
        source = escape_reg_exp_characters(&source);
        is_reg_exp = true;
    }
    if is_reg_exp {
        source = unicode_escapes_to_pcre2(&source);
    }
    if pattern.is_word_match {
        whole_word_regexp(&source, is_reg_exp)
    } else if is_reg_exp {
        fix_newline(&fix_regex_newline(&source))
    } else {
        escape_reg_exp_characters(&source)
    }
}

/// The byte offset each line of `text` starts at.
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(index, _)| index + 1));
    starts
}

/// A byte offset as ripgrep counts a position: the 0-based line it is on, and the UTF-16 column within that line, which
/// is what the view's ranges are in.
fn position(starts: &[usize], text: &str, offset: usize) -> (usize, usize) {
    let line = starts.partition_point(|start| *start <= offset).saturating_sub(1);
    (line, utf16_len(&text[starts[line]..offset]))
}

/// The text of the lines `first` to `last`, without the line ending after the last one: ripgrep's `lines` field for a
/// match that spans lines.
fn lines_between(text: &str, starts: &[usize], first: usize, last: usize) -> String {
    let start = starts[first];
    let end = match starts.get(last + 1) {
        Some(next) => *next,
        None => text.len(),
    };
    let lines = &text[start..end];
    lines.strip_suffix('\n').map(|lines| lines.strip_suffix('\r').unwrap_or(lines)).unwrap_or(lines).to_string()
}

#[cfg(test)]
mod tests;
