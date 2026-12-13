//! The few canvas operations the scene uses, done the way WebKit's `GraphicsContextCG` does them
//! for a 2D canvas on macOS, so the same Core Graphics calls reach the same rasterizer:
//!
//! - The backing store is an 8-bit premultiplied BGRA bitmap in sRGB, flipped so y grows down.
//! - Path coordinates and gradient points pass through `float`, as WebKit's canvas keeps them;
//!   transforms stay `double`.
//! - Colours given as CSS `rgba()` strings are 8-bit, alpha included (WebKit parses them into
//!   `SRGBA<uint8_t>`), so `color` rounds alpha to 1/255.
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
    fn CGColorCreateSRGB(r: f64, g: f64, b: f64, a: f64) -> Ref;
    fn CGColorCreate(space: Ref, components: *const f64) -> Ref;
    fn CGColorCreateGenericRGB(r: f64, g: f64, b: f64, a: f64) -> Ref;
    fn CGColorRelease(color: Ref);
    fn CGContextSetFillColorWithColor(c: Ref, color: Ref);
    fn CGContextSetStrokeColorWithColor(c: Ref, color: Ref);
    fn CGContextFillRect(c: Ref, rect: CGRect);
    fn CGContextClipToRect(c: Ref, rect: CGRect);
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
    fn CGContextBeginTransparencyLayer(c: Ref, aux: Ref);
    fn CGContextEndTransparencyLayer(c: Ref);
    fn CGContextSetInterpolationQuality(c: Ref, q: i32);
    fn CGContextSetShouldSmoothFonts(c: Ref, v: bool);
    fn CGContextSetAllowsFontSmoothing(c: Ref, v: bool);
    fn CGContextSetShouldSubpixelPositionFonts(c: Ref, v: bool);
}

/// Temporary experiment switches (WAFT_INTRO_EXP="a,b").
pub(crate) fn exp(name: &str) -> bool {
    std::env::var("WAFT_INTRO_EXP").map(|v| v.split(',').any(|p| p == name)).unwrap_or(false)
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

/// A colour as WebKit parses a canvas colour string: 8-bit sRGB, alpha in 1/255 steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// `rgba(r, g, b, alpha)` as WebKit's colour parser stores it.
pub(crate) fn color(rgb: [u8; 3], alpha: f64) -> Color {
    let a = if alpha.is_nan() { 0.0 } else { (alpha.clamp(0.0, 1.0) as f32 * 255.0).round() };
    Color { r: rgb[0], g: rgb[1], b: rgb[2], a: a as u8 }
}

impl Color {
    fn components(self) -> [f64; 4] {
        [self.r as f64 / 255.0, self.g as f64 / 255.0, self.b as f64 / 255.0, self.a as f64 / 255.0]
    }

    fn cg(self) -> Owned {
        let [r, g, b, a] = self.components();
        if exp("cgcolorcreate") {
            unsafe {
                let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
                let c = CGColorCreate(space, [r, g, b, a].as_ptr());
                CGColorSpaceRelease(space);
                return Owned(c, CGColorRelease);
            }
        }
        if exp("generic") {
            return Owned(unsafe { CGColorCreateGenericRGB(r, g, b, a) }, CGColorRelease);
        }
        Owned(unsafe { CGColorCreateSRGB(r, g, b, a) }, CGColorRelease)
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

pub(crate) struct Canvas {
    ctx: Ref,
    space: Ref,
    pub width: usize,
    pub height: usize,
}

impl Canvas {
    /// A canvas drawing into `data` (premultiplied BGRA, `width * 4` per row, top row first),
    /// which must outlive it.
    pub fn new(data: &mut [u8], width: usize, height: usize) -> Option<Canvas> {
        assert!(data.len() >= width * height * 4);
        unsafe {
            let space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            let ctx = CGBitmapContextCreate(
                data.as_mut_ptr().cast(),
                width,
                height,
                8,
                width * 4,
                space,
                PREMULTIPLIED_FIRST_32_LITTLE,
            );
            if ctx.is_null() {
                CGColorSpaceRelease(space);
                return None;
            }
            // The canvas's base transform: y grows down from the top edge.
            CGContextTranslateCTM(ctx, 0.0, height as f64);
            CGContextScaleCTM(ctx, 1.0, -1.0);
            Some(Canvas { ctx, space, width, height })
        }
    }

    pub fn raw(&self) -> Ref {
        self.ctx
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
            if exp("tlayer") {
                CGContextBeginTransparencyLayer(self.ctx, std::ptr::null_mut());
                CGContextBeginPath(self.ctx);
                CGContextAddPath(self.ctx, path.0 .0);
                CGContextClip(self.ctx);
                self.paint(self.ctx, gradient, stops);
                CGContextEndTransparencyLayer(self.ctx);
                CGContextRestoreGState(self.ctx);
                return;
            }
            for (name, q) in [("interp-none", 1), ("interp-low", 2), ("interp-high", 3), ("interp-medium", 4)] {
                if exp(name) { CGContextSetInterpolationQuality(self.ctx, q); }
            }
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
                CGContextScaleCTM(lc, layer_size.width / rect.size.width, layer_size.height / rect.size.height);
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
            if exp("smooth") { CGContextSetAllowsFontSmoothing(self.ctx, true); CGContextSetShouldSmoothFonts(self.ctx, true); }
            if exp("nosmooth") { CGContextSetShouldSmoothFonts(self.ctx, false); }
            if exp("nosubpos") { CGContextSetShouldSubpixelPositionFonts(self.ctx, false); }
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
            components.extend_from_slice(&color.components().map(|v| v as f32 as f64));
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
        }
    }
}
