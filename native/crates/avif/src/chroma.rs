//! Detect the local ImageIO treatment of unspecified 8-bit 4:2:0 chroma.
//! ImageIO sees one constant, synthetic edge per decoder process. It never
//! receives any part of the attachment. A missing decoder or an unfamiliar
//! reconstruction leaves the reader on its normal co-sited fallback.

use super::Siting;
use std::ffi::c_void;
use std::ptr::null;
use std::sync::OnceLock;

// Recreate with a 64 × 64 opaque sRGB PNG. Set the top-left 32 × 32 pixels
// to RGB(136,140,40), the rest to RGB(136,106,216), then run on macOS:
// sips -s format avif -s formatOptions 90 edge.png --out chroma-edge.avif
// The colours have nearly equal BT.601 luma and a sharp blue transition.
const EDGE: &[u8] = include_bytes!("chroma-edge.avif");
const SIDE: usize = 64;

pub(super) fn system_siting() -> Option<Siting> {
    static SITING: OnceLock<Option<Siting>> = OnceLock::new();
    *SITING.get_or_init(probe)
}

// Samples at offsets -2, -1, 0 and +1 from a block boundary. A co-sited
// reconstruction has one half-step, a centred one two quarter-steps.
fn classify(x: [u8; 4], y: [u8; 4]) -> Option<Siting> {
    let matches = |[lo, a, b, hi]: [u8; 4], first: i32, second: i32| {
        let span = i32::from(hi) - i32::from(lo);
        let near = |v: u8, quarters: i32| {
            let delta = i32::from(v) - i32::from(lo);
            (4 * delta - quarters * span).abs() * 2 < span
        };
        span >= 80 && near(a, first) && near(b, second)
    };
    if matches(x, 0, 4) && matches(y, 0, 4) {
        Some(Siting::Nearest)
    } else if matches(x, 1, 3) && matches(y, 1, 3) {
        Some(Siting::Center)
    } else if matches(x, 2, 4) && matches(y, 1, 3) {
        Some(Siting::Left)
    } else if matches(x, 2, 4) && matches(y, 2, 4) {
        Some(Siting::TopLeft)
    } else {
        None
    }
}

fn probe() -> Option<Siting> {
    let mut rgba = [0u8; SIDE * SIDE * 4];
    // SAFETY: every input pointer refers to the constant above or the live
    // RGBA buffer. Each Create result is checked and released after last use.
    unsafe {
        let data = CFDataCreate(null(), EDGE.as_ptr(), EDGE.len() as isize);
        if data.is_null() {
            return None;
        }
        let source = CGImageSourceCreateWithData(data, null());
        CFRelease(data);
        if source.is_null() {
            return None;
        }
        let image = CGImageSourceCreateImageAtIndex(source, 0, null());
        CFRelease(source);
        if image.is_null() {
            return None;
        }
        let space = CGColorSpaceCreateDeviceRGB();
        if space.is_null() {
            CGImageRelease(image);
            return None;
        }
        // kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big
        let context = CGBitmapContextCreate(rgba.as_mut_ptr().cast(), SIDE, SIDE, 8, SIDE * 4, space, 1 | (4 << 12));
        CGColorSpaceRelease(space);
        if !context.is_null() {
            CGContextDrawImage(context, Rect(0., 0., SIDE as f64, SIDE as f64), image);
            CGContextRelease(context);
        }
        CGImageRelease(image);
        if context.is_null() {
            return None;
        }
    }
    let blue = |x: usize, y: usize| rgba[(y * SIDE + x) * 4 + 2];
    let flipped = blue(16, 16) > blue(16, 47);
    let row = |y| if flipped { SIDE - 1 - y } else { y };
    let positions = [30, 31, 32, 33];
    let x = positions.map(|x| blue(x, row(16)));
    let y = positions.map(|y| blue(16, row(y)));
    #[cfg(test)]
    eprintln!("ImageIO synthetic chroma edge across {x:?}, down {y:?}");
    classify(x, y)
}

type Ref = *const c_void;
#[repr(C)]
struct Rect(f64, f64, f64, f64);

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataCreate(allocator: Ref, bytes: *const u8, length: isize) -> Ref;
    fn CFRelease(object: Ref);
}
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: Ref, options: Ref) -> Ref;
    fn CGImageSourceCreateImageAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGImageRelease(image: Ref);
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGColorSpaceRelease(space: Ref);
    fn CGBitmapContextCreate(data: *mut c_void, width: usize, height: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
    fn CGContextDrawImage(context: Ref, rect: Rect, image: Ref);
    fn CGContextRelease(context: Ref);
}

#[test]
fn detects_chroma_reconstruction_and_rejects_unfamiliar_edges() {
    let nearest = [40, 40, 216, 216];
    let centered = [40, 84, 172, 216];
    let cosited = [40, 128, 216, 216];
    assert_eq!(classify(nearest, nearest), Some(Siting::Nearest));
    assert_eq!(classify(centered, centered), Some(Siting::Center));
    assert_eq!(classify(cosited, centered), Some(Siting::Left));
    assert_eq!(classify(cosited, cosited), Some(Siting::TopLeft));
    assert_eq!(classify([0; 4], [0; 4]), None);
    assert_eq!(classify(nearest, [40, 140, 145, 216]), None);
    // Diagnostic for new OS releases. The integration test compares all
    // decoded channels against sips even if the probe uses its fallback.
    eprintln!("ImageIO reconstruction: {:?}", system_siting());
}
