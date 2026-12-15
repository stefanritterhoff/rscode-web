//! Syntax colours for the spike: a small tokenizer for the three file types it holds, Rust, Markdown
//! and TOML.
//!
//! **This is a temporary tokenizer that a real grammar engine will replace.** It is written here
//! because neither of the port's two grammars can cross into the browser: `textmate` needs
//! `onig_sys`, which is C, and `treesitter` drags `wasmtime` in (see the crate table in
//! `web/status.md`). So `native/crates/app/src/syntax.rs` — which colours text from a TextMate
//! theme through `token_theme` — cannot be reused yet, and the spike splits each line into spans
//! with the five kinds the editor needs to draw: a keyword, a string, a comment, a number, or
//! plain text.
//!
//! The tokenizer is line-at-a-time and keeps no state between lines, which is the honest scope of
//! a stop-gap: a Rust `/* */` comment or a TOML `"""` string that runs past the end of a line
//! colours the rest of that line and nothing more, and Markdown fenced code is coloured as far as
//! the fence itself. A grammar engine replaces the whole module.
//!
//! # Where the colours come from
//!
//! They are the native port's, not chosen here. The port's default theme is `Dark Modern`,
//! `load_theme(extensions, "Dark Modern")` in `native/crates/app/src/theme.rs`, whose token colours
//! the port's own tests pin, so the four token colours below are quoted from those tests:
//!
//! - `KEYWORD` `#569CD6` — `native/crates/app/src/syntax/tree_sitter/tests.rs`,
//!   `a_theme_change_recolors_without_parsing_again`, which asserts the keyword `class`
//!   (`storage.type.ts`) is `#569CD6`.
//! - `STRING` `#CE9178` — `native/crates/app/src/workbench/inspect_tokens/tests.rs`,
//!   `a_vscode_tree_sitter_token_shows_its_text_colors_scopes_and_node`, which asserts a string is
//!   `#CE9178`.
//! - `COMMENT` `#6A9955` — the same file,
//!   `a_typescript_comment_shows_its_scopes_innermost_first_and_the_theme_comment_rule`, which
//!   asserts a `//` comment is `#6A9955`.
//! - `NUMBER` `#B5CEA8` — `native/crates/app/src/theme/debug_colors.rs`,
//!   `debugTokenExpression.number`, whose dark value is `#b5cea8`.
//!
//! Plain text is left to the caller (`Kind::color`'s `plain` argument), so the spike's own editor
//! foreground stays in charge of everything that is not a token; Dark Modern's
//! `editor.foreground` is `#CCCCCC`.
//!
//! # Bracket pair colouring
//!
//! A second pass over the whole document colours its brackets by the nesting depth of the pair each
//! one belongs to, which is `editor.bracketPairColorization.enabled` (default true, `textModelDefaults.ts`)
//! through `colorizedBracketPairsDecorationProvider.ts`: the depth names a slot in the pool
//! `editorBracketHighlight.foreground1..3`, and a bracket with no partner takes
//! `editorBracketHighlight.unexpectedBracket.foreground`. Depth 0 - the outermost pair - is
//! `foreground1`. The pass runs once per edit and its result is cached ([`Brackets`]), never once a
//! frame: `line_spans_with_brackets` only looks a line's brackets up by offset.

use crate::theme::{
    BRACKET_HIGHLIGHT_1, BRACKET_HIGHLIGHT_2, BRACKET_HIGHLIGHT_3, BRACKET_HIGHLIGHT_UNEXPECTED,
};

/// The colour of a keyword: Dark Modern's `storage` / `keyword.control` / `keyword`.
pub const KEYWORD: u32 = 0x569cd6;

/// The colour of a string: Dark Modern's `string`.
pub const STRING: u32 = 0xce9178;

/// The colour of a comment: Dark Modern's `comment`.
pub const COMMENT: u32 = 0x6a9955;

/// The colour of a number: Dark Modern's `constant.numeric`.
pub const NUMBER: u32 = 0xb5cea8;

/// What a span of a line is, in the kinds the editor draws: the four tokens, plain text, and the
/// two a bracket can take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Keyword,
    String,
    Comment,
    Number,
    /// A bracket whose pair this document holds, carrying the slot its nesting depth names in
    /// `BRACKET_COLOURS`.
    Bracket(usize),
    /// A bracket with no partner - an unclosed opener, an unmatched closer, or one inside a pair
    /// that is never closed: `editorBracketHighlight.unexpectedBracket.foreground`.
    UnexpectedBracket,
}

/// The bracket colour pool, `editorBracketHighlight.foreground1..3`. Upstream builds it from the six
/// keys, drops the ones a theme leaves transparent - `foreground4..6` are #00000000 in every default
/// theme - and wraps a depth around what is left (`colorizedBracketPairsDecorationProvider.ts`).
pub const BRACKET_COLOURS: [u32; 3] = [BRACKET_HIGHLIGHT_1, BRACKET_HIGHLIGHT_2, BRACKET_HIGHLIGHT_3];

impl Kind {
    /// The span's colour, `plain` for text that is not a token so the caller's editor foreground
    /// shows through.
    pub fn color(self, plain: u32) -> u32 {
        match self {
            Kind::Plain => plain,
            Kind::Keyword => KEYWORD,
            Kind::String => STRING,
            Kind::Comment => COMMENT,
            Kind::Number => NUMBER,
            Kind::Bracket(slot) => BRACKET_COLOURS[slot % BRACKET_COLOURS.len()],
            Kind::UnexpectedBracket => BRACKET_HIGHLIGHT_UNEXPECTED,
        }
    }
}

/// The languages the tokenizer knows, by the name the status bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Rust,
    Markdown,
    Toml,
    Plain,
}

impl Language {
    /// A buffer's language, from its file name's extension.
    pub fn from_name(name: &str) -> Self {
        match name.rsplit('.').next().unwrap_or("") {
            "rs" => Language::Rust,
            "md" => Language::Markdown,
            "toml" => Language::Toml,
            _ => Language::Plain,
        }
    }

    /// The language's name in the status bar.
    pub fn name(self) -> &'static str {
        match self {
            Language::Rust => "Rust",
            Language::Markdown => "Markdown",
            Language::Toml => "TOML",
            Language::Plain => "Plain Text",
        }
    }
}

/// A run of a line with one kind. Adjacent spans need not be of different kinds: the renderer cuts
/// a span in two where the caret is, and keeps both halves' colours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub kind: Kind,
}

/// The spans of one line, covering it completely: joining the spans gives the line back.
pub fn line_spans(line: &str, language: Language) -> Vec<Span> {
    match language {
        Language::Rust => rust(line),
        Language::Markdown => markdown(line),
        Language::Toml => toml(line),
        Language::Plain => plain(line),
    }
}

/// One bracket the pass colourised, in document order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bracket {
    offset: usize,
    /// The logical line the bracket is on, counted in `'\n'` separators from the document's start.
    line: usize,
    /// The colour slot its nesting depth names, or `None` for a bracket with no partner.
    slot: Option<usize>,
    /// The partner's byte offset and line, when the pair is matched.
    partner: Option<(usize, usize)>,
}

/// A document's brackets, coloured by nesting depth once and looked up by byte offset afterwards.
///
/// This is `textModelBracketPairs`'s tree as far as the spike's drawing needs it: which brackets the
/// document holds, each one's depth, and which pairs are matched. Two things upstream does that this
/// does not: it recovers from a mismatched pair by searching the stack for a matching opener rather
/// than calling the closer unexpected (`brackets.ts` keeps a list of bracket kinds per pair), and it
/// keeps the tree up to date incrementally. Here a mismatched closer is unexpected and the whole
/// document is walked again whenever its text changes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Brackets {
    entries: Vec<Bracket>,
    /// The lines that open a range the document can fold, in order: a matched pair whose two ends
    /// are on different lines, which is the shape `indentRangeProvider.ts` folds a block by.
    folds: Vec<usize>,
}

/// Whether `opener` is the bracket `closer` closes.
fn closes(opener: char, closer: char) -> bool {
    matches!(
        (opener, closer),
        ('(', ')') | ('[', ']') | ('{', '}')
    )
}

impl Language {
    /// Whether the language configuration declares brackets at all: `brackets` is a list in
    /// `extensions/rust/language-configuration.json` and `markdown-basics`, and plain text has no
    /// language configuration, so nothing in it is a bracket upstream either.
    pub fn has_brackets(self) -> bool {
        !matches!(self, Language::Plain)
    }
}

impl Brackets {
    /// Every bracket of `text` and the colour slot its depth names. A bracket inside a string or a
    /// comment is not a bracket: upstream asks the tokenizer the same question, which is what
    /// `brackets.ts`'s `wasBracketIgnored` is for, and this pass reads its answer out of the same
    /// spans the editor draws.
    pub fn of(text: &str, language: Language) -> Self {
        let mut brackets = Brackets::default();
        if !language.has_brackets() {
            return brackets;
        }
        // The openers with no closer yet: its byte offset, its own character, its colour slot and
        // where its entry sits, so a closer can fill in the partner on both sides.
        let mut open: Vec<(usize, char, usize, usize)> = Vec::new();
        let mut line_start = 0;
        for (line, content) in text.split('\n').enumerate() {
            let mut at = 0;
            for span in line_spans(content, language) {
                let quoted = matches!(span.kind, Kind::String | Kind::Comment);
                if !quoted {
                    for (offset_in_line, character) in span.text.char_indices() {
                        let offset = line_start + at + offset_in_line;
                        match character {
                            '(' | '[' | '{' => {
                                let slot = open.len() % BRACKET_COLOURS.len();
                                open.push((offset, character, slot, brackets.entries.len()));
                                brackets.entries.push(Bracket {
                                    offset,
                                    line,
                                    slot: Some(slot),
                                    partner: None,
                                });
                            }
                            ')' | ']' | '}' => {
                                let matched = open
                                    .last()
                                    .is_some_and(|(_, opener, _, _)| closes(*opener, character));
                                if matched {
                                    let (opener_offset, _, slot, index) =
                                        open.pop().expect("just checked");
                                    let opener_line = brackets.entries[index].line;
                                    brackets.entries[index].partner = Some((offset, line));
                                    brackets.entries.push(Bracket {
                                        offset,
                                        line,
                                        slot: Some(slot),
                                        partner: Some((opener_offset, opener_line)),
                                    });
                                } else {
                                    brackets.entries.push(Bracket {
                                        offset,
                                        line,
                                        slot: None,
                                        partner: None,
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                }
                at += span.text.len();
            }
            line_start += content.len() + 1;
        }
        // An opener the document never closes is unexpected, and so is everything inside it: a pair
        // whose closer is missing carries `parentPairIsIncomplete` down to its children
        // (brackets.ts `collectBrackets`), and `BracketInfo.isInvalid` is what that flag becomes.
        if let Some((_, _, _, first)) = open.first() {
            for entry in &mut brackets.entries[*first..] {
                entry.slot = None;
            }
        }
        // A pair whose two ends are on different lines is a range that folds, and the line its
        // opener sits on is the line the gutter's chevron goes on.
        let mut folds: Vec<usize> = brackets
            .entries
            .iter()
            .filter_map(|entry| {
                let (partner_offset, partner_line) = entry.partner?;
                (partner_offset > entry.offset && partner_line > entry.line).then_some(entry.line)
            })
            .collect();
        folds.dedup();
        brackets.folds = folds;
        brackets
    }

    /// Whether the line opens a range that can be folded: the line the gutter's folding control is
    /// drawn on. `editor.folding` defaults to true and `editor.foldingStrategy` to "auto", which
    /// asks the language for ranges and falls back to the indentation; the spike folds a matched
    /// bracket pair that spans more than one line.
    pub fn opens_fold(&self, line: usize) -> bool {
        self.folds.binary_search(&line).is_ok()
    }

    /// Whether the document holds no bracket at all, which is when a row can skip the lookup.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The bracket at `offset` and the colour it draws in, or `None` where the document has no
    /// bracket there.
    pub fn kind_at(&self, offset: usize) -> Option<Kind> {
        self.entry_at(offset)
            .map(|entry| match entry.slot {
                Some(slot) => Kind::Bracket(slot),
                None => Kind::UnexpectedBracket,
            })
    }

    /// The two ends of the pair `offset` is a bracket of, in document order: what the bracket-match
    /// box is drawn around. `None` when the bracket has no partner.
    pub fn pair_at(&self, offset: usize) -> Option<(usize, usize)> {
        let entry = self.entry_at(offset)?;
        let (partner, _) = entry.partner?;
        Some(if partner < offset {
            (partner, offset)
        } else {
            (offset, partner)
        })
    }

    fn entry_at(&self, offset: usize) -> Option<&Bracket> {
        self.entries
            .binary_search_by_key(&offset, |entry| entry.offset)
            .ok()
            .map(|index| &self.entries[index])
    }
}

/// The spans of one line with `brackets`' colours laid over its tokens, `line_start` being the byte
/// offset the line starts at. The token pass still decides everything else: a bracket keeps its
/// token's colour unless the document's bracket pass gave it one, and a bracket inside a string or a
/// comment has none.
pub fn line_spans_with_brackets(
    line: &str,
    line_start: usize,
    language: Language,
    brackets: &Brackets,
) -> Vec<Span> {
    let spans = line_spans(line, language);
    if brackets.is_empty() {
        return spans;
    }
    let mut out: Vec<Span> = Vec::with_capacity(spans.len() + 2);
    let mut at = 0;
    for span in spans {
        let mut run = String::new();
        let mut run_kind = span.kind;
        for (offset_in_line, character) in span.text.char_indices() {
            let kind = brackets
                .kind_at(line_start + at + offset_in_line)
                .unwrap_or(span.kind);
            if !run.is_empty() && kind != run_kind {
                out.push(Span {
                    text: std::mem::take(&mut run),
                    kind: run_kind,
                });
            }
            run_kind = kind;
            run.push(character);
        }
        if !run.is_empty() {
            out.push(Span {
                text: run,
                kind: run_kind,
            });
        }
        at += span.text.len();
    }
    out
}

fn plain(line: &str) -> Vec<Span> {
    let mut spans = Vec::new();
    if !line.is_empty() {
        spans.push(Span {
            text: line.to_string(),
            kind: Kind::Plain,
        });
    }
    spans
}

/// One line's characters, the spans taken so far, and the start of the pending plain run.
struct Line {
    chars: Vec<char>,
    spans: Vec<Span>,
    plain: usize,
    at: usize,
}

fn text(chars: &[char], from: usize, to: usize) -> String {
    chars[from..to].iter().collect()
}

impl Line {
    fn new(line: &str) -> Self {
        Self {
            chars: line.chars().collect(),
            spans: Vec::new(),
            plain: 0,
            at: 0,
        }
    }

    fn len(&self) -> usize {
        self.chars.len()
    }

    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn starts(&self, needle: &str) -> bool {
        needle
            .chars()
            .enumerate()
            .all(|(ahead, expected)| self.peek(ahead) == Some(expected))
    }

    /// Takes `from..to` as `kind` and moves the cursor to `to`. A plain span is left to the pending
    /// run, so two plain stretches never become two spans.
    fn span(&mut self, from: usize, to: usize, kind: Kind) {
        self.at = to;
        if to <= from || kind == Kind::Plain {
            return;
        }
        if from > self.plain {
            self.spans.push(Span {
                text: text(&self.chars, self.plain, from),
                kind: Kind::Plain,
            });
        }
        self.spans.push(Span {
            text: text(&self.chars, from, to),
            kind,
        });
        self.plain = to;
    }

    fn finish(mut self) -> Vec<Span> {
        if self.plain < self.chars.len() {
            let tail = Span {
                text: text(&self.chars, self.plain, self.chars.len()),
                kind: Kind::Plain,
            };
            self.spans.push(tail);
        }
        self.spans
    }

    /// Whether everything before the cursor is indentation.
    fn at_line_start(&self) -> bool {
        self.chars[..self.at].iter().all(|c| *c == ' ' || *c == '\t')
    }

    /// A run of `character` starting at the cursor, as its end.
    fn run(&self, at: usize, character: char) -> usize {
        let mut end = at;
        while self.chars.get(end) == Some(&character) {
            end += 1;
        }
        end
    }

    /// A `"`-quoted body from `at` to just past its closing quote, escapes honoured; an unterminated
    /// body runs to the end of the line.
    fn quoted(&self, at: usize, quote: char) -> usize {
        let mut end = at + 1;
        while end < self.chars.len() {
            match self.chars[end] {
                '\\' => end += 2,
                c if c == quote => return end + 1,
                _ => end += 1,
            }
        }
        self.chars.len()
    }

    /// A word (`ident`, `-`, `1`, `.`) from `at` to its end.
    fn word(&self, at: usize) -> usize {
        let mut end = at;
        while end < self.chars.len() && (self.chars[end].is_alphanumeric() || self.chars[end] == '_')
        {
            end += 1;
        }
        end
    }
}

fn is_word_start(character: char) -> bool {
    character.is_alphabetic() || character == '_'
}

const RUST_KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "union",
    "unsafe", "use", "where", "while",
];

impl Line {
    /// `/*` to a `*/` on the same line, else to the end of the line.
    fn block_comment(&self, at: usize) -> usize {
        let mut end = at + 2;
        while end + 1 < self.chars.len() {
            if self.chars[end] == '*' && self.chars[end + 1] == '/' {
                return end + 2;
            }
            end += 1;
        }
        self.chars.len()
    }

    /// `r"…"` and `r#"…"#` from `at` (which points at the `r`), if this is a raw string at all.
    fn raw_string(&self, at: usize) -> Option<usize> {
        let mut open = at + 1;
        while self.chars.get(open) == Some(&'#') {
            open += 1;
        }
        if self.chars.get(open) != Some(&'"') {
            return None;
        }
        let hashes = open - at - 1;
        let mut end = open + 1;
        while end < self.chars.len() {
            if self.chars[end] == '"' && (0..hashes).all(|i| self.chars.get(end + 1 + i) == Some(&'#'))
            {
                return Some(end + 1 + hashes);
            }
            end += 1;
        }
        Some(self.chars.len())
    }

    /// `'a'` and `'\n'` from `at`, but not a lifetime such as the `'a` of `&'a str`.
    fn char_literal(&self, at: usize) -> Option<usize> {
        let body = match self.chars.get(at + 1)? {
            '\\' => {
                let mut end = at + 2;
                while let Some(character) = self.chars.get(end) {
                    if character.is_ascii_alphanumeric() || *character == '{' || *character == '}' {
                        end += 1;
                    } else {
                        break;
                    }
                }
                end
            }
            _ => at + 2,
        };
        match self.chars.get(body) == Some(&'\'') {
            true => Some(body + 1),
            false => None,
        }
    }

    /// A Rust number literal, including its prefix (`0x1f`), its fraction and its suffix (`1.0f32`);
    /// `1..2` and `1.max(2)` stop at the dot.
    fn number(&self, at: usize) -> usize {
        let mut end = at;
        let mut fraction = false;
        while let Some(character) = self.chars.get(end) {
            if character.is_ascii_alphanumeric() || *character == '_' {
                end += 1;
            } else if *character == '.' && !fraction {
                let next = self.chars.get(end + 1);
                if !next.is_some_and(char::is_ascii_digit) {
                    break;
                }
                fraction = true;
                end += 1;
            } else {
                break;
            }
        }
        end
    }
}

fn rust(line: &str) -> Vec<Span> {
    let mut line = Line::new(line);
    while line.at < line.len() {
        let at = line.at;
        let character = line.chars[at];
        if line.starts("//") {
            line.span(at, line.len(), Kind::Comment);
        } else if line.starts("/*") {
            let end = line.block_comment(at);
            line.span(at, end, Kind::Comment);
        } else if character == '"' {
            let end = line.quoted(at, '"');
            line.span(at, end, Kind::String);
        } else if character == 'r' && line.raw_string(at).is_some() {
            let end = line.raw_string(at).expect("just checked");
            line.span(at, end, Kind::String);
        } else if character == '\'' {
            match line.char_literal(at) {
                Some(end) => line.span(at, end, Kind::String),
                None => line.at = at + 1,
            }
        } else if character.is_ascii_digit() {
            let end = line.number(at);
            line.span(at, end, Kind::Number);
        } else if is_word_start(character) {
            let end = line.word(at);
            let word = text(&line.chars, at, end);
            match RUST_KEYWORDS.contains(&word.as_str()) {
                true => line.span(at, end, Kind::Keyword),
                false => line.at = end,
            }
        } else {
            line.at = at + 1;
        }
    }
    line.finish()
}

impl Line {
    /// `<!--` to a `-->` on the same line, else to the end of the line.
    fn html_comment(&self, at: usize) -> usize {
        let mut end = at + 4;
        while end + 2 < self.chars.len() {
            if self.chars[end] == '-' && self.chars[end + 1] == '-' && self.chars[end + 2] == '>' {
                return end + 3;
            }
            end += 1;
        }
        self.chars.len()
    }

    /// A backtick run from `at` to just past the `run` backticks that close it, else to the end of
    /// the line: inline code, and a fence, whose closing run is on another line.
    fn backticks(&self, at: usize, run: usize) -> usize {
        let mut end = at + run;
        while end < self.chars.len() {
            if self.chars[end] == '`' {
                let close = self.run(end, '`');
                if close - end >= run {
                    return close;
                }
            }
            end += 1;
        }
        self.chars.len()
    }
}

fn markdown(line: &str) -> Vec<Span> {
    let mut line = Line::new(line);
    while line.at < line.len() {
        let at = line.at;
        let character = line.chars[at];
        let start = line.at_line_start();
        if line.starts("<!--") {
            let end = line.html_comment(at);
            line.span(at, end, Kind::Comment);
        } else if start && character == '#' {
            // An ATX heading's markers, coloured like a keyword as `markup.heading` is.
            let end = line.run(at, '#');
            line.span(at, end, Kind::Keyword);
        } else if start && (character == '>' || character == '-' || character == '+' || character == '*') {
            line.span(at, at + 1, Kind::Keyword);
        } else if start && character.is_ascii_digit() {
            let end = line.word(at);
            match line.chars.get(end) == Some(&'.') || line.chars.get(end) == Some(&')') {
                true => line.span(at, end + 1, Kind::Number),
                false => line.at = at + 1,
            }
        } else if character == '[' && matches!(line.peek(1), Some(' ' | 'x' | 'X')) && line.peek(2) == Some(']') {
            // A task list's checkbox.
            line.span(at, at + 3, Kind::Keyword);
        } else if character == '`' {
            let run = line.run(at, '`');
            let end = line.backticks(at, run - at);
            line.span(at, end, Kind::String);
        } else if character == ']' && line.peek(1) == Some('(') {
            // A link's destination, coloured like a string as `markup.underline.link` is.
            let mut end = at + 2;
            while end < line.len() && line.chars[end] != ')' {
                end += 1;
            }
            let end = if end < line.len() { end + 1 } else { line.len() };
            line.span(at + 1, end, Kind::String);
        } else if (character == '*' || character == '_')
            && (start || line.chars[at - 1].is_whitespace())
            && line.chars.get(at + 1).is_some_and(|next| !next.is_whitespace())
        {
            // An emphasis marker, coloured like a keyword.
            let end = line.run(at, character);
            line.span(at, end, Kind::Keyword);
        } else {
            line.at = at + 1;
        }
    }
    line.finish()
}

impl Line {
    /// `"""` and `'''` from `at`, else a single-quoted body.
    fn toml_string(&self, at: usize) -> usize {
        let quote = self.chars[at];
        if self.chars.get(at + 1) == Some(&quote) && self.chars.get(at + 2) == Some(&quote) {
            let mut end = at + 3;
            while end + 2 < self.chars.len() {
                if self.chars[end] == quote
                    && self.chars[end + 1] == quote
                    && self.chars[end + 2] == quote
                {
                    return end + 3;
                }
                end += 1;
            }
            return self.chars.len();
        }
        match quote {
            // A basic string has escapes.
            '"' => self.quoted(at, quote),
            // A literal string has none: the next `'` closes it.
            _ => {
                let mut end = at + 1;
                while end < self.chars.len() {
                    if self.chars[end] == quote {
                        return end + 1;
                    }
                    end += 1;
                }
                self.chars.len()
            }
        }
    }

    /// A TOML integer, float or date: digits and the letters of its suffix, plus `_`, `.`, `:` and
    /// `-` so that `2024-01-01` stays one token.
    fn toml_number(&self, at: usize) -> usize {
        let mut end = at;
        while let Some(character) = self.chars.get(end) {
            let number = character.is_ascii_alphanumeric()
                || matches!(character, '_' | '.' | ':' | '+' | '-');
            if !number {
                break;
            }
            end += 1;
        }
        end
    }
}

fn toml(line: &str) -> Vec<Span> {
    let mut line = Line::new(line);
    while line.at < line.len() {
        let at = line.at;
        let character = line.chars[at];
        if character == '#' {
            line.span(at, line.len(), Kind::Comment);
        } else if character == '[' && line.at_line_start() {
            // A table header, `[table]` or `[[array]]`.
            let mut end = at;
            while end < line.len() && line.chars[end] != ']' {
                end += 1;
            }
            if end < line.len() {
                end += 1;
            }
            if line.chars.get(end) == Some(&']') {
                end += 1;
            }
            line.span(at, end, Kind::Keyword);
        } else if character == '"' || character == '\'' {
            let end = line.toml_string(at);
            line.span(at, end, Kind::String);
        } else if character.is_ascii_digit() {
            let end = line.toml_number(at);
            line.span(at, end, Kind::Number);
        } else if is_word_start(character) {
            let end = line.word(at);
            let word = text(&line.chars, at, end);
            match matches!(word.as_str(), "true" | "false" | "nan" | "inf") {
                true => line.span(at, end, Kind::Keyword),
                false => line.at = end,
            }
        } else {
            line.at = at + 1;
        }
    }
    line.finish()
}


#[cfg(test)]
mod tests {
    use super::*;

    /// The spans a screenshot shows: everything that is not plain.
    fn tokens(line: &str, language: Language) -> Vec<(String, Kind)> {
        line_spans(line, language)
            .into_iter()
            .filter(|span| span.kind != Kind::Plain)
            .map(|span| (span.text, span.kind))
            .collect()
    }

    fn span(text: &str, kind: Kind) -> (String, Kind) {
        (text.to_string(), kind)
    }

    /// The invariant the renderer relies on: the spans are the line, cut up.
    fn covers(line: &str, language: Language) {
        let joined: String = line_spans(line, language)
            .into_iter()
            .map(|span| span.text)
            .collect();
        assert_eq!(joined, line, "{language:?} line {line:?}");
    }

    #[test]
    fn rust_colours_keywords_strings_comments_and_numbers() {
        assert_eq!(
            tokens("fn main() { let s = \"42\"; } // 7", Language::Rust),
            [
                span("fn", Kind::Keyword),
                span("let", Kind::Keyword),
                span("\"42\"", Kind::String),
                span("// 7", Kind::Comment),
            ]
        );
        assert_eq!(
            tokens("    let greeting = \"rscode on gpui_web\";", Language::Rust),
            [
                span("let", Kind::Keyword),
                span("\"rscode on gpui_web\"", Kind::String),
            ]
        );
    }

    #[test]
    fn rust_numbers_are_numbers() {
        assert_eq!(
            tokens("let x: &'a str = 0x1f;", Language::Rust),
            [span("let", Kind::Keyword), span("0x1f", Kind::Number)]
        );
        assert_eq!(
            tokens("let n = 1_000.5f32;", Language::Rust),
            [span("let", Kind::Keyword), span("1_000.5f32", Kind::Number)]
        );
        assert_eq!(
            tokens("let r = 1..2;", Language::Rust),
            [span("let", Kind::Keyword), span("1", Kind::Number), span("2", Kind::Number)]
        );
    }

    #[test]
    fn rust_tells_a_char_literal_from_a_lifetime() {
        assert_eq!(
            tokens("let c = 'x';", Language::Rust),
            [span("let", Kind::Keyword), span("'x'", Kind::String)]
        );
        assert_eq!(
            tokens("fn f(&'a str) {}", Language::Rust),
            [span("fn", Kind::Keyword)],
            "a lifetime stays plain"
        );
    }

    #[test]
    fn rust_block_comment_and_raw_string() {
        assert_eq!(
            tokens("/* note */ r#\"a \"b\"#", Language::Rust),
            [
                span("/* note */", Kind::Comment),
                span("r#\"a \"b\"#", Kind::String),
            ]
        );
    }

    #[test]
    fn markdown_colours_headings_code_and_comments() {
        assert_eq!(
            tokens("## a `code` span", Language::Markdown),
            [span("##", Kind::Keyword), span("`code`", Kind::String)]
        );
        assert_eq!(
            tokens("Ported from `native/` to the browser.", Language::Markdown),
            [span("`native/`", Kind::String)]
        );
        assert_eq!(
            tokens("<!-- three buffers, one canvas -->", Language::Markdown),
            [span("<!-- three buffers, one canvas -->", Kind::Comment)]
        );
        assert_eq!(
            tokens("- [x] P0: a view on a canvas", Language::Markdown),
            [span("-", Kind::Keyword), span("[x]", Kind::Keyword)]
        );
        assert_eq!(
            tokens("- [ ] open a real folder", Language::Markdown),
            [span("-", Kind::Keyword), span("[ ]", Kind::Keyword)]
        );
    }

    #[test]
    fn toml_colours_tables_strings_comments_and_numbers() {
        assert_eq!(
            tokens("[package]", Language::Toml),
            [span("[package]", Kind::Keyword)]
        );
        assert_eq!(
            tokens("[[bin]]", Language::Toml),
            [span("[[bin]]", Kind::Keyword)]
        );
        assert_eq!(
            tokens("name = \"rscode-web-feasibility\" # the crate", Language::Toml),
            [
                span("\"rscode-web-feasibility\"", Kind::String),
                span("# the crate", Kind::Comment),
            ]
        );
        assert_eq!(
            tokens("lto = true", Language::Toml),
            [span("true", Kind::Keyword)]
        );
        assert_eq!(
            tokens("codegen-units = 1", Language::Toml),
            [span("1", Kind::Number)]
        );
    }

    #[test]
    fn every_line_survives_its_spans() {
        for line in [
            "fn main() {",
            "    let greeting = \"rscode on gpui_web\";",
            "    println!(\"{greeting}\");",
            "}",
            "",
            "/* unterminated",
            "let s = \"unterminated",
            "// tail",
        ] {
            covers(line, Language::Rust);
        }
        for line in [
            "# rscode-web",
            "",
            "<!-- three buffers, one canvas -->",
            "- [x] P0: a view on a canvas",
            "Ported from `native/` to the browser.",
            "- [ ] open a real folder",
            "```",
            "# a **bold** and _italic_ line",
            "[link](https://example.com)",
        ] {
            covers(line, Language::Markdown);
        }
        for line in [
            "[package]",
            "name = \"rscode-web-feasibility\"",
            "edition = \"2024\"",
            "",
            "# one canvas through WebGL2",
            "[[bin]]",
            "codegen-units = 1",
            "opt-level = 's'",
        ] {
            covers(line, Language::Toml);
        }
        covers("no colours here", Language::Plain);
    }

    /// The colour each bracket of `text` draws in, in document order: the span's text and its kind.
    fn brackets(text: &str) -> Vec<(String, Kind)> {
        let pass = Brackets::of(text, Language::Rust);
        line_spans_with_brackets(text, 0, Language::Rust, &pass)
            .into_iter()
            .filter(|span| matches!(span.kind, Kind::Bracket(_) | Kind::UnexpectedBracket))
            .map(|span| (span.text, span.kind))
            .collect()
    }

    #[test]
    fn brackets_take_the_colour_their_nesting_depth_names() {
        // A pair's colour is the depth of the pair it is in: the call's parentheses and the body's
        // braces are siblings, both at depth 0, and the call inside the body is one deeper. That is
        // `level % 3` over the pool upstream builds from the six keys (`brackets.ts`
        // `BracketInfo.nestingLevel`).
        assert_eq!(
            brackets("fn main() {\n    f();\n}"),
            [
                span("(", Kind::Bracket(0)),
                span(")", Kind::Bracket(0)),
                span("{", Kind::Bracket(0)),
                span("(", Kind::Bracket(1)),
                span(")", Kind::Bracket(1)),
                span("}", Kind::Bracket(0)),
            ]
        );
        // A fourth level wraps back to the first colour.
        assert_eq!(
            brackets("f(g(h(i())))"),
            [
                span("(", Kind::Bracket(0)),
                span("(", Kind::Bracket(1)),
                span("(", Kind::Bracket(2)),
                span("(", Kind::Bracket(0)),
                span(")", Kind::Bracket(0)),
                span(")", Kind::Bracket(2)),
                span(")", Kind::Bracket(1)),
                span(")", Kind::Bracket(0)),
            ]
        );
    }

    #[test]
    fn a_bracket_with_no_partner_is_unexpected() {
        // A closer with no opener, which is `BracketInfo.isInvalid` for an
        // `AstNodeKind.UnexpectedClosingBracket`.
        assert_eq!(brackets("}\n"), [span("}", Kind::UnexpectedBracket)]);
        // An opener the document never closes, and everything inside it, which is what
        // `parentPairIsIncomplete` marks.
        assert_eq!(
            brackets("fn main() {\n    f();\n"),
            [
                span("(", Kind::Bracket(0)),
                span(")", Kind::Bracket(0)),
                span("{", Kind::UnexpectedBracket),
                span("(", Kind::UnexpectedBracket),
                span(")", Kind::UnexpectedBracket),
            ]
        );
        // A closer that does not match the innermost opener is unexpected, and the pair it crossed
        // is left whole: this pass pops the top of the stack or nothing, where upstream searches the
        // stack for a matching opener (`brackets.ts`).
        assert_eq!(
            brackets("([)]"),
            [
                span("(", Kind::Bracket(0)),
                span("[", Kind::Bracket(1)),
                span(")", Kind::UnexpectedBracket),
                span("]", Kind::Bracket(1)),
            ]
        );
    }

    #[test]
    fn a_bracket_in_a_string_or_a_comment_is_not_a_bracket() {
        assert_eq!(
            brackets("let s = \"{ (\";\n// } )\nlet t = 1;"),
            []
        );
        // The call around the string is still a pair, and the string's own braces stay a string.
        let spans = line_spans_with_brackets(
            "println!(\"{greeting}\")",
            0,
            Language::Rust,
            &Brackets::of("println!(\"{greeting}\")", Language::Rust),
        );
        assert!(spans.iter().any(|span| span.text == "\"{greeting}\"" && span.kind == Kind::String));
        assert!(spans.iter().any(|span| span.text == "(" && span.kind == Kind::Bracket(0)));
    }

    #[test]
    fn a_pair_knows_both_of_its_ends() {
        let text = "fn main() {\n    f();\n}";
        let pass = Brackets::of(text, Language::Rust);
        let open = text.find('{').expect("a body");
        let close = text.rfind('}').expect("a body");
        assert_eq!(pass.pair_at(open), Some((open, close)));
        assert_eq!(pass.pair_at(close), Some((open, close)));
        // A bracket with no partner has no box to draw.
        let unclosed = Brackets::of("fn main() {", Language::Rust);
        assert_eq!(unclosed.pair_at("fn main() {".find('{').expect("a body")), None);
        assert_eq!(Brackets::of("} ", Language::Rust).pair_at(0), None);
        // Plain text declares no brackets, so nothing in it is colourised.
        assert!(Brackets::of("fn main() { }", Language::Plain).is_empty());
    }

    #[test]
    fn every_line_still_survives_the_bracket_pass() {
        let text = "fn main() {\n    let s = \"{ (\";\n}\n";
        let pass = Brackets::of(text, Language::Rust);
        let mut start = 0;
        for line in text.split('\n') {
            let joined: String = line_spans_with_brackets(line, start, Language::Rust, &pass)
                .into_iter()
                .map(|span| span.text)
                .collect();
            assert_eq!(joined, line);
            start += line.len() + 1;
        }
    }
}
