//! The inventory, as a test: every regex the 55 built-in extensions' grammars carry, compiled by this crate and by
//! Oniguruma, so the gap is a number rather than an impression.
//!
//! The grammars are the ones `crates/app/build.rs` `emit_languages` compiles into the wasm module; the patterns are
//! their `match`, `begin`, `end`, `while` and `patterns` strings. A pattern Oniguruma compiles and this crate does not
//! is a rule a grammar loses on the page, and the test prints them by the construct the refusal names - which is the
//! table the crate's doc comment and `web/decisions.md` quote.
//!
//! The split the test reports is three numbers, because the crate is three engines in one: how many patterns run on
//! `regex`, how many the backtracking engine takes instead, and how many are refused by name. A pattern that moves
//! from the third number to the second is a grammar rule that colours and did not.
//!
//! `cargo test -p onig-wasm --test inventory -- --nocapture` prints it.

mod support;

use std::collections::BTreeMap;

use onig_wasm::{Engine, Regex, RegexOptions, Syntax};

use support::{grammar_files, patterns, vscode_extensions};

#[test]
fn the_built_in_grammars_pattern_by_pattern() {
    let Some(extensions) = vscode_extensions() else {
        eprintln!("inventory: no VS Code checkout at $VSCODE_SRC or upstream/, the grammars are not counted here");
        return;
    };
    let grammars = grammar_files(&extensions);
    let patterns = patterns(&grammars);
    let mut fast = 0;
    let mut fancy = 0;
    let mut refused = 0;
    let mut oniguruma_refused = 0;
    // Patterns this crate runs and Oniguruma does not: upstream's `vscode-oniguruma` drops those rules, so running them
    // is a difference from VS Code. Counted rather than left implicit, because "compiles" is not the same claim as
    // "colour as VS Code does" and this is the one place the two can part.
    let mut oniguruma_would_refuse = 0;
    // The construct a refusal names, by grammar, for the table.
    let mut reasons: BTreeMap<String, (usize, Vec<String>)> = BTreeMap::new();
    let mut per_grammar: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for pattern in &patterns {
        let counts = per_grammar.entry(pattern.grammar.clone()).or_default();
        counts.0 += 1;
        // The oracle is the engine `crates/textmate`'s `rule.rs` asks for: `Syntax::default()`, which is Oniguruma's own
        // default (Ruby) syntax. Asking for `perl_ng()` here counted 554 patterns as unrunnable that Oniguruma runs.
        let oracle = onig::Regex::with_options(&pattern.source, onig::RegexOptions::REGEX_OPTION_NONE, onig::Syntax::default());
        // What this crate's `crates/textmate` asks for: `REGEX_OPTION_CAPTURE_GROUP`, Perl-NG syntax.
        match Regex::with_options(&pattern.source, RegexOptions::REGEX_OPTION_CAPTURE_GROUP, Syntax::default()) {
            Ok(regex) => {
                if oracle.is_err() {
                    oniguruma_would_refuse += 1;
                }
                match regex.engine() {
                    Engine::Fast => fast += 1,
                    Engine::Fancy => fancy += 1,
                }
            }
            Err(error) => {
                // Oniguruma itself refuses a pattern neither engine can run: then nothing is lost.
                if oracle.is_err() {
                    oniguruma_refused += 1;
                    continue;
                }
                refused += 1;
                counts.1 += 1;
                let message = error.to_string();
                let named = message.split('`').nth(1).unwrap_or("<unnamed>").to_string();
                let entry = reasons.entry(named).or_default();
                entry.0 += 1;
                if entry.1.len() < 4 {
                    entry.1.push(format!("{} {}", pattern.grammar, pattern.field));
                }
            }
        }
    }
    println!(
        "\n{} grammar files, {} patterns: {fast} on regex, {fancy} on fancy-regex, {refused} refused, {oniguruma_refused} refused by Oniguruma too, {oniguruma_would_refuse} run here but refused by Oniguruma",
        grammars.len(),
        patterns.len()
    );
    if !reasons.is_empty() {
        let mut rows: Vec<(&String, &(usize, Vec<String>))> = reasons.iter().collect();
        rows.sort_by_key(|(_, (count, _))| std::cmp::Reverse(*count));
        println!("\n{:<28} {:>5}  where", "construct", "count");
        for (name, (count, where_)) in rows {
            println!("{name:<28} {count:>5}  {}", where_.join(", "));
        }
    }
    if std::env::var_os("INVENTORY_DETAIL").is_some() {
        println!("\n{:<52} {:>5} {:>5}", "grammar", "n", "lost");
        let mut rows: Vec<(&String, &(usize, usize))> = per_grammar.iter().filter(|(_, (_, lost))| *lost > 0).collect();
        rows.sort_by_key(|(_, (_, lost))| std::cmp::Reverse(*lost));
        for (grammar, (total, lost)) in rows {
            println!("{grammar:<52} {total:>5} {lost:>5}");
        }
    }
    // The invariant this inventory holds the crate to: a pattern it refuses is one Oniguruma runs, and the refusal
    // names the construct, so no rule is dropped without a name attached to it.
    for pattern in &patterns {
        if let Err(error) = Regex::with_options(&pattern.source, RegexOptions::REGEX_OPTION_CAPTURE_GROUP, Syntax::default()) {
            let message = error.to_string();
            assert!(
                message.contains('`'),
                "the refusal of {} {} does not name a construct: {message}",
                pattern.grammar,
                pattern.field
            );
        }
    }
}
