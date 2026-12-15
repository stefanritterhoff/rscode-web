//! The wasm build's color theme files: `vscode.theme-defaults`' Dark 2026 and the files its `include` chain reaches,
//! compiled in.
//!
//! A page has neither a filesystem to read an extension's folder from nor an extension host to scan one, so the theme
//! JSON arrives as text at compile time instead: `include_str!` over the same VS Code tree the build already requires
//! (`VSCODE_SRC`, `native/vscode_src.rs`, whose sparse checkout carries `extensions/theme-defaults`). No copy of
//! upstream's data lives in this repo, and the page fetches nothing at runtime.
//!
//! Parsing is not repeated here: `theme::Theme::from_files` takes these files the way it takes an extension's folder on
//! disk, so the page resolves colors through the same registry, defaults, extension colors and token theme as a window.

use std::path::{Path, PathBuf};

use anyhow::bail;

use super::{ThemeKind, ThemeSource};

/// `contributes.themes` of `vscode.theme-defaults`: the settings id `workbench.colorTheme` defaults to
/// (`crates/config/core-settings.json`) and its `uiTheme` as `ThemeKind`. Dark Modern is not this theme's id but a file it
/// includes, so a workbench whose `workbench.colorTheme` is `Dark 2026` agrees with the theme it was given.
pub(super) const SETTINGS_ID: &str = "Dark 2026";
pub(super) const KIND: ThemeKind = ThemeKind::Dark;

/// The theme file as `ColorThemeEntry.path` names it: the loader resolves each `include` against its folder, and nothing
/// outside this module reads the folder itself.
pub(super) fn path() -> PathBuf {
    Path::new("/extensions/theme-defaults/themes/2026-dark.json").to_path_buf()
}

/// The theme files by name: `2026-dark.json`, then the `include` chain it reaches - `dark_modern.json`, `dark_plus.json`
/// and `dark_vs.json`, which includes nothing. A name outside that chain is an error rather than a silent default.
pub(super) struct WebFiles;

impl ThemeSource for WebFiles {
    fn text(&mut self, path: &Path) -> anyhow::Result<String> {
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let text = match name {
            "2026-dark.json" => include_str!(concat!(env!("VSCODE_SRC"), "/extensions/theme-defaults/themes/2026-dark.json")),
            "dark_modern.json" => include_str!(concat!(env!("VSCODE_SRC"), "/extensions/theme-defaults/themes/dark_modern.json")),
            "dark_plus.json" => include_str!(concat!(env!("VSCODE_SRC"), "/extensions/theme-defaults/themes/dark_plus.json")),
            "dark_vs.json" => include_str!(concat!(env!("VSCODE_SRC"), "/extensions/theme-defaults/themes/dark_vs.json")),
            other => bail!("the web build compiles in no color theme file {other}"),
        };
        Ok(text.to_owned())
    }
}
