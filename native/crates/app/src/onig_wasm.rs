//! Oniguruma's API, over the `regex` crate, for the wasm build.
//!
//! The port matches text with Oniguruma everywhere - auto-indent, folding, section headers, snippet
//! transforms, document colours, the find engine - because that is the engine upstream's TextMate and
//! JavaScript-compatible patterns are written for. A browser cannot load a C regex engine, so this
//! module gives those call sites the subset of `onig` they use, implemented on `regex`, which is
//! already a dependency of `app`.
//!
//! It is a shim, not a port: the names, the shapes and the error type match `onig` so the call sites
//! do not change, and the dialect does not. What differs, honestly:
//!
//! - Lookaround and backreferences are not in `regex`. A pattern using them fails to compile, and the
//!   call site gets the same `None`/`Err` it would get from a malformed pattern, so a feature that
//!   needs them is silently absent rather than silently wrong.
//! - `Syntax` selects an Oniguruma dialect and has no meaning here; it is accepted and ignored, which
//!   keeps the call sites identical.
//! - `RegexOptions` are translated to inline flags (`(?i)`, `(?m)`), and `NEGATE_SINGLELINE` is the
//!   default in `regex` so it maps to nothing.
//!
//! The native build keeps using `onig` itself; this file is compiled only for wasm.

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

/// `onig::Syntax`: which dialect a pattern is written in. Accepted and ignored - `regex` has one
/// dialect, and the call sites only ever ask for Perl-like syntax.
#[derive(Clone, Copy, Debug, Default)]
pub struct Syntax(u8);

impl Syntax {
    pub fn default() -> Syntax {
        Syntax(0)
    }
    pub fn perl_ng() -> Syntax {
        Syntax(1)
    }
    pub fn ruby() -> Syntax {
        Syntax(2)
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

    pub fn at(&self, index: usize) -> Option<Match<'t>> {
        let (start, end) = (*self.starts.get(index)?, *self.ends.get(index)?);
        Some(Match { text: self.text, start: start?, end: end? })
    }

    pub fn iter(&self) -> impl Iterator<Item = Option<Match<'t>>> + '_ {
        (0..self.len()).map(move |index| self.at(index))
    }

    pub fn name(&self, _name: &str) -> Option<Match<'t>> {
        None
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

    pub fn find<'t>(&self, text: &'t str) -> Option<Match<'t>> {
        self.inner.find(text).map(|found| Match {
            text,
            start: found.start(),
            end: found.end(),
        })
    }

    pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> FindMatches<'r, 't> {
        FindMatches {
            text,
            iter: self.inner.find_iter(text),
        }
    }

    pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        self.inner.captures(text).map(|captures| {
            let mut starts = Vec::with_capacity(captures.len());
            let mut ends = Vec::with_capacity(captures.len());
            for group in 0..captures.len() {
                let span = captures.get(group).map(|found| (found.start(), found.end()));
                starts.push(span.map(|(start, _)| start));
                ends.push(span.map(|(_, end)| end));
            }
            Captures { text, starts, ends }
        })
    }

    pub fn captures_iter<'r, 't>(&'r self, text: &'t str) -> CapturesMatches<'r, 't> {
        CapturesMatches {
            text,
            regex: &self.inner,
            iter: self.inner.captures_iter(text),
        }
    }

    pub fn replace<'t, R: AsRef<str>>(&self, text: &'t str, replace: R) -> Cow<'t, str> {
        self.inner.replace(text, replace.as_ref())
    }

    pub fn replace_all<'t, R: AsRef<str>>(&self, text: &'t str, replace: R) -> Cow<'t, str> {
        self.inner.replace_all(text, replace.as_ref())
    }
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
    regex: &'r regex::Regex,
    iter: regex::CaptureMatches<'r, 't>,
}

impl<'t> Iterator for CapturesMatches<'_, 't> {
    type Item = Captures<'t>;
    fn next(&mut self) -> Option<Captures<'t>> {
        let found = self.iter.next()?;
        let mut starts = Vec::with_capacity(found.len());
        let mut ends = Vec::with_capacity(found.len());
        for group in 0..found.len() {
            let span = found.get(group).map(|m| (m.start(), m.end()));
            starts.push(span.map(|(start, _)| start));
            ends.push(span.map(|(_, end)| end));
        }
        let _ = self.regex;
        Some(Captures { text: self.text, starts, ends })
    }
}
