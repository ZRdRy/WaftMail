//! WAFTMAIL: text boxes laid out as CSS lays them out, for an interface that has to match one
//! drawn by WebKit. Off unless the application turns it on with [`set_css_text_boxes`].
//!
//! Upstream GPUI rounds a text element's line height and its measured size to whole device
//! pixels and paints its lines from its pixel-snapped origin. WebKit keeps line heights such
//! as 19.5px (13px × 1.5) exact, places boxes in 1/64px layout units and puts each baseline
//! at the box's exact top plus half the leading plus the ascent, only rounding glyphs to
//! device pixels where it draws them. With upstream's rounding a 13px/19.5px line in a box at
//! y = 183.125 had its baseline at 197.41 (drawn at 197) where WebKit's is at 197.79 (198).
//!
//! When on: text line heights are not rounded, measured sizes are rounded up to 1/64 of a
//! device pixel rather than a whole one, and text is painted from its unsnapped origin.
//! Boxes' painted edges are still snapped to device pixels, as WebKit snaps backgrounds.

use std::sync::atomic::{AtomicBool, Ordering};

static ENABLED: AtomicBool = AtomicBool::new(false);

/// Turns CSS text boxes on or off (see the module documentation).
pub fn set_css_text_boxes(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

pub(crate) fn css_text_boxes() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

static SMOOTHING: AtomicBool = AtomicBool::new(true);

thread_local! {
    static SMOOTHING_OVERRIDE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// WAFTMAIL: whether glyphs are drawn with macOS font smoothing, which thickens strokes by an
/// amount that depends on the text colour (strongly for light text on a dark background).
/// On by default, as upstream. CSS turns it off with `-webkit-font-smoothing: antialiased`,
/// which an interface can ask for here; [`with_font_smoothing`] sets it for one part of the
/// window, such as mail that WebKit drew with the default (`auto`).
pub fn set_font_smoothing(enabled: bool) {
    SMOOTHING.store(enabled, Ordering::Relaxed);
}

/// Runs `f` with font smoothing set to `enabled` (see [`set_font_smoothing`]).
pub fn with_font_smoothing<R>(enabled: bool, f: impl FnOnce() -> R) -> R {
    let previous = SMOOTHING_OVERRIDE.with(|o| o.replace(Some(enabled)));
    let result = f();
    SMOOTHING_OVERRIDE.with(|o| o.set(previous));
    result
}

/// WAFTMAIL: [`RenderGlyphParams::dilation`](crate::RenderGlyphParams) of a glyph painted with
/// font smoothing off ([`set_font_smoothing`]). Level 0 is CoreGraphics' own smoothing for dark
/// text, which a bitmap context applies unless it is told not to; this value tells the
/// rasterizer to turn it off, as WebKit does for `-webkit-font-smoothing: antialiased`
/// (`CGContextSetShouldSmoothFonts(false)`). Platforms that don't dilate glyphs ignore it.
pub const NO_FONT_SMOOTHING: u8 = u8::MAX;

pub(crate) fn font_smoothing() -> bool {
    SMOOTHING_OVERRIDE.with(|o| o.get()).unwrap_or_else(|| SMOOTHING.load(Ordering::Relaxed))
}

/// A CSS length of `logical` pixels as layout takes it, in device pixels: rounded to a 1/64
/// layout unit when CSS text boxes are on, as WebKit keeps `py-[1.5px]` at 1.5px at every scale
/// (upstream rounds every length to a whole device pixel first, half toward zero, so 1.5px
/// padding was 1px at 1x and every list row's text sat half a pixel higher than WebKit's).
pub(crate) fn layout_length(logical: f32, scale_factor: f32) -> f32 {
    if css_text_boxes() && !tmp_old() {
        (logical * scale_factor * 64.0).round() / 64.0
    } else {
        crate::util::round_to_device_pixel(logical, scale_factor)
    }
}

/// `value` device pixels rounded up to a 1/64 layout unit (WebKit's `LayoutUnit::fromFloatCeil`).
pub(crate) fn ceil_to_layout_unit(value: f32) -> f32 {
    // A hair of tolerance so an exact 19.5 doesn't become 19.515625 through float noise.
    ((value * 64.0) - 1e-3).ceil() / 64.0
}

#[cfg(test)]
mod waftmail_css_text_tests {
    use super::*;

    #[test]
    fn rounds_up_to_layout_units() {
        assert_eq!(ceil_to_layout_unit(19.5), 19.5);
        assert_eq!(ceil_to_layout_unit(18.75), 18.75);
        assert_eq!(ceil_to_layout_unit(79.95508), 80.0);
        assert_eq!(ceil_to_layout_unit(37.20817), 37.21875);
        assert_eq!(ceil_to_layout_unit(0.0), 0.0);
    }
}

/// TMP-AB: temporary switch for before/after runs; removed after measuring.
pub fn tmp_old() -> bool {
    static OLD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OLD.get_or_init(|| std::env::var_os("WAFT_TMP_OLD_RENDER").is_some())
}
