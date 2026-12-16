// Which built-in extension contributes which language, which grammar files and which language configurations, and
// which of those a page fetches when a language is opened: the table `crates/app/build.rs` `emit_languages` writes
// into `OUT_DIR`, and the one a host test can read without a wasm build.
//
// The split this file describes is `web/plan.md` N17. A grammar is content, not code: its body is a file the page
// fetches the first time a file of that language is opened (`grammars/<extension>/<path>` and `manifest.json`,
// `web/tools/build-app.sh`), while the *metadata* - which language exists, what its file names are, what its
// configuration says - stays in the module, because the language registry has to know every language from the first
// frame: a `deep.rs` draws "Rust" in the status bar before its grammar has arrived.
//
// This file is compiled twice on purpose. `build.rs` includes it at its root, and `languages.rs` keeps it as a
// `#[cfg(test)]` module, because a build script cannot be tested: only the second half can check a checkout's
// contributions, a fabricated extension folder, or the error a missing named file produces.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// `crates/exthost/src/scan.rs` `REMOVED_BUILTINS` and `TEST_BUILTINS`: what a built-in scan leaves out.
pub(crate) const SKIPPED: [&str; 9] = ["copilot", "github-authentication", "microsoft-authentication", "prompt-basics", "tunnel-forwarding", "vscode-api-tests", "vscode-colorize-tests", "vscode-colorize-perf-tests", "vscode-test-resolver"];

/// The extensions whose absence a page would show as a wrong editor rather than a smaller one, by folder:
/// `extensions/rust` contributes `rust` and `source.rust`, `extensions/markdown-basics` contributes `markdown` and
/// `text.html.markdown`.
///
/// A sparse checkout that left one of these out is not a smaller build: it shipped for two releases, with
/// `languages.json` empty and every file opening as Plain Text, and the only sign was an `unreachable expression`
/// warning inside the generated file list (`web/decisions.md`, "A build input the script names is a build error, not a
/// smaller page"). Everything else is taken as the checkout has it, so a sparse clone still builds - with a manifest
/// that says what it carries.
pub(crate) const REQUIRED: [&str; 2] = ["markdown-basics", "rust"];

/// One built-in extension that contributes a language or a grammar.
pub(crate) struct Extension {
    /// `publisher.name`, the id `extensionsScannerService.ts` gives a built-in extension and the id
    /// `Languages::new` reports a rejected contribution under.
    pub(crate) id: String,
    /// The folder a scan would have read it from, `/extensions/<name>`, under the app root a browser opens.
    pub(crate) location: String,
    /// Its `contributes`, cut down to the two keys `Languages::new` reads and `textmate::Registry` registers.
    pub(crate) contributes: serde_json::Value,
}

/// One file a contribution names.
pub(crate) struct File {
    /// `/extensions/<extension>/<path>` exactly as the contribution writes it, `./` and all: the key
    /// `textmate::Registry::register` and `Languages::register` compose at run time, so a lookup needs no
    /// normalization on the other side.
    pub(crate) key: String,
    /// The file in the checkout.
    pub(crate) source: PathBuf,
    /// Where it is copied to, relative to the emitted tree's root: `<extension>/<path>` without the `./`.
    pub(crate) emitted: String,
    /// A grammar body, which the page fetches, rather than a language configuration, which the module carries.
    pub(crate) grammar: bool,
}

/// Everything `emit_languages` needs to write, and everything a test can check.
pub(crate) struct Layout {
    /// One entry per extension that contributes a language or a grammar, in folder-name order: the shape a scan hands
    /// `Languages::new`.
    pub(crate) extensions: Vec<Extension>,
    /// Every file those contributions name, deduplicated and sorted by key.
    pub(crate) files: Vec<File>,
    /// Language id -> the grammar files the page fetches when that language is opened, by `File::key`. A language
    /// with no grammar of its own is absent rather than empty, which is what the page answers `0` for.
    pub(crate) manifest: BTreeMap<String, Vec<String>>,
}

/// The contributions of every extension folder under `extensions`, the files they name, and the fetch manifest.
///
/// `Err` carries the fact that makes this a build error rather than a smaller page: no `extensions` folder at all, a
/// `REQUIRED` folder the checkout lacks, or a file a contribution names that is not there. The caller panics with it.
pub(crate) fn layout(extensions: &std::path::Path) -> Result<Layout, String> {
    let Ok(entries) = std::fs::read_dir(extensions) else {
        return Err(format!("VSCODE_SRC {}: no extensions folder to compile the languages in from", extensions.display()));
    };
    let mut folders: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).filter(|path| path.join("package.json").is_file()).collect();
    folders.sort();
    let missing: Vec<String> = REQUIRED
        .iter()
        .filter(|name| !folders.iter().any(|folder| folder.file_name().and_then(|found| found.to_str()) == Some(*name)))
        .map(|name| format!("extensions/{name}"))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "VSCODE_SRC {}: no {} in the checkout, so this build would register no languages and a page would open every file as Plain Text. The sparse set is `git -C upstream sparse-checkout set src/vs extensions/theme-defaults extensions/theme-seti extensions/rust extensions/markdown-basics` (`web/env.md`)",
            extensions.display(),
            missing.join(", ")
        ));
    }
    let mut layout = Layout { extensions: Vec::new(), files: Vec::new(), manifest: BTreeMap::new() };
    let mut keys: Vec<(String, PathBuf, String, bool)> = Vec::new();
    // Grammar scope name -> the file that contributes it, last contribution wins, as `Registry::register` replaces
    // an earlier grammar of the same scope; the injection targets, and the grammars each language names.
    let mut scopes: BTreeMap<String, String> = BTreeMap::new();
    let mut injections: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut languages: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for folder in folders {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        if SKIPPED.contains(&name.as_str()) {
            continue;
        }
        let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("package.json")).unwrap()).map_err(|error| format!("{}: package.json does not parse: {error}", folder.display()))?;
        let contributes = &manifest["contributes"];
        let (contributed_languages, grammars) = (contributes["languages"].as_array(), contributes["grammars"].as_array());
        if contributed_languages.is_none() && grammars.is_none() {
            continue;
        }
        // `extensionsScannerService.ts` names an extension `publisher.name`.
        let publisher = manifest["publisher"].as_str().unwrap_or("undefined_publisher");
        let location = format!("/extensions/{name}");
        let mut described = serde_json::Map::new();
        described.insert("languages".into(), contributes["languages"].clone());
        described.insert("grammars".into(), contributes["grammars"].clone());
        layout.extensions.push(Extension { id: format!("{publisher}.{name}"), location: location.clone(), contributes: serde_json::Value::Object(described) });
        for grammar in grammars.into_iter().flatten() {
            let Some(path) = grammar["path"].as_str().filter(|path| !path.is_empty()) else { continue };
            let key = format!("{location}/{path}");
            keys.push((key.clone(), folder.join(path.strip_prefix("./").unwrap_or(path)), emitted(&name, path), true));
            if let Some(scope) = grammar["scopeName"].as_str() {
                scopes.insert(scope.to_string(), key.clone());
            }
            if let Some(language) = grammar["language"].as_str() {
                languages.entry(language.to_string()).or_default().push(key.clone());
            }
            for target in grammar["injectTo"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str) {
                injections.entry(target.to_string()).or_default().push(key.clone());
            }
        }
        for language in contributed_languages.into_iter().flatten() {
            let Some(path) = language["configuration"].as_str().filter(|path| !path.is_empty()) else { continue };
            let key = format!("{location}/{path}");
            keys.push((key, folder.join(path.strip_prefix("./").unwrap_or(path)), emitted(&name, path), false));
        }
    }
    for (key, source, emitted, grammar) in keys {
        if !source.is_file() {
            return Err(format!(
                "VSCODE_SRC {}: {key} is contributed by a package.json and is not in the checkout, so a page would fetch a 404 for it. Re-fetch the sparse set (`web/env.md`), or leave the extension out of the checkout entirely",
                source.display()
            ));
        }
        layout.files.push(File { key, source, emitted, grammar });
    }
    // One entry per file, not per contribution: an injection grammar is often the file of the grammar it injects into.
    layout.files.sort_by(|left, right| left.key.cmp(&right.key));
    layout.files.dedup_by(|left, right| left.key == right.key);
    for (language, mut needed) in languages {
        // An injection grammar is fetched with the language it injects into, because `Registry` registers it at boot
        // and then reads its file when the target grammar is built. A grammar a language *includes* from another
        // extension is not followed: markdown's fenced-code blocks include sixty other scopes, 4.7 MB, which is not a
        // first-open fetch (`web/decisions.md`).
        let own = needed.clone();
        for key in &own {
            for (scope, contributor) in &scopes {
                if contributor == key {
                    needed.extend(injections.get(scope).into_iter().flatten().cloned());
                }
            }
        }
        needed.sort();
        needed.dedup();
        layout.manifest.insert(language, needed);
    }
    Ok(layout)
}

/// Where a contributed file is copied to, relative to the emitted tree's root (`OUT_DIR/grammars`, and `grammars/` in
/// the page's dist): `<extension>/<path>`, with the `./` a contribution usually writes dropped, so the URL a page
/// asks for has no `.` segment in it.
fn emitted(extension: &str, path: &str) -> String {
    format!("{extension}/{}", path.strip_prefix("./").unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A checkout the test wrote: one folder per `(extension, package.json)`, files under it as the contribution
    /// names them.
    fn checkout(name: &str, extensions: &[(&str, serde_json::Value, &[&str])]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("rscode-language-assets-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (folder, package, files) in extensions {
            let path = root.join("extensions").join(folder);
            std::fs::create_dir_all(&path).unwrap();
            std::fs::write(path.join("package.json"), serde_json::to_vec(package).unwrap()).unwrap();
            for file in *files {
                let file = path.join(file.strip_prefix("./").unwrap_or(file));
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, "{}").unwrap();
            }
        }
        root.join("extensions")
    }

    /// The two extensions the required list names, so a fabricated checkout is a buildable one.
    fn required(root: &std::path::Path) -> PathBuf {
        for name in REQUIRED {
            std::fs::create_dir_all(root.join(name)).unwrap();
            std::fs::write(root.join(name).join("package.json"), format!(r#"{{"publisher":"vscode","contributes":{{"languages":[{{"id":"{name}"}}]}}}}"#)).unwrap();
        }
        root.to_path_buf()
    }

    /// The manifest is what the page fetches, so it carries a language's own grammar and nothing that would make a
    /// first open a megabyte: a language's configuration is not in it, and a language with no grammar has no entry.
    #[test]
    fn the_manifest_is_a_languages_grammar_files_and_nothing_else() {
        let root = checkout(
            "manifest",
            &[
                (
                    "alpha",
                    serde_json::json!({ "publisher": "test", "contributes": {
                        "languages": [{ "id": "alpha", "extensions": [".a"], "configuration": "./language-configuration.json" }],
                        "grammars": [{ "language": "alpha", "scopeName": "source.alpha", "path": "./syntaxes/alpha.tmLanguage.json" }],
                    } }),
                    &["./language-configuration.json", "./syntaxes/alpha.tmLanguage.json"],
                ),
                (
                    "beta",
                    serde_json::json!({ "publisher": "test", "contributes": {
                        "languages": [{ "id": "beta", "extensions": [".b"] }],
                        "grammars": [{ "injectTo": ["source.alpha"], "scopeName": "source.beta.injection", "path": "./syntaxes/injection.tmLanguage.json" }],
                    } }),
                    &["./syntaxes/injection.tmLanguage.json"],
                ),
            ],
        );
        let layout = layout(&required(&root)).unwrap();
        let alpha: Vec<&str> = layout.manifest["alpha"].iter().map(String::as_str).collect();
        assert_eq!(alpha, ["/extensions/alpha/./syntaxes/alpha.tmLanguage.json", "/extensions/beta/./syntaxes/injection.tmLanguage.json"], "an injection grammar is fetched with the language it injects into, and a configuration is not fetched at all");
        assert!(layout.manifest.get("beta").is_none(), "beta contributes no grammar of its own, so the page answers `0` for it rather than fetching nothing");
        assert!(layout.files.iter().any(|file| !file.grammar && file.key.ends_with("language-configuration.json")), "a configuration is still a file the module carries");
        assert_eq!(layout.files.iter().filter(|file| !file.grammar).map(|file| file.emitted.as_str()).collect::<Vec<_>>(), ["alpha/language-configuration.json"]);
        assert_eq!(layout.files.iter().filter(|file| file.grammar).map(|file| file.emitted.as_str()).collect::<Vec<_>>(), ["alpha/syntaxes/alpha.tmLanguage.json", "beta/syntaxes/injection.tmLanguage.json"]);
        assert_eq!(layout.extensions.len(), 4, "the two required folders the test made are extensions too");
        let alpha = layout.extensions.iter().find(|extension| extension.location == "/extensions/alpha").unwrap();
        assert_eq!(alpha.id, "test.alpha", "the id is `publisher.name`, as `extensionsScannerService.ts` gives it");
        let contributes = alpha.contributes.as_object().unwrap();
        assert_eq!(contributes.len(), 2, "only `contributes` is carried: {:?}", contributes.keys().collect::<Vec<_>>());
        assert!(contributes.contains_key("languages") && contributes.contains_key("grammars"));
        std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
    }

    /// A file a contribution names but the checkout lacks is a build error naming it, the way a missing extension
    /// folder is: the alternative is a page that fetches a 404 the first time someone opens a Python file.
    #[test]
    fn a_named_file_the_checkout_lacks_is_an_error() {
        let root = checkout(
            "missing",
            &[(
                "alpha",
                serde_json::json!({ "publisher": "test", "contributes": {
                    "languages": [{ "id": "alpha", "extensions": [".a"] }],
                    "grammars": [{ "language": "alpha", "scopeName": "source.alpha", "path": "./syntaxes/alpha.tmLanguage.json" }],
                } }),
                &[],
            )],
        );
        let error = layout(&required(&root)).err().expect("a contributed grammar file the checkout lacks is an error");
        assert!(error.contains("/extensions/alpha/./syntaxes/alpha.tmLanguage.json") && error.contains("404"), "{error}");
        std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
    }

    /// A checkout with none of the folders a page's checks draw is an error, not a page that opens everything as Plain
    /// Text - the failure that shipped twice (`web/decisions.md`).
    #[test]
    fn a_checkout_without_the_languages_it_names_is_an_error() {
        let root = std::env::temp_dir().join(format!("rscode-language-assets-{}-sparse", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("extensions/theme-seti")).unwrap();
        std::fs::write(root.join("extensions/theme-seti/package.json"), "{}").unwrap();
        let error = layout(&root.join("extensions")).err().expect("a sparse checkout without the required languages is an error");
        assert!(error.contains("extensions/markdown-basics") && error.contains("extensions/rust"), "{error}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The checkout the build reads, where it has one: every file the manifest names exists, the two grammars a page
    /// draws are in it, and no entry is empty. Counts whatever `$VSCODE_SRC` carries, as `onig-wasm`'s inventory does.
    #[test]
    fn a_checkout_the_build_reads_has_every_file_its_manifest_names() {
        let Ok(vscode) = std::env::var("VSCODE_SRC") else { return };
        let extensions = std::path::Path::new(&vscode).join("extensions");
        if !extensions.is_dir() {
            return;
        }
        let layout = layout(&extensions).unwrap();
        for (language, keys) in &layout.manifest {
            assert!(!keys.is_empty(), "{language} is in the manifest with no file");
            for key in keys {
                let file = layout.files.iter().find(|file| &file.key == key).unwrap_or_else(|| panic!("{language} fetches {key}, which no contribution names"));
                assert!(file.grammar && file.source.is_file(), "{language} fetches {key}, which is not a grammar file in the checkout");
            }
        }
        for grammar in layout.files.iter().filter(|file| file.grammar) {
            assert_eq!(grammar.emitted, grammar.key.trim_start_matches("/extensions/").replace("/./", "/"), "{} is published at the path its key names, without the `./`", grammar.key);
            assert!(grammar.source.is_file(), "{} is in the checkout", grammar.source.display());
        }
        if extensions.join("rust").is_dir() {
            assert_eq!(layout.manifest["rust"], ["/extensions/rust/./syntaxes/rust.tmLanguage.json"], "a Rust file fetches one file, its own grammar");
        }
        if extensions.join("markdown-basics").is_dir() {
            assert!(layout.manifest["markdown"].iter().any(|key| key.ends_with("markdown.tmLanguage.json")), "markdown fetches its own grammar");
        }
    }
}
