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

/// The colour of a keyword: Dark Modern's `storage` / `keyword.control` / `keyword`.
pub const KEYWORD: u32 = 0x569cd6;

/// The colour of a string: Dark Modern's `string`.
pub const STRING: u32 = 0xce9178;

/// The colour of a comment: Dark Modern's `comment`.
pub const COMMENT: u32 = 0x6a9955;

/// The colour of a number: Dark Modern's `constant.numeric`.
pub const NUMBER: u32 = 0xb5cea8;

/// What a span of a line is, in the five kinds the editor draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Keyword,
    String,
    Comment,
    Number,
}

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

/// Cuts `spans` at a character column, for the caret: the spans before it, the one character the
/// caret sits on (if any) and the spans after it. The caret's own span keeps its kind, so the
/// character it covers is drawn in its syntax colour over the caret's background.
pub fn split_at(spans: Vec<Span>, column: usize) -> (Vec<Span>, Option<Span>, Vec<Span>) {
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut caret: Option<Span> = None;
    let mut seen = 0usize;
    for span in spans {
        let length = span.text.chars().count();
        if caret.is_some() {
            after.push(span);
            continue;
        }
        if column < seen + length {
            let offset = column - seen;
            let head: String = span.text.chars().take(offset).collect();
            if !head.is_empty() {
                before.push(Span {
                    text: head,
                    kind: span.kind,
                });
            }
            let mut tail = span.text.chars().skip(offset);
            if let Some(character) = tail.next() {
                caret = Some(Span {
                    text: character.to_string(),
                    kind: span.kind,
                });
            }
            let rest: String = tail.collect();
            if !rest.is_empty() {
                after.push(Span {
                    text: rest,
                    kind: span.kind,
                });
            }
        } else {
            before.push(span);
        }
        seen += length;
    }
    (before, caret, after)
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
            tokens("name = \"rscode-web-p0\" # the crate", Language::Toml),
            [
                span("\"rscode-web-p0\"", Kind::String),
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
            "name = \"rscode-web-p0\"",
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

    #[test]
    fn the_caret_lands_on_the_character_it_cuts() {
        // `"rscode"` starts at column 19 on this line, so column 21 is its `s`.
        let line = "    let greeting = \"rscode\";";
        let spans = line_spans(line, Language::Rust);
        for column in [0, 4, 19, 21, line.chars().count() - 1] {
            let (before, caret, after) = split_at(spans.clone(), column);
            let rebuilt: String = before
                .into_iter()
                .chain(caret.clone())
                .chain(after)
                .map(|span| span.text)
                .collect();
            assert_eq!(rebuilt, line, "column {column}");
            let expected = line.chars().nth(column).expect("a character");
            assert_eq!(
                caret.expect("a character under the caret").text,
                expected.to_string(),
                "column {column}"
            );
        }
        let (_, caret, _) = split_at(spans.clone(), 21);
        assert_eq!(
            caret.expect("a character").kind,
            Kind::String,
            "the `s` is in the string"
        );
        let (_, caret, _) = split_at(spans, line.chars().count());
        assert!(
            caret.is_none(),
            "a caret past the last character covers nothing"
        );
    }

    #[test]
    fn split_spans_keep_their_kind_and_their_order() {
        let line = "# a `code` span <!-- note -->";
        let spans = line_spans(line, Language::Markdown);
        let (before, caret, after) = split_at(spans, 6);
        assert_eq!(
            caret.as_ref().expect("a character").kind,
            Kind::String
        );
        assert_eq!(
            before.last().map(|span| span.kind),
            Some(Kind::String),
            "the head of the code span"
        );
        assert_eq!(after.first().map(|span| span.text.as_str()), Some("de`"));
        assert_eq!(
            after.last().map(|span| span.kind),
            Some(Kind::Comment),
            "the comment still follows"
        );
        let joined: String = before
            .into_iter()
            .chain(caret)
            .chain(after)
            .map(|span| span.text)
            .collect();
        assert_eq!(joined, line);
    }
}
