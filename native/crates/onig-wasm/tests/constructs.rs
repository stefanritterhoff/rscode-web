//! One test per construct, named for the Oniguruma behaviour, each carrying the grammar that needs it.
//!
//! Two kinds of test live here, and the difference is the point of the file:
//!
//! - **Supported.** The pattern runs and the assertion is the span Oniguruma answers for the same pattern and text - the
//!   value the desktop engine (`native/vendor/onig`) gives, which `crates/textmate` links there.
//! - **Unsupported.** The pattern answers `Err` naming the construct, which `crates/textmate`'s `Scanner::new` prints and
//!   drops the rule for. Written out so a construct cannot quietly become a wrong match later.
//!
//! `cargo test -p onig-wasm` runs all of it on the host in well under a second: this crate's semantics are the same on
//! both targets, which is why this is a host job and not a wasm one. The grammars' own patterns are counted by
//! `tests/inventory.rs`.

mod support;

use onig_wasm::{Captures, Regex, RegexOptions, Region, SearchOptions, Syntax};

use support::refuses_naming;

/// The text a grammar is tokenized as is one line plus its newline (`grammar.rs` `tokenize_line`), so `$` is the end of
/// the line rather than of the text: `rust.tmLanguage.json`'s line comment is `(//).*$` and it is a whole line's colour.
#[test]
fn dollar_is_the_end_of_the_line_and_caret_its_start() {
    let comment = Regex::with_options("(//).*$", RegexOptions::REGEX_OPTION_CAPTURE_GROUP, Syntax::default()).expect("compiles");
    assert_eq!(comment.find("// a comment\n"), Some((0, 12)));
    assert_eq!(comment.find("fn main() {\n"), None);
    let indent = Regex::new(r"^(\s*)").expect("compiles");
    assert_eq!(indent.captures("    let x = 1;\n").and_then(|captures| captures.pos(1)), Some((0, 4)));
    assert_eq!(indent.captures("no indent\n").and_then(|captures| captures.pos(1)), Some((0, 0)));
    // `$` inside a class is the character, so neither is rewritten.
    assert_eq!(Regex::new("[a$]+").expect("compiles").find("x$a"), Some((1, 3)));
}

/// `section_headers.rs` and `find/search.rs` search a whole document rather than one line, so `^` and `$` are per line
/// there too.
#[test]
fn every_line_has_its_own_start_and_end() {
    let word = Regex::new(r"^(\w+)").expect("compiles");
    assert_eq!(word.find("one\ntwo\n"), Some((0, 3)));
    let end = Regex::new(r"(\w+)$").expect("compiles");
    assert_eq!(end.find("one\ntwo\n"), Some((0, 3)));
    let second = end.captures_iter("one\ntwo\n").filter_map(|captures| captures.pos(1)).collect::<Vec<_>>();
    assert_eq!(second, vec![(0, 3), (4, 7)]);
}

/// `\A` and `\z` are the ends of the text: `\A` in 644 patterns of 18 grammars (cpp's `(?:\A|\Z)` prefix), `\z` in 11.
#[test]
fn a_and_z_are_the_ends_of_the_text() {
    assert_eq!(Regex::new(r"\A(\w+)").expect("compiles").find("one two\n"), Some((0, 3)));
    assert_eq!(Regex::new(r"\A(\w+)").expect("compiles").find(" one two\n"), None);
    // `\z` is the end of the *text*, so a text that ends in a newline has no word character there: Oniguruma answers no
    // match too, which is why `rule.rs`'s rewrite of `\z` is about `\n` at all.
    assert_eq!(Regex::new(r"(\w+)\z").expect("compiles").find("one two\n"), None);
    assert_eq!(Regex::new(r"(\w+)\z").expect("compiles").find("one two"), Some((4, 7)));
}

/// `\G`: 1,291 patterns of 49 grammars - 266 of `markdown.tmLanguage.json`'s, 246 of `yaml.tmLanguage.json`'s, 127 of
/// `cpp.tmLanguage.json`'s. `regex` has no anchor for "where the search started", so the escape is dropped when the
/// pattern is compiled and every match is checked against the offset it was searched from. That is what `\G` means in
/// the shape a grammar writes it, `(^|\G)`; it is an approximation, and the second half of this test says where:
/// Oniguruma also lets a branch that is not `\G` match later in the line.
#[test]
fn g_is_where_the_search_started() {
    let rule = Regex::with_options(r"(^|\G)([0-9]+)", RegexOptions::REGEX_OPTION_CAPTURE_GROUP, Syntax::default()).expect("compiles");
    let search = |from: usize| {
        let mut region = Region::new();
        let start = rule.search_with_options("12 ab 34", from, 10, SearchOptions::SEARCH_OPTION_NONE, Some(&mut region));
        start.map(|start| (start, region.pos(0)))
    };
    assert_eq!(search(0), Some((0, Some((0, 2)))));
    assert_eq!(search(6), Some((6, Some((6, 8)))));
    // From 3 it matches nothing: `\G` is where the search started, not wherever a number happens to be.
    assert_eq!(search(3), None);
    let anchored = Regex::new(r"\G\s*(\*)").expect("compiles");
    assert_eq!(anchored.find("  * item\n"), Some((0, 3)));
    assert_eq!(anchored.find("x * item\n"), None);
}

/// An inline flag: 934 patterns toggle `(?i)`, 315 scope it as `(?i:..)`, and `(?x)` writes the pattern across lines with
/// comments in `swift.tmLanguage.json`.
#[test]
fn inline_flags_change_the_match_where_they_stand() {
    assert_eq!(Regex::new(r"(?i)abc").expect("compiles").find("xABC"), Some((1, 4)));
    assert_eq!(Regex::new(r"(?i:abc)d").expect("compiles").find("xABCd"), Some((1, 5)));
    assert_eq!(Regex::new("a(?i)bc").expect("compiles").find("aBC"), Some((0, 3)));
    // `(?-i:..)` turns the flag back off where it stands; a lower-case `a` is what it wants.
    assert_eq!(Regex::new("(?i)(?-i:a)b").expect("compiles").find("Ab"), None);
    assert_eq!(Regex::new("(?i)(?-i:a)b").expect("compiles").find("aB"), Some((0, 2)));
    // `(?x)`: the whitespace and `#` comments are not part of the pattern.
    let extended = Regex::new(
        r"(?x)
  (/)
  (/)   # two slashes, written across lines with a comment between them
",
    )
    .expect("compiles");
    assert_eq!(extended.find("x//y"), Some((1, 3)));
}

/// `REGEX_OPTION_MULTILINE` is Oniguruma's "`.` matches a newline", which is `regex`'s `s` and not its `m` - the two
/// places the port passes it (`contextkey.rs` `JsRegex::new`, `section_headers.rs`) both mean a JavaScript `s` flag.
#[test]
fn the_multiline_option_is_dot_matches_a_newline() {
    let dot = "a.b";
    assert_eq!(Regex::with_options(dot, RegexOptions::REGEX_OPTION_MULTILINE, Syntax::default()).expect("compiles").find("a\nb"), Some((0, 3)));
    assert_eq!(Regex::with_options(dot, RegexOptions::REGEX_OPTION_NONE, Syntax::default()).expect("compiles").find("a\nb"), None);
}

/// A Unicode property: 150 patterns of 11 grammars, and `\p{Alpha}`, `\p{Cntrl}` and `\p{^Sc}` are Oniguruma's names for
/// the sets `regex` spells `Alphabetic`, `Cc` and `\P{Sc}`.
#[test]
fn unicode_properties_are_oniguruma_s_names() {
    assert_eq!(Regex::new(r"\p{Alpha}+").expect("compiles").find("1abc"), Some((1, 4)));
    assert_eq!(Regex::new(r"\p{Cntrl}").expect("compiles").find("a\x07b"), Some((1, 2)));
    assert_eq!(Regex::new(r"\p{^Sc}").expect("compiles").find("$a"), Some((1, 2)));
    assert_eq!(Regex::new(r"[\p{Nd}]+").expect("compiles").find("a123"), Some((1, 4)));
    assert_eq!(Regex::new(r"\p{Lu}\p{Ll}").expect("compiles").find("xAb"), Some((1, 3)));
}

/// A POSIX class: 93 patterns of 9 grammars, `[[:^xdigit:]]` included.
#[test]
fn posix_classes_are_the_ascii_sets() {
    assert_eq!(Regex::new(r"[[:alpha:]]+").expect("compiles").find("1abc"), Some((1, 4)));
    assert_eq!(Regex::new(r"[[:^xdigit:]]+").expect("compiles").find("xyz1").map(|(start, end)| (start, end)), Some((0, 3)));
    assert_eq!(Regex::new(r"[[:xdigit:]]+").expect("compiles").find("zab1"), Some((1, 4)));
    assert_eq!(Regex::new(r"[[:digit:]]+").expect("compiles").find("a12"), Some((1, 3)));
    assert_eq!(Regex::new(r"[[:word:]]+").expect("compiles").find("-a_1-"), Some((1, 4)));
}

/// `\h` is a hex digit: 28 patterns of 5 grammars (`less`, `scss`, `ruby`, `objective-c`, and JavaScript's own regex
/// grammar).
#[test]
fn h_is_a_hex_digit() {
    assert_eq!(Regex::new(r"\h{3}").expect("compiles").find("xabcy"), Some((1, 4)));
    assert_eq!(Regex::new(r"\h{3}").expect("compiles").find("abz"), None);
    assert_eq!(Regex::new(r"#(\h{3})").expect("compiles").find("#abc"), Some((0, 4)));
}

/// `\R` is a line break, a CRLF taken as one: 6 patterns of `less.tmLanguage.json`.
#[test]
fn r_is_a_line_break() {
    assert_eq!(Regex::new(r"a\Rb").expect("compiles").find("a\r\nb"), Some((0, 4)));
    assert_eq!(Regex::new(r"a\Rb").expect("compiles").find("a\nb"), Some((0, 3)));
}

/// `\Q..\E` quotes what follows to `\E`: 3 patterns of `swift.tmLanguage.json`.
#[test]
fn q_quotes_what_follows_to_e() {
    assert_eq!(Regex::new(r"\Qa.b\E").expect("compiles").find("xa.b"), Some((1, 4)));
    assert_eq!(Regex::new(r"\Qa.b\E").expect("compiles").find("axb"), None);
}

/// An octal escape is its character: one pattern, in `swift.tmLanguage.json`.
#[test]
fn an_octal_escape_is_its_character() {
    assert_eq!(Regex::new(r"\0").expect("compiles").find("a\u{0}b"), Some((1, 2)));
    assert_eq!(Regex::new(r"\07").expect("compiles").find("a\x07b"), Some((1, 2)));
}

/// A hex escape and a named group are `regex`'s own syntax and a grammar writes both: `\x{..}` in 323 patterns of 12
/// grammars, `(?<name>..)` in 101 of 12.
#[test]
fn hex_escapes_and_named_groups_run_as_written() {
    assert_eq!(Regex::new(r"\x{1F600}").expect("compiles").find("a\u{1F600}b"), Some((1, 5)));
    assert_eq!(Regex::new(r"(?<attr>[\w-]+)=").expect("compiles").captures("data-x=1").and_then(|captures| captures.at(1)), Some("data-x"));
}

/// `\<` and `\>` are the characters here rather than word boundaries, because
/// `crates/app/src/editor/in_place_replace.rs` needs VS Code's own `wordHelper.ts` read that way - its
/// `DEFAULT_WORD_REGEXP` escapes every separator, `[^\...\<\>]` among them. It is the one place this crate deliberately
/// answers something other than Oniguruma, and no built-in grammar uses either escape.
#[test]
fn an_escaped_angle_bracket_is_the_character() {
    assert_eq!(Regex::new(r"a\<b").expect("compiles").find("a<b"), Some((0, 3)));
    assert_eq!(Regex::new(r"[^\<\>]+").expect("compiles").find("<a>"), Some((1, 2)));
}

/// A lookaround cannot be honoured: 13,469 patterns of 71 grammars, among them `rust.tmLanguage.json`'s block comments
/// and half its operators and two thirds of `javascript.tmLanguage.json`'s rules. The refusal names the construct, and
/// `rule.rs`'s rewrite of `\z` into `$(?!\n)(?<!\n)` is refused the same way (11 patterns of 8 grammars).
#[test]
fn lookaround_is_refused_by_name() {
    refuses_naming(r"(?<=\W)case(?!\w)", "(?<=..)");
    refuses_naming(r"[^*]++(?!/)", "a possessive quantifier");
    refuses_naming(r"(?=\s)", "(?=..)");
    refuses_naming(r"(?<![\w$])\$", "(?<!..)");
    refuses_naming(r"$(?!\n)(?<!\n)", "(?!..)");
}

/// An atomic group (516 patterns of 24 grammars) and a possessive quantifier (1,673 of 34) cannot be honoured: `regex`
/// backtracks into both. `cpp.tmLanguage.json`'s whitespace-and-comment prefix is an atomic group around a possessive
/// quantifier.
#[test]
fn atomic_groups_and_possessive_quantifiers_are_refused_by_name() {
    refuses_naming(r"(?>(a+))b", "(?>..)");
    refuses_naming(r"[^*]++(\*/)", "a possessive quantifier");
    refuses_naming(r"\s*+(\S+)", "a possessive quantifier");
}

/// A backreference cannot be honoured: 442 patterns of 35 grammars, `(\w)\1` in an `end` pattern being the commonest once
/// `rule.rs` has not already replaced it with the text of the capture.
#[test]
fn backreferences_are_refused_by_name() {
    refuses_naming(r"(\w)\1", "\\1");
}

/// The rest of the dialect that cannot be honoured, with its count in the 83 built-in grammar files.
#[test]
fn the_rest_are_refused_by_name() {
    refuses_naming(r"a\Kb", "\\K"); // 2 patterns of 2 grammars
    refuses_naming(r"\X", "\\X"); // 0
    refuses_naming(r"(\w+)\Z", "\\Z"); // 629 patterns of 5 grammars, cpp's `(?:\A|\Z)` among them
    refuses_naming(r"\G(?=(?~\*/)$)", "(?~"); // 2 patterns of csharp.tmLanguage.json
    refuses_naming(r"(?(<chomp>)|x)", "(?("); // 3 patterns of 3 yaml grammars
    refuses_naming(r"\g<1>", "\\g<"); // 248 patterns of 18 grammars
}

/// `search_with_options` answers where the match *starts*, as `onig_search` does; the end is `region.pos(0)`.
#[test]
fn a_search_answers_the_start_and_the_region_the_groups() {
    let regex = Regex::new(r"(\w+)=(\w+)").expect("compiles");
    let mut region = Region::new();
    let found = regex.search_with_options("a=1 b=2", 0, 7, SearchOptions::SEARCH_OPTION_NONE, Some(&mut region));
    assert_eq!(found, Some(0));
    assert_eq!(region.len(), 3);
    assert_eq!(region.pos(0), Some((0, 3)));
    assert_eq!(region.pos(1), Some((0, 1)));
    assert_eq!(region.pos(2), Some((2, 3)));
    // The bounded search excludes a match that would run past `to`, as `grammar.rs`'s per-line bound needs.
    let letter = Regex::new("b").expect("compiles");
    assert_eq!(letter.search_with_options("ab", 0, 2, SearchOptions::SEARCH_OPTION_NONE, None), Some(1));
    assert_eq!(letter.search_with_options("ab", 0, 1, SearchOptions::SEARCH_OPTION_NONE, None), None);
}

/// `foreach_name` reports each name with the groups it labels, which `editor/section_headers.rs` reads.
#[test]
fn foreach_name_reports_the_groups_a_name_labels() {
    let mut names = Vec::new();
    let regex = Regex::new(r"(?<foo>he)(?<bar>l+)(o)").expect("compiles");
    assert_eq!(
        regex.foreach_name(|name, groups| {
            names.push((name.to_owned(), groups.to_vec()));
            true
        }),
        0
    );
    assert_eq!(names, vec![("foo".to_owned(), vec![1u32]), ("bar".to_owned(), vec![2u32])]);
    // Two groups on one name is a pattern `regex` refuses: absent rather than one of the two.
    assert!(Regex::new("(?<bar>l+)(?<bar>o)").is_err());
}

/// The iterators the call sites use: one match per `(start, end)`, an empty match advancing instead of repeating.
#[test]
fn find_iter_yields_one_pair_per_match() {
    let found: Vec<(usize, usize)> = Regex::new(r"\d+").expect("compiles").find_iter("a12b2").collect();
    assert_eq!(found, vec![(1, 3), (4, 5)]);
    let boundaries: Vec<(usize, usize)> = Regex::new(r"\b").expect("compiles").find_iter("test string").collect();
    assert_eq!(boundaries, vec![(0, 0), (4, 4), (5, 5), (11, 11)]);
}

/// `replace_all` with a literal and with a function of the captures, which `brackets.rs` and the snippet transform use.
#[test]
fn replace_takes_a_literal_or_the_captures() {
    let regex = Regex::new(r"(\w+)=(\w+)").expect("compiles");
    let literal: String = regex.replace_all("a=1 b=2", "<pair>");
    assert_eq!(literal, "<pair> <pair>");
    assert_eq!(regex.replace("a=1 b=2", "<pair>"), "<pair> b=2");
    assert_eq!(
        regex.replace_all("a=1", |captures: &Captures| format!("{}:{}", captures.at(2).unwrap_or_default(), captures.at(1).unwrap_or_default())),
        "1:a"
    );
}

/// A pattern with no closing bracket is an error rather than a match, as it was before any of this.
#[test]
fn a_broken_pattern_is_an_error() {
    assert!(Regex::new("(").is_err());
    assert!(Regex::new("[a").is_err());
    assert!(Regex::with_options("abc", RegexOptions::REGEX_OPTION_CAPTURE_GROUP, Syntax::default()).is_ok());
}
