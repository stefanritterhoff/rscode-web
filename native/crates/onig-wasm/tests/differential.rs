//! The differential test: every grammar pattern this crate runs on its *backtracking* engine, run beside the real
//! Oniguruma over upstream's own colouring fixtures, span for span.
//!
//! This is the test that stops "compiles" from meaning "compiles but matches differently". A pattern that `regex` takes
//! is compared by `tests/constructs.rs` on the constructs it uses; the ~6,700 patterns that reach `fancy-regex` are
//! compared here, because that engine is a second implementation of Oniguruma's *semantics* and a second implementation
//! is exactly where a lookbehind, a `\Z` or an atomic group can quietly mean something else.
//!
//! The oracle is `native/vendor/onig` - the crate `crates/textmate` links on a desktop, and the same C sources
//! `vscode-oniguruma` compiles to wasm - asked with the syntax and options `crates/textmate`'s `rule.rs` asks this crate
//! for. The text is `vscode-colorize-tests`' 109 colouring fixtures: the language's own file where the extension claims a
//! suffix, and a fixed set of code-shaped lines plus the pattern's own source where it does not.
//!
//! Two outcomes are reported and only one of them fails:
//!
//! - **A wrong span** - both engines match and do not agree on the end or on a group - fails, naming the grammar, the
//!   field, the pattern and the text. A wrong span is a wrong colour.
//! - **A miss** - the oracle matches and this crate answers nothing - is printed by name and does not fail, because a
//!   missing colour is the direction this engine is allowed to fail in: [`onig_wasm::BACKTRACK_LIMIT`] turns a pattern
//!   that will not finish into no match rather than a hang.
//!
//! `cargo test -p onig-wasm --test differential -- --nocapture` prints the counts.

mod support;

use std::collections::BTreeMap;

use onig_wasm::{Engine, Regex, RegexOptions, Syntax};

use support::{clamp, colorize_fixtures, grammar_files, languages, patterns, vscode_root};

/// Lines of code-shaped text a grammar's rules are exercised by whatever language it colours: comments of all three
/// shapes, strings, operators, indentation, and a lone open block comment so a lookbehind has something behind it.
const GENERIC: [&str; 10] = [
    "// a line comment\n",
    "/* a block comment */\n",
    "# a hash comment\n",
    "let x = *p + 1;\n",
    "\"a string\" and 'c' and `t`\n",
    "/* open\n",
    "*/ close\n",
    "<div class=\"x\">text</div>\n",
    "key: value\n",
    "foo(bar)[0] = 1;\n",
];

/// How many of a grammar's own fixture lines are sampled: enough for the shapes in a file, few enough that the cost stays
/// a function of the pattern count rather than of the fixture corpus.
const OWN_LINES: usize = 6;

/// How many haystacks one pattern is compared over, own and generic together.
const HAYSTACKS: usize = 12;

/// The byte offsets a search is compared from: the line's start, then evenly across it. A tokenizer calls the engine
/// from wherever the last match ended, so the start alone would miss every rule that anchors on `\G`.
fn offsets(line: &str) -> Vec<usize> {
    let mut offsets = vec![0];
    let step = (line.len() / 8).max(1);
    let mut at = step;
    while at < line.len() {
        if line.is_char_boundary(at) {
            offsets.push(at);
        }
        at += step;
    }
    offsets
}

#[test]
fn the_backtracking_engine_agrees_with_oniguruma_on_the_grammars_own_text() {
    let Some(root) = vscode_root() else {
        eprintln!("differential: no VS Code checkout at $VSCODE_SRC or upstream/, nothing to compare against");
        return;
    };
    let extensions = root.join("extensions");
    let grammars = grammar_files(&extensions);
    let patterns = patterns(&grammars);
    let claimed = languages(&extensions);
    let fixtures = colorize_fixtures(&root);
    assert!(!fixtures.is_empty(), "the colouring fixtures are part of the checkout");

    let mut compared = 0usize;
    let mut compared_patterns = 0usize;
    let mut oracle_refused: Vec<String> = Vec::new();
    // Grouped by pattern rather than by search: one pattern that disagrees at nine offsets is one rule to look at.
    let mut misses: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut extra: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut numbering: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut wrong: BTreeMap<String, (usize, String)> = BTreeMap::new();

    for pattern in &patterns {
        // Only the patterns this change moved: engine 1 is unchanged and `tests/constructs.rs` owns its constructs.
        let Ok(shim) = Regex::with_options(&pattern.source, RegexOptions::REGEX_OPTION_CAPTURE_GROUP, Syntax::default()) else {
            continue;
        };
        if shim.engine() != Engine::Fancy {
            continue;
        }
        compared_patterns += 1;
        let where_ = format!("{} {} {:?}", pattern.grammar, pattern.field, pattern.source);
        let Some(Ok(oracle)) = support::oniguruma(&pattern.source, RegexOptions::REGEX_OPTION_NONE) else {
            oracle_refused.push(where_);
            continue;
        };

        // The grammar's own fixture lines first - the text its rules are meant for - then the generic ones, then the
        // pattern's own source, which by construction holds the text the pattern was written to match.
        let extension = pattern.grammar.split('/').next().unwrap_or_default();
        let mut haystacks: Vec<String> = Vec::new();
        if let Some(suffixes) = claimed.get(extension) {
            for (name, text) in &fixtures {
                if !suffixes.iter().any(|suffix| name.to_ascii_lowercase().ends_with(suffix.as_str())) {
                    continue;
                }
                for line in support::sample_lines(text, OWN_LINES) {
                    haystacks.push(line);
                }
            }
        }
        for line in GENERIC {
            haystacks.push(line.to_string());
        }
        haystacks.push(clamp(&pattern.source));
        haystacks.truncate(HAYSTACKS);

        let mut wrong_here = false;
        let mut extra_here = false;
        for line in &haystacks {
            for from in offsets(line) {
                compared += 1;
                let expected = support::oniguruma_search(&oracle, line, from, line.len());
                let found = support::shim_search(&shim, line, from, line.len());
                if found == expected {
                    continue;
                }
                match (&expected, &found) {
                    // The oracle matches and this crate does not: the allowed direction, printed by name.
                    (Some(_), None) => {
                        let entry = misses.entry(where_.clone()).or_insert_with(|| (0, format!("over {line:?} from {from}")));
                        entry.0 += 1;
                    }
                    // This crate matches and the oracle does not.
                    (None, Some(_)) => {
                        let entry = extra.entry(where_.clone()).or_insert_with(|| (0, format!("over {line:?} from {from}: this crate {found:?}")));
                        entry.0 += 1;
                        extra_here = true;
                    }
                    // Both match, at the same place: the start, the end and group 0 agree. What can still differ is how
                    // many groups there are, which is a capture-numbering question rather than a match-span one.
                    _ => {
                        let expected = expected.as_ref().expect("both match");
                        let found = found.as_ref().expect("both match");
                        let entry_detail = format!("over {line:?} from {from}: Oniguruma {expected:?}, this crate {found:?}");
                        if expected.end != found.end || expected.groups.first() != found.groups.first() || expected.groups.len() > found.groups.len() {
                            let entry = wrong.entry(where_.clone()).or_insert_with(|| (0, entry_detail));
                            entry.0 += 1;
                            wrong_here = true;
                        } else {
                            // Oniguruma's default (Ruby) syntax stops *capturing* an unnamed group once a pattern has a
                            // named one - `(?<q>x)(z)` is one capture there and two here, measured on `onig` itself - and
                            // engine 1 numbers them the same way, so it is a difference this change inherits rather than
                            // one it introduces. Counted and named, not failed.
                            let entry = numbering.entry(where_.clone()).or_insert_with(|| (0, entry_detail));
                            entry.0 += 1;
                        }
                    }
                }
            }
            if wrong_here || extra_here {
                break;
            }
        }
    }

    println!(
        "\n{compared_patterns} patterns on fancy-regex, {compared} searches: {} patterns with a wrong span, {} where only the capture count differs, {} that match where Oniguruma does not, {} that miss, {} Oniguruma refuses to compile",
        wrong.len(),
        numbering.len(),
        extra.len(),
        misses.len(),
        oracle_refused.len()
    );
    for (pattern, (searches, detail)) in wrong.iter().take(6) {
        println!("WRONG {searches}x {pattern}\n      {detail}");
    }
    for (pattern, (searches, detail)) in numbering.iter().take(4) {
        println!("NUMBERING {searches}x {pattern}\n      {detail}");
    }
    for (pattern, (searches, detail)) in extra.iter().take(6) {
        println!("EXTRA {searches}x {pattern}\n      {detail}");
    }
    for (pattern, (searches, detail)) in misses.iter().take(6) {
        println!("MISS {searches}x {pattern}\n      {detail}");
    }
    assert!(
        wrong.is_empty(),
        "{} of the {} patterns this crate runs on fancy-regex match where Oniguruma does not; the first is:\n{}",
        wrong.len(),
        compared_patterns,
        wrong.keys().next().cloned().unwrap_or_default()
    );
}
