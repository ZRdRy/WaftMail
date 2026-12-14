//! A glyph's bitmap holds all of its ink: the raster bounds the text system gives a glyph
//! (`glyph_raster_bounds`) contain everything CoreText draws for it at that size. See "Glyph
//! bounds at the drawn size" under gpui_platform_apple in vendor/WAFTMAIL-PATCHES.md: the
//! bounds were measured in the font at the size it was loaded at, where San Francisco has
//! other outlines (its optical-size axis follows the size), and a bold "r" at 29px on a 2x
//! display lost the first column of its stem.
//!
//! Each glyph is drawn twice by the text system itself: into its own bounds, and into those
//! bounds with a wide margin. The two drawings are the same pixels (the glyph keeps its place
//! relative to the bitmap's origin), so any ink the first lacks fell outside its bounds.
#![cfg(target_os = "macos")]

use gpui::{
    font, point, px, DevicePixels, FontStyle, FontWeight, GlyphId, PlatformTextSystem,
    RenderGlyphParams, NO_FONT_SMOOTHING,
};
use gpui_platform_apple::AppleTextSystem;

/// Letters whose ink starts at a stem (r m n p l), or that reach out of their advance (italic
/// and bold f, j, g, y, the quote), at sizes on both sides of the 17pt where San Francisco's
/// optical size starts to follow the size.
const TEXT: &str = "rmnpl’fjgyWQ";
const SIZES: [f32; 8] = [12., 17., 18., 24., 29., 32., 48., 64.];
const SCALES: [f32; 2] = [1., 2.];
/// Variant 0 and a third of a pixel (`SUBPIXEL_VARIANTS_X` is 60).
const VARIANTS: [u8; 2] = [0, 20];

/// The sum of a grayscale bitmap's coverage
fn ink(bytes: &[u8]) -> u64 {
    bytes.iter().map(|&b| b as u64).sum()
}

#[test]
fn glyph_bitmaps_hold_all_their_ink() {
    let text_system = AppleTextSystem::new();
    let faces = [
        (FontWeight::NORMAL, FontStyle::Normal),
        (FontWeight::BOLD, FontStyle::Normal),
        (FontWeight::NORMAL, FontStyle::Italic),
        (FontWeight::BOLD, FontStyle::Italic),
    ];
    let mut checked = 0;
    let mut cut = Vec::new();
    for (weight, style) in faces {
        let mut descriptor = font(".SystemUIFont");
        descriptor.weight = weight;
        descriptor.style = style;
        let font_id = text_system.font_id(&descriptor).expect("the system UI font");
        for ch in TEXT.chars() {
            let glyph_id: GlyphId = text_system.glyph_for_char(font_id, ch).expect("a glyph");
            for size in SIZES {
                for scale in SCALES {
                    for variant in VARIANTS {
                        let params = RenderGlyphParams {
                            font_id,
                            glyph_id,
                            font_size: px(size),
                            subpixel_variant: point(variant, 0),
                            scale_factor: scale,
                            is_emoji: false,
                            subpixel_rendering: false,
                            dilation: NO_FONT_SMOOTHING,
                        };
                        let bounds = text_system.glyph_raster_bounds(&params).expect("bounds");
                        let (_, tight) = text_system.rasterize_glyph(&params, bounds).expect("bitmap");
                        let wide_bounds = bounds.dilate(DevicePixels((size * scale) as i32));
                        let (_, wide) =
                            text_system.rasterize_glyph(&params, wide_bounds).expect("bitmap");
                        let (inside, all) = (ink(&tight), ink(&wide));
                        assert!(all > 0, "{ch:?} {weight:?} {style:?} at {size}px x{scale} draws nothing");
                        if inside != all {
                            cut.push(format!(
                                "{ch:?} {weight:?} {style:?} at {size}px x{scale}, variant {variant}: \
                                 {:.2}% of the ink outside its bounds {bounds:?}",
                                100.0 * (all - inside) as f64 / all as f64
                            ));
                        }
                        checked += 1;
                    }
                }
            }
        }
    }
    assert!(cut.is_empty(), "{} of {checked} glyph bitmaps cut off ink:\n{}", cut.len(), cut.join("\n"));
}
