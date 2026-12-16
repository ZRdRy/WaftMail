//! The dark-mode reader: a port of `src/lib/darkFormatter.ts`.
//!
//! With the app in dark mode and "dim mail" on, `SandboxedEmailFrame.tsx` prepares a mail in
//! two layers:
//!
//! 1. [`transform_html_for_dark_mode`] (`transformHtmlForDarkMode`, through its cached
//!    variant) rewrites the sanitized body before it goes into the reader document: colours
//!    in `<style>` sheets, inline `background-color`/`background`/`bgcolor`, `color` and
//!    `<font color>`, and light inline borders.
//! 2. Once the reader document is loaded, `applyDarkLuminanceInversion` walks the body's
//!    elements reading their *computed* colours and writes `!important` inline overrides
//!    where contrast is still too low. Natively this runs on the Blitz document after style
//!    resolution: see [`crate::MailDocument::apply_dark_luminance_inversion`].
//!
//! When the mail declares its own dark scheme (the sanitizer's `declares_dark_scheme`), layer 1
//! leaves the body alone and layer 2 keeps the mail's backgrounds and borders, only lifting text
//! that is below 4.5:1 against them.
//!
//! The end-to-end path for the dark-dimmed reader is [`crate::sanitize_email_html`], then
//! [`crate::mail_frame_document`] with [`crate::FrameTheme::DarkDimmed`] (layer 1 and the
//! reader template), then [`crate::MailDocument::new`] with [`crate::Appearance::Dark`] and
//! [`crate::MailDocument::apply_dark_luminance_inversion`] (layer 2, run at the first layout).
//! Layer 2 lives on `MailDocument` rather than in a function over HTML because it reads
//! computed styles, which only exist once the document is styled for the reading column.
//!
//! The colour arithmetic is JavaScript's double arithmetic step for step (`Math.round`,
//! `Math.pow` from the same C library, `toFixed`), so the results match bit for bit; the
//! CSSOM reads and writes go through the WebKit declaration-block model of
//! [`crate::sanitize::style`]. `tests/dark_equivalence.rs` compares both layers with the
//! TypeScript running in WebKit.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};

use blitz_dom::{local_name, ns, BaseDocument, LocalName, NodeId as BlitzNodeId, QualName, RestyleHint};
use regex::Regex;

use crate::sanitize::dom::{self, Data, Dom, NodeId};
use crate::sanitize::js;
use crate::sanitize::style::InlineStyle;

/// A colour as the TypeScript keeps it: channels 0–255 (whole numbers), alpha 0–1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Rgba {
    fn same_rgb(&self, other: &Rgba) -> bool {
        self.r == other.r && self.g == other.g && self.b == other.b
    }
}

/// `DEFAULT_DARK_CANVAS`, the reader's dark paper (#17181c).
pub const DEFAULT_DARK_CANVAS: Rgba = Rgba { r: 23.0, g: 24.0, b: 28.0, a: 1.0 };

/// What the TypeScript throws on, instead of returning: a colour value that is the name of a
/// property every JavaScript object inherits (`constructor`, `__proto__`) is looked up in the
/// `NAMED_COLORS` object literal, found, and destructured as `[r, g, b]`, which throws a
/// `TypeError` (the value is not iterable). In the app the reader then fails to render the
/// mail. [`try_transform_html_for_dark_mode`] reports it; [`transform_html_for_dark_mode`]
/// falls back to the body unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DarkModeError {
    /// The colour value that was looked up.
    pub value: String,
}

impl std::fmt::Display for DarkModeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TypeError: the colour {:?} names an Object.prototype property, which is not iterable", self.value)
    }
}

impl std::error::Error for DarkModeError {}

type Parsed = Result<Option<Rgba>, DarkModeError>;

const NAMED_COLORS: &[(&str, [u8; 3])] = &[
    ("black", [0, 0, 0]),
    ("white", [255, 255, 255]),
    ("gray", [128, 128, 128]),
    ("grey", [128, 128, 128]),
    ("silver", [192, 192, 192]),
    ("dimgray", [105, 105, 105]),
    ("dimgrey", [105, 105, 105]),
    ("darkgray", [169, 169, 169]),
    ("darkgrey", [169, 169, 169]),
    ("lightgray", [211, 211, 211]),
    ("lightgrey", [211, 211, 211]),
    ("slategray", [112, 128, 144]),
    ("slategrey", [112, 128, 144]),
    ("darkslategray", [47, 79, 79]),
    ("darkslategrey", [47, 79, 79]),
    ("navy", [0, 0, 128]),
    ("darkblue", [0, 0, 139]),
    ("mediumblue", [0, 0, 205]),
    ("blue", [0, 0, 255]),
    ("royalblue", [65, 105, 225]),
    ("red", [255, 0, 0]),
    ("darkred", [139, 0, 0]),
    ("crimson", [220, 20, 60]),
    ("green", [0, 128, 0]),
    ("darkgreen", [0, 100, 0]),
    ("teal", [0, 128, 128]),
    ("purple", [128, 0, 128]),
    ("indigo", [75, 0, 130]),
    ("maroon", [128, 0, 0]),
    ("olive", [128, 128, 0]),
    ("brown", [165, 42, 42]),
    ("orange", [255, 165, 0]),
    ("yellow", [255, 255, 0]),
];

/// `NAMED_COLORS[key]` of the object literal: one of its colours, or (`Err`) a property it
/// inherits from `Object.prototype` that a lower-cased key can name.
fn named_color(key: &str) -> Result<Option<[u8; 3]>, ()> {
    if key == "constructor" || key == "__proto__" {
        return Err(());
    }
    Ok(NAMED_COLORS.iter().find(|(name, _)| *name == key).map(|(_, rgb)| *rgb))
}

fn clamp01(v: f64) -> f64 {
    js::max(0.0, js::min(1.0, v))
}

fn clamp255(v: f64) -> f64 {
    js::max(0.0, js::min(255.0, js::round(v)))
}

fn parse_alpha(raw: Option<&str>) -> f64 {
    let Some(raw) = raw.filter(|r| !r.is_empty()) else { return 1.0 };
    let s = js::trim(raw);
    if let Some(number) = s.strip_suffix('%') {
        let n = js::parse_float(number);
        return if n.is_finite() { clamp01(n / 100.0) } else { 1.0 };
    }
    let n = js::parse_float(s);
    if n.is_finite() {
        clamp01(n)
    } else {
        1.0
    }
}

/// `hslToRgb`: hue in degrees, saturation and lightness 0–1.
pub fn hsl_to_rgb(h: f64, s: f64, l: f64) -> [f64; 3] {
    let hue = (((h % 360.0) + 360.0) % 360.0) / 360.0;
    let sat = clamp01(s);
    let lig = clamp01(l);
    if sat == 0.0 {
        let v = clamp255(lig * 255.0);
        return [v, v, v];
    }
    let q = if lig < 0.5 { lig * (1.0 + sat) } else { lig + sat - lig * sat };
    let p = 2.0 * lig - q;
    let hue2rgb = |t: f64| {
        let mut x = t;
        if x < 0.0 {
            x += 1.0;
        }
        if x > 1.0 {
            x -= 1.0;
        }
        if x < 1.0 / 6.0 {
            return p + (q - p) * 6.0 * x;
        }
        if x < 1.0 / 2.0 {
            return q;
        }
        if x < 2.0 / 3.0 {
            return p + (q - p) * (2.0 / 3.0 - x) * 6.0;
        }
        p
    };
    [
        clamp255(hue2rgb(hue + 1.0 / 3.0) * 255.0),
        clamp255(hue2rgb(hue) * 255.0),
        clamp255(hue2rgb(hue - 1.0 / 3.0) * 255.0),
    ]
}

/// `rgbToHsl`: hue in degrees, saturation and lightness 0–1.
pub fn rgb_to_hsl(r: f64, g: f64, b: f64) -> [f64; 3] {
    let (rn, gn, bn) = (r / 255.0, g / 255.0, b / 255.0);
    let max = js::max(js::max(rn, gn), bn);
    let min = js::min(js::min(rn, gn), bn);
    let mut h = 0.0;
    let mut s = 0.0;
    let l = (max + min) / 2.0;
    if max != min {
        let d = max - min;
        s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
        if max == rn {
            h = (gn - bn) / d + if gn < bn { 6.0 } else { 0.0 };
        } else if max == gn {
            h = (bn - rn) / d + 2.0;
        } else if max == bn {
            h = (rn - gn) / d + 4.0;
        }
        h *= 60.0;
    }
    [h, s, l]
}

// ----- bounded caches (`setBoundedCache`) ------------------------------------------------------

const COLOR_CACHE_LIMIT: usize = 512;

/// A `Map` used as a cache of at most 512 entries that forgets the oldest insertion first.
struct BoundedCache<V> {
    map: HashMap<String, V>,
    order: VecDeque<String>,
}

impl<V: Clone> BoundedCache<V> {
    fn new() -> Self {
        BoundedCache { map: HashMap::new(), order: VecDeque::new() }
    }

    fn get(&self, key: &str) -> Option<V> {
        self.map.get(key).cloned()
    }

    fn set(&mut self, key: String, value: V) {
        if self.map.len() >= COLOR_CACHE_LIMIT {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            }
        }
        if self.map.insert(key.clone(), value).is_none() {
            self.order.push_back(key);
        }
    }
}

thread_local! {
    static PARSED_COLORS: std::cell::RefCell<BoundedCache<Option<Rgba>>> = std::cell::RefCell::new(BoundedCache::new());
    static DARKENED_BACKGROUNDS: std::cell::RefCell<BoundedCache<Rgba>> = std::cell::RefCell::new(BoundedCache::new());
    static LIFTED_FOREGROUNDS: std::cell::RefCell<BoundedCache<Rgba>> = std::cell::RefCell::new(BoundedCache::new());
}

/// A JavaScript number as `${n}` writes it, for the cache keys (only ever whole channels and
/// alphas in 0–1, which Rust's shortest round-trip form writes the same way).
fn js_number(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e21 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn color_key(c: &Rgba) -> String {
    format!("{},{},{},{}", js_number(c.r), js_number(c.g), js_number(c.b), js_number(c.a))
}

// ----- colours ---------------------------------------------------------------------------------

/// `parseCssColor`: named colours of the small `NAMED_COLORS` table, `#rgb[a]`/`#rrggbb[aa]`,
/// `color(srgb …)`, `rgb[a]()` and `hsl[a]()` in comma or space syntax, `transparent`; `None`
/// for anything else.
pub fn parse_css_color(raw: &str) -> Parsed {
    let s = js::to_lower(js::trim(raw));
    if let Some(cached) = PARSED_COLORS.with(|c| c.borrow().get(&s)) {
        return Ok(cached);
    }
    let parsed = parse_css_color_impl(&s)?;
    PARSED_COLORS.with(|c| c.borrow_mut().set(s, parsed));
    Ok(parsed)
}

fn js_ws_class() -> &'static str {
    r"\t\n\x0B\x0C\r \xA0\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}"
}

fn srgb_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let ws = format!("[{}]", js_ws_class());
        Regex::new(&format!(
            r"^color\({ws}*srgb{ws}+([0-9.+-]+){ws}+([0-9.+-]+){ws}+([0-9.+-]+)(?:{ws}*/{ws}*([0-9.%+-]+))?{ws}*\)$"
        ))
        .unwrap()
    })
}

/// The inside of `name(…)` when `s` is `^name\(\s*([^)]+)\s*\)$` (only one `)`, at the end).
fn function_inner<'a>(s: &'a str, names: &[&str]) -> Option<&'a str> {
    let rest = names.iter().find_map(|n| s.strip_prefix(n))?;
    let rest = rest.strip_prefix('(')?;
    let inner = rest.strip_suffix(')')?;
    (!inner.is_empty() && !inner.contains(')')).then_some(inner)
}

/// The channel and alpha parts of `rgb()`/`hsl()` arguments, comma or space/slash syntax.
fn channels(inner: &str) -> (Vec<String>, Option<String>) {
    let inner = js::trim(inner);
    if inner.contains(',') {
        let parts: Vec<String> = inner.split(',').map(|p| js::trim(p).to_owned()).collect();
        let alpha = parts.get(3).cloned();
        (parts.into_iter().take(3).collect(), alpha)
    } else {
        let slash: Vec<&str> = inner.split('/').map(js::trim).collect();
        let first = slash[0];
        // `"".split(/\s+/)` is `[""]`; the string is trimmed, so no other empty parts.
        let channels: Vec<String> = if first.is_empty() {
            vec![String::new()]
        } else {
            first.split(js::is_space).filter(|t| !t.is_empty()).map(str::to_owned).collect()
        };
        (channels, slash.get(1).map(|s| (*s).to_owned()))
    }
}

fn parse_css_color_impl(s: &str) -> Parsed {
    if s.is_empty() || s == "transparent" || s == "inherit" || s == "initial" || s == "currentcolor" {
        return Ok((s == "transparent").then_some(Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }));
    }
    match named_color(s) {
        Err(()) => return Err(DarkModeError { value: s.to_owned() }),
        Ok(Some([r, g, b])) => return Ok(Some(Rgba { r: r as f64, g: g as f64, b: b as f64, a: 1.0 })),
        Ok(None) => {}
    }
    if let Some(hex) = s.strip_prefix('#') {
        let digits: Option<Vec<f64>> = hex.chars().map(|c| c.to_digit(16).filter(|_| !c.is_ascii_uppercase()).map(f64::from)).collect();
        let Some(d) = digits else { return Ok(None) };
        return Ok(match d.len() {
            3 => Some(Rgba { r: d[0] * 17.0, g: d[1] * 17.0, b: d[2] * 17.0, a: 1.0 }),
            4 => Some(Rgba { r: d[0] * 17.0, g: d[1] * 17.0, b: d[2] * 17.0, a: d[3] * 17.0 / 255.0 }),
            6 => Some(Rgba { r: d[0] * 16.0 + d[1], g: d[2] * 16.0 + d[3], b: d[4] * 16.0 + d[5], a: 1.0 }),
            8 => Some(Rgba {
                r: d[0] * 16.0 + d[1],
                g: d[2] * 16.0 + d[3],
                b: d[4] * 16.0 + d[5],
                a: (d[6] * 16.0 + d[7]) / 255.0,
            }),
            _ => None,
        });
    }
    if let Some(m) = srgb_regex().captures(s) {
        return Ok(Some(Rgba {
            r: clamp255(js::parse_float(&m[1]) * 255.0),
            g: clamp255(js::parse_float(&m[2]) * 255.0),
            b: clamp255(js::parse_float(&m[3]) * 255.0),
            a: parse_alpha(m.get(4).map(|g| g.as_str())),
        }));
    }
    if let Some(inner) = function_inner(s, &["rgba", "rgb"]) {
        let (channels, alpha) = channels(inner);
        if channels.len() >= 3 {
            let chan = |tok: &str| match tok.strip_suffix('%') {
                Some(n) => clamp255(js::parse_float(n) / 100.0 * 255.0),
                None => clamp255(js::parse_float(tok)),
            };
            let (r, g, b) = (chan(&channels[0]), chan(&channels[1]), chan(&channels[2]));
            if r.is_finite() && g.is_finite() && b.is_finite() {
                return Ok(Some(Rgba { r, g, b, a: parse_alpha(alpha.as_deref()) }));
            }
        }
    }
    if let Some(inner) = function_inner(s, &["hsla", "hsl"]) {
        let (channels, alpha) = channels(inner);
        if channels.len() >= 3 {
            let h = js::parse_float(&channels[0]);
            let sat = js::parse_float(&channels[1]) / 100.0;
            let lig = js::parse_float(&channels[2]) / 100.0;
            if h.is_finite() && sat.is_finite() && lig.is_finite() {
                let [r, g, b] = hsl_to_rgb(h, sat, lig);
                return Ok(Some(Rgba { r, g, b, a: parse_alpha(alpha.as_deref()) }));
            }
        }
    }
    Ok(None)
}

/// `relativeLuminance` (WCAG).
pub fn relative_luminance(c: &Rgba) -> f64 {
    let lin = |v: f64| {
        let srgb = v / 255.0;
        if srgb <= 0.03928 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// `contrastRatio` (WCAG).
pub fn contrast_ratio(fg: &Rgba, bg: &Rgba) -> f64 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let bright = js::max(l1, l2);
    let dark = js::min(l1, l2);
    (bright + 0.05) / (dark + 0.05)
}

/// `compositeOver`: `fg` drawn over `bg`, opaque.
pub fn composite_over(fg: &Rgba, bg: &Rgba) -> Rgba {
    if fg.a >= 0.999 {
        return Rgba { a: 1.0, ..*fg };
    }
    let a = fg.a;
    Rgba {
        r: clamp255(fg.r * a + bg.r * (1.0 - a)),
        g: clamp255(fg.g * a + bg.g * (1.0 - a)),
        b: clamp255(fg.b * a + bg.b * (1.0 - a)),
        a: 1.0,
    }
}

/// `formatCssColor`: `rgb(r, g, b)`, or `rgba(r, g, b, a)` with `a` to three decimals.
pub fn format_css_color(c: &Rgba) -> String {
    if c.a >= 0.999 {
        format!("rgb({}, {}, {})", js_number(c.r), js_number(c.g), js_number(c.b))
    } else {
        format!("rgba({}, {}, {}, {})", js_number(c.r), js_number(c.g), js_number(c.b), js::fixed3(c.a))
    }
}

/// `darkenLightBackground`: a light surface made dark, keeping its hue.
pub fn darken_light_background(bg: &Rgba) -> Rgba {
    let key = color_key(bg);
    if let Some(cached) = DARKENED_BACKGROUNDS.with(|c| c.borrow().get(&key)) {
        return cached;
    }
    let result = darken_light_background_impl(bg);
    DARKENED_BACKGROUNDS.with(|c| c.borrow_mut().set(key, result));
    result
}

fn darken_light_background_impl(bg: &Rgba) -> Rgba {
    if bg.a <= 0.12 {
        return *bg;
    }
    if relative_luminance(bg) <= 0.28 {
        return *bg;
    }
    let [h, s, l] = rgb_to_hsl(bg.r, bg.g, bg.b);
    let new_l = clamp01(0.1 + (1.0 - l) * 0.36);
    let new_s = if s < 0.12 { s * 0.45 } else { s * 0.58 };
    let [r, g, b] = hsl_to_rgb(h, new_s, new_l);
    Rgba { r, g, b, a: bg.a }
}

/// `liftForegroundForBackground`: text made readable on `eff_bg`, keeping its hue.
pub fn lift_foreground_for_background(fg: &Rgba, eff_bg: &Rgba, min_contrast: Option<f64>) -> Rgba {
    let key = format!("{}|{}|{}", color_key(fg), color_key(eff_bg), min_contrast.map(js_number).unwrap_or_default());
    if let Some(cached) = LIFTED_FOREGROUNDS.with(|c| c.borrow().get(&key)) {
        return cached;
    }
    let result = lift_impl(fg, eff_bg, min_contrast);
    LIFTED_FOREGROUNDS.with(|c| c.borrow_mut().set(key, result));
    result
}

fn lift_impl(fg: &Rgba, eff_bg: &Rgba, min_contrast: Option<f64>) -> Rgba {
    let [h, s, l] = rgb_to_hsl(fg.r, fg.g, fg.b);
    let bg_lum = relative_luminance(eff_bg);
    let prefer_light = bg_lum < 0.35;
    let is_neutral_ink = s < 0.42;

    let blended = composite_over(fg, eff_bg);
    let current = contrast_ratio(&blended, eff_bg);
    if prefer_light && l >= 0.72 && current >= 4.5 {
        return *fg;
    }
    let white = Rgba { r: 255.0, g: 255.0, b: 255.0, a: 1.0 };
    let black = Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    let max_achievable = if prefer_light { contrast_ratio(&white, eff_bg) } else { contrast_ratio(&black, eff_bg) };
    let desired = min_contrast.unwrap_or(if prefer_light {
        if is_neutral_ink {
            if l < 0.35 {
                11.2
            } else {
                7.5
            }
        } else {
            5.6
        }
    } else {
        5.2
    });
    let target = js::min(desired, js::max(4.5, max_achievable * 0.92));
    if current >= target {
        return *fg;
    }
    let adj_s = if is_neutral_ink { s * 0.15 } else { js::min(0.92, s * 0.95) };
    let meets = |light: f64| {
        let [r, g, b] = hsl_to_rgb(h, adj_s, light);
        let test = composite_over(&Rgba { r, g, b, a: fg.a }, eff_bg);
        contrast_ratio(&test, eff_bg) >= target
    };
    let light = if prefer_light {
        let mut lo = js::min(0.96, js::max(l, 0.52));
        let mut hi = 0.96;
        for _ in 0..16 {
            let mid = (lo + hi) / 2.0;
            if meets(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        hi
    } else {
        let mut lo = 0.06;
        let mut hi = js::min(l, 0.45);
        for _ in 0..16 {
            let mid = (lo + hi) / 2.0;
            if meets(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    };
    let [r, g, b] = hsl_to_rgb(h, adj_s, light);
    Rgba { r, g, b, a: fg.a }
}

// ----- layer 1 ---------------------------------------------------------------------------------

struct Layer1Regexes {
    gradient: Regex,
    url: Regex,
    function: Regex,
    hex: Regex,
    prefers_dark: Regex,
    background_color: Regex,
    color: Regex,
}

fn layer1_regexes() -> &'static Layer1Regexes {
    static RE: OnceLock<Layer1Regexes> = OnceLock::new();
    RE.get_or_init(|| {
        let ws = format!("[{}]", js_ws_class());
        // JavaScript's `/i` without `/u` folds no non-ASCII letter onto an ASCII one (ſ is
        // not s, K is not k), so the case-insensitive literals are ASCII-only (`(?i-u:…)`).
        let declaration = |prop: &str| {
            Regex::new(&format!(r"(^|[;{{{}])((?i-u:{prop})){ws}*:{ws}*([^;!}}]+)((?i-u:!important))?", js_ws_class())).unwrap()
        };
        Layer1Regexes {
            gradient: Regex::new(&format!(r"(?i-u:gradient){ws}*\(")).unwrap(),
            url: Regex::new(&format!(r"(?i-u:url){ws}*\(")).unwrap(),
            function: Regex::new(r"(?i-u:rgba?|hsla?|color)\([^)]+\)").unwrap(),
            hex: Regex::new(r"#(?i-u:[0-9a-f]){3,8}(?-u:\b)").unwrap(),
            prefers_dark: Regex::new(&format!(r"(?i-u:prefers-color-scheme){ws}*:{ws}*(?i-u:dark)")).unwrap(),
            background_color: declaration("background-color"),
            color: declaration("color"),
        }
    })
}

/// `extractColorFromBackgroundShorthand`.
fn extract_color_from_background_shorthand(decl: &str) -> Option<String> {
    let re = layer1_regexes();
    let s = js::trim(decl);
    if s.is_empty() || re.gradient.is_match(s) || re.url.is_match(s) {
        return None;
    }
    if let Some(m) = re.function.find(s) {
        return Some(m.as_str().to_owned());
    }
    if let Some(m) = re.hex.find(s) {
        return Some(m.as_str().to_owned());
    }
    s.split(js::is_space)
        .filter(|t| !t.is_empty())
        // An inherited `Object.prototype` property is truthy too.
        .find(|tok| !matches!(named_color(&js::to_lower(tok)), Ok(None)))
        .map(str::to_owned)
}

/// `rewriteStaticCssBlock`: every `background-color` and `color` declaration of a style sheet
/// outside a sheet that mentions `prefers-color-scheme: dark`.
fn rewrite_static_css_block(css: &str) -> Result<String, DarkModeError> {
    let re = layer1_regexes();
    if re.prefers_dark.is_match(css) {
        return Ok(css.to_owned());
    }
    let pass = |text: &str, regex: &Regex, change: &dyn Fn(&Rgba) -> Rgba| -> Result<String, DarkModeError> {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        for m in regex.captures_iter(text) {
            let whole = m.get(0).unwrap();
            out.push_str(&text[last..whole.start()]);
            let (prefix, prop, value) = (&m[1], &m[2], &m[3]);
            let important = m.get(4).map_or("", |g| g.as_str());
            match parse_css_color(value)? {
                Some(parsed) => out.push_str(&format!("{prefix}{prop}: {}{important}", format_css_color(&change(&parsed)))),
                None => out.push_str(&format!("{prefix}{prop}: {value}{important}")),
            }
            last = whole.end();
        }
        out.push_str(&text[last..]);
        Ok(out)
    };
    let css = pass(css, &re.background_color, &darken_light_background)?;
    pass(&css, &re.color, &|c| lift_foreground_for_background(c, &DEFAULT_DARK_CANVAS, None))
}

/// `transformHtmlForDarkMode` (layer 1) on a sanitized body, with the app's behaviour when it
/// throws (see [`DarkModeError`]).
pub fn try_transform_html_for_dark_mode(raw_html: &str, declares_dark_scheme: bool) -> Result<String, DarkModeError> {
    if declares_dark_scheme || raw_html.is_empty() {
        return Ok(raw_html.to_owned());
    }
    let mut doc = Dom::parse_document(raw_html);
    let quirks = doc.quirks == html5ever::interface::QuirksMode::Quirks;

    // `doc.querySelectorAll("style")`: every element named `style`, in any namespace, outside
    // template contents.
    let styles: Vec<NodeId> = doc
        .descendants(dom::DOCUMENT)
        .into_iter()
        .filter(|&n| doc.element(n).is_some_and(|e| &*e.name.local == "style"))
        .collect();
    for st in styles {
        let text = doc.text_content(st);
        if !text.is_empty() {
            let rewritten = rewrite_static_css_block(&text)?;
            set_text_content(&mut doc, st, rewritten);
        }
    }

    let Some(body) = dom::document_body(&doc) else { return Ok(String::new()) };
    for child in doc.child_vec(body) {
        if doc.is_element(child) {
            walk(&mut doc, child, DEFAULT_DARK_CANVAS, quirks)?;
        }
    }
    Ok(doc.inner_html(body))
}

/// `transformHtmlForDarkMode`; where the TypeScript throws, the body unchanged.
pub fn transform_html_for_dark_mode(raw_html: &str, declares_dark_scheme: bool) -> String {
    try_transform_html_for_dark_mode(raw_html, declares_dark_scheme).unwrap_or_else(|_| raw_html.to_owned())
}

/// `textContent = value`: the children replaced by one text node (none for "").
fn set_text_content(doc: &mut Dom, node: NodeId, value: String) {
    for child in doc.child_vec(node) {
        doc.detach(child);
    }
    if !value.is_empty() {
        let text = doc.create(Data::Text(value));
        doc.append(node, text);
    }
}

fn walk(doc: &mut Dom, el: NodeId, parent_bg: Rgba, quirks_document: bool) -> Result<(), DarkModeError> {
    let mut current_bg = parent_bg;
    let is_html = doc.element(el).is_some_and(|e| e.name.ns == ns!(html));
    // WebKit parses an element's inline style in quirks mode in a quirks mode document, and
    // for SVG and MathML elements always.
    let mut style = InlineStyle::parse(doc.get_attribute(el, "style"), quirks_document || !is_html);

    let bg_attr = doc.get_attribute(el, "bgcolor").map(str::to_owned).filter(|v| !v.is_empty());
    let inline_bg_color = style.get("background-color");
    let inline_bg_short = style.get("background");

    let mut raw_bg = inline_bg_color.clone();
    let mut from_short = false;
    if raw_bg.is_empty() && !inline_bg_short.is_empty() {
        if let Some(extracted) = extract_color_from_background_shorthand(&inline_bg_short) {
            raw_bg = extracted;
            from_short = true;
        }
    }
    if raw_bg.is_empty() {
        if let Some(attr) = &bg_attr {
            raw_bg = attr.clone();
        }
    }
    if !raw_bg.is_empty() {
        if let Some(parsed) = parse_css_color(&raw_bg)? {
            if parsed.a > 0.12 {
                let darkened = darken_light_background(&parsed);
                let formatted = format_css_color(&darkened);
                if !darkened.same_rgb(&parsed) {
                    if !inline_bg_color.is_empty() || bg_attr.is_some() {
                        style.set("background-color", &formatted, false);
                        if bg_attr.is_some() {
                            doc.set_attribute(el, "bgcolor", &formatted);
                        }
                    } else if from_short {
                        style.set("background-color", &formatted, false);
                    }
                }
                current_bg = composite_over(&darkened, &parent_bg);
            }
        }
    }

    let inline_color = style.get("color");
    let raw_fg = if inline_color.is_empty() {
        doc.get_attribute(el, "color").unwrap_or("").to_owned()
    } else {
        inline_color
    };
    if !raw_fg.is_empty() {
        if let Some(parsed) = parse_css_color(&raw_fg)? {
            let lifted = lift_foreground_for_background(&parsed, &current_bg, None);
            if !lifted.same_rgb(&parsed) {
                let formatted = format_css_color(&lifted);
                style.set("color", &formatted, false);
                if doc.has_attribute(el, "color") {
                    doc.set_attribute(el, "color", &formatted);
                }
            }
        }
    }

    let mut border = style.get("border-color");
    if border.is_empty() {
        border = style.get("border-top-color");
    }
    if !border.is_empty() {
        if let Some(parsed) = parse_css_color(&border)? {
            if parsed.a > 0.12 && relative_luminance(&parsed) > 0.55 {
                style.set("border-color", "rgba(255, 255, 255, 0.14)", false);
            }
        }
    }

    if style.changed() {
        doc.set_attribute(el, "style", &style.css_text());
    }

    for child in doc.child_vec(el) {
        if doc.is_element(child) {
            walk(doc, child, current_bg, quirks_document)?;
        }
    }
    Ok(())
}

// ----- `transformHtmlForDarkModeCached` --------------------------------------------------------

/// The app's `createLruCache({ maxEntries: 24, maxWeight: 6_000_000 })` of dark bodies, weighed
/// by the UTF-16 length of the body as given plus as darkened.
struct DarkHtmlCache {
    entries: VecDeque<(String, String, usize)>,
    total: usize,
}

const DARK_CACHE_ENTRIES: usize = 24;
const DARK_CACHE_WEIGHT: usize = 6_000_000;

fn dark_html_cache() -> &'static Mutex<DarkHtmlCache> {
    static CACHE: OnceLock<Mutex<DarkHtmlCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(DarkHtmlCache { entries: VecDeque::new(), total: 0 }))
}

fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

impl DarkHtmlCache {
    fn get(&mut self, key: &str) -> Option<String> {
        let i = self.entries.iter().position(|(k, _, _)| k == key)?;
        let entry = self.entries.remove(i)?;
        let value = entry.1.clone();
        self.entries.push_back(entry);
        Some(value)
    }

    fn set(&mut self, key: String, value: String) {
        if let Some(i) = self.entries.iter().position(|(k, _, _)| *k == key) {
            if let Some((_, _, w)) = self.entries.remove(i) {
                self.total -= w;
            }
        }
        let weight = utf16_len(&key) + utf16_len(&value);
        if weight > DARK_CACHE_WEIGHT {
            return;
        }
        self.entries.push_back((key, value, weight));
        self.total += weight;
        while self.entries.len() > DARK_CACHE_ENTRIES || self.total > DARK_CACHE_WEIGHT {
            match self.entries.pop_front() {
                Some((_, _, w)) => self.total -= w,
                None => break,
            }
        }
    }
}

/// `transformHtmlForDarkModeCached`: [`try_transform_html_for_dark_mode`], remembering the
/// last 24 results (6 million UTF-16 units at most) as the reader does.
pub fn try_transform_html_for_dark_mode_cached(raw_html: &str, declares_dark_scheme: bool) -> Result<String, DarkModeError> {
    if declares_dark_scheme || raw_html.is_empty() {
        return Ok(raw_html.to_owned());
    }
    if let Some(kept) = dark_html_cache().lock().ok().and_then(|mut c| c.get(raw_html)) {
        return Ok(kept);
    }
    let dark = try_transform_html_for_dark_mode(raw_html, declares_dark_scheme)?;
    if let Ok(mut cache) = dark_html_cache().lock() {
        cache.set(raw_html.to_owned(), dark.clone());
    }
    Ok(dark)
}

/// `transformHtmlForDarkModeCached`; where the TypeScript throws, the body unchanged.
pub fn transform_html_for_dark_mode_cached(raw_html: &str, declares_dark_scheme: bool) -> String {
    try_transform_html_for_dark_mode_cached(raw_html, declares_dark_scheme).unwrap_or_else(|_| raw_html.to_owned())
}

/// `clearDarkHtmlCache`.
pub fn clear_dark_html_cache() {
    if let Ok(mut cache) = dark_html_cache().lock() {
        cache.entries.clear();
        cache.total = 0;
    }
}

// ----- layer 2 ---------------------------------------------------------------------------------

/// A style sheet's text with CSS escapes resolved, as `cssMayUseHas` resolves them.
fn css_unescaped(css: &str) -> std::borrow::Cow<'_, str> {
    static ESCAPE: OnceLock<Regex> = OnceLock::new();
    if !css.contains('\\') {
        return std::borrow::Cow::Borrowed(css);
    }
    let escape =
        ESCAPE.get_or_init(|| Regex::new(r"\\(?:((?i-u:[0-9a-f]){1,6})(?:\r\n|[ \t\n\r\x0C])?|([^\n\r\x0C]))").unwrap());
    escape.replace_all(css, |m: &regex::Captures<'_>| match (m.get(1), m.get(2)) {
        (Some(hex), _) => {
            let code = u32::from_str_radix(hex.as_str(), 16).unwrap_or(0);
            if code == 0 || code > 0x10ffff || (0xd800..=0xdfff).contains(&code) {
                "\u{fffd}".to_owned()
            } else {
                char::from_u32(code).map(String::from).unwrap_or_else(|| "\u{fffd}".to_owned())
            }
        }
        (None, Some(c)) => c.as_str().to_owned(),
        _ => String::new(),
    })
}

/// `cssMayUseHas`: whether a style sheet could contain `:has(`, escapes resolved first.
pub fn css_may_use_has(css: &str) -> bool {
    static HAS: OnceLock<Regex> = OnceLock::new();
    HAS.get_or_init(|| Regex::new(r"(?i-u::has)\(").unwrap()).is_match(&css_unescaped(css))
}

/// Whether a style sheet may select on what layer 2 writes: the `style` attribute, or the
/// `data-waftmail-dark` mark (escapes resolved, any namespace prefix). Erring towards yes
/// only costs restyles.
fn css_may_select_layer2_state(css: &str) -> bool {
    static ATTR: OnceLock<Regex> = OnceLock::new();
    ATTR.get_or_init(|| Regex::new(r"(?i)\[\s*(?:[^\]|=]*\|)?\s*(?:style|data-waftmail-dark)").unwrap())
        .is_match(&css_unescaped(css))
}

/// A computed colour as WebKit's `getComputedStyle` writes it. Stylo keeps colour channels
/// and alpha as floats; WebKit stores legacy sRGB colours in 8 bits per channel and writes the
/// alpha with two decimals when that reads back to the same byte, three otherwise. Other
/// colour spaces (`lab()`, `color()`, ...) are left as Stylo writes them.
pub fn webkit_color_string(stylo: &str) -> String {
    let Some(inner) = function_inner(stylo, &["rgba", "rgb"]) else { return stylo.to_owned() };
    let parts: Vec<f64> = inner.split(',').map(|p| p.trim().parse::<f64>().unwrap_or(f64::NAN)).collect();
    if !(parts.len() == 3 || parts.len() == 4) || parts.iter().any(|v| !v.is_finite()) {
        return stylo.to_owned();
    }
    let byte = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    let alpha = if parts.len() == 4 { (parts[3] * 255.0).round().clamp(0.0, 255.0) as u8 } else { 255 };
    let (r, g, b) = (byte(parts[0]), byte(parts[1]), byte(parts[2]));
    if alpha == 255 {
        return format!("rgb({r}, {g}, {b})");
    }
    let value = alpha as f64 / 255.0;
    let two = (value * 100.0).round() / 100.0;
    let written = if (two * 255.0).round() as u8 == alpha { two } else { (value * 1000.0).round() / 1000.0 };
    format!("rgba({r}, {g}, {b}, {})", js_number_short(written))
}

fn js_number_short(v: f64) -> String {
    let s = format!("{v}");
    if s == "-0" {
        "0".to_owned()
    } else {
        s
    }
}

/// `getComputedStyle(node)[property]` for a colour property, as WebKit writes it.
fn computed_color(doc: &BaseDocument, node: BlitzNodeId, property: &str) -> String {
    webkit_color_string(&doc.resolved_style_value(node, property))
}

/// The element children of `node`, template contents excluded.
fn element_children(doc: &BaseDocument, node: BlitzNodeId) -> Vec<BlitzNodeId> {
    doc.get_node(node)
        .map(|n| n.children.iter().copied().filter(|&c| doc.get_node(c).is_some_and(|c| c.is_element())).collect())
        .unwrap_or_default()
}

/// Every element below `root` in document order (`root.querySelectorAll("*")`).
pub(crate) fn descendant_elements(doc: &BaseDocument, root: BlitzNodeId) -> Vec<BlitzNodeId> {
    let mut out = Vec::new();
    let mut stack: Vec<BlitzNodeId> = element_children(doc, root).into_iter().rev().collect();
    while let Some(n) = stack.pop() {
        out.push(n);
        stack.extend(element_children(doc, n).into_iter().rev());
    }
    out
}

/// Inline style edits and the restyles they need before the next computed-style read.
struct Layer2<'a> {
    doc: &'a mut BaseDocument,
    /// Each edited element's declaration block, kept as WebKit keeps `element.style`.
    styles: HashMap<BlitzNodeId, InlineStyle>,
    /// Elements whose inline style changed since the last restyle.
    pending: HashSet<BlitzNodeId>,
    /// Restyle before every read (the mail's style sheets may use `:has()` or select on the
    /// `style` attribute, so a change can restyle any element).
    always: bool,
    /// The style sheets may use `:has()`: Blitz does not invalidate `:has()` when a
    /// descendant's attributes change, so every restyle re-matches the whole document.
    has: bool,
}

impl Layer2<'_> {
    fn restyle(&mut self) {
        if self.has {
            force_full_restyle(self.doc);
        }
        let now = (self.doc.frame_time() - self.doc.time_origin()).as_secs_f64();
        self.doc.resolve_stylist(now);
        self.pending.clear();
    }

    /// Restyles when an edit not yet applied can change `node`'s computed style: an edit of an
    /// ancestor (inheritance, `inherit`), of the node itself when `include_self`
    /// (`currentcolor`), or any edit in `always` mode.
    fn fresh(&mut self, node: BlitzNodeId, include_self: bool) {
        if self.pending.is_empty() {
            return;
        }
        if self.always {
            self.restyle();
            return;
        }
        let mut current = if include_self { Some(node) } else { self.doc.get_node(node).and_then(|n| n.parent) };
        while let Some(n) = current {
            if self.pending.contains(&n) {
                self.restyle();
                return;
            }
            current = self.doc.get_node(n).and_then(|n| n.parent);
        }
    }

    fn computed(&mut self, node: BlitzNodeId, property: &str, include_self: bool) -> Parsed {
        self.fresh(node, include_self);
        parse_css_color(&computed_color(self.doc, node, property))
    }

    /// `setAttribute("data-waftmail-dark", "1")`.
    fn mark(&mut self, node: BlitzNodeId) {
        self.doc.mutate().set_attribute(node, dark_mark_name(), "1");
        self.pending.insert(node);
    }

    /// `element.style.setProperty(name, value, important)`, written back to the attribute.
    fn set_style(&mut self, node: BlitzNodeId, edits: &[(&str, &str)], important: bool) {
        let style = match self.styles.get_mut(&node) {
            Some(style) => style,
            None => {
                let Some(element) = self.doc.get_node(node).and_then(|n| n.element_data()) else { return };
                // The reader document is in standards mode: quirks parsing only for SVG and MathML.
                let quirks = element.name.ns != ns!(html);
                let style = InlineStyle::parse(element.attr(local_name!("style")), quirks);
                self.styles.entry(node).or_insert(style)
            }
        };
        let mut changed = false;
        for (name, value) in edits {
            changed |= style.set(name, value, important);
        }
        if changed {
            let text = style.css_text();
            self.doc.mutate().set_attribute(node, QualName::new(None, ns!(), local_name!("style")), &text);
            self.pending.insert(node);
        }
    }
}

/// `applyDarkLuminanceInversion` (layer 2) on a reader document whose styles are resolved.
///
/// Reads every body element's computed `background-color`, `color` and `border-top-color`
/// in document order (the first 4000), restyling between reads where an earlier edit can
/// change the answer, as WebKit's `getComputedStyle` does; writes the same `!important`
/// inline declarations; marks each element `data-waftmail-dark="1"` (as it goes when a style
/// sheet may select on the mark, otherwise all at the end). Leaves the final restyle and layout
/// to the caller.
pub(crate) fn apply_dark_luminance_inversion(doc: &mut BaseDocument, declares_dark_scheme: bool, plain_ancestor_walk: bool) {
    let Some(body) = doc.find_body_node().map(|n| n.id) else { return };
    let root = doc.root_element().id;
    let sheets: Vec<String> = std::iter::once(root)
        .chain(descendant_elements(doc, root))
        .filter_map(|id| {
            let node = doc.get_node(id)?;
            node.element_data().is_some_and(|e| &*e.name.local == "style").then(|| node.text_content())
        })
        .collect();
    let has = sheets.iter().any(|css| css_may_use_has(css));
    // A style sheet selecting on the `style` attribute or on the mark can restyle any element
    // when an inline style changes or an element is marked.
    let selects_layer2_state = sheets.iter().any(|css| css_may_select_layer2_state(css));
    let mut layer =
        Layer2 { doc, styles: HashMap::new(), pending: HashSet::new(), always: has || selects_layer2_state, has };

    if !declares_dark_scheme {
        layer.set_style(body, &[("background-color", "transparent"), ("color", "#eceef2")], false);
    }
    let root_background = if declares_dark_scheme { layer.computed(root, "background-color", true).ok().flatten() } else { None };
    let canvas = root_background.map_or(DEFAULT_DARK_CANVAS, |bg| composite_over(&bg, &DEFAULT_DARK_CANVAS));

    // `createAncestorResolver` (or the plain walk when style sheets may use `:has()`).
    let memo = !(plain_ancestor_walk || has);
    let mut known: HashMap<BlitzNodeId, Option<Rgba>> = HashMap::new();

    let elements: Vec<BlitzNodeId> = descendant_elements(layer.doc, body).into_iter().take(4000).collect();
    let mut marked = Vec::new();
    for el in elements {
        let skip = layer
            .doc
            .get_node(el)
            .and_then(|n| n.element_data())
            .is_some_and(|e| e.attr(LocalName::from("data-waftmail-dark")) == Some("1"));
        if skip {
            continue;
        }
        let bg = layer.computed(el, "background-color", false).ok().flatten();
        let mut eff_bg = canvas;
        match bg {
            Some(bg) if bg.a > 0.15 => {
                let darkened = if declares_dark_scheme { bg } else { darken_light_background(&bg) };
                if !darkened.same_rgb(&bg) {
                    layer.set_style(el, &[("background-color", &format_css_color(&darkened))], true);
                }
                eff_bg = composite_over(&darkened, &canvas);
            }
            _ => {
                let parent = layer.doc.get_node(el).and_then(|n| n.parent);
                if let Some(inherited) = nearest_opaque_background(&mut layer, parent, root, canvas, memo.then_some(&mut known)) {
                    eff_bg = inherited;
                }
            }
        }

        // The element's own background edit cannot change its colour.
        let fg = layer.computed(el, "color", false).ok().flatten();
        let mut lifted_here = false;
        if let Some(fg) = fg {
            if fg.a > 0.15 && (!declares_dark_scheme || contrast_ratio(&composite_over(&fg, &eff_bg), &eff_bg) < 4.5) {
                let lifted = lift_foreground_for_background(&fg, &eff_bg, None);
                if !lifted.same_rgb(&fg) {
                    layer.set_style(el, &[("color", &format_css_color(&lifted))], true);
                    lifted_here = true;
                }
            }
        }

        if !declares_dark_scheme {
            // Read after the colour change: an unset border colour is `currentcolor`.
            if let Ok(Some(border)) = layer.computed(el, "border-top-color", lifted_here) {
                if border.a > 0.12 && relative_luminance(&border) > 0.55 {
                    layer.set_style(el, &[("border-color", "rgba(255, 255, 255, 0.14)")], true);
                }
            }
        }
        if layer.always {
            // A later element's style may depend on this mark.
            layer.mark(el);
        } else {
            marked.push(el);
        }
    }
    let mut mutator = layer.doc.mutate();
    for el in marked {
        mutator.set_attribute(el, dark_mark_name(), "1");
    }
    drop(mutator);
    if has {
        // For the caller's restyle, as for the ones above.
        force_full_restyle(layer.doc);
    }
}

/// Makes the next style pass re-match every element.
fn force_full_restyle(doc: &mut BaseDocument) {
    let root = doc.root_element().id;
    if let Some(node) = doc.get_node_mut(root) {
        node.set_restyle_hint(RestyleHint::restyle_subtree());
    }
}

fn dark_mark_name() -> QualName {
    QualName::new(None, ns!(), LocalName::from("data-waftmail-dark"))
}

/// The nearest ancestor (from `start` up, below the document element) whose computed
/// background is opaque enough, composited on the canvas.
fn nearest_opaque_background(
    layer: &mut Layer2<'_>,
    start: Option<BlitzNodeId>,
    root: BlitzNodeId,
    canvas: Rgba,
    known: Option<&mut HashMap<BlitzNodeId, Option<Rgba>>>,
) -> Option<Rgba> {
    let mut visited = Vec::new();
    let mut found = None;
    let mut node = start.filter(|&n| layer.doc.get_node(n).is_some_and(|n| n.is_element()));
    while let Some(n) = node {
        if n == root {
            break;
        }
        if let Some(known) = known.as_deref() {
            if let Some(value) = known.get(&n) {
                found = *value;
                break;
            }
        }
        visited.push(n);
        let own = layer
            .computed(n, "background-color", true)
            .ok()
            .flatten()
            .filter(|bg| bg.a > 0.25)
            .map(|bg| composite_over(&bg, &canvas));
        if own.is_some() {
            found = own;
            break;
        }
        node = layer.doc.get_node(n).and_then(|n| n.parent).filter(|&p| layer.doc.get_node(p).is_some_and(|p| p.is_element()));
    }
    if let Some(known) = known {
        for n in visited {
            known.insert(n, found);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_parse_like_the_app() {
        let p = |s: &str| parse_css_color(s).unwrap().map(|c| (c.r, c.g, c.b, c.a));
        assert_eq!(p(" #ABC "), Some((170.0, 187.0, 204.0, 1.0)));
        assert_eq!(p("#11223380"), Some((17.0, 34.0, 51.0, 128.0 / 255.0)));
        assert_eq!(p("rgb(255 0 0 / 50%)"), Some((255.0, 0.0, 0.0, 0.5)));
        assert_eq!(p("rgba(10.5, 300, -4, 2)"), Some((11.0, 255.0, 0.0, 1.0)));
        assert_eq!(p("hsl(120, 50%, 50%)"), Some((64.0, 191.0, 64.0, 1.0)));
        assert_eq!(p("color(srgb 1 0.5 0 / 0.25)"), Some((255.0, 128.0, 0.0, 0.25)));
        assert_eq!(p("whitesmoke"), None);
        assert_eq!(p("rgb(1,2,3) rgb(4,5,6)"), None);
        assert_eq!(p("transparent"), Some((0.0, 0.0, 0.0, 0.0)));
        assert!(parse_css_color("Constructor").is_err());
        assert_eq!(format_css_color(&Rgba { r: 1.0, g: 2.0, b: 3.0, a: 0.0625 }), "rgba(1, 2, 3, 0.063)");
    }

    #[test]
    fn has_detection_resolves_escapes() {
        assert!(css_may_use_has("a:has(b){}"));
        assert!(css_may_use_has("a:h\\61s(b){}"));
        assert!(css_may_use_has("a:H\\41 S(b){}"));
        assert!(!css_may_use_has("a:hover{}"));
    }

    #[test]
    fn webkit_alpha_form() {
        assert_eq!(webkit_color_string("rgba(0, 0, 0, 0.333)"), "rgba(0, 0, 0, 0.333)");
        assert_eq!(webkit_color_string("rgba(0, 0, 0, 0.5)"), "rgba(0, 0, 0, 0.5)");
        assert_eq!(webkit_color_string("rgba(0, 0, 0, 0)"), "rgba(0, 0, 0, 0)");
        assert_eq!(webkit_color_string("rgb(10, 20, 30)"), "rgb(10, 20, 30)");
        assert_eq!(webkit_color_string("lab(50 20 30)"), "lab(50 20 30)");
    }
}
