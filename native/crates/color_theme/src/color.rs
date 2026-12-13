//! A color as VS Code's `Color`/`RGBA` holds it: 0-1 channels, alpha last, and the operations
//! src/vs/base/common/color.ts defines on it.

/// One channel is `1. / 255.` times a byte, as `RGBA` stores it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// `transparent_black()`: what a `color-mix` against `transparent` leaves behind.
    pub const TRANSPARENT: Color = Color { r: 0., g: 0., b: 0., a: 0. };

    /// `#RGB`, `#RGBA`, `#RRGGBB` or `#RRGGBBAA`, as `Color.Format.CSS.parseHex` accepts.
    pub fn from_hex(text: &str) -> Option<Color> {
        let digits = text.strip_prefix('#')?;
        let expanded: String = match digits.len() {
            3 | 4 => digits.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => digits.to_string(),
            _ => return None,
        };
        let byte = |i: usize| u8::from_str_radix(expanded.get(i..i + 2)?, 16).ok().map(|b| b as f32 / 255.);
        let a = if expanded.len() == 8 { byte(6)? } else { 1. };
        Some(Color { r: byte(0)?, g: byte(2)?, b: byte(4)?, a })
    }

    /// The color as CSS writes it and as a theme file spells it: `#rrggbb` when opaque, else `#rrggbbaa`.
    pub fn to_hex(self) -> String {
        let byte = |value: f32| (value * 255.).round() as u8;
        let (r, g, b, a) = (byte(self.r), byte(self.g), byte(self.b), byte(self.a));
        match a {
            255 => format!("#{r:02x}{g:02x}{b:02x}"),
            a => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
        }
    }
}

/// CSS source-over of two translucent colors.
pub fn over(top: Color, bottom: Color) -> Color {
    let a = top.a + bottom.a * (1. - top.a);
    if a == 0. {
        return top;
    }
    let channel = |top_channel: f32, bottom_channel: f32| (top_channel * top.a + bottom_channel * bottom.a * (1. - top.a)) / a;
    Color { r: channel(top.r, bottom.r), g: channel(top.g, bottom.g), b: channel(top.b, bottom.b), a }
}

/// color.ts `Color.isLighter`: YIQ brightness of 128 or more on 0-255 channels, rounded where `RGBA` truncates, so
/// a hex channel `k / 255` stays `k` in f32.
pub fn is_lighter(color: Color) -> bool {
    let channel = |value: f32| (value * 255.).round();
    (channel(color.r) * 299. + channel(color.g) * 587. + channel(color.b) * 114.) / 1000. >= 128.
}

/// CSS `color-mix(in srgb, color amount, background)`, interpolated premultiplied: a mix with `transparent` keeps the
/// color and lowers its alpha.
pub fn color_mix(color: Color, amount: f32, background: Color) -> Color {
    let a = color.a * amount + background.a * (1. - amount);
    if a == 0. {
        return Color::TRANSPARENT;
    }
    let mix = |c: f32, b: f32| (c * color.a * amount + b * background.a * (1. - amount)) / a;
    Color { r: mix(color.r, background.r), g: mix(color.g, background.g), b: mix(color.b, background.b), a }
}

/// `Color.makeOpaque`: RGBA's `_clampUint8` truncates each blended byte (`| 0`). The alpha is RGBA's, rounded to 3
/// decimals; the math is JS doubles.
pub fn make_opaque(color: Color, background: Color) -> Color {
    let alpha = (color.a as f64 * 1000.).round() / 1000.;
    let blend = |c: f32, b: f32| {
        let (c, b) = ((c as f64 * 255.).round(), (b as f64 * 255.).round());
        ((b - alpha * (b - c)).floor() / 255.) as f32
    };
    Color { r: blend(color.r, background.r), g: blend(color.g, background.g), b: blend(color.b, background.b), a: 1. }
}

/// `Color.darken`: the HSLA lightness less `factor` of itself.
pub fn darken(color: Color, factor: f32) -> Color {
    let (h, s, l, a) = hsla(color);
    from_hsla(h, s, round3(l - l * factor as f64), a)
}

/// `Color.lighten`: the HSLA lightness plus `factor` of itself.
pub fn lighten(color: Color, factor: f32) -> Color {
    let (h, s, l, a) = hsla(color);
    from_hsla(h, s, round3(l + l * factor as f64), a)
}

/// colorUtils.ts `lessProminent`: `Color.getLighterColor` or `getDarkerColor` relative to the background, then
/// `transparent`, through `Color`'s HSLA with its rounding (hue to an integer, the rest to 3 decimals).
pub fn less_prominent(color: Color, background: Color, factor: f32, transparency: f32) -> Color {
    let (h, s, l, a) = hsla(color);
    let (lum, background_lum) = (relative_luminance(color), relative_luminance(background));
    let l = match lum < background_lum {
        true => round3(l + l * factor as f64 * (background_lum - lum) / background_lum),
        false => round3(l - l * factor as f64 * (lum - background_lum) / lum),
    };
    from_hsla(h, s, l, round3(a * transparency as f64))
}

/// `Color.getRelativeLuminance`, rounded to 4 decimals as upstream does.
pub fn relative_luminance(color: Color) -> f64 {
    let component = |value: f32| {
        let c = (value as f64 * 255.).round() / 255.;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let luminance = 0.2126 * component(color.r) + 0.7152 * component(color.g) + 0.0722 * component(color.b);
    (luminance * 10_000.).round() / 10_000.
}

/// `Color.getContrastRatio`.
pub fn contrast_ratio(a: Color, b: Color) -> f64 {
    let (a, b) = (relative_luminance(a), relative_luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn round3(value: f64) -> f64 {
    (value.clamp(0., 1.) * 1000.).round() / 1000.
}

/// `HSLA.fromRGBA`: hue in whole degrees, the rest to 3 decimals.
fn hsla(color: Color) -> (f64, f64, f64, f64) {
    let (r, g, b) = ((color.r as f64 * 255.).round() / 255., (color.g as f64 * 255.).round() / 255., (color.b as f64 * 255.).round() / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (min + max) / 2.;
    let chroma = max - min;
    let (mut h, mut s) = (0., 0.);
    if chroma > 0. {
        s = (if l <= 0.5 { chroma / (2. * l) } else { chroma / (2. - 2. * l) }).min(1.);
        h = match max {
            _ if max == r => (g - b) / chroma + if g < b { 6. } else { 0. },
            _ if max == g => (b - r) / chroma + 2.,
            _ => (r - g) / chroma + 4.,
        };
        h = (h * 60.).round();
    }
    (h, round3(s), round3(l), round3(color.a as f64))
}

/// `HSLA.toRGBA`, each channel rounded to a byte.
pub fn from_hsla(h: f64, s: f64, l: f64, a: f64) -> Color {
    let hue = |p: f64, q: f64, mut t: f64| {
        if t < 0. {
            t += 1.;
        }
        if t > 1. {
            t -= 1.;
        }
        match t {
            _ if t < 1. / 6. => p + (q - p) * 6. * t,
            _ if t < 1. / 2. => q,
            _ if t < 2. / 3. => p + (q - p) * (2. / 3. - t) * 6.,
            _ => p,
        }
    };
    let h = h.clamp(0., 360.).trunc() / 360.;
    let (r, g, b) = match s == 0. {
        true => (l, l, l),
        false => {
            let q = if l < 0.5 { l * (1. + s) } else { l + s - l * s };
            let p = 2. * l - q;
            (hue(p, q, h + 1. / 3.), hue(p, q, h), hue(p, q, h - 1. / 3.))
        }
    };
    let byte = |value: f64| (value * 255.).round() as f32 / 255.;
    Color { r: byte(r), g: byte(g), b: byte(b), a: a as f32 }
}
