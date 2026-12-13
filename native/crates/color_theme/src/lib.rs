//! VS Code's color themes, with no window system under them: `ColorThemeData` (workbench/services/themes/common/
//! colorThemeData.ts) — the `include` chain merged, then the registry default for every key the theme leaves out —
//! over a plain `Color` rather than a UI framework's color, and with the theme's files coming in as text.
//!
//! ```ignore
//! let mut files = TextFiles::default();
//! files.0.insert(path.clone(), jsonc_text);
//! let loaded = color_theme::load(&path, &mut files)?;
//! let theme = ColorTheme::new(ThemeKind::Dark, loaded.colors, Arc::default());
//! assert_eq!(theme.color("editor.background"), Some(Color::from_hex("#1f1f1f").unwrap()));
//! ```
//!
//! It depends on `serde_json` for the theme files, on `anyhow` for the errors the caller reports, and on `textmate`
//! with its `grammar` feature off, for the plist reader a `.tmTheme` token colors file needs. It reads no path and
//! touches no UI: `wasm32-unknown-unknown` builds it.
//!
//! `registry.tsv` beside this crate lists every key [`registry::keys`] knows with what Dark Modern and Light Modern
//! resolve it to, so a UI can be compared against the workbench without reading the registry. `tests/registry_list.rs`
//! generates it (`UPDATE_REGISTRY=1 cargo test -p color_theme registry.tsv`) and fails when it is stale.

#![forbid(unsafe_code)]

pub mod color;
pub mod json;
pub mod load;
pub mod registry;
pub mod theme;

pub use color::{Color, color_mix, contrast_ratio, darken, from_hsla, is_lighter, less_prominent, lighten, make_opaque, over, relative_luminance};
pub use json::strip_jsonc;
pub use load::{Files, LoadedColors, TextFiles, convert_settings, load, setting_color_ids};
pub use registry::{ColorValue, ExtensionColors, defaults_for, keys, registry_default};
pub use theme::{ColorTheme, Defaults, ThemeKind};
