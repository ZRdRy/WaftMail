//! The few canvas operations the scene uses, done the way WebKit's `GraphicsContextCG` does them
//! for a 2D canvas on macOS, so the same Core Graphics calls reach the same rasterizer:
//!
//! - The backing store is an 8-bit premultiplied BGRA bitmap in sRGB, flipped so y grows down.
//! - Path coordinates and gradient points pass through `float`, as WebKit's canvas keeps them;
//!   transforms stay `double`.
//! - Colours given as CSS `rgba()` strings are 8-bit, alpha included, read the way WebKit's
//!   CSS fast path reads them (`css_alpha`).
//! - A gradient fill clips to the path and paints a `CGGradient` (unpremultiplied sRGB stops,
//!   extended past both ends); a gradient stroke clips to the stroked outline first.
//! - A gradient fill with a shadow is drawn into a `CGLayer` the size of the path's bounds in
//!   device pixels and that layer is drawn with the shadow, as `GraphicsContextCG::fillPath`
//!   does, at full opacity whatever `globalAlpha` is (as WebKit draws it, measured).
//! - Shadows ignore the transform (canvas shadows are in device pixels): offset y is negated
//!   for Core Graphics' upward base space, nudged by 1/128 as WebKit does, and the blur is the
//!   canvas `shadowBlur` as is (WebKit's legacy radius mode).

use core_graphics::geometry::{CGAffineTransform, CGPoint, CGRect, CGSize};
use std::ffi::c_void;

pub(crate) type Ref = *mut c_void;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGColorSpaceSRGB: Ref;
    fn CGColorSpaceCreateWithName(name: Ref) -> Ref;
    fn CGColorSpaceRelease(space: Ref);
    fn CGBitmapContextCreate(data: *mut c_void, width: usize, height: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
    fn CGContextRelease(c: Ref);
    fn CGContextSaveGState(c: Ref);
    fn CGContextRestoreGState(c: Ref);
    fn CGContextConcatCTM(c: Ref, t: CGAffineTransform);
    fn CGContextTranslateCTM(c: Ref, x: f64, y: f64);
    fn CGContextScaleCTM(c: Ref, x: f64, y: f64);
    fn CGContextGetCTM(c: Ref) -> CGAffineTransform;
    fn CGContextSetAlpha(c: Ref, alpha: f64);
    fn CGContextSetBlendMode(c: Ref, mode: i32);
    // Not `CGColorCreateSRGB`, which is macOS 10.15's: with the sRGB space it makes the same colour.
    fn CGColorCreate(space: Ref, components: *const f64) -> Ref;
    fn CGColorRelease(color: Ref);
    fn CGContextSetFillColorWithColor(c: Ref, color: Ref);
    fn CGContextSetStrokeColorWithColor(c: Ref, color: Ref);
    fn CGContextFillRect(c: Ref, rect: CGRect);
    fn CGContextClipToRect(c: Ref, rect: CGRect);
    fn CGContextClearRect(c: Ref, rect: CGRect);
    fn CGContextBeginPath(c: Ref);
    fn CGContextAddPath(c: Ref, path: Ref);
    fn CGContextFillPath(c: Ref);
    fn CGContextStrokePath(c: Ref);
    fn CGContextClip(c: Ref);
    fn CGContextReplacePathWithStrokedPath(c: Ref);
    fn CGContextSetLineWidth(c: Ref, width: f64);
    fn CGContextSetLineCap(c: Ref, cap: i32);
    fn CGContextSetLineJoin(c: Ref, join: i32);
    fn CGContextSetShadowWithColor(c: Ref, offset: CGSize, blur: f64, color: Ref);
    fn CGPathCreateMutable() -> Ref;
    fn CGPathRelease(path: Ref);
    fn CGPathMoveToPoint(path: Ref, m: *const CGAffineTransform, x: f64, y: f64);
    fn CGPathAddLineToPoint(path: Ref, m: *const CGAffineTransform, x: f64, y: f64);
    fn CGPathAddArcToPoint(path: Ref, m: *const CGAffineTransform, x1: f64, y1: f64, x2: f64, y2: f64, r: f64);
    fn CGPathAddArc(path: Ref, m: *const CGAffineTransform, x: f64, y: f64, r: f64, start: f64, end: f64, clockwise: bool);
    fn CGPathCloseSubpath(path: Ref);
    fn CGPathGetBoundingBox(path: Ref) -> CGRect;
    fn CGGradientCreateWithColorComponents(space: Ref, components: *const f64, locations: *const f64, count: usize) -> Ref;
    fn CGGradientRelease(gradient: Ref);
    fn CGContextDrawLinearGradient(c: Ref, g: Ref, start: CGPoint, end: CGPoint, options: u32);
    fn CGContextDrawRadialGradient(c: Ref, g: Ref, sc: CGPoint, sr: f64, ec: CGPoint, er: f64, options: u32);
    fn CGLayerCreateWithContext(c: Ref, size: CGSize, aux: Ref) -> Ref;
    fn CGLayerGetContext(layer: Ref) -> Ref;
    fn CGLayerRelease(layer: Ref);
    fn CGContextDrawLayerInRect(c: Ref, rect: CGRect, layer: Ref);
    fn CGContextSetTextMatrix(c: Ref, t: CGAffineTransform);
    fn CGContextSetTextPosition(c: Ref, x: f64, y: f64);
    fn CGContextSetShouldSubpixelQuantizeFonts(c: Ref, v: bool);
}

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontDrawGlyphs(font: Ref, glyphs: *const u16, positions: *const CGPoint, count: usize, c: Ref);
}

const PREMULTIPLIED_FIRST_32_LITTLE: u32 = 2 | (2 << 12);
const BLEND_NORMAL: i32 = 0;
const BLEND_DESTINATION_OUT: i32 = 23;
const CAP_ROUND: i32 = 1;
const JOIN_ROUND: i32 = 1;
const EXTEND_BOTH: u32 = 1 | 2;

/// WebKit keeps canvas path points and gradient points as `float`.
#[inline]
fn fl(v: f64) -> f64 {
    v as f32 as f64
}

/// A colour as WebKit keeps a canvas colour string: 8-bit sRGB channels and an 8-bit alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// The colour of the string `rgba(r, g, b, ${alpha})`, which is how the scene writes them.
pub(crate) fn color(rgb: [u8; 3], alpha: f64) -> Color {
    Color { r: rgb[0], g: rgb[1], b: rgb[2], a: css_alpha(alpha) }
}

/// The 8-bit alpha WebKit's CSS fast path (`CSSParserFastPaths::parseAlphaValue`) gives the
/// alpha in `rgba(…, ${alpha})`: JavaScript writes the number in its shortest form; one
/// decimal ("0.3") is looked up in a table of rounded tenths; anything else is read with at most
/// six decimals (the rest is cut, not rounded) and rounded as `lround(float(alpha) * 255.0f)`.
/// So `0.2294118` is 58 where rounding the number itself would give 59; checked against WebKit
/// for 2,193 alphas (`intro-webkit --probe`).
pub(crate) fn css_alpha(alpha: f64) -> u8 {
    const TENTHS: [u8; 10] = [0, 26, 51, 77, 102, 128, 153, 179, 204, 230];
    if alpha.is_nan() || alpha <= 0.0 {
        // "-0.5" is clamped to 0; NaN makes the string invalid, which the scene never writes.
        return 0;
    }
    if alpha >= 1.0 {
        return 255;
    }
    if alpha < 1e-6 {
        // JavaScript writes these with an exponent, which the full parser reads exactly.
        return 0;
    }
    // Rust's `Display` writes the same shortest round-trip digits as JavaScript, without an
    // exponent in this range.
    let mut buf = [0u8; 40];
    let len = {
        use std::io::Write;
        let mut cursor = std::io::Cursor::new(&mut buf[..]);
        let _ = write!(cursor, "{alpha}");
        cursor.position() as usize
    };
    let text = &buf[..len];
    let Some(digits) = text.strip_prefix(b"0.") else { return 0 };
    if let [d] = digits {
        return TENTHS[(d - b'0') as usize];
    }
    let (mut fraction, mut scale) = (0.0f64, 1.0f64);
    for &d in digits.iter().take(6) {
        fraction = fraction * 10.0 + (d - b'0') as f64;
        scale *= 10.0;
    }
    let value = (fraction / scale) as f32;
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

impl Color {
    /// The channels as 0–1, converted in `float` as WebKit converts them.
    fn components(self) -> [f64; 4] {
        [self.r, self.g, self.b, self.a].map(|v| (v as f32 / 255.0) as f64)
    }

    fn cg(self) -> Owned {
        let components = self.components();
        unsafe {
            let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            let color = CGColorCreate(space, components.as_ptr());
            CGColorSpaceRelease(space);
            Owned(color, CGColorRelease)
        }
    }
}

/// A Core Graphics object released when dropped.
struct Owned(Ref, unsafe extern "C" fn(Ref));

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1)(self.0) }
        }
    }
}

/// A canvas path, in user space (points rounded to `float`).
pub(crate) struct Path(Owned);

impl Path {
    pub fn new() -> Self {
        Path(Owned(unsafe { CGPathCreateMutable() }, CGPathRelease))
    }
    pub fn move_to(&mut self, x: f64, y: f64) {
        unsafe { CGPathMoveToPoint(self.0 .0, std::ptr::null(), fl(x), fl(y)) }
    }
    pub fn line_to(&mut self, x: f64, y: f64) {
        unsafe { CGPathAddLineToPoint(self.0 .0, std::ptr::null(), fl(x), fl(y)) }
    }
    /// `arcTo`, which Core Graphics implements with the canvas's own semantics.
    pub fn arc_to(&mut self, x1: f64, y1: f64, x2: f64, y2: f64, r: f64) {
        unsafe { CGPathAddArcToPoint(self.0 .0, std::ptr::null(), fl(x1), fl(y1), fl(x2), fl(y2), fl(r)) }
    }
    /// A whole circle, as `arc(x, y, r, 0, 2π)`.
    pub fn circle(&mut self, x: f64, y: f64, r: f64) {
        let full = std::f64::consts::TAU as f32 as f64;
        unsafe { CGPathAddArc(self.0 .0, std::ptr::null(), fl(x), fl(y), fl(r), 0.0, full, false) }
    }
    pub fn close(&mut self) {
        unsafe { CGPathCloseSubpath(self.0 .0) }
    }
    fn bounds(&self) -> CGRect {
        unsafe { CGPathGetBoundingBox(self.0 .0) }
    }
}

/// A gradient's colour stops (offset, colour), as `addColorStop` gives them.
pub(crate) type Stops<'a> = &'a [(f64, Color)];

pub(crate) enum Gradient {
    Linear { x0: f64, y0: f64, x1: f64, y1: f64 },
    Radial { x0: f64, y0: f64, r0: f64, x1: f64, y1: f64, r1: f64 },
}

/// A drop shadow in device pixels, as the canvas's `shadow*` attributes give it.
pub(crate) struct Shadow {
    pub offset_x: f64,
    pub offset_y: f64,
    pub blur: f64,
    pub color: Color,
}

/// A drawing surface the size of the canvas, kept from frame to frame.
pub(crate) struct Canvas {
    ctx: Ref,
    space: Ref,
    /// The IOSurface drawn into; null when drawing into `pixels` instead.
    surface: Ref,
    pixels: Vec<u8>,
    width: usize,
    height: usize,
}

#[link(name = "IOSurface", kind = "framework")]
unsafe extern "C" {
    static kIOSurfaceWidth: Ref;
    static kIOSurfaceHeight: Ref;
    static kIOSurfaceBytesPerElement: Ref;
    static kIOSurfaceBytesPerRow: Ref;
    static kIOSurfacePixelFormat: Ref;
    fn IOSurfaceCreate(properties: Ref) -> Ref;
    fn IOSurfaceLock(surface: Ref, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceUnlock(surface: Ref, options: u32, seed: *mut u32) -> i32;
    fn IOSurfaceGetBaseAddress(surface: Ref) -> *mut c_void;
    fn IOSurfaceGetBytesPerRow(surface: Ref) -> usize;
    fn IOSurfaceAlignProperty(property: Ref, value: usize) -> usize;
}

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    fn CFRelease(object: Ref);
    fn CGContextFlush(c: Ref);
}

type IOSurfaceContextCreate = unsafe extern "C" fn(Ref, usize, usize, usize, usize, Ref, u32) -> Ref;

/// `CGIOSurfaceContextCreate`, the Core Graphics call WebKit draws an accelerated canvas with
/// (`ImageBufferIOSurfaceBackend`), if this system has it.
fn iosurface_context_create() -> Option<IOSurfaceContextCreate> {
    static CREATE: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let f = *CREATE.get_or_init(|| unsafe { dlsym(-2isize as *mut c_void, c"CGIOSurfaceContextCreate".as_ptr()) as usize });
    (f != 0).then(|| unsafe { std::mem::transmute::<usize, IOSurfaceContextCreate>(f) })
}

/// A BGRA IOSurface of `width` by `height`. Rows are padded as IOSurface wants them (Core
/// Graphics' Metal path aborts on a row that isn't 16-byte aligned, e.g. 201 pixels wide).
unsafe fn create_surface(width: usize, height: usize) -> Ref {
    use core_foundation::base::TCFType;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    let key = |k: Ref| unsafe { CFString::wrap_under_get_rule(k as _) };
    let props = unsafe {
        CFDictionary::from_CFType_pairs(&[
            (key(kIOSurfaceWidth), CFNumber::from(width as i64)),
            (key(kIOSurfaceHeight), CFNumber::from(height as i64)),
            (key(kIOSurfaceBytesPerElement), CFNumber::from(4i64)),
            (key(kIOSurfaceBytesPerRow), CFNumber::from(IOSurfaceAlignProperty(kIOSurfaceBytesPerRow, width * 4) as i64)),
            (key(kIOSurfacePixelFormat), CFNumber::from(0x4247_5241i64)), // 'BGRA'
        ])
    };
    unsafe { IOSurfaceCreate(props.as_concrete_TypeRef() as Ref) }
}

impl Canvas {
    /// A transparent canvas of `width` by `height` pixels, y growing down.
    ///
    /// It draws into an IOSurface, as WebKit's accelerated canvas does: Core Graphics blends
    /// into an IOSurface context with more precision than into a plain bitmap context (a fill
    /// of `rgba(232, 240, 255, 10/255)` over `rgb(8, 20, 59)` gives 29 green there, 28 in a
    /// bitmap), and only the IOSurface context matches WebKit. Where that context can't be made
    /// it draws into a bitmap context, a level or two off in faint, layered fills.
    pub fn new(width: usize, height: usize) -> Option<Canvas> {
        if width == 0 || height == 0 {
            return None;
        }
        unsafe {
            let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            let mut surface: Ref = std::ptr::null_mut();
            let mut ctx: Ref = std::ptr::null_mut();
            let mut pixels = Vec::new();
            if let Some(create) = iosurface_context_create() {
                surface = create_surface(width, height);
                if !surface.is_null() {
                    // (surface, width, height, bits per component, bits per pixel, space, info)
                    ctx = create(surface, width, height, 8, 32, space, PREMULTIPLIED_FIRST_32_LITTLE);
                    if ctx.is_null() {
                        CFRelease(surface);
                        surface = std::ptr::null_mut();
                    }
                }
            }
            if ctx.is_null() {
                pixels = vec![0u8; width * height * 4];
                ctx = CGBitmapContextCreate(
                    pixels.as_mut_ptr().cast(),
                    width,
                    height,
                    8,
                    width * 4,
                    space,
                    PREMULTIPLIED_FIRST_32_LITTLE,
                );
            }
            if ctx.is_null() {
                CGColorSpaceRelease(space);
                return None;
            }
            // The canvas's base transform: y grows down from the top edge.
            CGContextTranslateCTM(ctx, 0.0, height as f64);
            CGContextScaleCTM(ctx, 1.0, -1.0);
            Some(Canvas { ctx, space, surface, pixels, width, height })
        }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Starts a frame: everything transparent, the drawing state as new.
    pub fn begin(&self) {
        unsafe {
            CGContextSaveGState(self.ctx);
            CGContextClearRect(self.ctx, CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(self.width as f64, self.height as f64)));
        }
    }

    /// Ends the frame begun with `begin` and copies its pixels (premultiplied BGRA, `width * 4`
    /// per row, top row first) into `out`.
    pub fn finish(&self, out: &mut [u8]) {
        let row = self.width * 4;
        assert!(out.len() >= row * self.height);
        unsafe {
            CGContextRestoreGState(self.ctx);
            CGContextFlush(self.ctx);
            if self.surface.is_null() {
                out[..row * self.height].copy_from_slice(&self.pixels[..row * self.height]);
                return;
            }
            IOSurfaceLock(self.surface, 1, std::ptr::null_mut());
            let base = IOSurfaceGetBaseAddress(self.surface) as *const u8;
            let stride = IOSurfaceGetBytesPerRow(self.surface);
            if stride == row {
                std::ptr::copy_nonoverlapping(base, out.as_mut_ptr(), row * self.height);
            } else {
                for y in 0..self.height {
                    std::ptr::copy_nonoverlapping(base.add(y * stride), out.as_mut_ptr().add(y * row), row);
                }
            }
            IOSurfaceUnlock(self.surface, 1, std::ptr::null_mut());
        }
    }

    pub fn save(&self) {
        unsafe { CGContextSaveGState(self.ctx) }
    }
    pub fn restore(&self) {
        unsafe { CGContextRestoreGState(self.ctx) }
    }
    /// `ctx.transform(a, b, c, d, e, f)` (also `setTransform` from the base transform).
    pub fn transform(&self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) {
        unsafe { CGContextConcatCTM(self.ctx, CGAffineTransform { a, b, c, d, tx: e, ty: f }) }
    }
    pub fn translate(&self, x: f64, y: f64) {
        self.transform(1.0, 0.0, 0.0, 1.0, x, y);
    }
    /// `ctx.rotate(angle)`: WebKit's `AffineTransform::rotateRadians`.
    pub fn rotate(&self, angle: f64) {
        let (s, c) = angle.sin_cos();
        self.transform(c, s, -s, c, 0.0, 0.0);
    }
    pub fn scale(&self, x: f64, y: f64) {
        self.transform(x, 0.0, 0.0, y, 0.0, 0.0);
    }
    pub fn set_global_alpha(&self, alpha: f64) {
        unsafe { CGContextSetAlpha(self.ctx, alpha as f32 as f64) }
    }
    /// `globalCompositeOperation`: "source-over" or "destination-out".
    pub fn set_destination_out(&self, on: bool) {
        unsafe { CGContextSetBlendMode(self.ctx, if on { BLEND_DESTINATION_OUT } else { BLEND_NORMAL }) }
    }
    /// `lineCap = lineJoin = "round"`.
    pub fn set_round_lines(&self) {
        unsafe {
            CGContextSetLineCap(self.ctx, CAP_ROUND);
            CGContextSetLineJoin(self.ctx, JOIN_ROUND);
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect::new(&CGPoint::new(fl(x), fl(y)), &CGSize::new(fl(w), fl(h)))
    }

    /// `fillRect` with a solid colour.
    pub fn fill_rect(&self, x: f64, y: f64, w: f64, h: f64, color: Color) {
        let c = color.cg();
        unsafe {
            CGContextSetFillColorWithColor(self.ctx, c.0);
            CGContextFillRect(self.ctx, Self::rect(x, y, w, h));
        }
    }

    /// `fillRect` with a gradient: clipped to the rectangle, the gradient painted.
    pub fn fill_rect_gradient(&self, x: f64, y: f64, w: f64, h: f64, gradient: &Gradient, stops: Stops) {
        unsafe {
            CGContextSaveGState(self.ctx);
            CGContextClipToRect(self.ctx, Self::rect(x, y, w, h));
            self.paint(self.ctx, gradient, stops);
            CGContextRestoreGState(self.ctx);
        }
    }

    /// `fill()` with a solid colour (non-zero winding).
    pub fn fill_path(&self, path: &Path, color: Color) {
        let c = color.cg();
        unsafe {
            CGContextSetFillColorWithColor(self.ctx, c.0);
            CGContextBeginPath(self.ctx);
            CGContextAddPath(self.ctx, path.0 .0);
            CGContextFillPath(self.ctx);
        }
    }

    /// `fill()` with a gradient, and optionally a shadow (`GraphicsContextCG::fillPath`).
    pub fn fill_path_gradient(&self, path: &Path, gradient: &Gradient, stops: Stops, shadow: Option<&Shadow>) {
        unsafe {
            let Some(shadow) = shadow else {
                CGContextBeginPath(self.ctx);
                CGContextAddPath(self.ctx, path.0 .0);
                CGContextSaveGState(self.ctx);
                CGContextClip(self.ctx);
                self.paint(self.ctx, gradient, stops);
                CGContextRestoreGState(self.ctx);
                return;
            };
            CGContextSaveGState(self.ctx);
            self.apply_shadow(shadow);
            // The gradient is drawn into a layer as large as the path's bounds are in device
            // pixels, and the layer is drawn over those bounds, casting the shadow.
            let rect = path.bounds();
            let m = CGContextGetCTM(self.ctx);
            let layer_size = CGSize::new(
                fl(rect.size.width * (m.a * m.a + m.b * m.b).sqrt()),
                fl(rect.size.height * (m.c * m.c + m.d * m.d).sqrt()),
            );
            let layer = Owned(CGLayerCreateWithContext(self.ctx, layer_size, std::ptr::null_mut()), CGLayerRelease);
            if !layer.0.is_null() {
                let lc = CGLayerGetContext(layer.0);
                // `layerSize.width() / rect.width()`, in `float`.
                let ratio = |a: f64, b: f64| (a as f32 / b as f32) as f64;
                CGContextScaleCTM(lc, ratio(layer_size.width, rect.size.width), ratio(layer_size.height, rect.size.height));
                CGContextTranslateCTM(lc, -rect.origin.x, -rect.origin.y);
                CGContextAddPath(lc, path.0 .0);
                CGContextClip(lc);
                self.paint(lc, gradient, stops);
                // WebKit draws this layer, and so the shadow it casts, at full opacity whatever
                // the canvas's `globalAlpha` (measured: while the letter fades out its body and
                // shadow stay opaque and only the flap and fold fade).
                CGContextSetAlpha(self.ctx, 1.0);
                CGContextDrawLayerInRect(self.ctx, rect, layer.0);
            }
            CGContextRestoreGState(self.ctx);
        }
    }

    /// `stroke()` with a solid colour, at `lineWidth` = `width`.
    pub fn stroke_path(&self, path: &Path, color: Color, width: f64) {
        let c = color.cg();
        unsafe {
            CGContextSetStrokeColorWithColor(self.ctx, c.0);
            CGContextSetLineWidth(self.ctx, fl(width));
            CGContextBeginPath(self.ctx);
            CGContextAddPath(self.ctx, path.0 .0);
            CGContextStrokePath(self.ctx);
        }
    }

    /// `stroke()` with a gradient: the stroked outline becomes the clip and the gradient is
    /// painted through it (`GraphicsContextCG::strokePath`).
    pub fn stroke_path_gradient(&self, path: &Path, gradient: &Gradient, stops: Stops, width: f64) {
        unsafe {
            CGContextSetLineWidth(self.ctx, fl(width));
            CGContextBeginPath(self.ctx);
            CGContextAddPath(self.ctx, path.0 .0);
            CGContextSaveGState(self.ctx);
            CGContextReplacePathWithStrokedPath(self.ctx);
            CGContextClip(self.ctx);
            self.paint(self.ctx, gradient, stops);
            CGContextRestoreGState(self.ctx);
        }
    }

    /// `clip()` (non-zero winding).
    pub fn clip(&self, path: &Path) {
        unsafe {
            CGContextBeginPath(self.ctx);
            CGContextAddPath(self.ctx, path.0 .0);
            CGContextClip(self.ctx);
        }
    }

    /// Draws glyphs whose origins are `positions` (in the font's text space, y up) from the
    /// pen position (x, y), in `color`, as `GraphicsContextCG::drawGlyphs` does.
    pub fn draw_glyphs(&self, font: Ref, glyphs: &[u16], positions: &[CGPoint], x: f64, y: f64, color: Color) {
        if glyphs.is_empty() {
            return;
        }
        let c = color.cg();
        unsafe {
            CGContextSetFillColorWithColor(self.ctx, c.0);
            // WebKit's glyphs are quantized to fractions of a device pixel only where the
            // transform keeps text upright and unskewed (the tagline); the leaning wordmark is
            // drawn at its exact positions.
            let m = CGContextGetCTM(self.ctx);
            CGContextSetShouldSubpixelQuantizeFonts(self.ctx, m.b == 0.0 && m.c == 0.0);
            CGContextSetTextMatrix(self.ctx, CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: -1.0, tx: 0.0, ty: 0.0 });
            CGContextSetTextPosition(self.ctx, fl(x), fl(y));
            CTFontDrawGlyphs(font, glyphs.as_ptr(), positions.as_ptr(), glyphs.len(), self.ctx);
        }
    }

    unsafe fn apply_shadow(&self, shadow: &Shadow) {
        // Work around <rdar://problem/5539388> as WebKit does, so offsets truncate to the
        // intended whole pixel.
        let nudge = |v: f64| if v > 0.0 { v + 1.0 / 128.0 } else if v < 0.0 { v - 1.0 / 128.0 } else { v };
        let c = shadow.color.cg();
        let offset = CGSize::new(nudge(fl(shadow.offset_x)), nudge(-fl(shadow.offset_y)));
        unsafe { CGContextSetShadowWithColor(self.ctx, offset, fl(shadow.blur).min(1000.0), c.0) };
    }

    unsafe fn paint(&self, ctx: Ref, gradient: &Gradient, stops: Stops) {
        let mut components = Vec::with_capacity(stops.len() * 4);
        let mut locations = Vec::with_capacity(stops.len());
        for &(offset, color) in stops {
            components.extend_from_slice(&color.components());
            locations.push(offset as f32 as f64);
        }
        let g = Owned(
            unsafe { CGGradientCreateWithColorComponents(self.space, components.as_ptr(), locations.as_ptr(), stops.len()) },
            CGGradientRelease,
        );
        match *gradient {
            Gradient::Linear { x0, y0, x1, y1 } => unsafe {
                CGContextDrawLinearGradient(ctx, g.0, CGPoint::new(fl(x0), fl(y0)), CGPoint::new(fl(x1), fl(y1)), EXTEND_BOTH)
            },
            Gradient::Radial { x0, y0, r0, x1, y1, r1 } => unsafe {
                CGContextDrawRadialGradient(
                    ctx,
                    g.0,
                    CGPoint::new(fl(x0), fl(y0)),
                    fl(r0),
                    CGPoint::new(fl(x1), fl(y1)),
                    fl(r1),
                    EXTEND_BOTH,
                )
            },
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            CGContextRelease(self.ctx);
            CGColorSpaceRelease(self.space);
            if !self.surface.is_null() {
                CFRelease(self.surface);
            }
        }
    }
}
