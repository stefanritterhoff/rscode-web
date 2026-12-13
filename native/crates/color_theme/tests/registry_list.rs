//! The checked-in list in `registry.tsv`: what every key of this crate's registry resolves to under VS Code's Dark
//! Modern and Light Modern, so a page can be compared against the workbench without re-reading the registry.
//!
//! `registry.tsv` is generated here: `UPDATE_REGISTRY=1 cargo test -p color_theme registry.tsv` rewrites it, and
//! `cargo test -p color_theme` fails when the checked-in list and the themes disagree. The themes come from the VS Code
//! checkout `$VSCODE_SRC` names, else `upstream/`; without one the test reports the skip and passes.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use color_theme::{ColorTheme, TextFiles, ThemeKind, keys, load};

const LIST: &str = include_str!("../registry.tsv");

const HEADER: &str = "key\tDark Modern\tLight Modern";

/// The `themes` directory of VS Code's built-in color themes, when a checkout is there.
fn theme_directory() -> Option<PathBuf> {
    let root = match std::env::var_os("VSCODE_SRC") {
        Some(root) => PathBuf::from(root),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../upstream"),
    };
    let themes = root.join("extensions/theme-defaults/themes");
    themes.is_dir().then_some(themes)
}

/// The theme file at `file` under `themes`, resolved against the colors of its include chain and of the registry.
fn builtin_themes(themes: &Path) -> Vec<ColorTheme> {
    let mut files = TextFiles::default();
    for entry in std::fs::read_dir(themes).expect("the themes directory") {
        let path = entry.expect("a theme file").path();
        if path.extension().is_some_and(|extension| extension == "json") {
            files.insert(path.clone(), std::fs::read_to_string(&path).expect("a theme file's text"));
        }
    }
    [("dark_modern.json", ThemeKind::Dark), ("light_modern.json", ThemeKind::Light)]
        .into_iter()
        .map(|(file, kind)| {
            let path = themes.join(file);
            let loaded = load(&path, &mut files).expect("the theme loads");
            ColorTheme::new(kind, loaded.colors, Arc::default())
        })
        .collect()
}

/// The list as `registry.tsv` writes it: one line per key, its Dark Modern and Light Modern color, or `-` where the
/// theme resolves none.
fn registry_list() -> Option<String> {
    let themes = theme_directory()?;
    let builtin = builtin_themes(&themes);
    let [dark, light] = [&builtin[0], &builtin[1]];
    let mut text = String::from(HEADER);
    text.push('\n');
    for key in keys() {
        let value = |theme: &ColorTheme| theme.color(key).map_or_else(|| "-".to_string(), |color| color.to_hex());
        text.push_str(&format!("{key}\t{}\t{}\n", value(&dark), value(&light)));
    }
    Some(text)
}

#[test]
fn the_checked_in_list_is_the_themes_defaults() {
    let Some(regenerated) = registry_list() else {
        eprintln!("registry.tsv: no VS Code checkout at $VSCODE_SRC or upstream/, the list is not checked here");
        return;
    };
    if std::env::var_os("UPDATE_REGISTRY").is_some() {
        std::fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("registry.tsv"), &regenerated).expect("write registry.tsv");
        return;
    }
    let mut mismatches = Vec::new();
    for (checked_in, regenerated) in LIST.lines().zip(regenerated.lines()) {
        if checked_in != regenerated {
            mismatches.push(format!("{checked_in:?} is {regenerated:?}"));
        }
    }
    assert_eq!(LIST.lines().count(), regenerated.lines().count(), "registry.tsv has {} lines, the registry {}", LIST.lines().count(), regenerated.lines().count());
    assert!(mismatches.is_empty(), "registry.tsv is stale, run UPDATE_REGISTRY=1 cargo test -p color_theme registry.tsv:\n{}", mismatches.join("\n"));
}

/// The list is the registry's, not a hand-kept one: every key it knows is a line, and nothing else is.
#[test]
fn the_list_covers_every_key_the_registry_knows() {
    let listed: Vec<&str> = LIST.lines().skip(1).filter_map(|line| line.split('\t').next()).collect();
    let known: Vec<&str> = keys().collect();
    assert_eq!(listed, known, "registry.tsv and color_theme::keys() disagree");
    assert!(LIST.starts_with(HEADER), "registry.tsv starts with its header");
    for line in LIST.lines().skip(1) {
        assert_eq!(line.split('\t').count(), 3, "{line:?} is not key, dark, light");
    }
}
