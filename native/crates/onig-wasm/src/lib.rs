//! Oniguruma's API, over the `regex` crate, for the wasm build.
//!
//! The port matches text with Oniguruma everywhere - auto-indent, folding, section headers, snippet transforms, document colours, the find engine, and the scope and rule matchers of `crates/textmate` - because that is the engine upstream's TextMate and JavaScript-compatible patterns are written for. A browser cannot load a C regex engine: `onig_sys` builds Oniguruma from C sources and needs libc headers, and `vscode-oniguruma`'s `onig.wasm` is an emscripten build the page loads as a peer rather than something cargo links (`web/decisions.md`).
//!
//! So this crate is a second implementation of the *dependency*, not of the call sites: a crate package named `onig-wasm` that each crate aliases to `onig` for `cfg(target_family = "wasm")` in its own `Cargo.toml`. `use onig::{...}` then resolves to Oniguruma natively and to this on wasm, and not one line of calling code is cfg'd.
//!
//! It is a shim, not a port. The names, the shapes and the error type match `onig` so the call sites do not change, and the dialect does not. What differs, honestly:
//!
//! - Lookaround and backreferences are not in `regex`. A pattern using them fails to compile, and the call site gets the same `None`/`Err` it would get from a malformed pattern, so a feature that needs them is absent rather than wrong.
//! - `Syntax` selects an Oniguruma dialect and has no meaning here; it is accepted and ignored, which keeps the call sites identical.
//! - `RegexOptions` are translated to inline flags (`(?i)`, `(?m)`); `NEGATE_SINGLELINE` is `regex`'s default and maps to nothing.
//! - Oniguruma's `\G`, `\K` and variable-length lookbehind do not exist; a grammar that needs them loses those rules and keeps the rest.

use std::borrow::Cow;
use std::fmt;

/// `onig::RegexOptions`, as the named constants the call sites use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RegexOptions(u32);

impl RegexOptions {
    pub const REGEX_OPTION_NONE: RegexOptions = RegexOptions(0);
    pub const REGEX_OPTION_IGNORECASE: RegexOptions = RegexOptions(1);
    pub const REGEX_OPTION_MULTILINE: RegexOptions = RegexOptions(2);
    pub const REGEX_OPTION_NEGATE_SINGLELINE: RegexOptions = RegexOptions(4);
    pub const REGEX_OPTION_CAPTURE_GROUP: RegexOptions = RegexOptions(8);

    fn contains(self, other: RegexOptions) -> bool {
        self.0 & other.0 != 0
    }
}

impl std::ops::BitOr for RegexOptions {
    type Output = RegexOptions;
    fn bitor(self, other: RegexOptions) -> RegexOptions {
        RegexOptions(self.0 | other.0)
    }
}

impl std::ops::BitOrAssign for RegexOptions {
    fn bitor_assign(&mut self, other: RegexOptions) {
        self.0 |= other.0;
    }
}

/// `onig::SearchOptions`: accepted and ignored - `regex` has no anchor at the start of the search
/// range, and every call site asks for the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SearchOptions;

impl SearchOptions {
    pub const SEARCH_OPTION_NONE: SearchOptions = SearchOptions;
}

/// `onig::Syntax`: which dialect a pattern is written in. Accepted and ignored - `regex` has one
/// dialect, and the call sites only ever ask for Perl-like syntax.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Syntax;

impl Syntax {
    pub fn default() -> Syntax {
        Syntax
    }
    pub fn perl_ng() -> Syntax {
        Syntax
    }
    pub fn ruby() -> Syntax {
        Syntax
    }
}

/// `onig::Error`: the pattern did not compile.
#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// A match, borrowing the text it matched.
#[derive(Clone, Copy, Debug)]
pub struct Match<'t> {
    text: &'t str,
    start: usize,
    end: usize,
}

impl<'t> Match<'t> {
    pub fn start(&self) -> usize {
        self.start
    }
    pub fn end(&self) -> usize {
        self.end
    }
    pub fn range(&self) -> std::ops::Range<usize> {
        self.start..self.end
    }
    pub fn as_str(&self) -> &'t str {
        &self.text[self.start..self.end]
    }
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

impl std::ops::Index<usize> for Match<'_> {
    type Output = str;
    fn index(&self, index: usize) -> &str {
        match index {
            0 => self.as_str(),
            _ => panic!("no group {}", index),
        }
    }
}

/// `onig::Captures`: the groups of one match. `at` is `None` for a group the pattern did not take.
#[derive(Clone, Debug)]
pub struct Captures<'t> {
    text: &'t str,
    starts: Vec<Option<usize>>,
    ends: Vec<Option<usize>>,
}

impl<'t> Captures<'t> {
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// `onig::Captures::at`: the group's text, which is what every call site reads it as -
    /// `unwrap_or("")`, `trim().parse()`, a `Vec<&str>`.
    pub fn at(&self, index: usize) -> Option<&'t str> {
        self.pos(index).map(|(start, end)| &self.text[start..end])
    }

    /// `onig::Captures::pos`: the group's byte range, the pair `Regions` are read from.
    pub fn pos(&self, index: usize) -> Option<(usize, usize)> {
        let (start, end) = (*self.starts.get(index)?, *self.ends.get(index)?);
        Some((start?, end?))
    }

    pub fn name(&self, _name: &str) -> Option<&'t str> {
        None
    }
}

/// `onig::Region`: the group positions of the last search, filled by `search_with_options`.
///
/// Oniguruma resizes the region to the pattern's group count on every search, and the call site in
/// `crates/textmate`'s `Scanner::search` takes `region.len()` as "one entry per group", so the same
/// holds here: a region holds group 0 and every capture group, `pos` is `None` for a group the match
/// did not take.
#[derive(Clone, Debug, Default)]
pub struct Region {
    positions: Vec<Option<(usize, usize)>>,
}

impl Region {
    pub fn new() -> Region {
        Region { positions: Vec::new() }
    }

    pub fn clear(&mut self) {
        self.positions.clear();
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    pub fn pos(&self, index: usize) -> Option<(usize, usize)> {
        self.positions.get(index).copied().flatten()
    }
}

/// `onig::Regex`.
pub struct Regex {
    inner: regex::Regex,
}

impl Regex {
    pub fn new(pattern: &str) -> Result<Regex, Error> {
        Self::with_options(pattern, RegexOptions::REGEX_OPTION_NONE, Syntax::default())
    }

    pub fn with_options(
        pattern: &str,
        options: RegexOptions,
        _syntax: Syntax,
    ) -> Result<Regex, Error> {
        let mut flags = String::new();
        if options.contains(RegexOptions::REGEX_OPTION_IGNORECASE) {
            flags.push('i');
        }
        if options.contains(RegexOptions::REGEX_OPTION_MULTILINE) {
            flags.push('m');
        }
        let source = if flags.is_empty() {
            pattern.to_string()
        } else {
            format!("(?{flags}){pattern}")
        };
        regex::Regex::new(&source)
            .map(|inner| Regex { inner })
            .map_err(|error| Error(error.to_string()))
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.inner.is_match(text)
    }

    /// `onig::Regex::find`: the match's byte range, which `brackets.rs` destructures as a pair.
    pub fn find(&self, text: &str) -> Option<(usize, usize)> {
        self.inner.find(text).map(|found| (found.start(), found.end()))
    }

    pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> FindMatches<'r, 't> {
        FindMatches {
            text,
            iter: self.inner.find_iter(text),
        }
    }

    pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        captured(text, self.inner.captures(text).as_ref())
    }

    pub fn captures_iter<'r, 't>(&'r self, text: &'t str) -> CapturesMatches<'r, 't> {
        CapturesMatches {
            text,
            iter: self.inner.captures_iter(text),
        }
    }

    /// `onig::Regex::search_with_options`: the leftmost match at or after `from` and ending within
    /// `to`, with every group's span in `region`. The return value is the end of the match, as
    /// Oniguruma's is; `crates/textmate` only checks that it found one.
    pub fn search_with_options(
        &self,
        text: &str,
        from: usize,
        to: usize,
        _options: SearchOptions,
        region: Option<&mut Region>,
    ) -> Option<usize> {
        let end = to.min(text.len());
        let haystack = text.get(..end)?;
        let start = from.min(haystack.len());
        if !haystack.is_char_boundary(start) {
            return None;
        }
        let found = self.inner.captures_at(haystack, start)?;
        let whole = found.get(0)?;
        if let Some(region) = region {
            region.positions.clear();
            region.positions.extend((0..found.len()).map(|group| {
                found.get(group).map(|found| (found.start(), found.end()))
            }));
        }
        Some(whole.end())
    }

    pub fn replace<'t, R: Replacer>(&self, text: &'t str, replace: R) -> Cow<'t, str> {
        self.inner.replace(text, |found: &regex::Captures<'_>| replaced(text, found, &replace))
    }

    pub fn replace_all<'t, R: Replacer>(&self, text: &'t str, replace: R) -> Cow<'t, str> {
        self.inner.replace_all(text, |found: &regex::Captures<'_>| replaced(text, found, &replace))
    }

    /// `onig::Regex::match_with_options`: the leftmost match at or after `from`, as the position its
    /// end falls at. `snippets/anchors.rs` uses the return value as a length into a char table, so
    /// the value is Oniguruma's own - the end offset within the text it was given - and not a
    /// reinterpretation of it.
    pub fn match_with_options(
        &self,
        text: &str,
        from: usize,
        _options: SearchOptions,
        region: Option<&mut Region>,
    ) -> Option<usize> {
        self.search_with_options(text, from, text.len(), SearchOptions::SEARCH_OPTION_NONE, region)
    }
}

/// `onig::Replacer`: what `replace` and `replace_all` accept in place of the match - a literal, or a
/// function of the captures, which is what `editor/snippet/transform.rs` passes.
pub trait Replacer {
    fn replace(&self, captures: &Captures<'_>, out: &mut String);
}

impl Replacer for &str {
    fn replace(&self, _captures: &Captures<'_>, out: &mut String) {
        out.push_str(self);
    }
}

impl Replacer for String {
    fn replace(&self, _captures: &Captures<'_>, out: &mut String) {
        out.push_str(self);
    }
}

impl Replacer for &String {
    fn replace(&self, _captures: &Captures<'_>, out: &mut String) {
        out.push_str(self);
    }
}

impl<F> Replacer for F
where
    F: for<'a, 't> Fn(&'a Captures<'t>) -> String,
{
    fn replace(&self, captures: &Captures<'_>, out: &mut String) {
        out.push_str(&self(captures));
    }
}

fn replaced<'t, R: Replacer>(text: &'t str, found: &regex::Captures<'_>, replace: &R) -> String {
    let mut out = String::new();
    match captured(text, Some(found)) {
        Some(captures) => replace.replace(&captures, &mut out),
        None => out.push_str(&text[found.get(0).map_or(0..0, |whole| whole.start()..whole.end())]),
    }
    out
}

fn captured<'t>(text: &'t str, found: Option<&regex::Captures<'_>>) -> Option<Captures<'t>> {
    let found = found?;
    let mut starts = Vec::with_capacity(found.len());
    let mut ends = Vec::with_capacity(found.len());
    for group in 0..found.len() {
        let span = found.get(group).map(|found| (found.start(), found.end()));
        starts.push(span.map(|(start, _)| start));
        ends.push(span.map(|(_, end)| end));
    }
    Some(Captures { text, starts, ends })
}

/// `onig::FindMatches`.
pub struct FindMatches<'r, 't> {
    text: &'t str,
    iter: regex::Matches<'r, 't>,
}

impl<'t> Iterator for FindMatches<'_, 't> {
    type Item = Match<'t>;
    fn next(&mut self) -> Option<Match<'t>> {
        self.iter.next().map(|found| Match {
            text: self.text,
            start: found.start(),
            end: found.end(),
        })
    }
}

/// `onig::CapturesMatches`.
pub struct CapturesMatches<'r, 't> {
    text: &'t str,
    iter: regex::CaptureMatches<'r, 't>,
}

impl<'t> Iterator for CapturesMatches<'_, 't> {
    type Item = Captures<'t>;
    fn next(&mut self) -> Option<Captures<'t>> {
        let found = self.iter.next()?;
        captured(self.text, Some(&found))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_become_inline_flags() {
        let regex = Regex::with_options("abc", RegexOptions::REGEX_OPTION_IGNORECASE, Syntax::default()).unwrap();
        assert!(regex.is_match("ABC"));
    }

    #[test]
    fn both_engines_read_a_textmate_style_rule() {
        let regex = Regex::with_options(r#"\b(fn|let)\s+(\w+)"#, RegexOptions::REGEX_OPTION_CAPTURE_GROUP, Syntax::default()).unwrap();
        let captures = regex.captures("    fn main").unwrap();
        assert_eq!(captures.pos(0), Some((4, 11)));
        assert_eq!(captures.pos(1), Some((4, 6)));
        assert_eq!(captures.at(0), Some("fn main"));
        assert_eq!(captures.at(1), Some("fn"));
        assert_eq!(captures.at(2), Some("main"));
    }

    #[test]
    fn find_is_the_pair_the_call_sites_destructure() {
        let regex = Regex::new(r"\w+").unwrap();
        assert_eq!(regex.find("ab cd"), Some((0, 2)));
        assert_eq!(regex.find("	tab"), Some((1, 4)));
    }

    #[test]
    fn replace_takes_a_literal_or_the_captures() {
        let regex = Regex::new(r"(\w+)=(\w+)").unwrap();
        assert_eq!(regex.replace_all("a=1 b=2", "<pair>"), "<pair> <pair>");
        assert_eq!(regex.replace_all("a=1", |captures: &Captures| format!("{}:{}", captures.at(2).unwrap_or_default(), captures.at(1).unwrap_or_default())), "1:a");
    }

    #[test]
    fn a_search_fills_the_region_and_returns_its_end() {
        let regex = Regex::new(r#"(\w+)=(\w+)"#).unwrap();
        let mut region = Region::new();
        let end = regex.search_with_options("a=1 b=2", 0, 7, SearchOptions::SEARCH_OPTION_NONE, Some(&mut region));
        assert_eq!(end, Some(3));
        assert_eq!(region.len(), 3);
        assert_eq!(region.pos(0), Some((0, 3)));
        assert_eq!(region.pos(1), Some((0, 1)));
        assert_eq!(region.pos(2), Some((2, 3)));
    }

    #[test]
    fn a_search_to_the_bound_excludes_a_match_past_it() {
        let regex = Regex::new("b").unwrap();
        assert_eq!(regex.search_with_options("ab", 0, 2, SearchOptions::SEARCH_OPTION_NONE, None), Some(2));
        assert_eq!(regex.search_with_options("ab", 0, 1, SearchOptions::SEARCH_OPTION_NONE, None), None);
    }

    #[test]
    fn lookaround_is_absent_rather_than_wrong() {
        assert!(Regex::new(r"(?<=fn )main").is_err());
    }
}
