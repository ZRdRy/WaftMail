//! The compose editor's colours: the `--waftmail-*` variables of `src/styles/index.css` the
//! editor's CSS uses, plus WebKit's selection colours on macOS.

use gpui::{Hsla, Rgba};

/// Colours the editor paints with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorTheme {
    pub dark: bool,
    /// `--waftmail-ink`: text.
    pub ink: Hsla,
    /// `--waftmail-ink-2`: text in block quotes.
    pub ink_2: Hsla,
    /// `--waftmail-ink-3`: the placeholder.
    pub ink_3: Hsla,
    /// `--waftmail-border-strong`: the block quote bar.
    pub border_strong: Hsla,
    /// `--waftmail-accent-text`: links.
    pub accent_text: Hsla,
    /// Selection background while the editor has focus (WebKit's `selectedTextBackgroundColor`).
    pub selection: Hsla,
    /// Selection background without focus (`unemphasizedSelectedTextBackgroundColor`).
    pub selection_inactive: Hsla,
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a }
}

impl EditorTheme {
    pub fn light() -> EditorTheme {
        EditorTheme {
            dark: false,
            ink: rgba(0x18, 0x18, 0x1c, 1.0).into(),
            ink_2: rgba(0x58, 0x59, 0x63, 1.0).into(),
            ink_3: rgba(0x8c, 0x8d, 0x96, 1.0).into(),
            border_strong: rgba(15, 18, 28, 0.12).into(),
            accent_text: rgba(0x1d, 0x4e, 0xd8, 1.0).into(),
            selection: rgba(0xb3, 0xd7, 0xff, 1.0).into(),
            selection_inactive: rgba(0xdc, 0xdc, 0xdc, 1.0).into(),
        }
    }

    pub fn dark() -> EditorTheme {
        EditorTheme {
            dark: true,
            ink: rgba(0xec, 0xee, 0xf2, 1.0).into(),
            ink_2: rgba(0x9a, 0x9d, 0xa8, 1.0).into(),
            ink_3: rgba(0x63, 0x67, 0x73, 1.0).into(),
            border_strong: rgba(255, 255, 255, 0.12).into(),
            accent_text: rgba(0x7c, 0xb3, 0xff, 1.0).into(),
            selection: rgba(0x3f, 0x63, 0x8b, 1.0).into(),
            selection_inactive: rgba(0x46, 0x46, 0x46, 1.0).into(),
        }
    }
}

/// Parses a CSS colour as the `color` of a `textStyle` mark can hold it (`#rgb`, `#rrggbb`,
/// `#rgba`, `#rrggbbaa`, `rgb()`/`rgba()`, `hsl()`/`hsla()`, named colours).
pub fn parse_css_color(value: &str) -> Option<Hsla> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let digits: Vec<u8> = hex.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
        let (r, g, b, a) = match digits.len() {
            3 | 4 => (
                digits[0] * 17,
                digits[1] * 17,
                digits[2] * 17,
                if digits.len() == 4 { digits[3] as f32 * 17.0 / 255.0 } else { 1.0 },
            ),
            6 | 8 => (
                digits[0] * 16 + digits[1],
                digits[2] * 16 + digits[3],
                digits[4] * 16 + digits[5],
                if digits.len() == 8 { (digits[6] * 16 + digits[7]) as f32 / 255.0 } else { 1.0 },
            ),
            _ => return None,
        };
        return Some(rgba(r, g, b, a).into());
    }
    if let Some(open) = v.find('(') {
        let name = v[..open].trim();
        let inner = v[open + 1..].trim_end().strip_suffix(')')?;
        let parts: Vec<&str> = inner.split(|c: char| c == ',' || c == '/' || c.is_whitespace()).filter(|s| !s.is_empty()).collect();
        if parts.len() < 3 {
            return None;
        }
        let alpha = |s: Option<&&str>| -> Option<f32> {
            match s {
                None => Some(1.0),
                Some(s) => {
                    if let Some(p) = s.strip_suffix('%') {
                        p.parse::<f32>().ok().map(|x| (x / 100.0).clamp(0.0, 1.0))
                    } else {
                        s.parse::<f32>().ok().map(|x| x.clamp(0.0, 1.0))
                    }
                }
            }
        };
        match name {
            "rgb" | "rgba" => {
                let channel = |s: &str| -> Option<f32> {
                    if let Some(p) = s.strip_suffix('%') {
                        p.parse::<f32>().ok().map(|x| (x / 100.0).clamp(0.0, 1.0))
                    } else {
                        s.parse::<f32>().ok().map(|x| (x / 255.0).clamp(0.0, 1.0))
                    }
                };
                let c = Rgba { r: channel(parts[0])?, g: channel(parts[1])?, b: channel(parts[2])?, a: alpha(parts.get(3))? };
                return Some(c.into());
            }
            "hsl" | "hsla" => {
                let h = parts[0].trim_end_matches("deg").parse::<f32>().ok()?;
                let pct = |s: &str| s.trim_end_matches('%').parse::<f32>().ok().map(|x| (x / 100.0).clamp(0.0, 1.0));
                return Some(gpui::hsla(h.rem_euclid(360.0) / 360.0, pct(parts[1])?, pct(parts[2])?, alpha(parts.get(3))?));
            }
            _ => return None,
        }
    }
    let hex = match v.as_str() {
        "black" => 0x000000,
        "silver" => 0xc0c0c0,
        "gray" | "grey" => 0x808080,
        "white" => 0xffffff,
        "maroon" => 0x800000,
        "red" => 0xff0000,
        "purple" => 0x800080,
        "fuchsia" | "magenta" => 0xff00ff,
        "green" => 0x008000,
        "lime" => 0x00ff00,
        "olive" => 0x808000,
        "yellow" => 0xffff00,
        "navy" => 0x000080,
        "blue" => 0x0000ff,
        "teal" => 0x008080,
        "aqua" | "cyan" => 0x00ffff,
        "orange" => 0xffa500,
        "pink" => 0xffc0cb,
        "brown" => 0xa52a2a,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "darkred" => 0x8b0000,
        "darkgreen" => 0x006400,
        "darkblue" => 0x00008b,
        "darkorange" => 0xff8c00,
        "gold" => 0xffd700,
        "indigo" => 0x4b0082,
        "violet" => 0xee82ee,
        "crimson" => 0xdc143c,
        "transparent" => return Some(gpui::transparent_black()),
        _ => return None,
    };
    Some(rgba((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 1.0).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colours() {
        let red: Hsla = rgba(255, 0, 0, 1.0).into();
        assert_eq!(parse_css_color("#f00"), Some(red));
        assert_eq!(parse_css_color("#FF0000"), Some(red));
        assert_eq!(parse_css_color("rgb(255, 0, 0)"), Some(red));
        assert_eq!(parse_css_color("red"), Some(red));
        assert_eq!(parse_css_color("rgba(255,0,0,0.5)").map(|c| c.a), Some(0.5));
        assert!(parse_css_color("var(--x)").is_none());
        assert!(parse_css_color("hsl(0, 100%, 50%)").is_some());
    }
}
