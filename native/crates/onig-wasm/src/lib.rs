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
//! - Oniguruma's `\K` and variable-length lookbehind do not exist; a grammar that needs them loses those rules and keeps the rest. Oniguruma's `\G` does exist: no `regex` anchor says "where the search started", so the escape is dropped when the pattern is compiled and every match is checked against the offset it was searched from - the same thing `(^|\G)` means in a TextMate grammar, where a rule starts at the line's start and carries on from where the last match ended.
//! - A name belongs to one group. Oniguruma lets two groups share a name and `foreach_name` reports them together; `regex` rejects the pattern, so a grammar that names two groups the same loses its `group_index` lookup rather than getting one of the two.
//! - An escaped `<` or `>` is the character, as Oniguruma and JavaScript's `RegExp` read it. `regex` rejects those two escapes inside a character class ("invalid escape sequence found in character class"), and it reads them as the characters everywhere else, so `translated` drops the backslash and the pattern means the same thing in both dialects. `crates/app/src/editor/in_place_replace.rs`'s `DEFAULT_WORD_REGEXP` - wordHelper.ts's own, which escapes every separator - needs it: without it the workbench traps the moment any file opens.
//!
//! What is absent besides the dialect: the rest of `onig`'s surface, which is everything the port's call sites do not use. A call site that needs one of those methods fails to compile here rather than quietly doing something else.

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
    /// The pattern carries Oniguruma's `\G`, which no `regex` anchor spells: the match has to begin exactly where the
    /// search did. The pattern is compiled without the escape and every match is checked against that, which is what
    /// `\G` means - `(^|\G)` in a TextMate grammar starts a line's rule at the line's start and continues it at the
    /// position the last match ended.
    at_search_start: bool,
}

impl Regex {
    /// Whether a match starting at `at` is a match at all: everything starts anywhere, except a `\G` pattern, which
    /// starts where the search did.
    fn starts_here(&self, at: usize, search_start: usize) -> bool {
        !self.at_search_start || at == search_start
    }
}

/// The pattern as `regex` reads it: `\<` and `\>` are the characters themselves, which is what Oniguruma and
/// JavaScript's `RegExp` make of them and the one escape the two dialects disagree on inside a character class
/// (`[^\<\>]` is a valid Oniguruma class and an invalid `regex` one). Escapes are consumed in pairs, so the
/// `\\` of a literal backslash is left alone.
fn translated(pattern: &str) -> (String, bool) {
    let mut out = String::with_capacity(pattern.len());
    let mut at_search_start = false;
    let mut chars = pattern.chars();
    while let Some(next) = chars.next() {
        if next != '\\' {
            out.push(next);
            continue;
        }
        match chars.next() {
            Some(angle @ ('<' | '>')) => out.push(angle),
            // `\G` is checked against the search start instead, and leaving the escape in would fail to compile.
            Some('G') => at_search_start = true,
            Some(escape) => {
                out.push('\\');
                out.push(escape);
            }
            None => out.push('\\'),
        }
    }
    (out, at_search_start)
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
        let (source, at_search_start) = translated(pattern);
        let source = if flags.is_empty() {
            source
        } else {
            format!("(?{flags}){source}")
        };
        regex::Regex::new(&source)
            .map(|inner| Regex { inner, at_search_start })
            .map_err(|error| Error(error.to_string()))
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.inner.is_match(text)
    }

    /// `onig::Regex::find`: the match's byte range; the call sites only ask whether there is one.
    pub fn find(&self, text: &str) -> Option<(usize, usize)> {
        self.inner.find(text).filter(|found| self.starts_here(found.start(), 0)).map(|found| (found.start(), found.end()))
    }

    /// `onig::Regex::find_iter`: one `(start, end)` pair per match, which
    /// `editor/auto_indent.rs` and the snippet transform destructure.
    pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> FindMatches<'r, 't> {
        FindMatches { iter: self.inner.find_iter(text) }
    }

    pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        let found = self.inner.captures(text)?;
        if !self.starts_here(found.get(0)?.start(), 0) {
            return None;
        }
        captured(text, Some(&found))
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
        if !self.starts_here(whole.start(), start) {
            return None;
        }
        if let Some(region) = region {
            region.positions.clear();
            region.positions.extend((0..found.len()).map(|group| {
                found.get(group).map(|found| (found.start(), found.end()))
            }));
        }
        Some(whole.end())
    }

    /// `onig::Regex::replace` and `replace_all`: an owned string, as Oniguruma's is, because
    /// `brackets.rs` returns it from `strip` and the snippet transform stores it.
    pub fn replace<'t, R: Replacer>(&self, text: &'t str, replace: R) -> String {
        self.inner.replacen(text, 1, |found: &regex::Captures<'_>| replaced(text, found, &replace)).into_owned()
    }

    pub fn replace_all<'t, R: Replacer>(&self, text: &'t str, replace: R) -> String {
        self.inner.replacen(text, 0, |found: &regex::Captures<'_>| replaced(text, found, &replace)).into_owned()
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

    /// `onig::Regex::foreach_name`: `f` for each name and the group indices it labels, until it
    /// returns `false`. `0` when every name was visited, `-1` when the callback stopped it -
    /// Oniguruma's own return value, which `editor/section_headers.rs` ignores.
    pub fn foreach_name<F>(&self, mut f: F) -> i32
    where
        F: FnMut(&str, &[u32]) -> bool,
    {
        let mut names: Vec<(&str, Vec<u32>)> = Vec::new();
        for (index, name) in self.inner.capture_names().enumerate() {
            let Some(name) = name else { continue };
            match names.iter_mut().find(|(known, _)| *known == name) {
                Some((_, indices)) => indices.push(index as u32),
                None => names.push((name, vec![index as u32])),
            }
        }
        for (name, indices) in &names {
            if !f(name, indices) {
                return -1;
            }
        }
        0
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

/// `onig::FindMatches`: one `(start, end)` pair per match.
pub struct FindMatches<'r, 't> {
    iter: regex::Matches<'r, 't>,
}

impl Iterator for FindMatches<'_, '_> {
    type Item = (usize, usize);
    fn next(&mut self) -> Option<(usize, usize)> {
        self.iter.next().map(|found| (found.start(), found.end()))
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
    fn g_anchors_a_match_at_the_search_start() {
        let regex = Regex::with_options(r"(^|\G)([0-9]+)", RegexOptions::REGEX_OPTION_CAPTURE_GROUP, Syntax::default()).unwrap();
        let mut region = Region::new();
        let mut search = |from| regex.search_with_options("12 ab 34", from, 10, SearchOptions::SEARCH_OPTION_NONE, Some(&mut region));
        // From the line's start `(^|\G)` is the line's start, and the match is the first number.
        assert_eq!(search(0), Some(2));
        // From 6 - where the last match of a `while` clause would have ended - the pattern matches there.
        assert_eq!(search(6), Some(8));
        // From 3 it matches nothing: `\G` is where the search started, not wherever a number happens to be.
        assert_eq!(search(3), None);
    }

    #[test]
    fn g_is_not_a_match_later_in_the_text() {
        let regex = Regex::new(r"\G[0-9]").unwrap();
        assert_eq!(regex.find("1"), Some((0, 1)));
        assert_eq!(regex.find("a1"), None);
        assert_eq!(regex.captures("a1").map(|captures| captures.pos(0)), None);
    }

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
    fn find_iter_yields_the_same_pairs() {
        let regex = Regex::new(r"\d+").unwrap();
        let found: Vec<(usize, usize)> = regex.find_iter("a12b2").collect();
        assert_eq!(found, vec![(1, 3), (4, 5)]);
        let regex = Regex::new(r"\b").unwrap();
        assert_eq!(regex.find_iter("test string").collect::<Vec<_>>(), vec![(0, 0), (4, 4), (5, 5), (11, 11)]);
    }

    #[test]
    fn foreach_name_reports_each_name_with_its_groups() {
        let regex = Regex::new("(?<foo>he)(?<bar>l+)(o)").unwrap();
        let mut names = Vec::new();
        let status = regex.foreach_name(|name, groups| {
            names.push((name.to_owned(), groups.to_vec()));
            true
        });
        assert_eq!(status, 0);
        assert_eq!(names, vec![("foo".to_owned(), vec![1u32]), ("bar".to_owned(), vec![2u32])]);
        assert_eq!(Regex::new("(he)(l+)(o)").unwrap().foreach_name(|_, _| true), 0);
    }

    #[test]
    fn foreach_name_stops_when_the_callback_says_so() {
        let regex = Regex::new("(?<foo>he)(?<bar>l+)").unwrap();
        let mut seen = Vec::new();
        let status = regex.foreach_name(|name, _| {
            seen.push(name.to_owned());
            name != "bar"
        });
        assert_eq!(status, -1);
        assert_eq!(seen, vec!["foo".to_owned(), "bar".to_owned()]);
    }

    #[test]
    fn a_name_on_two_groups_is_absent_rather_than_wrong() {
        assert!(Regex::new("(?<bar>l+)(?<bar>o)").is_err());
    }

    #[test]
    fn replace_takes_a_literal_or_the_captures_and_is_owned() {
        let regex = Regex::new(r"(\w+)=(\w+)").unwrap();
        let literal: String = regex.replace_all("a=1 b=2", "<pair>");
        assert_eq!(literal, "<pair> <pair>");
        assert_eq!(regex.replace("a=1 b=2", "<pair>"), "<pair> b=2");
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

    /// The pattern `crates/app/src/editor/in_place_replace.rs` builds when a file opens: JavaScript reads every
    /// escaped separator as itself and so does Oniguruma, and only `\<` and `\>` are refused by `regex`.
    #[test]
    fn an_escaped_angle_bracket_is_the_character() {
        let word = r#"(-?\d*\.\d\w*)|([^\`\~\!\@\#\$\%\^\&\*\(\)\-\=\+\[\{\]\}\\\|\;\:\'\"\,\.\<\>\/\?\s]+)"#;
        let regex = Regex::new(word).expect("wordHelper.ts's own pattern compiles");
        assert_eq!(regex.find("a<b"), Some((0, 1)));
        assert_eq!(regex.find("<"), None);
        // Only the angle brackets lose their backslash; a literal one keeps both.
        assert_eq!(translated(r"\\"), (r"\\".to_string(), false));
        assert_eq!(translated(r"\<"), ("<".to_string(), false));
    }
}
