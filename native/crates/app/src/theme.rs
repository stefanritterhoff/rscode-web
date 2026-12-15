//! Color themes as `ColorThemeData` resolves them: the theme file's `include` chain merged, then the
//! color registry default for every key the theme leaves out (src/vs/platform/theme/common/colorUtils.ts).
//!
//! The merge, the registry defaults and that precedence are `color_theme`'s, which needs no window system, so the same
//! code answers a workbench and a page; this module is the workbench's adapter over it: gpui's `Rgba` in place of the
//! crate's plain `Color`, the TextMate theme of the token colors, the settings' customizations, the semantic token
//! colors and the Modern UI tab colors.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, bail};
use color_theme::ColorTheme;
// A browser has no extension host, so there is nothing to scan: the wasm build gets the same shape
// from `no_extensions`, always empty, and the themes it loads are the ones the page ships.
#[cfg(not(target_family = "wasm"))]
use exthost::scan::ScannedExtension;
#[cfg(target_family = "wasm")]
use crate::no_extensions::ScannedExtension;
use gpui::Rgba;
use serde_json::Value;

use crate::semantic_tokens::{SemanticTheme, SemanticTokenRule, TokenClassificationRegistry, read_semantic_token_customizations, read_theme_file_semantics, semantic_highlighting};

pub use color_theme::{Color, ColorValue, ExtensionColors, ThemeKind};

// The wasm build's theme files: the JSON of `vscode.theme-defaults` compiled in, which is the only way a page can have
// them (`theme/web.rs`). The tests read them on the host too, so the page's parse is compared with the folder's.
#[cfg(any(target_family = "wasm", test))]
mod web;

#[derive(Clone)]
pub struct Theme {
    pub kind: ThemeKind,
    /// `IWorkbenchColorTheme.settingsId`, the `workbench.colorTheme` value.
    pub settings_id: String,
    /// The theme file's colors, the settings' customizations and the registry defaults, as `color_theme` resolves them.
    theme: ColorTheme,
    /// The theme file's `tokenColors`, before `editor.tokenColorCustomizations` is appended.
    token_rules: Vec<Value>,
    /// The TextMate theme of the token colors (`ColorThemeData.tokenColors`).
    pub tokens: textmate::Theme,
    /// The theme file's `semanticTokenColors` and `semanticHighlighting`, before the settings' customizations.
    semantic_rules: Vec<SemanticTokenRule>,
    file_semantic_highlighting: bool,
    /// `ColorThemeData.getTokenStyleMetadata` with `editor.semanticTokenColorCustomizations` applied.
    pub semantic: SemanticTheme,
    /// The `ColorThemeData.semanticHighlighting` getter.
    pub semantic_highlighting: bool,
}

/// `Theme::editor_tab_colors`: one group's Modern UI editor tab colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorTabColors {
    pub active_background: Option<Rgba>,
    pub active_hover_background: Option<Rgba>,
    pub inactive_background: Option<Rgba>,
    pub hover_background: Option<Rgba>,
    pub active_foreground: Option<Rgba>,
    pub inactive_foreground: Option<Rgba>,
    pub hover_foreground: Option<Rgba>,
}

/// `Theme::editor_tab_strokes`: one group's Modern UI editor tab borders and tab action backgrounds after
/// modernTabColorCustomizations.ts; `None` keeps tabs.css's transparent default.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EditorTabStrokes {
    /// `--modern-ui-editor-tab-border`: every pill's outline.
    pub border: Option<Rgba>,
    /// `--modern-ui-editor-tab-last-pinned-border`: before the first tab after the sticky ones.
    pub last_pinned_border: Option<Rgba>,
    /// `--modern-ui-editor-tab-active-border` and `-active-border-top`: under and over the active pill.
    pub active_border: Option<Rgba>,
    pub active_border_top: Option<Rgba>,
    /// `--modern-ui-editor-tab-hover-border`: under a hovered inactive pill.
    pub hover_border: Option<Rgba>,
    /// `--modern-ui-editor-tab-custom-active-border-top`: the connected active tab's top accent.
    pub custom_active_border_top: Option<Rgba>,
    /// `--modern-ui-editor-tab-action-*-background`: behind a pill's action column and its fade, of the focused active
    /// tab, a hovered tab and the hovered active tab.
    pub action_active: Option<Rgba>,
    pub action_hover: Option<Rgba>,
    pub action_active_hover: Option<Rgba>,
    /// `--modern-ui-editor-tab-custom-action-*-background`: a hovered or focused action button's, else
    /// `toolbar.hoverBackground`.
    pub button_active: Option<Rgba>,
    pub button_active_hover: Option<Rgba>,
    pub button_hover: Option<Rgba>,
}

/// A contributed color theme before its file is read (`ColorThemeData.fromExtensionTheme`).
#[derive(Clone, Debug)]
pub struct ColorThemeEntry {
    pub settings_id: String,
    pub label: String,
    pub description: Option<String>,
    pub kind: ThemeKind,
    pub extension_id: String,
    path: PathBuf,
    extension_colors: Arc<ExtensionColors>,
}

/// Where a theme's files come from: an extension's folder on disk, or the JSON the wasm build compiles in
/// (`theme/web.rs`, which is where the page's files are, since it has no folder to read).
trait ThemeSource {
    /// The text of `path`.
    fn text(&mut self, path: &Path) -> anyhow::Result<String>;
}

/// A theme's files through `source`, and the `semanticTokenColors` of every one of them.
struct ThemeFiles<'a> {
    source: &'a mut dyn ThemeSource,
    semantic_rules: &'a mut Vec<SemanticTokenRule>,
    semantic_highlighting: &'a mut bool,
}

impl color_theme::Files for ThemeFiles<'_> {
    fn text(&mut self, path: &Path) -> anyhow::Result<String> {
        self.source.text(path)
    }

    fn theme_file(&mut self, _path: &Path, theme: &Value) {
        read_theme_file_semantics(theme, self.semantic_rules, self.semantic_highlighting);
    }
}

/// The theme files of an extension on disk.
struct DiskFiles;

impl ThemeSource for DiskFiles {
    fn text(&mut self, path: &Path) -> anyhow::Result<String> {
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
    }
}

impl ColorThemeEntry {
    pub fn load(&self) -> anyhow::Result<Theme> {
        #[cfg(test)]
        if self.extension_colors.is_empty() && self.path.starts_with(env!("VSCODE_SRC")) {
            thread_local! {
                static CACHE: std::cell::RefCell<HashMap<(PathBuf, ThemeKind, String), Theme>> = std::cell::RefCell::default();
            }
            let key = (self.path.clone(), self.kind, self.settings_id.clone());
            if let Some(theme) = CACHE.with(|cache| cache.borrow().get(&key).cloned()) {
                return Ok(theme);
            }
            let theme = self.load_uncached()?;
            CACHE.with(|cache| cache.borrow_mut().insert(key, theme.clone()));
            return Ok(theme);
        }
        self.load_uncached()
    }

    fn load_uncached(&self) -> anyhow::Result<Theme> {
        Theme::from_files(&mut DiskFiles, &self.path, self.kind, &self.settings_id, self.extension_colors.clone())
    }
}

/// `contributes.themes` of every extension (`ThemeRegistry.onExtensionsRead`); a contribution without a path is skipped.
pub fn color_themes(extensions: &[ScannedExtension]) -> anyhow::Result<Vec<ColorThemeEntry>> {
    let extension_colors = Arc::new(extension_colors(extensions));
    let mut entries = Vec::new();
    for extension in extensions {
        let Some(themes) = extension.description["contributes"]["themes"].as_array() else { continue };
        for theme in themes {
            let Some(path) = theme["path"].as_str() else { continue };
            let label = theme["label"].as_str().map_or_else(|| file_name(path), str::to_owned);
            let settings_id = theme["id"].as_str().map_or_else(|| label.clone(), str::to_owned);
            let kind = match theme["uiTheme"].as_str().unwrap_or("vs-dark") {
                "vs" => ThemeKind::Light,
                "vs-dark" => ThemeKind::Dark,
                "hc-black" => ThemeKind::HighContrastDark,
                "hc-light" => ThemeKind::HighContrastLight,
                other => bail!("theme {settings_id}: unknown ui theme {other}"),
            };
            let description = theme["description"].as_str().map(str::to_owned);
            entries.push(ColorThemeEntry { settings_id, label, description, kind, extension_id: extension.id.clone(), path: extension.location.join(path), extension_colors: extension_colors.clone() });
        }
    }
    Ok(entries)
}

/// colorExtensionPoint.ts: each `contributes.colors` entry's defaults; high contrast light falls back to light.
fn extension_colors(extensions: &[ScannedExtension]) -> ExtensionColors {
    let mut colors = HashMap::new();
    for extension in extensions {
        for color in extension.description["contributes"]["colors"].as_array().into_iter().flatten() {
            let Some(id) = color["id"].as_str() else { continue };
            let value = |key: &str| color["defaults"][key].as_str().map(str::to_owned);
            colors.insert(id.to_owned(), [value("dark"), value("light"), value("highContrast"), value("highContrastLight").or_else(|| value("light"))]);
        }
    }
    colors
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned())
}

/// themes.test.contribution.ts `getThemeName`: the themes of `vscode.theme-defaults`, each by its file's name
/// without `.json`, the ones that fail to load left out.
pub fn default_themes(extensions: &[ScannedExtension]) -> Vec<(String, Theme)> {
    let Ok(entries) = color_themes(extensions) else { return Vec::new() };
    entries
        .iter()
        .filter(|entry| entry.extension_id == "vscode.theme-defaults")
        .filter_map(|entry| {
            let name = entry.path.file_stem()?.to_string_lossy().into_owned();
            Some((name, entry.load().ok()?))
        })
        .collect()
}

/// Finds the theme whose settings id (`id`, else `label`, as in `ColorThemeData.fromExtensionTheme`) is `settings_id`.
pub fn load_theme(extensions: &[ScannedExtension], settings_id: &str) -> anyhow::Result<Theme> {
    let themes = color_themes(extensions)?;
    let entry = themes.iter().find(|entry| entry.settings_id == settings_id).with_context(|| format!("no extension contributes the color theme {settings_id}"))?;
    entry.load()
}

/// The page's color theme: VS Code's default dark one, `vscode.theme-defaults`' Dark 2026, which is also the settings id
/// `workbench.colorTheme` defaults to. It is `load_theme`'s counterpart for a build with no extension host and no
/// filesystem: the files come from `theme/web.rs`'s compiled-in JSON, and `Theme::from_files` parses them exactly as it
/// parses an extension's folder on the host.
///
/// Its extension colors are empty, as the extension's are: `vscode.theme-defaults` contributes no `contributes.colors`
/// (its `package.json` has `themes` and `iconThemes`), so nothing of its own is missing. The colors other built-in
/// extensions contribute are: git's `gitDecoration.*`, for one, reaches a window's theme through `color_themes`' scan of
/// the extension folder, and a page has no folder to scan. Until those are compiled in, a key only a contributed color
/// defines resolves to its registry default, else to no color, where a window resolves that extension's default -
/// `gitDecoration.modifiedResourceForeground` is `#e2c08d` on a window and absent on a page. The `terminal.ansi*` keys are
/// the same story from `registry_default`: its terminal arm is native-only (`crate::terminal` is not in this build) and the
/// theme file sets none of them, so a page resolves those keys to no color.
// The tests read it on the host so that the page's parse is compared with the folder's (`web.rs`'s files are compiled in
// there too); the wasm build is the only one that calls it, and a host build without `test` does not have it.
#[cfg(any(target_family = "wasm", test))]
pub fn web_theme() -> anyhow::Result<Theme> {
    Theme::from_files(&mut web::WebFiles, &web::path(), web::KIND, web::SETTINGS_ID, Arc::new(ExtensionColors::default()))
        .with_context(|| format!("loading the compiled-in color theme {}", web::SETTINGS_ID))
}

impl Theme {
    /// The whole parse, for both targets: `source` hands over the theme file at `path` and the files its `include`
    /// names, and the colors, token rules and semantics they contribute become a workbench theme. A window reaches it
    /// through `ColorThemeEntry::load` over an extension's folder, a page through `web_theme` over compiled-in JSON, and
    /// both go through the same registry defaults, the same `ColorTheme::new(..).with_defaults(..)` and the same
    /// `syntax::token_theme`, so a page's palette cannot drift from a window's.
    fn from_files(source: &mut dyn ThemeSource, path: &Path, kind: ThemeKind, settings_id: &str, extension_colors: Arc<ExtensionColors>) -> anyhow::Result<Theme> {
        let mut semantic_rules = Vec::new();
        let mut file_semantic_highlighting = false;
        let loaded = {
            let mut files = ThemeFiles { source, semantic_rules: &mut semantic_rules, semantic_highlighting: &mut file_semantic_highlighting };
            color_theme::load(path, &mut files)?
        };
        let semantic = SemanticTheme::new(TokenClassificationRegistry::new(), kind, semantic_rules.clone(), Vec::new(), &[]);
        let mut theme = Theme {
            kind,
            settings_id: settings_id.to_owned(),
            theme: ColorTheme::new(kind, loaded.colors, extension_colors).with_defaults(registry_default),
            token_rules: loaded.token_colors,
            tokens: textmate::Theme::new(&[]),
            semantic_rules,
            file_semantic_highlighting,
            semantic,
            semantic_highlighting: file_semantic_highlighting,
        };
        theme.tokens = crate::syntax::token_theme(&theme, &theme.token_rules);
        theme.set_semantic_customizations(&Value::Null, &Value::Null);
        Ok(theme)
    }

    /// The theme's color, else the registry default; `None` where upstream resolves to no color.
    pub fn color(&self, key: &str) -> Option<Rgba> {
        self.theme.color(key).map(to_rgba)
    }

    /// The color before the workbench rounds its alpha for `--vscode-*`, for the callers that blend it themselves.
    fn resolve(&self, key: &str) -> Option<Rgba> {
        self.theme.resolve(key).map(to_rgba)
    }

    /// `getColor(color, true, ignoreOverrides)`: the theme file's color, else the default, without the user's. The tests
    /// read the theme file's own colors through it; nothing else in the workbench bypasses the settings.
    #[cfg(test)]
    fn theme_color(&self, key: &str) -> Option<Rgba> {
        self.theme.theme_color(key).map(to_rgba)
    }

    /// The tests paint with a known palette: the theme's own colors replaced, its defaults and extension colors kept.
    #[cfg(test)]
    fn set_theme_colors(&mut self, colors: HashMap<String, Color>) {
        self.theme = ColorTheme::new(self.kind, colors, self.theme.extension_colors().clone()).with_defaults(registry_default);
    }

    /// `ColorThemeData.defines`: the theme file or a customization sets the color, `"default"` unsets it.
    pub fn defines(&self, key: &str) -> bool {
        self.theme.defines(key)
    }

    /// The theme file itself sets the key, whatever the settings say.
    fn theme_defines(&self, key: &str) -> bool {
        self.theme.theme_defines(key)
    }

    /// `--vscode-tab-divider` under Modern UI (modernTabColorCustomizations.ts, tabDividerColor.ts): a customized
    /// `tab.border` wins over a theme's `tab.divider` unless `tab.divider` is customized too.
    pub fn tab_divider(&self) -> Option<Rgba> {
        match self.customizes("tab.border") && !self.customizes("tab.divider") {
            true => self.color("tab.border"),
            false => self.color("tab.divider"),
        }
    }

    /// `--modern-ui-editor-tab-custom-border` (modernTabColorCustomizations.ts): a customized `tab.border`, else a
    /// customized `editorGroupHeader.tabsBorder`.
    pub fn custom_tab_border(&self) -> Option<Rgba> {
        ["tab.border", "editorGroupHeader.tabsBorder"].into_iter().find(|key| self.customizes(key)).and_then(|key| self.color(key))
    }

    /// The Modern UI editor tab colors of a group (tabs.css, connectedEditorTabs.css) after modernTabColorCustomizations.ts:
    /// a customized legacy `tab.*` color wins over the modern default unless a modern color is customized too. Connected
    /// tabs fill only with an explicit color, `None` keeps their surface or the strip.
    pub fn editor_tab_colors(&self, active_group: bool, connected: bool) -> EditorTabColors {
        const ACTIVE: [&str; 2] = ["modernEditorTab.activeBackground", "modernTab.activeBackground"];
        const INACTIVE: [&str; 1] = ["modernEditorTab.inactiveBackground"];
        const HOVER: [&str; 2] = ["modernEditorTab.hoverBackground", "modernTab.hoverBackground"];
        const ACTIVE_HOVER: [&str; 3] = ["modernEditorTab.activeHoverBackground", "modernEditorTab.hoverBackground", "modernTab.hoverBackground"];
        const ACTIVE_FOREGROUND: [&str; 2] = ["modernEditorTab.activeForeground", "modernTab.activeForeground"];
        const HOVER_FOREGROUND: [&str; 2] = ["modernEditorTab.hoverForeground", "modernTab.hoverForeground"];
        let (unfocused_active, unfocused_inactive, unfocused_hover) = match active_group {
            true => (None, None, None),
            false => (Some("tab.unfocusedActiveBackground"), Some("tab.unfocusedInactiveBackground"), Some("tab.unfocusedHoverBackground")),
        };
        // `--modern-ui-editor-tab-unfocused-*` defaults to the focused variable: the legacy unfocused color, else the focused one.
        let legacy = |focused: &str, unfocused: Option<&str>, modern: &[&str], related: &[&str]| match unfocused {
            Some(unfocused) => self.legacy_tab_color(unfocused, modern, &[related, &[focused]].concat()).or_else(|| self.legacy_tab_color(focused, modern, related)),
            None => self.legacy_tab_color(focused, modern, related),
        };
        let explicit = |modern_key: &str, focused: &str, unfocused: Option<&str>, modern: &[&str]| match modern.iter().any(|key| self.customizes(key)) {
            true => self.color(modern_key),
            false => match unfocused {
                Some(unfocused) => self.legacy_tab_color(unfocused, modern, &[focused]),
                None => self.legacy_tab_color(focused, modern, &[]),
            },
        };
        let hover_foreground = legacy("tab.hoverForeground", (!active_group).then_some("tab.unfocusedHoverForeground"), &HOVER_FOREGROUND, &[]).or_else(|| self.color("modernEditorTab.hoverForeground"));
        let active_foreground = legacy("tab.activeForeground", (!active_group).then_some("tab.unfocusedActiveForeground"), &ACTIVE_FOREGROUND, &[]).or_else(|| self.color("modernEditorTab.activeForeground"));
        // The connected tabs' `:where` default is tab.inactiveForeground, outside high contrast.
        let default_inactive_foreground = match connected && !self.kind.is_high_contrast() {
            true => self.color("tab.inactiveForeground"),
            false => self.color("foreground").map(|foreground| color_mix(foreground, 0.5, gpui::transparent_black().into())),
        };
        let inactive_foreground = match active_group {
            true => self.legacy_tab_color("tab.inactiveForeground", &[], &["tab.activeForeground"]),
            false => self.legacy_tab_color("tab.unfocusedInactiveForeground", &[], &["tab.inactiveForeground", "tab.activeForeground"]).or_else(|| self.legacy_tab_color("tab.inactiveForeground", &[], &["tab.activeForeground"])),
        }
        .or(default_inactive_foreground);
        if connected {
            // connectedEditorTabs.css: `--modern-ui-editor-tab-custom-*` or the connected surface and strip.
            let active = match unfocused_active {
                Some(unfocused) => self.theme_defined_active_tab_color(unfocused, &["tab.activeBackground"]),
                None => self.theme_defined_active_tab_color("tab.activeBackground", &[]),
            };
            return EditorTabColors {
                active_background: active,
                active_hover_background: explicit("modernEditorTab.activeHoverBackground", "tab.hoverBackground", unfocused_hover, &ACTIVE_HOVER).or(active),
                inactive_background: explicit("modernEditorTab.inactiveBackground", "tab.inactiveBackground", unfocused_inactive, &INACTIVE),
                hover_background: explicit("modernEditorTab.hoverBackground", "tab.hoverBackground", unfocused_hover, &HOVER),
                active_foreground,
                inactive_foreground,
                hover_foreground,
            };
        }
        EditorTabColors {
            active_background: legacy("tab.activeBackground", unfocused_active, &ACTIVE, &[]).or_else(|| self.color("modernEditorTab.activeBackground")),
            active_hover_background: legacy("tab.hoverBackground", unfocused_hover, &ACTIVE_HOVER, &[]).or_else(|| self.color("modernEditorTab.activeHoverBackground")),
            inactive_background: legacy("tab.inactiveBackground", unfocused_inactive, &INACTIVE, &[]).or_else(|| self.color("modernEditorTab.inactiveBackground")),
            hover_background: legacy("tab.hoverBackground", unfocused_hover, &HOVER, &[]).or_else(|| self.color("modernEditorTab.hoverBackground")),
            active_foreground,
            inactive_foreground,
            hover_foreground,
        }
    }

    /// modernTabColorCustomizations.ts `resolveLegacyTabColor`: the legacy color when it, or a color its default derives
    /// from, is customized and none of `modern` is.
    fn legacy_tab_color(&self, legacy: &str, modern: &[&str], related: &[&str]) -> Option<Rgba> {
        if modern.iter().any(|key| self.customizes(key)) || !(self.customizes(legacy) || related.iter().any(|key| self.customizes(key))) {
            return None;
        }
        self.color(legacy)
    }

    /// modernTabColorCustomizations.ts `collectModernTabColorCustomizations`, the borders and the action backgrounds.
    pub fn editor_tab_strokes(&self, active_group: bool) -> EditorTabStrokes {
        const ACTIVE: [&str; 2] = ["modernEditorTab.activeBackground", "modernTab.activeBackground"];
        const HOVER: [&str; 2] = ["modernEditorTab.hoverBackground", "modernTab.hoverBackground"];
        const ACTIVE_HOVER: [&str; 3] = ["modernEditorTab.activeHoverBackground", "modernEditorTab.hoverBackground", "modernTab.hoverBackground"];
        const ACTIVE_ACTION: &str = "modernEditorTab.activeActionBackground";
        const HOVER_ACTION: &str = "modernEditorTab.hoverActionBackground";
        const ACTIVE_HOVER_ACTION: &str = "modernEditorTab.activeHoverActionBackground";
        // An unfocused variable that is not emitted falls back to the focused one (tabs.css).
        let legacy = |focused: &str, unfocused: &str, modern: &[&str]| match active_group {
            true => self.legacy_tab_color(focused, modern, &[]),
            false => self.legacy_tab_color(unfocused, modern, &[focused]).or_else(|| self.legacy_tab_color(focused, modern, &[])),
        };
        let editor = self.color("editor.background");
        // `flattenTabBackground`, emitted only while the theme does not define the action color.
        let action = |modern_action: &str, focused: &str, unfocused: &str, modern: &[&str]| {
            let flattened = |color: Option<Rgba>| color.filter(|_| !self.defines(modern_action)).map(|color| editor.map_or(color, |editor| make_opaque(color, editor)));
            let focused_value = flattened(self.legacy_tab_color(focused, modern, &[])).or_else(|| self.color(modern_action));
            match active_group {
                true => focused_value,
                false => flattened(self.legacy_tab_color(unfocused, modern, &[focused])).or(focused_value),
            }
        };
        let custom = |key: &str| self.defines(key).then(|| self.color(key)).flatten();
        let selected_border_top = self.legacy_tab_color("tab.selectedBorderTop", &[], &[]);
        let custom_active_border_top = match active_group {
            true if self.color("tab.activeBorderTop").is_some() => self.legacy_tab_color("tab.activeBorderTop", &[], &[]),
            false if self.color("tab.unfocusedActiveBorderTop").is_some() => self.legacy_tab_color("tab.unfocusedActiveBorderTop", &[], &["tab.activeBorderTop"]),
            _ => selected_border_top,
        };
        EditorTabStrokes {
            border: self.legacy_tab_color("tab.border", &[], &[]),
            last_pinned_border: self.legacy_tab_color("tab.lastPinnedBorder", &[], &[]),
            active_border: legacy("tab.activeBorder", "tab.unfocusedActiveBorder", &[]),
            active_border_top: legacy("tab.activeBorderTop", "tab.unfocusedActiveBorderTop", &[]),
            hover_border: legacy("tab.hoverBorder", "tab.unfocusedHoverBorder", &[]),
            custom_active_border_top,
            action_active: action(ACTIVE_ACTION, "tab.activeBackground", "tab.unfocusedActiveBackground", &ACTIVE),
            action_hover: action(HOVER_ACTION, "tab.hoverBackground", "tab.unfocusedHoverBackground", &HOVER),
            action_active_hover: action(ACTIVE_HOVER_ACTION, "tab.hoverBackground", "tab.unfocusedHoverBackground", &ACTIVE_HOVER),
            button_active: custom(ACTIVE_ACTION),
            button_active_hover: custom(ACTIVE_HOVER_ACTION),
            button_hover: custom(HOVER_ACTION),
        }
    }

    /// `resolveThemeDefinedActiveTabColor` (#350185): a customized modern or legacy active background, else the theme
    /// file's own modern one.
    fn theme_defined_active_tab_color(&self, legacy: &str, related: &[&str]) -> Option<Rgba> {
        const ACTIVE: [&str; 2] = ["modernEditorTab.activeBackground", "modernTab.activeBackground"];
        if ACTIVE.iter().any(|key| self.customizes(key)) {
            return self.color("modernEditorTab.activeBackground");
        }
        self.legacy_tab_color(legacy, &ACTIVE, related).or_else(|| ACTIVE.iter().any(|key| self.theme_defines(key)).then(|| self.color("modernEditorTab.activeBackground")).flatten())
    }

    /// connectedPaneTabs.css `--modern-ui-connected-tab-border` of a panel or a side bar: the part's own
    /// `connectedTabsBorder` (#351190), a side bar's `modernSideBar.border`, then `modernPanel.border`, `contrastBorder`
    /// in high contrast.
    pub fn connected_pane_tab_border(&self, panel: bool) -> Option<Rgba> {
        let own = match panel {
            true => self.color("panelTitle.connectedTabsBorder"),
            false => self.color("sideBarTitle.connectedTabsBorder").or_else(|| self.color("modernSideBar.border")),
        };
        own.or_else(|| self.color(if self.kind.is_high_contrast() { "contrastBorder" } else { "modernPanel.border" }))
    }

    /// common/theme.ts `getModernSideBarBackground`: `modernSideBar.background` made opaque over the side bar's, itself
    /// made opaque over the editor's, over black or white.
    pub fn modern_side_bar_background(&self) -> Option<Rgba> {
        let background = self.color("modernSideBar.background")?;
        let fallback = parse_hex(if self.kind.is_light() { "#FFFFFF" } else { "#000000" }).expect("a hex color");
        let editor = make_opaque(self.color("editor.background").unwrap_or(fallback), fallback);
        let side_bar = make_opaque(self.color("sideBar.background").unwrap_or(editor), editor);
        Some(make_opaque(background, side_bar))
    }

    /// floatingPanels.css `--modern-ui-floating-card-edge-color` and the compact stroke of both side bars.
    pub fn side_bar_card_border(&self) -> &'static str {
        if self.color("modernSideBar.border").is_some() { "modernSideBar.border" } else { "surface.border" }
    }

    /// `ColorThemeData.getColorCustomization`: the user's settings set the color.
    fn customizes(&self, key: &str) -> bool {
        self.theme.customizes(key)
    }

    /// `ColorThemeData.setCustomColors` and `setCustomTokenColors`: the settings' values, then those of every
    /// `[theme id]` block matching this theme, with the token rules appended after the theme's own.
    pub fn set_customizations(&mut self, colors: &Value, token_colors: &Value) {
        let mut customized = HashMap::new();
        for colors in [Some(colors.clone()), self.theme_specific(colors)].into_iter().flatten() {
            for (key, value) in colors.as_object().into_iter().flatten() {
                match value.as_str() {
                    Some("default") => customized.insert(key.clone(), None),
                    // Color.fromHex: an unparsable value is red.
                    Some(hex) => customized.insert(key.clone(), Some(Color::from_hex(hex).unwrap_or(Color { r: 1., g: 0., b: 0., a: 1. }))),
                    None => continue,
                };
            }
        }
        self.theme.set_custom_colors(customized);
        let mut rules = self.token_rules.clone();
        for customizations in [Some(token_colors.clone()), self.theme_specific(token_colors)].into_iter().flatten() {
            custom_token_rules(&customizations, &mut rules);
        }
        self.tokens = crate::syntax::token_theme(self, &rules);
    }

    /// `setCustomSemanticTokenColors`: `editor.semanticTokenColorCustomizations` after the theme's rules, over the
    /// customized token colors; call after `set_customizations`.
    pub fn set_semantic_customizations(&mut self, token_colors: &Value, semantic_colors: &Value) {
        let mut custom_rules = Vec::new();
        let theme_specific = self.theme_specific(semantic_colors);
        let enabled = read_semantic_token_customizations(semantic_colors, theme_specific.as_ref(), &mut custom_rules);
        let theme_specific_deprecated = self.theme_specific(token_colors).and_then(|colors| colors["semanticHighlighting"].as_bool());
        let deprecated = theme_specific_deprecated.or(token_colors["semanticHighlighting"].as_bool());
        self.semantic_highlighting = semantic_highlighting(enabled, deprecated, self.file_semantic_highlighting);
        self.semantic = SemanticTheme::new(TokenClassificationRegistry::new(), self.kind, self.semantic_rules.clone(), custom_rules, self.tokens.rules());
    }

    /// `getThemeSpecificColors`: the merged values of the `[id]` keys (`[a][b]`, `*` wildcards at either end) matching
    /// this theme; arrays of several blocks concatenate.
    fn theme_specific(&self, colors: &Value) -> Option<Value> {
        let mut merged: Option<serde_json::Map<String, Value>> = None;
        for (key, scoped) in colors.as_object().into_iter().flatten() {
            if !(key.starts_with('[') && key.ends_with(']')) || !scoped.is_object() {
                continue;
            }
            // themeScopeRegex `/\[(.+?)\]/g`
            for theme_id in key[1..key.len() - 1].split("][").filter(|id| !id.is_empty()) {
                if !self.is_theme_scope_match(theme_id) {
                    continue;
                }
                let merged = merged.get_or_insert_default();
                for (subkey, value) in scoped.as_object().unwrap() {
                    match (merged.get_mut(subkey), value) {
                        (Some(Value::Array(original)), Value::Array(more)) => original.extend(more.iter().cloned()),
                        (_, Value::Null | Value::Bool(false)) => {}
                        _ => _ = merged.insert(subkey.clone(), value.clone()),
                    }
                }
            }
        }
        merged.map(Value::Object)
    }

    fn is_theme_scope_match(&self, theme_id: &str) -> bool {
        let id = &self.settings_id;
        let (starts, ends) = (theme_id.starts_with('*'), theme_id.ends_with('*'));
        theme_id == id
            || (starts && ends && theme_id.len() >= 2 && id.contains(&theme_id[1..theme_id.len() - 1]))
            || (ends && id.starts_with(&theme_id[..theme_id.len() - 1]))
            || (starts && id.ends_with(&theme_id[1..]))
    }

    /// titlebarPart.ts `updateStyles` `makeOpaque`: `key` over `WORKBENCH_BACKGROUND` of the theme's kind.
    pub fn opaque_on_workbench(&self, key: &str) -> Option<Rgba> {
        let workbench = match self.kind {
            ThemeKind::Light => "#F3F3F3",
            ThemeKind::HighContrastLight => "#FFFFFF",
            ThemeKind::HighContrastDark => "#000000",
            ThemeKind::Dark => "#252526",
        };
        Some(make_opaque(self.resolve(key)?, parse_hex(workbench).expect("a hex color")))
    }
}

/// `addCustomTokenColors`: the groups (`comments`, `strings`, ...) as their scopes first, so `textMateRules` override them.
fn custom_token_rules(customizations: &Value, rules: &mut Vec<Value>) {
    const GROUPS: [(&str, &[&str]); 7] = [
        ("comments", &["comment", "punctuation.definition.comment"]),
        ("strings", &["string", "meta.embedded.assembly"]),
        ("keywords", &["keyword - keyword.operator", "keyword.control", "storage", "storage.type"]),
        ("numbers", &["constant.numeric"]),
        ("types", &["entity.name.type", "entity.name.class", "support.type", "support.class"]),
        ("functions", &["entity.name.function", "support.function"]),
        ("variables", &["variable", "entity.name.variable"]),
    ];
    for (group, scopes) in GROUPS {
        let settings = match &customizations[group] {
            Value::String(color) if !color.is_empty() => serde_json::json!({ "foreground": color }),
            Value::Object(settings) => Value::Object(settings.clone()),
            _ => continue,
        };
        for scope in scopes {
            rules.push(serde_json::json!({ "scope": scope, "settings": settings }));
        }
    }
    rules.extend(customizations["textMateRules"].as_array().into_iter().flatten().cloned());
}

/// `registry.getDefaultColor` with the colors this workbench registers itself — the symbol icons (symbolIcons.ts) and
/// the terminal palette (terminalColorRegistry.ts) — ahead of the `color_theme` registry's table, which carries the
/// rest (theme.ts, baseColors.ts, editorColors.ts, miscColors.ts, minimapColors.ts, quickpickColors.ts, the debug and
/// notebook colors).
fn registry_default(key: &str, kind: ThemeKind) -> ColorValue {
    let index = match kind {
        ThemeKind::Dark => 0,
        ThemeKind::Light => 1,
        ThemeKind::HighContrastDark => 2,
        ThemeKind::HighContrastLight => 3,
    };
    if let Some(defaults) = crate::symbol_icons::color_default(key) {
        return defaults[index];
    }
    #[cfg(not(target_family = "wasm"))]
    if let Some(defaults) = crate::terminal::colors::ansi_default(key) {
        return ColorValue::Hex(defaults[index]);
    }
    color_theme::registry_default(key, kind)
}

/// The workbench's colour in the crate's plain one.
fn to_color(color: Rgba) -> Color {
    Color { r: color.r, g: color.g, b: color.b, a: color.a }
}

/// The crate's colour as gpui paints it.
fn to_rgba(color: Color) -> Rgba {
    Rgba { r: color.r, g: color.g, b: color.b, a: color.a }
}

/// `Color.getRelativeLuminance`, rounded to 4 decimals as upstream does.
pub fn relative_luminance(color: Rgba) -> f64 {
    color_theme::relative_luminance(to_color(color))
}

/// `Color.getContrastRatio`.
pub fn contrast_ratio(a: Rgba, b: Rgba) -> f64 {
    color_theme::contrast_ratio(to_color(a), to_color(b))
}

/// colorUtils.ts `lessProminent`, for the tests of the crate's math through the workbench's type.
#[cfg(test)]
fn less_prominent(color: Rgba, background: Rgba, factor: f32, transparency: f32) -> Rgba {
    to_rgba(color_theme::less_prominent(to_color(color), to_color(background), factor, transparency))
}

/// CSS source-over of two translucent colors.
pub(crate) fn over(top: Rgba, bottom: Rgba) -> Rgba {
    to_rgba(color_theme::over(to_color(top), to_color(bottom)))
}

/// color.ts `Color.isLighter`.
pub(crate) fn is_lighter(color: Rgba) -> bool {
    color_theme::is_lighter(to_color(color))
}

/// CSS `color-mix(in srgb, color amount, background)`.
pub(crate) fn color_mix(color: Rgba, amount: f32, background: Rgba) -> Rgba {
    to_rgba(color_theme::color_mix(to_color(color), amount, to_color(background)))
}

/// `Color.makeOpaque`.
pub(crate) fn make_opaque(color: Rgba, background: Rgba) -> Rgba {
    to_rgba(color_theme::make_opaque(to_color(color), to_color(background)))
}

/// `Color.darken`, for the tests of the crate's math.
#[cfg(test)]
fn darken(color: Rgba, factor: f32) -> Rgba {
    to_rgba(color_theme::darken(to_color(color), factor))
}

/// `HSLA.toRGBA`, each channel rounded to a byte.
pub(crate) fn from_hsla(h: f64, s: f64, l: f64, a: f64) -> Rgba {
    to_rgba(color_theme::from_hsla(h, s, l, a))
}

/// `#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA`, as `Color.Format.CSS.parseHex` accepts.
pub fn parse_hex(text: &str) -> Option<Rgba> {
    Color::from_hex(text).map(to_rgba)
}

/// Theme files are JSON with comments and trailing commas; drops both outside strings.
pub fn strip_jsonc(text: &str) -> String {
    color_theme::strip_jsonc(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exthost::scan::scan_extension;
    use serde_json::json;

    fn hex(color: Rgba) -> String {
        let byte = |v: f32| (v * 255.).round() as u8;
        format!("#{:02x}{:02x}{:02x}{:02x}", byte(color.r), byte(color.g), byte(color.b), byte(color.a))
    }

    fn builtin_theme(id: &str) -> Theme {
        let folder = Path::new(env!("VSCODE_SRC")).join("extensions/theme-defaults");
        load_theme(&[scan_extension(&folder, true).unwrap()], id).unwrap()
    }

    /// `theme/web.rs` compiles the theme file and its `include` chain in; the page must then resolve exactly what the
    /// extension folder does, for every color the workbench paints, with the same token and semantic colors. A file the
    /// chain names but the module does not ship fails the parse itself, which this also covers.
    #[test]
    fn the_compiled_in_theme_resolves_like_the_extension_on_disk() {
        let page = web_theme().unwrap();
        let disk = builtin_theme("Dark 2026");
        assert_eq!((page.settings_id.as_str(), page.kind), ("Dark 2026", ThemeKind::Dark));
        for color_id in include_str!("webview/color_ids.txt").lines() {
            assert_eq!(page.color(color_id).map(hex), disk.color(color_id).map(hex), "{color_id}");
        }
        assert_eq!(page.tokens.color_map(), disk.tokens.color_map());
        assert!(page.semantic_highlighting, "2026-dark.json turns semantic highlighting on");
        assert_eq!(page.semantic_highlighting, disk.semantic_highlighting);
    }

    /// The reference's hovered inactive tab under Dark Modern: `color(srgb 0.20651 ...)`, foreground 6% over #2B2B2B.
    #[test]
    fn color_mix_matches_the_reference_tab_hover_fill() {
        let mixed = color_mix(parse_hex("#CCCCCC").unwrap(), 0.06, parse_hex("#2B2B2B").unwrap());
        assert!((mixed.r - 0.20651).abs() < 0.0001, "{mixed:?}");
        assert_eq!(mixed.a, 1.);
        // tabs.css `color-mix(in srgb, var(--vscode-foreground) 50%, transparent)`: the reference's pill label is #727272
        // over #181818, the foreground at half alpha.
        let half = color_mix(parse_hex("#CCCCCC").unwrap(), 0.5, gpui::transparent_black().into());
        assert_eq!((half.r, half.a), (parse_hex("#CCCCCC").unwrap().r, 0.5));
    }

    /// colorThemeData.ts `_loadSyntaxTokens`: a JSON theme's `tokenColors` path and a theme that is a .tmTheme file.
    #[test]
    fn tm_theme_settings_give_token_rules_and_editor_colors() {
        let folder = std::env::temp_dir().join(format!("rscode-tm-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("themes")).unwrap();
        let themes = r#"[{ "id": "Json", "label": "Json", "uiTheme": "vs-dark", "path": "./themes/json.json" }, { "id": "Tm", "label": "Tm", "uiTheme": "vs-dark", "path": "./themes/plain.tmTheme" }]"#;
        std::fs::write(folder.join("package.json"), format!(r#"{{ "name": "t", "publisher": "p", "version": "1.0.0", "engines": {{ "vscode": "*" }}, "contributes": {{ "themes": {themes} }} }}"#)).unwrap();
        std::fs::write(folder.join("themes/json.json"), r##"{ "colors": { "editor.background": "#000000", "editor.foreground": "#010101" }, "tokenColors": "./plain.tmTheme" }"##).unwrap();
        let plist = r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict><key>settings</key><array>
            <dict><key>settings</key><dict><key>background</key><string>#102030</string><key>caret</key><string>#405060</string><key>ansiRed</key><string>#aa0000</string></dict></dict>
            <dict><key>scope</key><string>comment</string><key>settings</key><dict><key>foreground</key><string>#708090</string></dict></dict>
        </array></dict></plist>"#;
        std::fs::write(folder.join("themes/plain.tmTheme"), plist).unwrap();
        let extension = scan_extension(&folder, false).unwrap();
        for id in ["Json", "Tm"] {
            let theme = load_theme(std::slice::from_ref(&extension), id).unwrap();
            assert_eq!(hex(theme.theme_color("editor.background").unwrap()), "#102030ff", "{id}: the tmTheme's colors win");
            assert_eq!(hex(theme.theme_color("editorCursor.foreground").unwrap()), "#405060ff");
            assert_eq!(hex(theme.theme_color("terminal.ansiRed").unwrap()), "#aa0000ff");
            assert_eq!(theme.token_rules, vec![json!({ "settings": { "background": "#102030" } }), json!({ "scope": "comment", "settings": { "foreground": "#708090" } })]);
        }
        assert_eq!(hex(load_theme(&[extension], "Json").unwrap().theme_color("editor.foreground").unwrap()), "#010101ff");
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn strips_comments_and_trailing_commas_outside_strings() {
        let text = "{ // c\n \"a\": \"//x,}\", /* b */ \"c\": [1, 2,], }";
        let value: Value = serde_json::from_str(&strip_jsonc(text)).unwrap();
        assert_eq!(value, serde_json::json!({ "a": "//x,}", "c": [1, 2] }));
    }

    // Expected values: upstream color.ts `lessProminent` and `darken` run under Bun on the same inputs.
    #[test]
    fn less_prominent_matches_upstream_color_math() {
        let color = |text| parse_hex(text).unwrap();
        assert_eq!(hex(less_prominent(color("#84613daa"), color("#221a0f"), 0.3, 0.6)), "#60462c66");
        assert_eq!(hex(less_prominent(color("#C9D0D9"), color("#F5F5F5"), 0.3, 0.6)), "#e0e4ea99");
        assert_eq!(hex(darken(color("#0060C0"), 0.3)), "#004386ff");
        assert_eq!(hex(darken(color("#3794ff80"), 0.3)), "#0065d980");
    }

    /// colorExtensionPoint.ts: git's `gitDecoration.modifiedResourceForeground` default for dark themes, and a default
    /// naming another color resolves through it.
    #[test]
    fn a_contributed_color_has_its_default_in_themes_without_it() {
        let root = Path::new(env!("VSCODE_SRC")).join("extensions");
        let extensions = [scan_extension(&root.join("theme-defaults"), true).unwrap(), scan_extension(&root.join("git"), true).unwrap()];
        let theme = load_theme(&extensions, "Dark Modern").unwrap();
        assert_eq!(hex(theme.color("gitDecoration.modifiedResourceForeground").unwrap()), "#e2c08dff");
        assert_eq!(theme.color("git.blame.editorDecorationForeground"), theme.color("editorInlayHint.foreground"));
    }

    // Expected values: the reference workbench's --vscode-* variables per theme (port/results/pixels.md method).
    #[test]
    fn resolves_like_the_reference_workbench() {
        let cases = [
            ("Dark Modern", "surface.border", "#252526ff"),
            ("Dark Modern", "commandCenter.background", "#ffffff0d"),
            ("Dark Modern", "commandCenter.border", "#cccccc33"),
            ("Dark Modern", "statusBar.noFolderBackground", "#1f1f1fff"),
            ("Dark Modern", "checkbox.selectBackground", "#202020ff"),
            ("Dark Modern", "checkbox.selectBorder", "#ccccccff"),
            ("Dark Modern", "activityBar.inactiveForeground", "#868686ff"),
            ("Dark Modern", "statusBarItem.warningBackground", "#7a6400ff"),
            ("Dark Modern", "charts.red", "#f14c4cff"),
            ("Light Modern", "surface.border", "#e5e5e5ff"),
            ("Light Modern", "commandCenter.border", "#1e1e1e33"),
            ("Light Modern", "editor.background", "#ffffffff"),
            ("Default High Contrast", "window.activeBorder", "#6fc3dfff"),
            ("Default High Contrast", "commandCenter.border", "#6fc3dfff"),
            ("Default High Contrast", "statusBar.noFolderForeground", "#ffffffff"),
            ("Dark Modern", "modernActivityBarItem.activeBackground", "#ffffff21"),
            ("Dark Modern", "modernActivityBarItem.activeForeground", "#ccccccff"),
            ("Light Modern", "sideBarSectionHeader.border", "#e5e5e5ff"),
            ("Default High Contrast", "contrastActiveBorder", "#f38518ff"),
            ("Default High Contrast", "sideBarSectionHeader.border", "#6fc3dfff"),
            ("Default High Contrast", "sideBarTitle.border", "#6fc3dfff"),
            ("Dark Modern", "editorLineNumber.activeForeground", "#ccccccff"),
            ("Dark Modern", "editor.lineHighlightBorder", "#282828ff"),
            ("Dark Modern", "editor.wordHighlightTextBackground", "#575757b8"),
            ("Dark Modern", "editor.findMatchBackground", "#9e6a03ff"),
            ("Dark Modern", "editor.findMatchHighlightBackground", "#ea5c0054"),
            ("Dark Modern", "editor.rangeHighlightBackground", "#ffffff0a"),
            ("Default High Contrast", "editor.findMatchBorder", "#f38518ff"),
            ("Default High Contrast", "editor.rangeHighlightBorder", "#f38518ff"),
            ("Dark Modern", "editorOverviewRuler.wordHighlightTextForeground", "#a0a0a0cc"),
            ("Dark Modern", "breadcrumb.foreground", "#cccccccc"),
            ("Dark Modern", "editorGroupHeader.connectedTabsBackground", "#2b2b2bff"),
            ("Dark Modern", "sideBySideEditor.verticalBorder", "#ffffff17"),
            ("Default High Contrast", "sideBySideEditor.horizontalBorder", "#6fc3dfff"),
            ("Light Modern", "editor.wordHighlightTextBackground", "#57575740"),
            ("Light Modern", "editorLineNumber.activeForeground", "#171184ff"),
            ("Light Modern", "editorCursor.foreground", "#000000ff"),
            ("Default High Contrast", "editorLineNumber.activeForeground", "#f38518ff"),
            ("Default High Contrast", "editor.wordHighlightTextBorder", "#f38518ff"),
            ("Default High Contrast", "editorOverviewRuler.border", "#7f7f7f4d"),
            ("Default High Contrast", "editorLineNumber.foreground", "#ffffffff"),
            ("Default High Contrast", "breadcrumb.foreground", "#ffffffcc"),
            ("Dark Modern", "breadcrumb.focusForeground", "#e0e0e0ff"),
            ("Light Modern", "breadcrumb.activeSelectionForeground", "#2f2f2fff"),
            ("Default High Contrast Light", "breadcrumb.focusForeground", "#2d2d2dff"),
            ("Dark Modern", "breadcrumbPicker.background", "#202020ff"),
            ("Default High Contrast", "breadcrumbPicker.background", "#0c141fff"),
            ("Dark Modern", "editorOverviewRuler.findMatchForeground", "#d186167d"),
            ("Dark Modern", "editorOverviewRuler.errorForeground", "#ff1212b3"),
            ("Dark Modern", "editorOverviewRuler.infoForeground", "#59a4f9ff"),
            ("Default High Contrast", "editorOverviewRuler.infoForeground", "#59a4f9cc"),
            ("Dark Modern", "minimap.findMatchHighlight", "#d18616cc"),
            ("Default High Contrast", "editorOverviewRuler.findMatchForeground", "#ab5a00ff"),
            ("Default High Contrast", "minimap.findMatchHighlight", "#f38518ff"),
            ("Dark Modern", "modernEditorTab.activeForeground", "#ccccccff"),
            ("Dark Modern", "tab.activeForeground", "#ffffffff"),
            ("Default High Contrast", "tab.inactiveForeground", "#ffffffff"),
            ("Default High Contrast Light", "tab.activeForeground", "#292929ff"),
            // 2026-dark.json (1.150.0, #350022) outlines the current find match.
            ("Dark 2026", "editor.findMatchBorder", "#3994bcff"),
        ];
        for (theme, key, expected) in cases {
            assert_eq!(builtin_theme(theme).color(key).map(hex).as_deref(), Some(expected), "{theme} {key}");
        }
        assert_eq!(builtin_theme("Default High Contrast").color("commandCenter.background"), None);
        assert_eq!(builtin_theme("Default High Contrast").color("statusBar.noFolderBackground"), None);
        assert_eq!(builtin_theme("Default High Contrast").color("statusBar.background"), None);
        assert_eq!(builtin_theme("Default High Contrast").color("modernActivityBarItem.activeBackground"), None);
        assert_eq!(builtin_theme("Default High Contrast").color("editor.wordHighlightTextBackground"), None);
        assert_eq!(builtin_theme("Default High Contrast").color("editorGroupHeader.connectedTabsBackground"), None);
    }

    /// The extraction into `color_theme` changed no value: these are the reference workbench's own `--vscode-*`
    /// variables for a handful of keys of both Modern themes, recorded in `port/fixtures/theme-colors` before the
    /// registry, the precedence and the colour math moved to that crate.
    #[test]
    fn a_handful_of_keys_resolve_exactly_as_before() {
        let cases = [
            ("Dark Modern", "activityBar.background", "#181818ff"),
            ("Dark Modern", "editorGroupHeader.tabsBackground", "#181818ff"),
            ("Dark Modern", "sideBarSectionHeader.border", "#2b2b2bff"),
            ("Dark Modern", "statusBarItem.warningBackground", "#7a6400ff"),
            ("Dark Modern", "list.hoverBackground", "#2a2d2eff"),
            ("Dark Modern", "widget.shadow", "#0000005c"),
            ("Dark Modern", "tab.activeForeground", "#ffffffff"),
            ("Dark Modern", "statusBar.noFolderBackground", "#1f1f1fff"),
            ("Light Modern", "activityBar.background", "#f8f8f8ff"),
            ("Light Modern", "editorGroupHeader.tabsBackground", "#f8f8f8ff"),
            ("Light Modern", "sideBarSectionHeader.border", "#e5e5e5ff"),
            ("Light Modern", "statusBarItem.warningBackground", "#725102ff"),
            ("Light Modern", "list.hoverBackground", "#f2f2f2ff"),
            ("Light Modern", "widget.shadow", "#00000029"),
            ("Light Modern", "tab.activeForeground", "#3b3b3bff"),
            ("Light Modern", "statusBar.noFolderBackground", "#f8f8f8ff"),
        ];
        for (theme, key, expected) in cases {
            assert_eq!(builtin_theme(theme).color(key).map(hex).as_deref(), Some(expected), "{theme} {key}");
        }
    }

    // colorThemeData.test.ts has no customization cases; expected values follow setCustomColors,
    // setCustomTokenColors and isThemeScopeMatch.
    #[test]
    fn customizations_override_the_theme_and_its_scoped_blocks_match_by_id() {
        let mut theme = builtin_theme("Dark Modern");
        let colors = serde_json::json!({
            "editor.background": "#102030",
            "statusBar.background": "default",
            "[Dark*]": { "editor.background": "#405060" },
            "[Light Modern][*Modern]": { "tab.activeForeground": "#abc" },
            "[Abyss]": { "editor.background": "#000000" },
        });
        let token_colors = serde_json::json!({
            "comments": "#111111",
            "textMateRules": [{ "scope": "comment.line", "settings": { "foreground": "#222222" } }],
            "[*Dark Modern]": { "strings": { "foreground": "#333333", "fontStyle": "italic" } },
        });
        theme.set_customizations(&colors, &token_colors);
        assert_eq!(theme.color("editor.background").map(hex).as_deref(), Some("#405060ff"));
        assert_eq!(theme.color("tab.activeForeground").map(hex).as_deref(), Some("#aabbccff"));
        // "default": the registry's statusBar.background, not Dark Modern's #181818.
        assert_eq!(theme.color("statusBar.background").map(hex).as_deref(), Some("#007accff"));
        let color = |theme: &Theme, names: &[&str]| theme.tokens.color_map()[theme.tokens.style(&textmate::ScopeStack::from_names(names)).foreground].clone();
        assert_eq!(color(&theme, &["source.ts", "comment.block"]), "#111111");
        assert_eq!(color(&theme, &["source.ts", "comment.line"]), "#222222");
        assert_eq!(color(&theme, &["source.ts", "string.quoted"]), "#333333");
        // The default rule follows the customized editor colors.
        assert_eq!(theme.tokens.color_map()[theme.tokens.defaults().background], "#405060");
        theme.set_customizations(&Value::Null, &Value::Null);
        assert_eq!(theme.color("editor.background").map(hex).as_deref(), Some("#1f1f1fff"));
        assert_ne!(color(&theme, &["source.ts", "comment.block"]), "#111111");
    }

    /// `Color.toString`: `#rrggbb` when opaque, else `rgba(r, g, b, a)`.
    fn parse_css_color(text: &str) -> Option<Rgba> {
        let Some(channels) = text.strip_prefix("rgba(").and_then(|rest| rest.strip_suffix(')')) else { return parse_hex(text) };
        let values: Vec<f32> = channels.split(',').map(|value| value.trim().parse().ok()).collect::<Option<_>>()?;
        let [r, g, b, a] = values[..] else { return None };
        Some(Rgba { r: r / 255., g: g / 255., b: b / 255., a })
    }

    // port/fixtures/theme-colors: the reference workbench's --vscode-* variables per theme (`port/tools/ref-dom colors:<key>`).
    // Each color the port resolves must equal the reference's; ids the port leaves unresolved are not painted by it.
    #[test]
    fn resolved_colors_match_the_reference_workbench_variables() {
        let root = Path::new(env!("VSCODE_SRC")).to_path_buf();
        let extensions = exthost::scan::scan_builtin_extensions(&root.join("extensions")).unwrap();
        let themes = [
            ("dark", "Dark Modern"), ("light", "Light Modern"), ("hc", "Default High Contrast"), ("hclight", "Default High Contrast Light"),
            ("abyss", "Abyss"), ("kimbie", "Kimbie Dark"), ("monokai", "Monokai"), ("dimmed", "Monokai Dimmed"), ("quiet", "Quiet Light"),
            ("red", "Red"), ("sdark", "Solarized Dark"), ("slight", "Solarized Light"), ("tnb", "Tomorrow Night Blue"),
        ];
        let mut mismatches = Vec::new();
        for (key, id) in themes {
            let fixture = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../../port/fixtures/theme-colors/{key}.json"))).unwrap();
            let reference: serde_json::Map<String, Value> = serde_json::from_str(&fixture).unwrap();
            let theme = load_theme(&extensions, id).unwrap();
            for color_id in include_str!("webview/color_ids.txt").lines() {
                let Some(color) = theme.color(color_id) else { continue };
                let variable = format!("--vscode-{}", color_id.replace('.', "-"));
                let expected = reference.get(&variable).and_then(Value::as_str).and_then(parse_css_color);
                let same = expected.is_some_and(|expected| hex(expected) == hex(color));
                if !same {
                    let expected = expected.map(hex);
                    mismatches.push(format!("{id} {color_id}: port {} reference {expected:?}", hex(color)));
                }
            }
        }
        assert!(mismatches.is_empty(), "{} mismatches:\n{}", mismatches.len(), mismatches.join("\n"));
    }

    #[test]
    fn every_builtin_theme_loads_with_token_colors() {
        let extensions = exthost::scan::scan_builtin_extensions(&Path::new(env!("VSCODE_SRC")).join("extensions")).unwrap();
        let mut loaded = 0;
        for extension in &extensions {
            for contribution in extension.description["contributes"]["themes"].as_array().into_iter().flatten() {
                let id = contribution["id"].as_str().or(contribution["label"].as_str()).unwrap();
                let theme = load_theme(&extensions, id).unwrap_or_else(|error| panic!("{id}: {error:#}"));
                // Index 0 is unused, 1 and 2 are the editor colors of the default rule.
                assert!(theme.tokens.color_map().len() > 3, "{id} has no token colors");
                loaded += 1;
            }
        }
        assert_eq!(loaded, 19);
        assert_eq!(builtin_theme("Default High Contrast Light").kind, ThemeKind::HighContrastLight);
    }

    /// defaultThemeColors.test.ts "Light Modern Quick Pick focus is distinct from idle and hovered rows with readable content".
    #[test]
    fn light_modern_quick_pick_focus_is_distinct_from_idle_and_hovered_rows_with_readable_content() {
        let theme = builtin_theme("Light Modern");
        let background = theme.color("quickInput.background").unwrap();
        let focused = make_opaque(theme.color("quickInputList.focusBackground").unwrap(), background);
        let hovered = make_opaque(theme.color("list.hoverBackground").unwrap(), background);
        assert!(contrast_ratio(focused, background) >= 3.);
        assert!(contrast_ratio(focused, hovered) >= 3.);
        for id in ["quickInputList.focusForeground", "quickInputList.focusIconForeground", "quickInputList.focusHighlightForeground"] {
            assert!(contrast_ratio(make_opaque(theme.color(id).unwrap(), focused), focused) >= 4.5, "{id}");
        }
    }

    /// defaultThemeColors.test.ts "Light 2026 connected tabs have a light strip, visible dividers, and readable labels".
    #[test]
    fn light_2026_connected_tabs_have_a_light_strip_visible_dividers_and_readable_labels() {
        let mut theme = builtin_theme("Light 2026");
        let strip = make_opaque(theme.color("editorGroupHeader.connectedTabsBackground").unwrap(), theme.color("editor.background").unwrap());
        let divider = make_opaque(theme.color("tab.divider").unwrap(), strip);
        assert!(relative_luminance(strip) >= 0.85);
        assert!(relative_luminance(divider) < relative_luminance(strip));
        assert!(contrast_ratio(divider, strip) >= 1.3);
        for id in ["editor.background", "sideBar.background", "panel.background"] {
            assert!(contrast_ratio(theme.color(id).unwrap(), strip) >= 1.08, "{id}");
        }
        for id in ["tab.inactiveForeground", "activityBarTop.inactiveForeground", "panelTitle.inactiveForeground"] {
            assert!(contrast_ratio(make_opaque(theme.color(id).unwrap(), strip), strip) >= 4.5, "{id}");
        }

        theme.set_customizations(&json!({ "editorGroupHeader.connectedTabsBackground": "#123456", "tab.divider": "#abcdef" }), &json!({}));
        assert_eq!(theme.color("editorGroupHeader.connectedTabsBackground").map(hex).as_deref(), Some("#123456ff"));
        assert_eq!(theme.color("tab.divider").map(hex).as_deref(), Some("#abcdefff"));
    }

    /// defaultThemeColors.test.ts "Light 2026 dividers follow a customized tab.border unless tab.divider is customized".
    #[test]
    fn light_2026_dividers_follow_a_customized_tab_border_unless_tab_divider_is_customized() {
        let mut theme = builtin_theme("Light 2026");
        let mut resolve = |colors: Value| {
            theme.set_customizations(&colors, &json!({}));
            [theme.tab_divider(), theme.color("tab.divider")].map(|color| hex(color.unwrap()))
        };
        assert_eq!(resolve(json!({})), ["#cececeff", "#cececeff"]);
        assert_eq!(resolve(json!({ "tab.border": "#ff0000" })), ["#ff0000ff", "#cececeff"]);
        assert_eq!(resolve(json!({ "tab.border": "#ff0000", "tab.divider": "#00ff00" })), ["#00ff00ff", "#00ff00ff"]);
    }

    /// modernUI.contribution.test.ts "connected pane tab outlines can be customized independently of their frames and
    /// each other": the panel's and the side bars' outlines each take their own color, the frame's otherwise.
    #[test]
    fn connected_pane_tab_outlines_can_be_customized_independently_of_their_frames_and_each_other() {
        for (name, frame) in [("Dark Modern", "modernPanel.border"), ("Default High Contrast", "contrastBorder")] {
            let mut theme = builtin_theme(name);
            let default = theme.color(frame).map(hex);
            let mut outlines = |colors: Value| {
                theme.set_customizations(&colors, &json!({}));
                [true, false].map(|panel| theme.connected_pane_tab_border(panel).map(hex))
            };
            let custom = Some("#555555ff".to_string());
            let side_custom = Some("#777777ff".to_string());
            assert_eq!(outlines(json!({})), [default.clone(), default.clone()], "{name}");
            assert_eq!(outlines(json!({ "panelTitle.connectedTabsBorder": "#555555" })), [custom.clone(), default.clone()], "{name}");
            assert_eq!(outlines(json!({ "sideBarTitle.connectedTabsBorder": "#777777" })), [default.clone(), side_custom.clone()], "{name}");
            assert_eq!(outlines(json!({ "panelTitle.connectedTabsBorder": "#555555", "sideBarTitle.connectedTabsBorder": "#777777" })), [custom.clone(), side_custom.clone()], "{name}");
            assert_eq!(outlines(json!({ "modernSideBar.border": "#345678" })), [default.clone(), Some("#345678ff".to_string())], "{name}");
            assert_eq!(outlines(json!({ "modernSideBar.border": "#345678", "sideBarTitle.connectedTabsBorder": "#777777" })), [default, side_custom], "{name}");
        }
    }

    /// modernUI.contribution.test.ts "composites translucent modern side bar backgrounds once and restores the theme"
    /// (#350536): modernSideBar.background is made opaque over sideBar.background, itself over the editor's.
    #[test]
    fn a_translucent_modern_side_bar_background_is_composited_once() {
        let mut theme = builtin_theme("Dark Modern");
        let mut background = |colors: Value| {
            theme.set_customizations(&json!({ "sideBar.background": "#101010", "editor.background": "#FFFFFF" }).as_object().unwrap().iter().chain(colors.as_object().unwrap()).map(|(key, value)| (key.clone(), value.clone())).collect::<serde_json::Map<_, _>>().into(), &json!({}));
            theme.modern_side_bar_background().map(hex)
        };
        assert_eq!(background(json!({})), None);
        assert_eq!(background(json!({ "modernSideBar.background": "#FF000080" })).as_deref(), Some("#870707ff"));
        assert_eq!(background(json!({ "modernSideBar.background": "#FF000080", "sideBar.background": "#000000" })).as_deref(), Some("#800000ff"));
        assert_eq!(background(json!({ "modernSideBar.background": "#123456" })).as_deref(), Some("#123456ff"));
    }

    /// suggestWidgetColors.test.ts "focused match highlights follow the source of the focused row background".
    #[test]
    fn focused_match_highlights_follow_the_source_of_the_focused_row_background() {
        let mut theme = builtin_theme("Light Modern");
        assert_eq!(theme.color("editorSuggestWidget.focusHighlightForeground").map(hex).as_deref(), Some("#ffffffff"));
        theme.set_customizations(&json!({ "editorSuggestWidget.selectedBackground": "#00000025" }), &json!({}));
        assert_eq!(theme.color("editorSuggestWidget.focusHighlightForeground").map(hex).as_deref(), Some("#0066bfff"));
    }

    /// modernTabColorCustomizations.ts `--modern-ui-editor-tab-custom-border`: `tab.border`, else
    /// `editorGroupHeader.tabsBorder`, only when the user customizes them.
    #[test]
    fn the_custom_tab_border_is_a_customized_tab_border_then_tabs_border() {
        let mut theme = builtin_theme("Light 2026");
        assert_eq!(theme.custom_tab_border(), None);
        theme.set_customizations(&json!({ "editorGroupHeader.tabsBorder": "#123456" }), &json!({}));
        assert_eq!(theme.custom_tab_border().map(hex).as_deref(), Some("#123456ff"));
        theme.set_customizations(&json!({ "editorGroupHeader.tabsBorder": "#123456", "tab.border": "#654321" }), &json!({}));
        assert_eq!(theme.custom_tab_border().map(hex).as_deref(), Some("#654321ff"));
    }

    /// A dark theme whose file defines only `colors`, as `ColorThemeData.createUnloadedTheme('vs-dark', colors)`.
    fn theme_with_colors(colors: Value, customizations: Value) -> Theme {
        let mut theme = builtin_theme("Dark Modern");
        theme.set_theme_colors(colors.as_object().unwrap().iter().map(|(key, value)| (key.clone(), Color::from_hex(value.as_str().unwrap()).unwrap())).collect());
        theme.set_customizations(&customizations, &json!({}));
        theme
    }

    /// modernUI.contribution.test.ts (1.150.0, #350185) "uses theme-defined modern tab backgrounds while preserving user
    /// customizations": the active tab's fill in the active and an inactive group; a connected one without a color of
    /// its own keeps the editor's background.
    #[test]
    fn theme_defined_modern_tab_backgrounds_keep_the_user_customizations() {
        let cases = [
            (json!({ "modernEditorTab.activeBackground": "#2468AC", "tab.activeBackground": "#123456" }), json!({}), true),
            (json!({ "modernEditorTab.activeBackground": "#2468AC", "tab.activeBackground": "#123456" }), json!({}), false),
            (json!({ "modernTab.activeBackground": "#345678" }), json!({}), true),
            (json!({ "modernEditorTab.activeBackground": "#2468AC" }), json!({ "tab.activeBackground": "#56789A" }), true),
            (json!({ "modernEditorTab.activeBackground": "#2468AC" }), json!({ "modernEditorTab.activeBackground": "#789ABC" }), true),
            (json!({ "modernEditorTab.activeBackground": "#00000000" }), json!({}), true),
            (json!({ "tab.activeBackground": "#123456" }), json!({}), true),
        ];
        let actual: Vec<[String; 2]> = cases
            .into_iter()
            .map(|(colors, customizations, connected)| {
                let theme = theme_with_colors(json!({ "editor.background": "#000000" }).as_object().unwrap().iter().chain(colors.as_object().unwrap()).map(|(key, value)| (key.clone(), value.clone())).collect::<serde_json::Map<_, _>>().into(), customizations);
                [true, false].map(|active_group| hex(theme.editor_tab_colors(active_group, connected).active_background.or(theme.color("editor.background")).unwrap()))
            })
            .collect();
        let expected = ["#2468acff", "#2468acff", "#345678ff", "#56789aff", "#789abcff", "#00000000", "#000000ff"];
        assert_eq!(actual, expected.map(|color| [color.to_string(), color.to_string()]));
    }

    /// modernUI.contribution.test.ts "derives inactive tab foreground from a legacy active foreground customization".
    #[test]
    fn a_customized_active_tab_foreground_derives_the_inactive_ones() {
        let theme = theme_with_colors(json!({ "editor.background": "#000000" }), json!({ "tab.activeForeground": "#FEDCBA" }));
        let inactive = [true, false].map(|active_group| theme.editor_tab_colors(active_group, false).inactive_foreground.map(hex).unwrap());
        assert_eq!(inactive, ["#fedcba80", "#fedcba40"]);
    }

    /// modernUI.contribution.test.ts "prefers editor-specific modern tab customizations over legacy colors" (pills) and
    /// "prefers explicit modern tab customizations over legacy colors" (connected tabs).
    #[test]
    fn modern_tab_customizations_win_over_legacy_ones() {
        let theme = theme_with_colors(
            json!({ "editor.background": "#000000", "modernTab.activeBackground": "#ABCDEF", "modernTab.activeForeground": "#102030" }),
            json!({
                "modernEditorTab.activeBackground": "#2468AC", "modernEditorTab.activeForeground": "#13579B", "modernEditorTab.activeHoverBackground": "#48ACF0",
                "modernEditorTab.inactiveBackground": "#369CF0", "modernEditorTab.hoverBackground": "#7C2D12", "modernEditorTab.hoverForeground": "#FFEDD5",
                "tab.activeBackground": "#123456", "tab.activeForeground": "#FEDCBA", "tab.hoverBackground": "#456789", "tab.inactiveBackground": "#345678",
            }),
        );
        let pill = theme.editor_tab_colors(true, false);
        let pill = [pill.active_background, pill.active_foreground, pill.inactive_background, pill.active_hover_background, pill.hover_background, pill.hover_foreground].map(|color| color.map(hex).unwrap());
        assert_eq!(pill, ["#2468acff", "#13579bff", "#369cf0ff", "#48acf0ff", "#7c2d12ff", "#ffedd5ff"]);
        let theme = theme_with_colors(
            json!({ "editor.background": "#000000" }),
            json!({ "modernTab.activeBackground": "#ABCDEF", "modernTab.activeForeground": "#102030", "modernTab.hoverBackground": "#9A3412", "modernTab.hoverForeground": "#FFF7ED", "tab.activeBackground": "#123456", "tab.activeForeground": "#FEDCBA" }),
        );
        let connected = theme.editor_tab_colors(true, true);
        let connected = [connected.active_background, connected.active_foreground, connected.hover_background, connected.hover_foreground].map(|color| color.map(hex).unwrap());
        assert_eq!(connected, ["#abcdefff", "#102030ff", "#9a3412ff", "#fff7edff"]);
    }

    /// modernTabColorCustomizations.ts `resolveLegacyTabColor`: a customized legacy color drives the pills of both
    /// groups, the unfocused ones through their registry defaults, until a modern color is customized.
    #[test]
    fn legacy_tab_customizations_color_the_modern_pills() {
        let theme = theme_with_colors(json!({ "editor.background": "#000000" }), json!({ "tab.activeBackground": "#123456", "tab.hoverBackground": "#456789", "tab.unfocusedHoverBackground": "#0A0B0C" }));
        let colors = |active_group| {
            let colors = theme.editor_tab_colors(active_group, false);
            [colors.active_background, colors.hover_background, colors.active_hover_background].map(|color| color.map(hex).unwrap())
        };
        assert_eq!(colors(true), ["#123456ff", "#456789ff", "#456789ff"]);
        assert_eq!(colors(false), ["#123456ff", "#0a0b0cff", "#0a0b0cff"]);
        let default = theme_with_colors(json!({ "editor.background": "#000000" }), json!({}));
        assert_eq!(default.editor_tab_colors(true, true), EditorTabColors { active_hover_background: None, inactive_background: None, hover_background: None, active_background: None, ..default.editor_tab_colors(true, true) });
    }

    /// modernUI.contribution.test.ts "uses legacy color customizations for Modern UI editor tabs only", its borders and
    /// action backgrounds.
    #[test]
    fn legacy_tab_customizations_give_the_modern_tab_borders_and_action_backgrounds() {
        let theme = theme_with_colors(
            json!({ "editor.background": "#000000", "modernTab.activeBackground": "#010203", "modernTab.activeForeground": "#A0B0C0", "modernTab.hoverBackground": "#020304", "modernTab.hoverForeground": "#B0C0D0", "tab.unfocusedHoverBackground": "#0A0B0C" }),
            json!({
                "tab.activeBackground": "#123456", "tab.activeBorder": "#556677", "tab.activeBorderTop": "#334455", "tab.activeForeground": "#FEDCBA", "tab.border": "#778899",
                "tab.hoverBackground": "#456789", "tab.hoverBorder": "#112233", "tab.hoverForeground": "#DDEEFF", "tab.inactiveBackground": "#345678", "tab.inactiveForeground": "#CCDDEE",
                "tab.lastPinnedBorder": "#8899AA",
            }),
        );
        let strokes = theme.editor_tab_strokes(true);
        let focused = [strokes.active_border_top, strokes.active_border, strokes.action_active, strokes.action_active_hover, strokes.border, strokes.last_pinned_border];
        assert_eq!(focused.map(|color| color.map(hex).unwrap()), ["#334455ff", "#556677ff", "#123456ff", "#456789ff", "#778899ff", "#8899aaff"]);
        assert_eq!(theme.custom_tab_border().map(hex).as_deref(), Some("#778899ff"));
        let unfocused = theme.editor_tab_strokes(false);
        let unfocused = [unfocused.active_border, unfocused.active_border_top, unfocused.hover_border];
        assert_eq!(unfocused.map(|color| color.map(hex).unwrap()), ["#55667780", "#33445580", "#11223380"]);
    }

    /// modernUI.contribution.test.ts "uses explicitly customized selected borders only when the active top border is
    /// absent": the connected active tab's top accent of the active and an unfocused group, `None` for the tab border.
    #[test]
    fn a_customized_selected_border_is_the_top_accent_only_without_an_active_top_border() {
        let cases = [
            (json!({}), json!({}), [None, None]),
            (json!({}), json!({ "tab.selectedBorderTop": "#a3e635" }), [Some("#a3e635ff"), Some("#a3e635ff")]),
            (json!({ "tab.activeBorderTop": "#3994bc" }), json!({ "tab.selectedBorderTop": "#a3e635" }), [None, None]),
            (json!({}), json!({ "tab.selectedBorderTop": "#a3e635", "tab.activeBorderTop": "#22d3ee", "tab.unfocusedActiveBorderTop": "#c084fc" }), [Some("#22d3eeff"), Some("#c084fcff")]),
            (json!({}), json!({ "tab.selectedBorderTop": "#a3e635", "tab.activeBorderTop": "#00000000" }), [Some("#00000000"), Some("#00000000")]),
        ];
        for (colors, customizations, expected) in cases {
            let theme = theme_with_colors(colors, customizations);
            let accents = [true, false].map(|active_group| theme.editor_tab_strokes(active_group).custom_active_border_top.map(hex));
            assert_eq!(accents, expected.map(|color| color.map(str::to_string)));
        }
    }

    /// modernUI.contribution.test.ts "uses theme-defined action colors while preserving user overrides and default hover
    /// colors": the action buttons' backgrounds, `None` for `toolbar.hoverBackground`.
    #[test]
    fn theme_defined_tab_action_colors_keep_the_user_overrides() {
        let action_colors = json!({ "modernEditorTab.activeActionBackground": "#0E3747", "modernEditorTab.activeHoverActionBackground": "#4C1678", "modernEditorTab.hoverActionBackground": "#5A1F0C" });
        let cases = [(json!({}), json!({})), (action_colors.clone(), json!({})), (json!({}), action_colors.clone()), (action_colors, json!({ "modernEditorTab.activeActionBackground": "#123456" }))];
        let actual: Vec<[Option<String>; 3]> = cases
            .into_iter()
            .map(|(colors, customizations)| {
                let strokes = theme_with_colors(colors, customizations).editor_tab_strokes(true);
                [strokes.button_active, strokes.button_hover, strokes.button_active_hover].map(|color| color.map(hex))
            })
            .collect();
        let some = |colors: [&str; 3]| colors.map(|color| Some(color.to_string()));
        assert_eq!(actual, [[None, None, None], some(["#0e3747ff", "#5a1f0cff", "#4c1678ff"]), some(["#0e3747ff", "#5a1f0cff", "#4c1678ff"]), some(["#123456ff", "#5a1f0cff", "#4c1678ff"])]);
    }

    /// debugColors.test.ts (1.150.0, #350385): the Debug Console's info and warning colors take the theme's editor
    /// diagnostic colors, not the user's transparent customizations of them; its own customizations still win.
    #[test]
    fn debug_console_colors_ignore_customized_editor_diagnostic_colors() {
        let unloaded = |kind, colors: &[(&str, &str)]| {
            let mut theme = builtin_theme("Dark Modern");
            theme.kind = kind;
            theme.set_theme_colors(colors.iter().map(|(key, value)| (key.to_string(), Color::from_hex(value).unwrap())).collect());
            theme
        };
        let transparent = json!({ "editorInfo.foreground": "#00000000", "editorWarning.foreground": "#00000000" });
        let console = |theme: &Theme| ["debugConsole.infoForeground", "debugConsole.warningForeground"].map(|key| theme.color(key).map(hex).unwrap());
        let kinds = [ThemeKind::Dark, ThemeKind::Light, ThemeKind::HighContrastDark, ThemeKind::HighContrastLight];
        let defaults = [["#59a4f9ff", "#cca700ff"], ["#0063d3ff", "#bf8803ff"], ["#ffffffff", "#008000ff"], ["#292929ff", "#895503ff"]];
        let theme_defined = [["#17ff12ff", "#ff1212ff"], ["#17ff12ff", "#ff1212ff"], ["#ffffffff", "#008000ff"], ["#292929ff", "#ff1212ff"]];
        let diagnostics = [("editorInfo.foreground", "#17ff12"), ("editorWarning.foreground", "#ff1212")];
        for (index, kind) in kinds.into_iter().enumerate() {
            let mut theme = unloaded(kind, &[]);
            theme.set_customizations(&transparent, &json!({}));
            assert_eq!(console(&theme), defaults[index], "{kind:?}");
            let mut theme = unloaded(kind, &diagnostics);
            theme.set_customizations(&transparent, &json!({}));
            assert_eq!(console(&theme), theme_defined[index], "{kind:?} theme-defined");
        }
        let mut theme = unloaded(ThemeKind::Dark, &[diagnostics[0], diagnostics[1], ("debugConsole.infoForeground", "#112233"), ("debugConsole.warningForeground", "#445566")]);
        assert_eq!(console(&theme), ["#112233ff", "#445566ff"]);
        theme.set_customizations(&json!({ "editorInfo.foreground": "#00000000", "editorWarning.foreground": "#00000000", "debugConsole.infoForeground": "#123456", "debugConsole.warningForeground": "#abcdef" }), &json!({}));
        assert_eq!(console(&theme), ["#123456ff", "#abcdefff"]);
    }

    /// colorThemeData.test.ts "preserves default-color customization semantics" (1.150.0): `"default"` unsets the
    /// theme's color, the theme color without overrides keeps it.
    #[test]
    fn a_default_customization_unsets_the_theme_color_but_not_the_theme_color_without_overrides() {
        let mut theme = builtin_theme("Dark Modern");
        theme.set_theme_colors(HashMap::from([("editor.background".to_string(), Color::from_hex("#202020").unwrap())]));
        theme.set_customizations(&json!({ "editor.background": "#123456" }), &json!({}));
        assert_eq!([theme.color("editor.background"), theme.theme_color("editor.background")].map(|color| hex(color.unwrap())), ["#123456ff", "#202020ff"]);
        theme.set_customizations(&json!({ "editor.background": "default" }), &json!({}));
        assert_eq!([theme.color("editor.background"), theme.theme_color("editor.background")].map(|color| hex(color.unwrap())), ["#1e1e1eff", "#202020ff"]);
    }
}
