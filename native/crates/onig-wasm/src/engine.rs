//! Why a pattern stops: the construct in it that this crate cannot run, named.
//!
//! `regex` has no lookaround of either direction, no backreference, no atomic group and no possessive quantifier, and
//! Oniguruma has all four - so a grammar's rule written with one of them cannot run on the page. Measured over the 55
//! extensions `crates/app/build.rs` compiles into the wasm module: 13,469 of their 17,383 `match`/`begin`/`end`/`while`
//! regexes carry a lookaround, 1,673 a possessive quantifier, 516 an atomic group, 442 a backreference, 248 a
//! subexpression call, 629 `\Z`, 11 `\z` (which `rule.rs` turns into a lookbehind before it is compiled), 2 `\K`, 3 a
//! conditional and 2 the absent operator.
//!
//! This module reads the pattern far enough to name the construct, so the refusal a grammar's rule gets is a sentence
//! about itself: `crates/textmate`'s `Scanner::new` prints it and drops the rule, which is a rule absent rather than a
//! rule matching the wrong text - and never a panic.
//!
//! A parser rather than a search: the dialect is read the way Oniguruma reads it (groups, classes, escapes, quantifiers,
//! the `x` flag), which is what makes the name reliable, and nothing here matches text.

#![allow(dead_code, reason = "a pattern is parsed into its tree so that the parse is real; only the refusal it names is read")]

use std::fmt;

/// Why a pattern is not run: the construct, what it means, and where in the pattern it sits.
#[derive(Debug)]
pub struct Refusal {
    pub construct: &'static str,
    pub reason: &'static str,
    pub detail: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot run `{}` ({}): {}", self.construct, self.reason, self.detail)
    }
}

fn refusal(construct: &'static str, reason: &'static str, detail: impl Into<String>) -> Refusal {
    Refusal { construct, reason, detail: detail.into() }
}

/// A pattern, parsed: the tree, the group count and the names of the groups (`foreach_name`'s answer).
pub struct Engine {
    pub root: Expr,
    pub groups: usize,
    pub names: Vec<(String, usize)>,
    /// The construct in the pattern that `regex` has no syntax for, and what it means.
    pub reason: Refusal,
}

/// Why `pattern` cannot run here, for the possessive quantifier `pattern` carries at `quantifier`.
pub fn why_possessive(quantifier: &str) -> Refusal {
    refusal(
        "a possessive quantifier (`*+`, `++`, `?+`)",
        "`regex` reads `a++` as `(a+)+`, which gives text back where Oniguruma keeps it",
        format!("`{quantifier}` in a pattern with no other construct to name it"),
    )
}

/// Why `pattern` cannot run here, for the subexpression call `pattern` carries.
///
/// Not because `fancy-regex` cannot parse one - it can, by inlining the group's tree - but because inlining changes what
/// the pattern's groups *are*: measured against Oniguruma over the csharp grammar's own fixture text, a pattern with a
/// `\g<..>` in it comes back with one more capture group than Oniguruma gives it and every group after the call shifted,
/// so `rule.rs`'s `$1`, `group_index` and `captures.pos(i)` all read the wrong span. Twenty-one of the built-in grammars'
/// patterns are this shape, all in `csharp.tmLanguage.json`, which is why they are refused by name instead.
pub fn why_subexpression() -> Refusal {
    refusal(
        "\\g<..>",
        "a subexpression call is inlined by the backtracking engine, which renumbers the pattern's captures",
        "a rule written with it is dropped, and the rest of the grammar runs",
    )
}

/// Why `pattern` cannot run here: the construct `regex` has no syntax for, in the pattern's own words.
pub fn why(pattern: &str) -> Refusal {
    match compile(pattern, false, false) {
        Ok(engine) => engine.reason,
        Err(refusal) => refusal,
    }
}

/// One node of a pattern.
pub enum Expr {
    Empty,
    /// One char, matched exactly. A char under the `i` flag is a [`Expr::Class`] of its cases instead.
    Char(char),
    /// A set of ranges, already case-folded for the `i` flag in force where it sits.
    Class(Ranges),
    Anchor(Anchor),
    Concat(Vec<Expr>),
    Alt(Vec<Expr>),
    Repeat { expr: Box<Expr>, min: u32, max: Option<u32>, greedy: bool, possessive: bool },
    Atomic(Box<Expr>),
    Group { index: usize, expr: Box<Expr> },
    Backref { index: usize, ignore_case: bool },
    Look { behind: bool, positive: bool, expr: Box<Expr> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// `^`: the start of a line.
    LineStart,
    /// `$`: the end of a line.
    LineEnd,
    /// `\A`: the start of the text.
    TextStart,
    /// `\z`: the end of the text.
    TextEnd,
    /// `\Z`: the end of the text, or before a final newline.
    TextEndBeforeNewline,
    /// `\G`: where the search started.
    SearchStart,
    /// `\b` and `\B`.
    WordBoundary,
    NotWordBoundary,
}

/// A character class as inclusive ranges of chars; `regex-syntax` has already resolved the negation, the properties and
/// the case folding by the time one exists, so a match is a binary search.
#[derive(Clone, Debug, Default)]
pub struct Ranges(Vec<(char, char)>);

impl Ranges {
    fn contains(&self, c: char) -> bool {
        self.0.binary_search_by(|&(start, end)| {
            if end < c {
                std::cmp::Ordering::Less
            } else if start > c {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
    }
}

/// The flags in force at a point in a pattern, in Oniguruma's letters rather than `regex`'s: `m` is "`.` matches a
/// newline" and `s` is "`^` is `\A` and `$` is `\Z`", which is the reverse of what the `regex` crate calls them.
#[derive(Clone, Copy, Default)]
pub struct Flags {
    ignore_case: bool,
    dot_all: bool,
    single_line: bool,
    /// `x`: whitespace outside a class is not part of the pattern, and `#` comments out the rest of its line.
    extended: bool,
}

/// The ranges of one atom as `regex-syntax` reads it: `source` is either a bracketed class (which also carries
/// `\p{..}`, `\d`, `\x{..}` and the rest) or `.`. Everything Unicode - the properties, the case folding, the word
/// characters - comes from there rather than from a table in this file.
fn delegating(source: &str, flags: Flags) -> Result<Ranges, Refusal> {
    let mut builder = regex_syntax::ParserBuilder::new();
    builder.case_insensitive(flags.ignore_case);
    builder.multi_line(false);
    builder.dot_matches_new_line(flags.dot_all);
    builder.ignore_whitespace(false);
    builder.unicode(true);
    let hir = builder.build().parse(source).map_err(|error| {
        refusal(
            "a character class",
            "this engine reads classes through `regex-syntax`",
            format!("{source:?}: {}", error.to_string().lines().last().unwrap_or("unreadable").trim()),
        )
    })?;
    let mut ranges = Vec::new();
    collect(&hir, &mut ranges)?;
    if ranges.is_empty() {
        return Err(refusal("a character class", "an atom that matches no character", source.to_string()));
    }
    Ok(Ranges(ranges))
}

fn collect(hir: &regex_syntax::hir::Hir, out: &mut Vec<(char, char)>) -> Result<(), Refusal> {
    use regex_syntax::hir::{Class, HirKind};
    match hir.kind() {
        HirKind::Class(Class::Unicode(class)) => out.extend(class.iter().map(|range| (range.start(), range.end()))),
        HirKind::Literal(literal) => {
            let text = std::str::from_utf8(&literal.0).expect("a literal atom is text");
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) => out.push((c, c)),
                _ => return Err(refusal("a character class", "an atom that is several characters", text.to_string())),
            }
        }
        HirKind::Empty => {}
        _ => return Err(refusal("a character class", "an atom `regex-syntax` reads as more than a set", String::new())),
    }
    Ok(())
}

/// Compiles `pattern`, or names the construct that stops it. `ignore_case` and `dot_all` are the two `RegexOptions` a
/// call site can pass that change what the pattern means - Oniguruma's `MULTILINE` is "`.` matches a newline".
pub fn compile(pattern: &str, ignore_case: bool, dot_all: bool) -> Result<Engine, Refusal> {
    let flags = Flags { ignore_case, dot_all, single_line: false, extended: false };
    let mut parser = Parser { chars: pattern.chars().collect(), at: 0, flags, groups: 0, names: Vec::new(), seen: Vec::new() };
    let root = parser.alternation()?;
    let (groups, names) = (parser.groups, parser.names.clone());
    if parser.at < parser.chars.len() {
        return Err(refusal("a group", "a group this parser could not close", format!("at char {}", parser.at)));
    }
    let reason = parser.seen.into_iter().next().unwrap_or_else(|| {
        refusal(
            "a construct `regex` cannot express",
            "`regex` refused the pattern and this reader found no construct it knows to name",
            String::new(),
        )
    });
    Ok(Engine { root, groups, names, reason })
}

struct Parser {
    chars: Vec<char>,
    at: usize,
    flags: Flags,
    groups: usize,
    names: Vec<(String, usize)>,
    /// The constructs seen so far that `regex` has no syntax for, in the order they appear.
    seen: Vec<Refusal>,
}

/// `{n,m}` read ahead; `None` when the braces are not a quantifier, which Oniguruma then reads as literal ones.
fn counted(chars: &[char], at: usize) -> Option<(u32, Option<u32>, usize)> {
    let digits = |from: usize| {
        let mut end = from;
        while chars.get(end).is_some_and(|c| c.is_ascii_digit()) {
            end += 1;
        }
        (end, chars[from..end].iter().collect::<String>())
    };
    let (mut end, text) = digits(at + 1);
    if text.is_empty() {
        return None;
    }
    let min: u32 = text.parse().ok()?;
    let max = if chars.get(end) == Some(&',') {
        let (next, text) = digits(end + 1);
        end = next;
        if text.is_empty() { None } else { Some(text.parse().ok()?) }
    } else {
        Some(min)
    };
    (chars.get(end) == Some(&'}')).then_some((min, max, end + 1))
}

/// The narrowest and widest a node can be, in chars; `None` for the widest when it is unbounded.
fn width(expr: &Expr) -> (usize, Option<usize>) {
    match expr {
        Expr::Empty | Expr::Anchor(_) | Expr::Look { .. } => (0, Some(0)),
        Expr::Char(_) | Expr::Class(_) => (1, Some(1)),
        Expr::Backref { .. } => (0, None),
        Expr::Concat(items) => items.iter().fold((0, Some(0)), |(min, max), item| {
            let (item_min, item_max) = width(item);
            (min + item_min, max.and_then(|max| item_max.map(|item_max| max + item_max)))
        }),
        Expr::Alt(branches) => {
            let mut min = usize::MAX;
            let mut max = Some(0);
            for branch in branches {
                let (branch_min, branch_max) = width(branch);
                min = min.min(branch_min);
                max = match (max, branch_max) {
                    (Some(max), Some(branch_max)) => Some(max.max(branch_max)),
                    _ => None,
                };
            }
            (min, max)
        }
        Expr::Repeat { expr, min, max, .. } => {
            let (item_min, item_max) = width(expr);
            let low = item_min * *min as usize;
            let high = match (max, item_max) {
                (Some(max), Some(item_max)) => Some(item_max * *max as usize),
                _ => None,
            };
            (low, high)
        }
        Expr::Atomic(expr) | Expr::Group { expr, .. } => width(expr),
    }
}

impl Parser {
    fn note(&mut self, construct: &'static str, reason: &'static str) {
        if !self.seen.iter().any(|seen| seen.construct == construct) {
            self.seen.push(refusal(construct, reason, "a rule written with it is dropped, and the rest of the grammar runs"));
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.at += 1;
            return true;
        }
        false
    }

    fn slice(&self, from: usize, to: usize) -> String {
        self.chars[from..to.min(self.chars.len())].iter().collect()
    }

    fn alternation(&mut self) -> Result<Expr, Refusal> {
        let mut branches = vec![self.concat()?];
        while self.eat('|') {
            branches.push(self.concat()?);
        }
        Ok(if branches.len() == 1 { branches.pop().expect("one branch") } else { Expr::Alt(branches) })
    }

    fn concat(&mut self) -> Result<Expr, Refusal> {
        let mut items = Vec::new();
        loop {
            self.skip_extended();
            let Some(c) = self.peek() else { break };
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            let atom = self.quantifiers(atom)?;
            if !matches!(atom, Expr::Empty) {
                items.push(atom);
            }
        }
        Ok(match items.len() {
            0 => Expr::Empty,
            1 => items.pop().expect("one item"),
            _ => Expr::Concat(items),
        })
    }

    /// `(?x)`: the whitespace and `#` comments a pattern in extended mode carries are not part of it.
    fn skip_extended(&mut self) {
        if !self.flags.extended {
            return;
        }
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.at += 1;
            } else if c == '#' {
                while let Some(c) = self.peek() {
                    self.at += 1;
                    if c == '\n' {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }

    /// `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}`, each with `?` for lazy and `+` for possessive.
    fn quantifiers(&mut self, mut atom: Expr) -> Result<Expr, Refusal> {
        loop {
            self.skip_extended();
            let (min, max) = match self.peek() {
                Some('*') => {
                    self.at += 1;
                    (0, None)
                }
                Some('+') => {
                    self.at += 1;
                    (1, None)
                }
                Some('?') => {
                    self.at += 1;
                    (0, Some(1))
                }
                Some('{') => match counted(&self.chars, self.at) {
                    Some((min, max, next)) => {
                        self.at = next;
                        (min, max)
                    }
                    None => return Ok(atom),
                },
                _ => return Ok(atom),
            };
            let (mut greedy, mut possessive) = (true, false);
            if self.eat('?') {
                greedy = false;
            } else if self.eat('+') {
                possessive = true;
                self.note("a possessive quantifier (`*+`, `++`, `?+`)", "`regex` has no possessive quantifier: it backtracks");
            }
            atom = Expr::Repeat { expr: Box::new(atom), min, max, greedy, possessive };
        }
    }

    fn atom(&mut self) -> Result<Expr, Refusal> {
        let Some(c) = self.peek() else { return Ok(Expr::Empty) };
        match c {
            '(' => self.group(),
            '[' => self.class(),
            '.' => {
                self.at += 1;
                Ok(Expr::Class(delegating(".", self.flags)?))
            }
            '\\' => self.escape(),
            '^' => {
                self.at += 1;
                Ok(Expr::Anchor(if self.flags.single_line { Anchor::TextStart } else { Anchor::LineStart }))
            }
            '$' => {
                self.at += 1;
                Ok(Expr::Anchor(if self.flags.single_line { Anchor::TextEndBeforeNewline } else { Anchor::LineEnd }))
            }
            '*' | '+' | '?' => Err(refusal("a quantifier", "a quantifier with nothing before it", c.to_string())),
            _ => {
                self.at += 1;
                self.literal_char(c)
            }
        }
    }

    fn literal_char(&self, c: char) -> Result<Expr, Refusal> {
        if !self.flags.ignore_case {
            return Ok(Expr::Char(c));
        }
        // Folded through `regex-syntax`, which is where the case table lives: `[c]` with `i` is every case a char takes.
        let mut source = String::from("[");
        push_class_char(&mut source, c);
        source.push(']');
        Ok(Expr::Class(delegating(&source, self.flags)?))
    }

    fn class(&mut self) -> Result<Expr, Refusal> {
        let start = self.at;
        // The text up to the class's own `]`, handed to `regex-syntax` as it stands: it reads the escapes, the nested
        // POSIX classes and the ranges, and it wants that text exactly.
        self.at += 1;
        self.eat('^');
        if self.peek() == Some(']') {
            self.at += 1;
        }
        while let Some(c) = self.peek() {
            match c {
                ']' => {
                    self.at += 1;
                    let source = self.slice(start, self.at);
                    return Ok(Expr::Class(delegating(&source, self.flags)?));
                }
                '[' if matches!(self.peek_at(1), Some(':' | '.' | '=')) => {
                    let marker = self.peek_at(1).expect("checked");
                    self.at += 2;
                    while self.at + 1 < self.chars.len() && !(self.chars[self.at] == marker && self.chars[self.at + 1] == ']') {
                        self.at += 1;
                    }
                    self.at = (self.at + 2).min(self.chars.len());
                }
                '\\' => self.at += 2,
                _ => self.at += 1,
            }
        }
        Err(refusal("a character class", "a class with no closing `]`", self.slice(start, self.chars.len())))
    }

    fn group(&mut self) -> Result<Expr, Refusal> {
        let start = self.at;
        let outer = self.flags;
        self.at += 1;
        if self.peek() == Some('*') {
            return Err(refusal("(*..)", "an Oniguruma control verb is not part of this engine", self.slice(start, start + 2)));
        }
        if self.peek() == Some('>') && self.peek_at(1).is_none() {
            // A `>` that is a literal, not a group.
        }
        if self.peek() != Some('?') {
            self.groups += 1;
            let index = self.groups;
            let expr = self.alternation()?;
            self.close(start)?;
            self.flags = outer;
            return Ok(Expr::Group { index, expr: Box::new(expr) });
        }
        self.at += 1;
        let kind = self.peek();
        let expr = match kind {
            Some('>') => {
                self.note("(?>..)", "an atomic group: `regex` backtracks into it, Oniguruma does not");
                self.at += 1;
                Expr::Atomic(Box::new(self.body(start, outer)?))
            }
            Some(':') => {
                self.at += 1;
                self.body(start, outer)?
            }
            Some('=') => {
                self.note("(?=..)", "a lookahead: `regex` has no lookaround at all");
                self.at += 1;
                Expr::Look { behind: false, positive: true, expr: Box::new(self.body(start, outer)?) }
            }
            Some('!') => {
                self.note("(?!..)", "a negative lookahead: `regex` has no lookaround at all");
                self.at += 1;
                Expr::Look { behind: false, positive: false, expr: Box::new(self.body(start, outer)?) }
            }
            Some('<') if matches!(self.peek_at(1), Some('=')) => {
                self.note("(?<=..)", "a lookbehind: `regex` has no lookaround at all");
                self.at += 2;
                let body = self.body(start, outer)?;
                self.check_lookbehind(&body, start)?;
                Expr::Look { behind: true, positive: true, expr: Box::new(body) }
            }
            Some('<') if matches!(self.peek_at(1), Some('!')) => {
                self.note("(?<!..)", "a negative lookbehind: `regex` has no lookaround at all");
                self.at += 2;
                let body = self.body(start, outer)?;
                self.check_lookbehind(&body, start)?;
                Expr::Look { behind: true, positive: false, expr: Box::new(body) }
            }
            Some('<') | Some('\'') => {
                let end = if kind == Some('<') { '>' } else { '\'' };
                self.at += 1;
                let name = self.name_until(end, start)?;
                self.groups += 1;
                let index = self.groups;
                self.names.push((name, index));
                let body = self.body(start, outer)?;
                Expr::Group { index, expr: Box::new(body) }
            }
            Some('(') => {
                return Err(refusal(
                    "(?(..)..|..)",
                    "a conditional branch needs a subexpression this engine does not build",
                    self.slice(start, start + 3),
                ));
            }
            Some('~') => {
                return Err(refusal("(?~..)", "the absent operator needs the rest of the tree, not a node of it", self.slice(start, start + 3)));
            }
            Some('#') => {
                while let Some(c) = self.peek() {
                    self.at += 1;
                    if c == ')' {
                        return Ok(Expr::Empty);
                    }
                }
                return Err(refusal("(?#..)", "a comment with no closing `)`", self.slice(start, self.chars.len())));
            }
            _ => {
                // `(?imsx-imsx)` and `(?imsx-imsx:..)`.
                let (on, off) = self.flag_letters()?;
                self.flags = Flags {
                    ignore_case: on.ignore_case || (self.flags.ignore_case && !off.ignore_case),
                    dot_all: on.dot_all || (self.flags.dot_all && !off.dot_all),
                    single_line: on.single_line || (self.flags.single_line && !off.single_line),
                    extended: on.extended || (self.flags.extended && !off.extended),
                };
                if self.eat(')') {
                    // The flags hold to the end of the enclosing group, which restores `outer` on the way out.
                    return Ok(Expr::Empty);
                }
                if !self.eat(':') {
                    return Err(refusal(
                        "a group",
                        "a group opening this engine does not know",
                        self.slice(start, start + 4),
                    ));
                }
                let expr = self.body(start, self.flags)?;
                self.flags = outer;
                expr
            }
        };
        Ok(expr)
    }

    /// The body of a group up to its `)`, with the flags it was opened under put back on the way out.
    fn body(&mut self, start: usize, outer: Flags) -> Result<Expr, Refusal> {
        let expr = self.alternation()?;
        self.close(start)?;
        self.flags = outer;
        Ok(expr)
    }

    fn check_lookbehind(&self, body: &Expr, start: usize) -> Result<(), Refusal> {
        match width(body) {
            (_, Some(_)) => Ok(()),
            (_, None) => Err(refusal(
                "(?<=..)",
                "a lookbehind has to be bounded, and this one can be any length",
                self.slice(start, self.chars.len().min(start + 12)),
            )),
        }
    }

    /// The flag letters after `(?` up to `)` or `:`, split into the ones turned on and the ones turned off.
    fn flag_letters(&mut self) -> Result<(Flags, Flags), Refusal> {
        let (mut on, mut off) = (Flags::default(), Flags::default());
        let mut negate = false;
        while let Some(c) = self.peek() {
            match c {
                '-' => {
                    negate = true;
                    self.at += 1;
                }
                'i' | 'm' | 's' | 'x' => {
                    self.at += 1;
                    let target = match (c, negate) {
                        ('i', false) => &mut on.ignore_case,
                        ('i', true) => &mut off.ignore_case,
                        ('m', false) => &mut on.dot_all,
                        ('m', true) => &mut off.dot_all,
                        ('s', false) => &mut on.single_line,
                        ('s', true) => &mut off.single_line,
                        ('x', false) => &mut on.extended,
                        ('x', true) => &mut off.extended,
                        _ => unreachable!("four letters, two spellings"),
                    };
                    *target = true;
                }
                // Oniguruma's `W`, `D`, `A`, `S` and `P` make `\w`, `\d`, `\s` and the anchors ASCII-only; this
                // engine's classes come from `regex-syntax` with no ASCII mode, so a pattern asking for one stops here
                // rather than matching a set Oniguruma would not. No built-in grammar uses one.
                'W' | 'D' | 'A' | 'S' | 'P' => {
                    return Err(refusal(
                        "an ASCII-only flag",
                        "`regex-syntax` has no ASCII mode for a class, so `(?W)` and its neighbours stop here",
                        format!("(?{c}"),
                    ));
                }
                _ => break,
            }
        }
        Ok((on, off))
    }

    fn name_until(&mut self, end: char, start: usize) -> Result<String, Refusal> {
        let name_start = self.at;
        while let Some(c) = self.peek() {
            self.at += 1;
            if c == end {
                return Ok(self.slice(name_start, self.at - 1));
            }
        }
        Err(refusal("a group name", "a group name with no closing delimiter", self.slice(start, self.chars.len())))
    }

    fn close(&mut self, start: usize) -> Result<(), Refusal> {
        if self.eat(')') {
            return Ok(());
        }
        Err(refusal("a group", "a group with no closing `)`", self.slice(start, self.chars.len().min(start + 12))))
    }

    fn escape(&mut self) -> Result<Expr, Refusal> {
        let start = self.at;
        self.at += 1;
        let Some(c) = self.peek() else {
            return Err(refusal("a trailing backslash", "a pattern may not end in a backslash", String::new()));
        };
        self.at += 1;
        match c {
            'A' => Ok(Expr::Anchor(Anchor::TextStart)),
            'z' => Ok(Expr::Anchor(Anchor::TextEnd)),
            'Z' => {
                self.note("\\Z", "`regex` has no `\\Z`; its `$` is the end of the text alone");
                Ok(Expr::Anchor(Anchor::TextEndBeforeNewline))
            }
            'G' => Ok(Expr::Anchor(Anchor::SearchStart)),
            'b' => Ok(Expr::Anchor(Anchor::WordBoundary)),
            'B' => Ok(Expr::Anchor(Anchor::NotWordBoundary)),
            'K' => Err(refusal(
                "\\K",
                "keeping the match start where it stands rewrites the match, which is not a node",
                self.slice(start, start + 2),
            )),
            'X' => Err(refusal("\\X", "a grapheme cluster is not a class `regex-syntax` reads", self.slice(start, start + 2))),
            'y' | 'Y' => Err(refusal("\\y", "a text segment boundary needs the encoding's boundary table", self.slice(start, start + 2))),
            'R' => {
                // `\R`: a line break - a CRLF, or any single character Oniguruma counts as one.
                let class = delegating(r"[\n\v\f\r\x{85}\x{2028}\x{2029}]", self.flags)?;
                Ok(Expr::Alt(vec![Expr::Concat(vec![Expr::Char('\r'), Expr::Char('\n')]), Expr::Class(class)]))
            }
            'h' => Ok(Expr::Class(delegating("[0-9a-fA-F]", self.flags)?)),
            'H' => Ok(Expr::Class(delegating("[^0-9a-fA-F]", self.flags)?)),
            'Q' => {
                // `\Q..\E`: everything up to `\E` is literal, and a `\Q` with no `\E` is literal to the pattern's end.
                let mut text = String::new();
                while self.at < self.chars.len() {
                    if self.peek() == Some('\\') && self.peek_at(1) == Some('E') {
                        self.at += 2;
                        return Ok(literal(&text));
                    }
                    text.push(self.chars[self.at]);
                    self.at += 1;
                }
                Ok(literal(&text))
            }
            'p' | 'P' => Ok(Expr::Class(self.property(c, start)?)),
            'k' => {
                let close = if self.eat('<') {
                    '>'
                } else if self.eat('\'') {
                    '\''
                } else {
                    return Err(refusal("\\k<name>", "a named backreference needs `<name>`", self.slice(start, self.at + 1)));
                };
                let name = self.name_until(close, start)?;
                self.named_reference(&name, start)
            }
            'g' => Err(refusal(
                "\\g<..>",
                "a subexpression call re-runs a group's tree, which this engine has no node for",
                self.slice(start, self.at + 2),
            )),
            '1'..='9' => {
                let mut index = c.to_digit(10).expect("a digit") as usize;
                while let Some(next) = self.peek().and_then(|c| c.to_digit(10)) {
                    let widened = index * 10 + next as usize;
                    if widened > self.groups {
                        break;
                    }
                    index = widened;
                    self.at += 1;
                }
                if index == 0 || index > self.groups {
                    return Err(refusal("\\1", "a backreference to a group the pattern has not opened", self.slice(start, self.at)));
                }
                self.note("\\1", "a backreference: `regex` has no backreference");
                Ok(Expr::Backref { index, ignore_case: self.flags.ignore_case })
            }
            '0' => {
                let mut value = 0u32;
                let mut digits = 0;
                while let Some(next) = self.peek().and_then(|c| c.to_digit(8)) {
                    value = value * 8 + next;
                    self.at += 1;
                    digits += 1;
                    if digits == 2 {
                        break;
                    }
                }
                Ok(char::from_u32(value).map_or(Expr::Empty, Expr::Char))
            }
            _ => {
                // Everything else is an atom `regex-syntax` reads: `\d`, `\w`, `\s`, `\x{..}`, `\n`, an escaped
                // punctuation mark, and an escaped character no sequence names - which `rule.rs` writes an anchor a
                // variant may not use as, a backslash and `U+FFFF` - and which is that character.
                let mut source = String::from("[");
                push_class_char(&mut source, c);
                if c == 'x' && self.peek() == Some('{') {
                    while let Some(next) = self.peek() {
                        source.push(next);
                        self.at += 1;
                        if next == '}' {
                            break;
                        }
                    }
                }
                source.push(']');
                match delegating(&source, self.flags) {
                    Ok(class) => Ok(Expr::Class(class)),
                    Err(_) => Ok(Expr::Char(c)),
                }
            }
        }
    }

    /// `\k<name>`, which names a group the pattern has already opened: the built-in grammars only ever write a
    /// backreference to a group before it. A name that is not open yet is a call, which is refused by name.
    fn named_reference(&mut self, name: &str, start: usize) -> Result<Expr, Refusal> {
        let known = self.names.iter().find(|(known, _)| known == name).map(|(_, index)| *index);
        match known {
            Some(index) => {
                self.note("\\k<name>", "a backreference: `regex` has no backreference");
                Ok(Expr::Backref { index, ignore_case: self.flags.ignore_case })
            }
            None => Err(refusal(
                "\\k<name>",
                "a backreference to a group that is not yet open is a subexpression call",
                format!("{} named {name:?}", self.slice(start, self.at)),
            )),
        }
    }

    /// `\p{..}` and `\P{..}`, with Oniguruma's names for the ones `regex-syntax` spells differently.
    fn property(&mut self, kind: char, start: usize) -> Result<Ranges, Refusal> {
        let name = if self.eat('{') {
            let name_start = self.at;
            while self.peek().is_some_and(|c| c != '}') {
                self.at += 1;
            }
            let name = self.slice(name_start, self.at);
            self.eat('}');
            name
        } else {
            let Some(c) = self.peek() else {
                return Err(refusal("\\p{..}", "a property with no name", self.slice(start, self.at)));
            };
            self.at += 1;
            c.to_string()
        };
        // `\p{^Sc}` is Oniguruma's negated form inside the braces, where `regex-syntax` spells it `\P{Sc}`.
        let (kind, name) = match name.strip_prefix('^') {
            Some(rest) => (if kind == 'p' { 'P' } else { 'p' }, rest.to_string()),
            None => (kind, name),
        };
        // The names Oniguruma has and Unicode spells differently.
        let spelled = match name.as_str() {
            "Cntrl" => "Cc",
            "Surrogate" => "Cs",
            "Alpha" => "Alphabetic",
            other => other,
        };
        delegating(&format!("[\\{kind}{{{spelled}}}]"), self.flags)
            .map_err(|_| refusal("\\p{..}", "a property `regex-syntax` has no name for", format!("\\{kind}{{{name}}}")))
    }
}

fn literal(text: &str) -> Expr {
    let mut items: Vec<Expr> = text.chars().map(Expr::Char).collect();
    match items.len() {
        0 => Expr::Empty,
        1 => items.pop().expect("one char"),
        _ => Expr::Concat(items),
    }
}

/// A char written so that `regex-syntax` reads it as itself inside a class.
fn push_class_char(source: &mut String, c: char) {
    match c {
        '\\' => source.push_str(r"\\"),
        ']' => source.push_str(r"\]"),
        '[' => source.push_str(r"\["),
        '^' | '-' if source.ends_with('[') => {
            source.push('\\');
            source.push(c);
        }
        _ => source.push(c),
    }
}

