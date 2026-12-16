//! WAFTMAIL: where GPUI draws a glyph horizontally, as WebKit draws text on macOS.
//!
//! Self-contained (no other GPUI items), so that `scripts/test-vendor.sh` can test it on its
//! own: GPUI's own test suite needs Zed's repository, not just the published package.

/// Number of subpixel glyph variants along the X axis, the denominator of a glyph's
/// horizontal subpixel offset: variant `v` is drawn `v / SUBPIXEL_VARIANTS_X` px right of its
/// whole pixel. It is 60, the least common multiple of the 1 to 5 positions per pixel macOS
/// gives text of different sizes (see [`quantize_glyph_x`]), rather than upstream's 4.
pub const SUBPIXEL_VARIANTS_X: u8 = 60;

/// Where a glyph whose origin is at device x-coordinate `x` is drawn, as its whole
/// device pixel and its subpixel variant (in `1 / SUBPIXEL_VARIANTS_X` px), for text
/// `device_font_size` device pixels in size.
///
/// On macOS this is where WebKit (Core Graphics) draws it, measured: a glyph's position is
/// rounded down to one of `n` evenly spaced positions in its pixel, `n` being
/// `ceil(33.33 / size)` clamped to 1 to 5. Text of 12 to 16 device pixels takes thirds
/// (0, 1/3, 2/3), 16px text on a 2x display halves, and text from 33.4 device pixels
/// whole pixels; 14px text starting at x = 10.33 is drawn at 10, and at 10.34 at 10⅓. Rounded
/// to the nearest quarter as upstream GPUI does, text in a table column starting at
/// x = 129.66 was drawn a third of a pixel right of where the WebKit reader draws it.
///
/// Other platforms keep upstream's nearest quarter pixel (half toward zero) until they are
/// measured against the readers there.
pub(crate) fn quantize_glyph_x(x: f32, device_font_size: f32) -> (f32, u8) {
    let positions = if cfg!(target_os = "macos") {
        let size = device_font_size.max(f32::MIN_POSITIVE);
        ((100.0 / 3.0) / size).ceil().clamp(1.0, 5.0)
    } else {
        4.0
    };
    let quantized = if cfg!(target_os = "macos") {
        (x * positions).floor() / positions
    } else {
        round_half_toward_zero(x * positions) / positions
    };
    let whole = quantized.floor();
    let variant = ((quantized - whole) * SUBPIXEL_VARIANTS_X as f32).round();
    // A fraction a hair below 1 rounds up to a whole variant count: that is the next pixel
    if variant >= SUBPIXEL_VARIANTS_X as f32 {
        (whole + 1.0, 0)
    } else {
        (whole, variant as u8)
    }
}

/// Upstream GPUI's rounding (`util::round_half_toward_zero`), kept for other platforms
fn round_half_toward_zero(value: f32) -> f32 {
    (value.abs() - 0.5).ceil().copysign(value)
}

/// Glyph x positions against what the WebKit reader draws on macOS, measured by
/// moving a glyph 1/64px at a time.
#[cfg(all(test, target_os = "macos"))]
mod waftmail_glyph_quantization_tests {
    use super::{SUBPIXEL_VARIANTS_X, quantize_glyph_x};

    /// The variant a glyph at `10 + k/64` px is drawn at, as a fraction of a pixel
    fn phase(k: u32, size: f32) -> f32 {
        let (whole, variant) = quantize_glyph_x(10.0 + k as f32 / 64.0, size);
        whole - 10.0 + variant as f32 / SUBPIXEL_VARIANTS_X as f32
    }

    /// The 1/64px steps at which the drawn position changes
    fn changes(size: f32) -> Vec<u32> {
        (1..64).filter(|&k| phase(k, size) != phase(k - 1, size)).collect()
    }

    #[test]
    fn positions_per_pixel_follow_the_text_size() {
        assert_eq!(changes(6.0), [13, 26, 39, 52]);
        assert_eq!(changes(8.3), [13, 26, 39, 52]);
        assert_eq!(changes(8.4), [16, 32, 48]);
        assert_eq!(changes(11.1), [16, 32, 48]);
        assert_eq!(changes(11.2), [22, 43]);
        assert_eq!(changes(16.0), [22, 43]);
        assert_eq!(changes(16.6), [22, 43]);
        assert_eq!(changes(16.7), [32]);
        assert_eq!(changes(33.2), [32]);
        assert!(changes(33.4).is_empty());
        assert!(changes(64.0).is_empty());
    }

    #[test]
    fn positions_round_down() {
        assert_eq!(phase(21, 16.0), 0.0);
        assert_eq!(phase(22, 16.0), 1.0 / 3.0);
        assert_eq!(phase(63, 16.0), 2.0 / 3.0);
        assert_eq!(phase(64, 16.0), 1.0);
        // Whole pixels to the left of 0 are floored, not truncated
        assert_eq!(quantize_glyph_x(-0.2, 16.0), (-1.0, 40));
        // A fraction a hair below 1 is the next pixel, not variant 60
        assert_eq!(quantize_glyph_x(9.999_999, 64.0), (9.0, 0));
    }
}
