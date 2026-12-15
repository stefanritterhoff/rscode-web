//! Oniguruma's API, over the `regex` crate, for the wasm build.
//!
//! The port matches text with Oniguruma everywhere - auto-indent, folding, section headers, snippet transforms, document colours, the find engine, and the scope and rule matchers of `crates/textmate` - because that is the engine upstream's TextMate and JavaScript-compatible patterns are written for. A browser cannot load a C regex engine: `onig_sys` builds Oniguruma from C sources and needs libc headers, and `vscode-oniguruma`'s `onig.wasm` is an emscripten build the page loads as a peer rather than something cargo links (`web/decisions.md`).
//!
//! So this crate is a second implementation of the *dependency*, not of the call sites: a crate package named `onig-wasm` that each crate aliases to `onig` for `cfg(target_family = "wasm")` in its own `Cargo.toml`. `use onig::{...}` then resolves to Oniguruma natively and to this on wasm, and not one line of calling code is cfg'd.
//!
//! It is a shim, not a port. The names, the shapes and the error type match `onig` so the call sites do not change, and the dialect mostly does not. What differs, honestly:
//!
//! - A pattern `regex` can express runs on `regex`, at its speed, after [`translated`] spells the places the two dialects disagree the way `regex` reads them.
//! - A pattern it cannot express answers `Err` with the construct named by [`engine`], never `Ok` with a match that is not Oniguruma's and never a panic. That is `crates/textmate`'s `Scanner::new` report-then-drop contract: the rule is absent and the rest of the grammar tokenizes. Over the 55 built-in extensions' grammars - 83 files, 17,383 `match`/`begin`/`end`/`while`/`patterns` regexes - the constructs refused are lookaround (13,469 patterns of 71 grammars), a possessive quantifier (1,673 of 34), an atomic group (516 of 24), a backreference (442 of 35), a subexpression call `\g<..>` (248 of 18), `\Z` (629 of 5), `\K` (2), a conditional (3), the absent operator (2), `\X` (0) and `\z` (11 of 8, which `rule.rs` rewrites into a lookbehind before it is compiled). `cargo test -p onig-wasm --test inventory` counts them against the checkout.
//! - `\G` is honoured approximately: `regex` has no anchor for "where the search started", so the escape is dropped at compile time and every match is checked against the offset it was searched from. That is what `(^|\G)` means in a grammar (1,291 patterns of 49 grammars); what it is not is Oniguruma's rule that a branch *other* than `\G` may match further along the line.
//! - `^` and `$` are the start and end of a *line*, as Oniguruma's are by default, which `regex` spells as `(?m:^)` and `(?m:$)` - `regex`'s own `$` is the end of the text and never reaches the end of the line `grammar.rs` hands it.
//! - `REGEX_OPTION_MULTILINE` is Oniguruma's "`.` matches a newline", which is `regex`'s `s` rather than its `m`; `Syntax` and `REGEX_OPTION_CAPTURE_GROUP` are accepted and ignored, because `regex` has one dialect and captures every group.
//! - `\h`, `\R`, `\Q..\E`, an octal escape, `\p{^Sc}`, `\p{Cntrl}`, `\p{Surrogate}` and `\p{Alpha}` are translated to the syntax `regex` has for the same set.
//! - An escaped `<` or `>` is the character, as Oniguruma and JavaScript's `RegExp` read it - the one place this crate deliberately answers something other than Oniguruma, because `crates/app/src/editor/in_place_replace.rs` needs VS Code's own `wordHelper.ts` read that way and no built-in grammar uses either escape.
//! - A name belongs to one group: `regex` refuses a pattern that puts two groups on one name, so a grammar that does loses its `group_index` lookup rather than getting one of the two.
//!
//! What is absent besides the dialect: the rest of `onig`'s surface, which is everything the port's call sites do not use. A call site that needs one of those methods fails to compile here rather than quietly doing something else.
mod engine;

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
    positions: Vec<Option<(usize, usize)>>,
}

impl<'t> Captures<'t> {
    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// `onig::Captures::at`: the group's text, which is what every call site reads it as -
    /// `unwrap_or("")`, `trim().parse()`, a `Vec<&str>`.
    pub fn at(&self, index: usize) -> Option<&'t str> {
        self.pos(index).map(|(start, end)| &self.text[start..end])
    }

    /// `onig::Captures::pos`: the group's byte range, the pair `Regions` are read from.
    pub fn pos(&self, index: usize) -> Option<(usize, usize)> {
        self.positions.get(index).copied().flatten()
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

/// `onig::Regex`: the `regex` crate's engine, with the places the two dialects spell the same thing differently
/// translated in [`translated`], and the constructs `regex` has no syntax for refused by name in [`engine`].
pub struct Regex {
    inner: regex::Regex,
    /// The pattern carries Oniguruma's `\G`, which no `regex` anchor spells: the match has to begin exactly where the
    /// search did. The pattern is compiled without the escape and every match is checked against that, which is what
    /// `\G` means in the shape a grammar uses it - `(^|\G)` starts a rule at the line's start and continues it where
    /// the last match ended. It is an approximation and it is recorded as one: Oniguruma asserts `\G` at the search
    /// start and lets the *other* branches of an alternation match anywhere, where this check makes the whole pattern
    /// start there. The 1,291 patterns of 49 grammars that use `\G` are 137 of them in `latex`, 127 in `cpp`, 246 in
    /// `yaml`, 266 in `markdown`; `rust`, `javascript` and `typescript` use none.
    at_search_start: bool,
}

/// One match: the whole span and every group's, group 0 first - the shape `onig::Region` carries.
#[derive(Clone, Debug, Default)]
struct Found {
    positions: Vec<Option<(usize, usize)>>,
}

impl Found {
    fn span(&self) -> (usize, usize) {
        self.positions[0].expect("group 0 is the match")
    }
}

impl Regex {
    pub fn new(pattern: &str) -> Result<Regex, Error> {
        Self::with_options(pattern, RegexOptions::REGEX_OPTION_NONE, Syntax::default())
    }

    pub fn with_options(pattern: &str, options: RegexOptions, _syntax: Syntax) -> Result<Regex, Error> {
        let ignore_case = options.contains(RegexOptions::REGEX_OPTION_IGNORECASE);
        // Oniguruma's `REGEX_OPTION_MULTILINE` is "`.` matches a newline": `regex`'s `s`, not its `m`
        // (`contextkey.rs` `JsRegex::new` says the same in its own words).
        let dot_all = options.contains(RegexOptions::REGEX_OPTION_MULTILINE);
        if let Some(quantifier) = possessive(pattern) {
            return Err(Error(engine::why_possessive(quantifier).to_string()));
        }
        let (mut source, at_search_start) = translated(pattern);
        if ignore_case {
            source.insert_str(0, "(?i)");
        }
        if dot_all {
            source.insert_str(0, "(?s)");
        }
        match regex::Regex::new(&source) {
            Ok(inner) => Ok(Regex { inner, at_search_start }),
            // `regex` has no syntax for the construct: the refusal names it, so a grammar's lost rule is a line in the
            // log rather than a match that colours the wrong text.
            Err(_) => Err(Error(engine::why(pattern).to_string())),
        }
    }

    /// Whether a match starting at `at` is a match at all: everything starts anywhere, except a `\G` pattern.
    fn starts_here(&self, at: usize, search_start: usize) -> bool {
        !self.at_search_start || at == search_start
    }

    pub fn is_match(&self, text: &str) -> bool {
        self.search(text, 0, text.len()).is_some()
    }

    /// `onig::Regex::find`: the leftmost match, as its byte range.
    pub fn find(&self, text: &str) -> Option<(usize, usize)> {
        self.search(text, 0, text.len()).map(|found| found.span())
    }

    /// `onig::Regex::find_iter`: one `(start, end)` pair per match, which `editor/auto_indent.rs` and the snippet
    /// transform destructure.
    pub fn find_iter<'r, 't>(&'r self, text: &'t str) -> FindMatches<'r, 't> {
        FindMatches { regex: self, text, at: 0, last: None }
    }

    pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        self.search(text, 0, text.len()).map(|found| Captures { text, positions: found.positions })
    }

    pub fn captures_iter<'r, 't>(&'r self, text: &'t str) -> CapturesMatches<'r, 't> {
        CapturesMatches { regex: self, text, at: 0, last: None }
    }

    /// `onig::Regex::search_with_options`: the leftmost match at or after `from` and ending within `to`, with every
    /// group's span in `region`. The return value is where the match *starts*, which is what Oniguruma's `onig_search`
    /// answers - this crate used to answer the end, a value no call site read but not the one the API promises.
    pub fn search_with_options(
        &self,
        text: &str,
        from: usize,
        to: usize,
        _options: SearchOptions,
        region: Option<&mut Region>,
    ) -> Option<usize> {
        let found = self.search(text, from, to)?;
        if let Some(region) = region {
            region.positions.clear();
            region.positions.extend(found.positions.iter().copied());
        }
        Some(found.span().0)
    }

    /// `onig::Regex::match_with_options`: the match at `from` alone, as the position it ends at - Oniguruma's
    /// `onig_match`, which `snippets/anchors.rs` reads as a length.
    pub fn match_with_options(
        &self,
        text: &str,
        from: usize,
        _options: SearchOptions,
        region: Option<&mut Region>,
    ) -> Option<usize> {
        let found = self.search(text, from, text.len())?;
        if found.span().0 != from {
            return None;
        }
        if let Some(region) = region {
            region.positions.clear();
            region.positions.extend(found.positions.iter().copied());
        }
        Some(found.span().1)
    }

    /// `onig::Regex::replace` and `replace_all`: an owned string, as Oniguruma's is, because `brackets.rs` returns it
    /// from `strip` and the snippet transform stores it.
    pub fn replace<'t, R: Replacer>(&self, text: &'t str, replace: R) -> String {
        self.replace_n(text, 1, replace)
    }

    pub fn replace_all<'t, R: Replacer>(&self, text: &'t str, replace: R) -> String {
        self.replace_n(text, usize::MAX, replace)
    }

    fn replace_n<R: Replacer>(&self, text: &str, limit: usize, replace: R) -> String {
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        let mut done = 0;
        let mut last: Option<(usize, usize)> = None;
        while done < limit {
            let Some(found) = self.iterate(text, at, last) else { break };
            let (start, end) = found.span();
            out.push_str(&text[at..start]);
            replace.replace(&Captures { text, positions: found.positions }, &mut out);
            at = end;
            last = Some((start, end));
            done += 1;
        }
        out.push_str(&text[at.min(text.len())..]);
        out
    }

    /// `onig::Regex::foreach_name`: `f` for each name and the group indices it labels, until it returns `false`.
    /// `0` when every name was visited, `-1` when the callback stopped it - Oniguruma's own return value, which
    /// `editor/section_headers.rs` ignores.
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

    /// The leftmost match at or after `from`, ending within `to`, every group's span.
    fn search(&self, text: &str, from: usize, to: usize) -> Option<Found> {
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
        Some(Found {
            positions: (0..found.len()).map(|group| found.get(group).map(|found| (found.start(), found.end()))).collect(),
        })
    }

    /// The next match of an iteration: the search from `at`, skipping the empty match that begins where the previous
    /// one ended - `regex`'s own rule, so a pattern with no width (`\b`) advances instead of repeating.
    fn iterate(&self, text: &str, at: usize, last: Option<(usize, usize)>) -> Option<Found> {
        let mut at = at;
        loop {
            let found = self.search(text, at, text.len())?;
            let (start, end) = found.span();
            if last == Some((start, end)) && start == end {
                if at >= text.len() {
                    return None;
                }
                at += text[at..].chars().next().map(char::len_utf8).unwrap_or(0);
                continue;
            }
            return Some(found);
        }
    }
}

/// `onig::Replacer`: what `replace` and `replace_all` accept in place of the match - a literal, or a function of the
/// captures, which `editor/snippet/transform.rs` passes.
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

/// `onig::FindMatches`: one `(start, end)` pair per match.
pub struct FindMatches<'r, 't> {
    regex: &'r Regex,
    text: &'t str,
    at: usize,
    last: Option<(usize, usize)>,
}

impl Iterator for FindMatches<'_, '_> {
    type Item = (usize, usize);
    fn next(&mut self) -> Option<(usize, usize)> {
        let found = self.regex.iterate(self.text, self.at, self.last)?;
        let span = found.span();
        self.at = span.1;
        self.last = Some(span);
        Some(span)
    }
}

/// `onig::CapturesMatches`.
pub struct CapturesMatches<'r, 't> {
    regex: &'r Regex,
    text: &'t str,
    at: usize,
    last: Option<(usize, usize)>,
}

impl<'t> Iterator for CapturesMatches<'_, 't> {
    type Item = Captures<'t>;
    fn next(&mut self) -> Option<Captures<'t>> {
        let found = self.regex.iterate(self.text, self.at, self.last)?;
        let span = found.span();
        self.at = span.1;
        self.last = Some(span);
        Some(Captures { text: self.text, positions: found.positions })
    }
}

/// The possessive quantifier in `pattern`, if it has one: `regex` reads `a++` as the nested repetition `(a+)+`, which
/// is a *different* pattern - it gives text back where Oniguruma keeps it - so compiling it would be a wrong match
/// rather than a missing one. 1,673 of the built-in grammars' patterns carry one.
fn possessive(pattern: &str) -> Option<&'static str> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut at = 0;
    let mut in_class = false;
    while at < chars.len() {
        match chars[at] {
            '\\' => {
                at += 2;
                continue;
            }
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            '*' | '+' if !in_class && chars.get(at + 1) == Some(&'+') => return Some("*+"),
            '?' if !in_class && chars.get(at + 1) == Some(&'+') => return Some("?+"),
            '}' if !in_class && chars.get(at + 1) == Some(&'+') && counted_before(&chars, at) => return Some("{n,m}+"),
            _ => {}
        }
        at += 1;
    }
    None
}

/// Whether the `}` at `close` ends a `{n,m}` and not the braces of a `\p{..}` or `\x{..}` escape.
fn counted_before(chars: &[char], close: usize) -> bool {
    let Some(open) = chars[..close].iter().rposition(|&c| c == '{') else { return false };
    if matches!(chars.get(open.wrapping_sub(1)), Some('p' | 'P' | 'x' | 'u')) {
        return false;
    }
    let inner: String = chars[open + 1..close].iter().collect();
    !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit() || c == ',') && inner.starts_with(|c: char| c.is_ascii_digit())
}

/// The pattern as `regex` reads it, where the two dialects spell the same thing differently:
///
/// - `\<` and `\>` are the characters themselves. Oniguruma reads them as word boundaries and JavaScript's `RegExp` as
///   the characters, and `crates/app/src/editor/in_place_replace.rs` needs the second reading: `wordHelper.ts`'s
///   `DEFAULT_WORD_REGEXP` escapes every separator, `[^...\<\>]` among them, and that is an invalid `regex` class.
/// - `^` and `$` are line anchors in Oniguruma and only text anchors in `regex`, so both are spelled as the zero-width
///   assertion they mean; `regex`'s `$` otherwise never reaches the end of the line `grammar.rs` hands it.
/// - `\p{^Sc}` is `regex`'s `\P{Sc}`, and `Cntrl`, `Surrogate` and `Alpha` are `Cc`, `Cs` and `Alphabetic`.
/// - an escape of a character `regex` has no sequence for is that character, which is how Oniguruma reads it too:
///   `rule.rs` spells an anchor a variant may not use as a backslash and `U+FFFF`, a character no line holds.
///
/// Escapes are consumed in pairs, so the `\\` of a literal backslash is left alone, and `$` or `^` inside a class is
/// the character.
fn translated(pattern: &str) -> (String, bool) {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len());
    let mut at = 0;
    let mut in_class = false;
    let mut at_search_start = false;
    while at < chars.len() {
        let c = chars[at];
        match c {
            '\\' => {
                let Some(&escape) = chars.get(at + 1) else {
                    out.push('\\');
                    break;
                };
                at += 2;
                match escape {
                    '<' | '>' => out.push(escape),
                    // `\G` is checked against the search start instead, and leaving the escape in would not compile.
                    'G' => at_search_start = true,
                    // `\h` is a hex digit, which `regex` has no escape for.
                    'h' => out.push_str("[0-9a-fA-F]"),
                    'H' => out.push_str("[^0-9a-fA-F]"),
                    // `\R` is a line break: a CRLF or any single character Oniguruma counts as one.
                    'R' => out.push_str(r"(?:\r\n|[\n\v\f\r\x{85}\x{2028}\x{2029}])"),
                    // `\Q..\E` is literal to the end of the quoted run.
                    'Q' => {
                        while at < chars.len() {
                            if chars[at] == '\\' && chars.get(at + 1) == Some(&'E') {
                                at += 2;
                                break;
                            }
                            let quoted = chars[at];
                            at += 1;
                            if "-\\{}*+?|^$.,[]()#".contains(quoted) || quoted.is_whitespace() {
                                out.push('\\');
                            }
                            out.push(quoted);
                        }
                    }
                    // An octal escape is that character, written as the hex escape `regex` reads.
                    '0' => {
                        let mut value = 0u32;
                        let mut digits = 0;
                        while digits < 2 {
                            match chars.get(at).and_then(|c| c.to_digit(8)) {
                                Some(digit) => {
                                    value = value * 8 + digit;
                                    at += 1;
                                    digits += 1;
                                }
                                None => break,
                            }
                        }
                        out.push_str(&format!("\\x{{{value:x}}}"));
                    }
                    'p' | 'P' if chars.get(at) == Some(&'{') => {
                        let end = chars[at..].iter().position(|&c| c == '}').map(|end| at + end);
                        let Some(end) = end else {
                            out.push('\\');
                            out.push(escape);
                            continue;
                        };
                        let name: String = chars[at + 1..end].iter().collect();
                        at = end + 1;
                        let (kind, name) = match name.strip_prefix('^') {
                            Some(rest) => (if escape == 'p' { 'P' } else { 'p' }, rest.to_string()),
                            None => (escape, name),
                        };
                        let name = match name.as_str() {
                            "Cntrl" => "Cc",
                            "Surrogate" => "Cs",
                            "Alpha" => "Alphabetic",
                            other => other,
                        };
                        out.push('\\');
                        out.push(kind);
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                    escape if !escape.is_ascii() => out.push(escape),
                    escape => {
                        out.push('\\');
                        out.push(escape);
                    }
                }
            }
            '$' if !in_class => {
                out.push_str("(?m:$)");
                at += 1;
            }
            '^' if !in_class => {
                out.push_str("(?m:^)");
                at += 1;
            }
            '[' if in_class && matches!(chars.get(at + 1), Some(':' | '.' | '=')) => {
                // `[[:alpha:]]`: the nested class has a `]` of its own, and it is not the outer one.
                let marker = chars[at + 1];
                out.push('[');
                out.push(marker);
                at += 2;
                while at < chars.len() {
                    out.push(chars[at]);
                    if chars[at] == marker && chars.get(at + 1) == Some(&']') {
                        out.push(']');
                        at += 2;
                        break;
                    }
                    at += 1;
                }
            }
            '[' => {
                in_class = true;
                out.push(c);
                at += 1;
                // A class's own `]` is the one that ends it: the first one is a member when it follows `[` or `[^`.
                if chars.get(at) == Some(&'^') {
                    out.push('^');
                    at += 1;
                }
                if chars.get(at) == Some(&']') {
                    out.push(']');
                    at += 1;
                }
            }
            ']' => {
                in_class = false;
                out.push(c);
                at += 1;
            }
            _ => {
                out.push(c);
                at += 1;
            }
        }
    }
    (out, at_search_start)
}
