//! The precedence `ColorThemeData.getColor` walks: the user's customization, then a color an extension contributes,
//! then the theme file's own value, then the registry default the theme leaves out.

use std::collections::HashMap;
use std::sync::Arc;

use crate::color::{Color, darken, less_prominent, lighten, make_opaque};
use crate::registry::{ColorValue, ExtensionColors, registry_default};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeKind {
    Dark,
    Light,
    HighContrastDark,
    HighContrastLight,
}

impl ThemeKind {
    /// `isHighContrast` (platform/theme/common/theme.ts): the `.hc-black` and `.hc-light` CSS rules.
    pub fn is_high_contrast(self) -> bool {
        matches!(self, ThemeKind::HighContrastDark | ThemeKind::HighContrastLight)
    }

    /// `isDark` negated: the light variant of an icon path applies.
    pub fn is_light(self) -> bool {
        matches!(self, ThemeKind::Light | ThemeKind::HighContrastLight)
    }
}

/// The registry defaults a theme resolves its keys against. `registry_default` is the one this crate carries; a caller
/// that knows more keys (the workbench's symbol icons and terminal palette) passes its own, which falls back to it.
pub type Defaults = fn(&str, ThemeKind) -> ColorValue;

#[derive(Clone)]
pub struct ColorTheme {
    kind: ThemeKind,
    /// The theme file's colors after its include chain, as `ColorThemeData.colors`.
    pub(crate) colors: HashMap<String, Color>,
    /// `workbench.colorCustomizations` for this theme; `None` is `"default"`, the registry default over the theme's color.
    custom_colors: HashMap<String, Option<Color>>,
    /// colorExtensionPoint.ts: the `contributes.colors` defaults of every extension, by color id.
    extension_colors: Arc<ExtensionColors>,
    defaults: Defaults,
}

impl ColorTheme {
    pub fn new(kind: ThemeKind, colors: HashMap<String, Color>, extension_colors: Arc<ExtensionColors>) -> ColorTheme {
        ColorTheme { kind, colors, custom_colors: HashMap::new(), extension_colors, defaults: registry_default }
    }

    /// `ColorThemeData.getColor(color, useDefault, false)`: the key's color, else the registry default; `None` where
    /// upstream resolves to no color. The alpha has two decimals, as `Color.toString` writes it into the workbench's
    /// `--vscode-*` variables, and then 8 bits, as Blink paints it.
    pub fn color(&self, key: &str) -> Option<Color> {
        self.resolve(key).map(|color| Color { a: ((color.a * 100.).round() / 100. * 255.).round() / 255., ..color })
    }

    pub fn resolve(&self, key: &str) -> Option<Color> {
        match self.custom_colors.get(key) {
            Some(Some(color)) => Some(*color),
            Some(None) => self.default_color(key),
            None => self.theme_color(key),
        }
    }

    /// `getColor(color, true, ignoreOverrides)`: the theme file's color, else the default, without the user's.
    pub fn theme_color(&self, key: &str) -> Option<Color> {
        match self.colors.get(key) {
            Some(color) => Some(*color),
            None => self.default_color(key),
        }
    }

    /// `ColorThemeData.defines`: the theme file or a customization sets the color, `"default"` unsets it.
    pub fn defines(&self, key: &str) -> bool {
        match self.custom_colors.get(key) {
            Some(color) => color.is_some(),
            None => self.colors.contains_key(key),
        }
    }

    /// The theme file itself sets the key, whatever the settings say.
    pub fn theme_defines(&self, key: &str) -> bool {
        self.colors.contains_key(key)
    }

    /// `ColorThemeData.getColorCustomization`: the user's settings set the color.
    pub fn customizes(&self, key: &str) -> bool {
        matches!(self.custom_colors.get(key), Some(Some(_)))
    }

    /// `ColorThemeData.setCustomColors`: `None` for a key the settings unset to `"default"`.
    pub fn set_custom_colors(&mut self, colors: HashMap<String, Option<Color>>) {
        self.custom_colors = colors;
    }

    pub fn clear_custom_colors(&mut self) {
        self.custom_colors.clear();
    }

    /// Reads every color with `other`'s registry defaults: the workbench adds the symbol icon and terminal colors it
    /// carries itself to this crate's.
    pub fn with_defaults(mut self, defaults: Defaults) -> ColorTheme {
        self.defaults = defaults;
        self
    }

    pub fn kind(&self) -> ThemeKind {
        self.kind
    }

    /// colorExtensionPoint.ts: the `contributes.colors` defaults the theme resolves its keys against last.
    pub fn extension_colors(&self) -> &Arc<ExtensionColors> {
        &self.extension_colors
    }

    fn default_color(&self, key: &str) -> Option<Color> {
        if let Some(defaults) = self.extension_colors.get(key) {
            let index = match self.kind {
                ThemeKind::Dark => 0,
                ThemeKind::Light => 1,
                ThemeKind::HighContrastDark => 2,
                ThemeKind::HighContrastLight => 3,
            };
            // `parseColorValue`: a `#` value is a color, anything else the id of another color.
            return match defaults[index].as_deref()? {
                hex if hex.starts_with('#') => Color::from_hex(hex),
                id => self.resolve(id),
            };
        }
        self.evaluate(&(self.defaults)(key, self.kind))
    }

    fn evaluate(&self, value: &ColorValue) -> Option<Color> {
        match value {
            ColorValue::None => None,
            ColorValue::Hex(hex) => Some(Color::from_hex(hex).expect("registry hex")),
            ColorValue::Key(key) => self.resolve(key),
            ColorValue::Transparent(inner, factor) => self.evaluate(inner).map(|color| Color { a: (color.a * factor).min(1.), ..color }),
            ColorValue::Opacity(inner, opacity) => self.evaluate(inner).map(|color| Color { a: *opacity, ..color }),
            ColorValue::Darken(inner, factor) => self.evaluate(inner).map(|color| darken(color, *factor)),
            ColorValue::Lighten(inner, factor) => self.evaluate(inner).map(|color| lighten(color, *factor)),
            ColorValue::Opaque(inner, background) => Some(make_opaque(self.evaluate(inner)?, self.evaluate(background)?)),
            ColorValue::LessProminent(inner, background, factor, transparency) => {
                let color = self.evaluate(inner)?;
                let Some(background) = self.evaluate(background) else {
                    return Some(Color { a: color.a * factor * transparency, ..color });
                };
                Some(less_prominent(color, background, *factor, *transparency))
            }
            ColorValue::IfDefinedThenElse(key, then, otherwise) => self.evaluate(if self.defines(key) { then } else { otherwise }),
            ColorValue::ThemeColor(key) => self.theme_color(key),
        }
    }
}
