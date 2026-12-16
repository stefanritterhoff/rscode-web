//! The oracle: Oniguruma itself, so a conformance test says what the engine upstream ships does rather than what this
//! crate hopes it does.
//!
//! `native/vendor/onig` is the crate `crates/textmate` links on a desktop, patched in place of crates.io's 6.5.3
//! (`native/Cargo.toml`), and it is a dev-dependency here only: the wasm build of the crates that depend on this one
//! never sees it. A test that asserts agreement therefore asserts agreement with the engine vscode-oniguruma compiles
//! to wasm, on the same pattern, at the same offsets.
//!
//! The call compared is `search_with_options`, not `find`: it is the one `crates/textmate`'s `Scanner::search` makes,
//! it carries the search start `\G` is relative to, and it answers every group's span the rule matchers read.

#![allow(dead_code, reason = "each test binary uses a subset of the shared helpers")]

use onig_wasm::{Regex, Region, RegexOptions, SearchOptions, Syntax};

/// The search (`from`, `to`, options) `crates/textmate`'s `Scanner::search` makes: the whole line, from an offset.
pub const SEARCH: (usize, SearchOptions) = (0, SearchOptions::SEARCH_OPTION_NONE);

/// One engine's answer to one search: the end offset, and each group's span.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub end: usize,
    pub groups: Vec<Option<(usize, usize)>>,
}

/// What real Oniguruma answers for `pattern` searched over `text` from `from` to `to`.
///
/// The syntax is `Syntax::default()`, which is Oniguruma's own default and what `crates/textmate`'s `rule.rs` asks for
/// (`Regex::with_options(source, REGEX_OPTION_CAPTURE_GROUP, Syntax::default())`). Asking for `perl_ng()` here instead
/// counted 554 of the built-in grammars' patterns as unrunnable that Oniguruma runs.
///
/// `None` for a pattern Oniguruma itself refuses - a test then has nothing to compare against and says so - and
/// `Some(Err(..))` for a pattern it refuses at search time (its backtracking limit), which both engines read as no
/// match.
pub fn oniguruma(pattern: &str, options: RegexOptions) -> Option<Result<onig::Regex, String>> {
    let mut flags = onig::RegexOptions::REGEX_OPTION_NONE;
    if options == RegexOptions::REGEX_OPTION_IGNORECASE {
        flags = flags | onig::RegexOptions::REGEX_OPTION_IGNORECASE;
    }
    match onig::Regex::with_options(pattern, flags, onig::Syntax::default()) {
        Ok(regex) => Some(Ok(regex)),
        Err(error) => {
            let _ = error;
            None
        }
    }
}

/// The oracle's answer to the same search the shim is asked.
pub fn oniguruma_search(regex: &onig::Regex, text: &str, from: usize, to: usize) -> Option<Found> {
    let mut region = onig::Region::new();
    let end = regex.search_with_options(text, from, to, onig::SearchOptions::SEARCH_OPTION_NONE, Some(&mut region))?;
    Some(Found { end, groups: (0..region.len()).map(|index| region.pos(index)).collect() })
}

/// The shim's answer to the same search.
pub fn shim_search(regex: &Regex, text: &str, from: usize, to: usize) -> Option<Found> {
    let mut region = Region::new();
    let end = regex.search_with_options(text, from, to, SEARCH.1, Some(&mut region))?;
    Some(Found { end, groups: (0..region.len()).map(|index| region.pos(index)).collect() })
}

/// Compiles `pattern` with both engines and asserts they agree on every search of `text` from each offset up to `to`:
/// the same match or no match, the same end, the same group spans.
///
/// Panics with both answers when they differ, so a failure names the pattern and the text rather than a boolean.
pub fn agree(pattern: &str, text: &str) {
    agree_with(pattern, text, RegexOptions::REGEX_OPTION_NONE);
}

/// `agree`, with `options` and the pattern's own `i`/`m` flags aside.
pub fn agree_with(pattern: &str, text: &str, options: RegexOptions) {
    let Some(Ok(oracle)) = oniguruma(pattern, options) else {
        panic!("Oniguruma refuses {pattern:?}, so there is nothing to agree with");
    };
    let shim = Regex::with_options(pattern, options, Syntax::default())
        .unwrap_or_else(|error| panic!("the shim refuses {pattern:?}, which Oniguruma runs: {error}"));
    for from in 0..=text.len() {
        if !text.is_char_boundary(from) {
            continue;
        }
        let expected = oniguruma_search(&oracle, text, from, text.len());
        let found = shim_search(&shim, text, from, text.len());
        assert_eq!(
            found,
            expected,
            "onig-wasm and Oniguruma disagree on {pattern:?} over {text:?} from {from}"
        );
    }
}

/// `agree`, for the leftmost match alone: `find`'s pair, which is what the call sites that only ask "is there one"
/// read.
pub fn agree_find(pattern: &str, text: &str) {
    let Some(Ok(oracle)) = oniguruma(pattern, RegexOptions::REGEX_OPTION_NONE) else {
        panic!("Oniguruma refuses {pattern:?}, so there is nothing to agree with");
    };
    let shim = Regex::new(pattern).unwrap_or_else(|error| panic!("the shim refuses {pattern:?}: {error}"));
    assert_eq!(
        shim.find(text),
        oracle.find(text).map(|(start, end)| (start, end)),
        "find disagrees on {pattern:?} over {text:?}"
    );
}

/// The shim refuses `pattern` and names `construct` in the refusal: the shape every construct this crate cannot honour
/// has to answer in - visible, named, and never a wrong match.
pub fn refuses_naming(pattern: &str, construct: &str) {
    match Regex::new(pattern) {
        Ok(_) => panic!("{pattern:?} compiled, and it uses {construct}: a rule this engine cannot run must not silently match"),
        Err(error) => {
            let message = error.to_string();
            assert!(
                message.contains(construct),
                "the refusal of {pattern:?} does not name {construct}: {message}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The grammars: what the wasm build compiles in, and the regexes in them.
// ---------------------------------------------------------------------------------------------------------------

use std::path::{Path, PathBuf};

/// One regex a grammar rule carries, with the file and field it came from, so a failure names its origin.
#[derive(Clone, Debug)]
pub struct Pattern {
    /// `rust/syntaxes/rust.tmLanguage.json`, relative to `extensions/`.
    pub grammar: String,
    /// `match`, `begin`, `end`, `while` or `patterns`.
    pub field: String,
    pub source: String,
}

/// The extensions a built-in scan skips (`crates/app/build.rs` `emit_languages`' `SKIPPED`, which is
/// `crates/exthost/src/scan.rs`' `REMOVED_BUILTINS` and `TEST_BUILTINS`): their grammars are not in the module either.
const SKIPPED: [&str; 9] = [
    "copilot",
    "github-authentication",
    "microsoft-authentication",
    "prompt-basics",
    "tunnel-forwarding",
    "vscode-api-tests",
    "vscode-colorize-tests",
    "vscode-colorize-perf-tests",
    "vscode-test-resolver",
];

/// The VS Code checkout `$VSCODE_SRC` names, else `upstream/`: `None` when there is none, and every test that reads a
/// grammar then reports the skip and passes, as `crates/color_theme/tests/registry_list.rs` does.
pub fn vscode_extensions() -> Option<PathBuf> {
    let root = match std::env::var_os("VSCODE_SRC") {
        Some(root) => PathBuf::from(root),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../upstream"),
    };
    let extensions = root.join("extensions");
    extensions.is_dir().then_some(extensions)
}

/// Every grammar file the built-in extensions contribute, in the order `crates/app/build.rs` compiles them in: the
/// extension folder's name and the file, for the `contributes.grammars[].path` of its `package.json`.
pub fn grammar_files(extensions: &Path) -> Vec<(String, PathBuf)> {
    let mut folders: Vec<PathBuf> = std::fs::read_dir(extensions)
        .expect("the extensions folder")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("package.json").is_file())
        .collect();
    folders.sort();
    let mut files = Vec::new();
    for folder in folders {
        let name = folder.file_name().expect("a folder name").to_string_lossy().into_owned();
        if SKIPPED.contains(&name.as_str()) {
            continue;
        }
        let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("package.json")).expect("a package.json")).expect("a package.json parses");
        let Some(grammars) = manifest["contributes"]["grammars"].as_array() else { continue };
        for grammar in grammars {
            let Some(path) = grammar["path"].as_str() else { continue };
            let file = folder.join(path.strip_prefix("./").unwrap_or(path));
            files.push((name.clone(), file));
        }
    }
    files.sort();
    files.dedup();
    files
}

/// Every regex in `grammars`, `match`/`begin`/`end`/`while`/`patterns`, from a `.tmLanguage.json` or a plist
/// `.tmLanguage` (one built-in grammar is the old format: `javascript/syntaxes/Regular Expressions (JavaScript)`).
pub fn patterns(grammars: &[(String, PathBuf)]) -> Vec<Pattern> {
    let mut patterns = Vec::new();
    for (extension, path) in grammars {
        let grammar = path.strip_prefix(path.parent().and_then(|p| p.parent()).unwrap_or(path)).unwrap_or(path);
        let grammar = format!("{extension}/{}", grammar.display());
        let text = std::fs::read_to_string(path).expect("a grammar file");
        let found = if path.extension().is_some_and(|extension| extension == "json") {
            let document: serde_json::Value = serde_json::from_str(&text).expect("a grammar json");
            let mut found = Vec::new();
            collect_json(&document, &mut found);
            found
        } else {
            collect_plist(&text)
        };
        for (field, source) in found {
            patterns.push(Pattern { grammar: grammar.clone(), field, source });
        }
    }
    patterns
}

fn collect_json(node: &serde_json::Value, out: &mut Vec<(String, String)>) {
    match node {
        serde_json::Value::Array(items) => items.iter().for_each(|item| collect_json(item, out)),
        serde_json::Value::Object(fields) => {
            for (key, value) in fields {
                match (key.as_str(), value) {
                    ("match" | "begin" | "end" | "while" | "patterns", serde_json::Value::String(source)) => out.push((key.clone(), source.clone())),
                    _ => collect_json(value, out),
                }
            }
        }
        _ => {}
    }
}

/// `<key>match</key><string>..</string>`, with the five XML entities a grammar uses unescaped.
fn collect_plist(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<key>") {
        rest = &rest[start + 5..];
        let Some(end) = rest.find("</key>") else { break };
        let key = &rest[..end];
        rest = &rest[end + 6..];
        if !matches!(key, "match" | "begin" | "end" | "while" | "patterns") {
            continue;
        }
        let Some(open) = rest.find("<string>") else { break };
        let Some(close) = rest[open + 8..].find("</string>") else { break };
        let source = &rest[open + 8..open + 8 + close];
        rest = &rest[open + 8 + close + 9..];
        let source = source
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&");
        out.push((key.to_string(), source));
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The text: upstream's own colouring fixtures, so a grammar's patterns are run over text a grammar sees.
// ---------------------------------------------------------------------------------------------------------------

/// The file suffixes each extension's `package.json` claims, keyed by the extension folder's name - what decides
/// whether a colouring fixture is *that* grammar's own text.
pub fn languages(extensions: &Path) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut all = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(extensions).expect("the extensions folder").flatten() {
        let folder = entry.path();
        let manifest = folder.join("package.json");
        if !manifest.is_file() {
            continue;
        }
        let name = folder.file_name().expect("a folder name").to_string_lossy().into_owned();
        let Ok(text) = std::fs::read(&manifest) else { continue };
        let Ok(document) = serde_json::from_slice::<serde_json::Value>(&text) else { continue };
        let Some(languages) = document["contributes"]["languages"].as_array() else { continue };
        let mut suffixes = Vec::new();
        for language in languages {
            let Some(claimed) = language["extensions"].as_array() else { continue };
            for suffix in claimed {
                if let Some(suffix) = suffix.as_str() {
                    suffixes.push(suffix.to_ascii_lowercase());
                }
            }
        }
        all.insert(name, suffixes);
    }
    all
}

/// The 109 files `vscode-colorize-tests` tokenizes, by name: upstream's own fixtures, one per language shape, and the
/// text a grammar's patterns are meant to be run over rather than text invented here.
pub fn colorize_fixtures(root: &Path) -> Vec<(String, String)> {
    let folder = root.join("extensions/vscode-colorize-tests/test/colorize-fixtures");
    let Ok(entries) = std::fs::read_dir(&folder) else { return Vec::new() };
    let mut fixtures: Vec<(String, String)> = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let text = std::fs::read(entry.path()).ok()?;
            Some((name, String::from_utf8_lossy(&text).into_owned()))
        })
        .collect();
    fixtures.sort();
    fixtures
}

/// The checkout `$VSCODE_SRC` names, else `upstream/`: the root `vscode_extensions` is one folder under.
pub fn vscode_root() -> Option<PathBuf> {
    let root = match std::env::var_os("VSCODE_SRC") {
        Some(root) => PathBuf::from(root),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../upstream"),
    };
    root.join("extensions").is_dir().then_some(root)
}

/// The lines of `text` a tokenizer would see - `grammar.rs` hands the engine one line - sampled evenly, at most
/// `most` of them, each cut to [`LINE`] bytes.
///
/// Evenly rather than the first `most`, because a fixture's first lines are its header and a grammar's rules are
/// exercised by its body: the point is coverage of the shapes in a file, not of its beginning.
pub fn sample_lines(text: &str, most: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let step = lines.len().div_ceil(most).max(1);
    let mut out: Vec<String> = Vec::new();
    for line in lines.iter().step_by(step).take(most) {
        let mut line = line.to_string();
        line.push('\n');
        out.push(line);
    }
    out
}

/// How long a line a search compares over. A grammar's own line is shorter; this bounds a pathological fixture line
/// so the differential test's cost stays a function of the pattern count.
pub const LINE: usize = 200;

/// `text`'s first [`LINE`] bytes, cut on a character boundary.
pub fn clamp(text: &str) -> String {
    if text.len() <= LINE {
        return text.to_string();
    }
    let mut end = LINE;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}
