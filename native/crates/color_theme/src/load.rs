//! A color theme's files as `ColorThemeData._loadColorTheme` reads them: the `include` chain merged with the including
//! theme winning, then the file's own colors and token colors. The text of every file comes from the caller through
//! [`Files`]: this crate reads no path, so the same code serves a disk, an extension package and a page that holds the
//! theme as a string.

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, bail};
use serde_json::Value;

use crate::color::Color;
use crate::json::strip_jsonc;

/// Where the theme's files and its `tokenColors` file come from.
pub trait Files {
    /// The text of `path`, read once per file the theme names.
    fn text(&mut self, path: &Path) -> anyhow::Result<String>;

    /// Every color theme file, after its own `include` is merged and before its colors: the workbench reads the file's
    /// `semanticTokenColors` and `semanticHighlighting` here, where a caller that paints no semantic tokens ignores it.
    fn theme_file(&mut self, _path: &Path, _theme: &Value) {}
}

/// The files of a theme a caller already holds in memory, by path: a page's `include` chain, or a test's.
#[derive(Default)]
pub struct TextFiles(pub HashMap<PathBuf, String>);

impl TextFiles {
    /// Holds `text` under `path`, with the `.` components an `include` such as `./dark_plus.json` carries dropped.
    pub fn insert(&mut self, path: impl Into<PathBuf>, text: impl Into<String>) {
        self.0.insert(normalize(&path.into()), text.into());
    }
}

/// `iterate/./a.json` and `iterate/a.json` are the same file.
fn normalize(path: &Path) -> PathBuf {
    path.components().filter(|component| !matches!(component, Component::CurDir)).collect()
}

impl Files for TextFiles {
    fn text(&mut self, path: &Path) -> anyhow::Result<String> {
        self.0.get(&normalize(path)).cloned().with_context(|| format!("reading {}", path.display()))
    }
}

/// What a loaded theme file contributes: `colors` as the include chain merged them, and `tokenColors` as
/// `ColorThemeData.tokenColors` lists them.
#[derive(Default)]
pub struct LoadedColors {
    pub colors: HashMap<String, Color>,
    pub token_colors: Vec<Value>,
}

/// `_loadColorTheme` of the theme file at `path`: merges the included file first, so the including theme wins. A file
/// that is not `.json` is a TextMate theme.
pub fn load(path: &Path, files: &mut dyn Files) -> anyhow::Result<LoadedColors> {
    let mut loaded = LoadedColors::default();
    read_colors(path, files, &mut loaded).with_context(|| format!("loading the color theme {}", path.display()))?;
    Ok(loaded)
}

fn read_colors(path: &Path, files: &mut dyn Files, loaded: &mut LoadedColors) -> anyhow::Result<()> {
    if path.extension().is_none_or(|extension| extension != "json") {
        return read_syntax_tokens(path, files, loaded);
    }
    let text = files.text(path)?;
    let theme: Value = serde_json::from_str(&strip_jsonc(&text)).with_context(|| format!("parsing {}", path.display()))?;
    if let Some(include) = theme["include"].as_str() {
        read_colors(&path.parent().unwrap().join(include), files, loaded)?;
    }
    if let Some(settings) = theme["settings"].as_array() {
        convert_settings(settings, &mut loaded.colors, &mut loaded.token_colors);
        return Ok(());
    }
    files.theme_file(path, &theme);
    if let Some(entries) = theme["colors"].as_object() {
        for (key, value) in entries {
            // A null or malformed value leaves the key to the registry default, as Color.fromHex does upstream.
            if let Some(color) = value.as_str().and_then(Color::from_hex) {
                loaded.colors.insert(key.clone(), color);
            }
        }
    }
    match &theme["tokenColors"] {
        Value::Array(rules) => loaded.token_colors.extend(rules.iter().cloned()),
        Value::String(file) => read_syntax_tokens(&path.parent().unwrap().join(file), files, loaded)?,
        Value::Null => {}
        _ => bail!("Problem parsing color theme file: {}. Property 'tokenColors' should be either an array specifying colors or a path to a TextMate theme file", path.display()),
    }
    Ok(())
}

/// `_loadSyntaxTokens`: the `settings` rules of a .tmTheme plist.
fn read_syntax_tokens(path: &Path, files: &mut dyn Files, loaded: &mut LoadedColors) -> anyhow::Result<()> {
    let content = files.text(path)?;
    let theme = textmate::plist::parse(&content).map_err(|error| anyhow::anyhow!("Problems parsing tmTheme file: {error}"))?;
    let Some(settings) = theme["settings"].as_array() else {
        bail!("Problem parsing tmTheme file: {}. 'settings' is not array.", path.display());
    };
    convert_settings(settings, &mut loaded.colors, &mut loaded.token_colors);
    Ok(())
}

/// themeCompatibility.ts `convertSettings`: a rule without a scope sets the editor colors its settings map to and
/// keeps only its foreground, background and font style.
pub fn convert_settings(rules: &[Value], colors: &mut HashMap<String, Color>, token_colors: &mut Vec<Value>) {
    for rule in rules {
        let mut rule = rule.clone();
        let has_scope = rule["scope"].as_str().is_some_and(|scope| !scope.is_empty()) || rule["scope"].is_array();
        if let (false, Some(object)) = (has_scope, rule.as_object_mut()) {
            let settings = object.entry("settings").or_insert(Value::Null);
            if settings.is_null() {
                *settings = Value::Object(Default::default());
            }
            if let Some(settings) = settings.as_object_mut() {
                for (key, value) in settings.iter() {
                    let Some(color) = value.as_str().and_then(Color::from_hex) else { continue };
                    for color_id in setting_color_ids(key) {
                        colors.insert(color_id, color);
                    }
                }
                settings.retain(|key, _| matches!(key.as_str(), "foreground" | "background" | "fontStyle"));
            }
        }
        token_colors.push(rule);
    }
}

/// themeCompatibility.ts `addSettingMapping` calls: the color ids a tmTheme setting name stands for.
pub fn setting_color_ids(setting: &str) -> Vec<String> {
    let ids: &[&str] = match setting {
        "background" => &["editor.background"],
        "foreground" => &["editor.foreground"],
        "selection" => &["editor.selectionBackground"],
        "inactiveSelection" => &["editor.inactiveSelectionBackground"],
        "selectionHighlightColor" => &["editor.selectionHighlightBackground"],
        "findMatchHighlight" => &["editor.findMatchHighlightBackground", "peekViewResult.matchHighlightBackground"],
        "currentFindMatchHighlight" => &["editor.findMatchBackground"],
        "hoverHighlight" => &["editor.hoverHighlightBackground"],
        "wordHighlight" => &["editor.wordHighlightBackground"],
        "wordHighlightStrong" => &["editor.wordHighlightStrongBackground"],
        "findRangeHighlight" => &["editor.findRangeHighlightBackground"],
        "referenceHighlight" => &["peekViewEditor.matchHighlightBackground"],
        "lineHighlight" => &["editor.lineHighlightBackground"],
        "rangeHighlight" => &["editor.rangeHighlightBackground"],
        "caret" => &["editorCursor.foreground"],
        "invisibles" => &["editorWhitespace.foreground"],
        "guide" => &["editorIndentGuide.background1"],
        "activeGuide" => &["editorIndentGuide.activeBackground1"],
        ansi if ANSI_SETTINGS.contains(&ansi) => return vec![format!("terminal.{ansi}")],
        _ => &[],
    };
    ids.iter().map(|id| id.to_string()).collect()
}

const ANSI_SETTINGS: [&str; 16] = [
    "ansiBlack", "ansiRed", "ansiGreen", "ansiYellow", "ansiBlue", "ansiMagenta", "ansiCyan", "ansiWhite",
    "ansiBrightBlack", "ansiBrightRed", "ansiBrightGreen", "ansiBrightYellow", "ansiBrightBlue", "ansiBrightMagenta", "ansiBrightCyan", "ansiBrightWhite",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// `_loadColorTheme`: the include chain is merged first, so the including theme's colors win, and a JSON theme's
    /// `tokenColors` path and a theme file that is a `.tmTheme` both contribute the settings' editor colors.
    #[test]
    fn the_include_chain_merges_from_text_and_the_tm_theme_maps_its_settings() {
        let root = Path::new("/themes");
        let plist = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>settings</key><array>
            <dict><key>settings</key><dict><key>background</key><string>#102030</string><key>caret</key><string>#405060</string><key>ansiRed</key><string>#aa0000</string></dict></dict>
            <dict><key>scope</key><string>comment</string><key>settings</key><dict><key>foreground</key><string>#708090</string></dict></dict>
        </array></dict></plist>"#;
        let mut files = TextFiles::default();
        // JSONC: a comment and a trailing comma, as the workbench's themes carry them.
        files.insert(root.join("base.json"), r##"{ "colors": { "editorWidget.border": "#000001", "editor.foreground": "#010101" }, }"##);
        files.insert(root.join("theme.json"), r##"{
            // the base theme first
            "include": "./base.json",
            "colors": { "editorWidget.border": "#111111" },
            "tokenColors": "./plain.tmTheme",
        }"##);
        files.insert(root.join("plain.tmTheme"), plist);
        let mut visited = Vec::new();
        let loaded = load(&root.join("theme.json"), &mut Visiting { files: &mut files, visited: &mut visited }).unwrap();
        assert_eq!(loaded.colors["editorWidget.border"], Color::from_hex("#111111").unwrap(), "the including theme wins");
        assert_eq!(loaded.colors["editor.foreground"], Color::from_hex("#010101").unwrap(), "the included file contributes");
        assert_eq!(loaded.colors["editor.background"], Color::from_hex("#102030").unwrap(), "the tmTheme's background is the last word");
        assert_eq!(loaded.colors["editorCursor.foreground"], Color::from_hex("#405060").unwrap(), "the tmTheme's caret");
        assert_eq!(loaded.colors["terminal.ansiRed"], Color::from_hex("#aa0000").unwrap());
        assert_eq!(loaded.token_colors, vec![serde_json::json!({ "settings": { "background": "#102030" } }), serde_json::json!({ "scope": "comment", "settings": { "foreground": "#708090" } })]);
        // The workbench reads a theme file's semantic colors here: once per JSON color theme, never for a tmTheme.
        let names: Vec<&str> = visited.iter().map(|path| path.file_name().unwrap().to_str().unwrap()).collect();
        assert_eq!(names, ["base.json", "theme.json"], "the workbench reads every JSON theme file's semantics, the included one first");
    }

    /// Reads `files` and remembers the theme files the loader hands back.
    struct Visiting<'a> {
        files: &'a mut TextFiles,
        visited: &'a mut Vec<PathBuf>,
    }

    impl Files for Visiting<'_> {
        fn text(&mut self, path: &Path) -> anyhow::Result<String> {
            self.files.text(path)
        }

        fn theme_file(&mut self, path: &Path, _theme: &Value) {
            self.visited.push(path.to_path_buf());
        }
    }

    #[test]
    fn a_theme_file_that_is_not_json_is_a_tm_theme() {
        let root = Path::new("/themes");
        let mut files = TextFiles::default();
        files.insert(root.join("plain.tmTheme"), r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>settings</key><array><dict><key>settings</key><dict><key>foreground</key><string>#010101</string></dict></dict></array></dict></plist>"#);
        let loaded = load(&root.join("plain.tmTheme"), &mut files).unwrap();
        assert_eq!(loaded.colors["editor.foreground"], Color::from_hex("#010101").unwrap());
        assert_eq!(loaded.token_colors, vec![serde_json::json!({ "settings": { "foreground": "#010101" } })]);
    }
}
