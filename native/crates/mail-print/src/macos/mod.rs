//! macOS: the PDF drawn with Quartz (a CoreGraphics PDF context, CoreText for the text), its
//! page count, the system's page setup and its print panel.

mod fonts;
mod sys;

use std::collections::HashMap;
use std::ffi::CString;
use std::path::Path;
use std::sync::Arc;

use core_foundation::attributed_string::CFMutableAttributedString;
use core_foundation::base::{CFRange, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_foundation::url::CFURL;
use core_graphics::base::{
    kCGBitmapByteOrder32Big, kCGBitmapByteOrder32Little, kCGImageAlphaFirst, kCGImageAlphaLast, kCGImageAlphaNone,
    kCGImageAlphaPremultipliedFirst, kCGImageAlphaPremultipliedLast, kCGRenderingIntentDefault, CGFloat,
};
use core_graphics::color::CGColor;
use core_graphics::color_space::{kCGColorSpaceSRGB, CGColorSpace};
use core_graphics::context::{CGBlendMode, CGContext, CGLineCap, CGLineJoin, CGTextDrawingMode};
use core_graphics::data_provider::CGDataProvider;
use core_graphics::geometry::{CGAffineTransform, CGPoint, CGRect, CGSize};
use core_graphics::gradient::{CGGradient, CGGradientDrawingOptions};
use core_graphics::image::CGImage;
use core_text::font::CTFont;
use core_text::line::CTLine;
use core_text::string_attributes::{kCTFontAttributeName, kCTForegroundColorFromContextAttributeName};
use foreign_types::ForeignType;
use waftmail_mail_html::kurbo::{self, Affine, BezPath, PathEl, Shape};
use waftmail_mail_html::peniko::{self, Color, Extend, Fill, ImageAlphaType, ImageBrush, ImageFormat, Mix};
use waftmail_mail_html::{BoxShadowKind, Glyph, GlyphRunCommand, Paint, RenderCommand, Scene};

use crate::paginate::Band;
use crate::PageSetup;
use fonts::Fonts;

/// Writes the pages of `scene` to a PDF at `out`. Page `i` shows the document from
/// `ends[i - 1]` (0 for the first) to `ends[i]`, scaled by `fit`, in `setup`'s margin box;
/// `extents` are those of [`crate::paginate::extents`] for the scene's commands.
pub(crate) fn write_pdf(
    scene: &Scene,
    extents: &[Option<Band>],
    ends: &[f64],
    fit: f64,
    setup: &PageSetup,
    title: &str,
    out: &Path,
) -> Result<(), String> {
    let url = CFURL::from_path(out, false).ok_or_else(|| format!("{} is not a file path", out.display()))?;
    let media = CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(setup.width as CGFloat, setup.height as CGFloat));
    let info = if title.is_empty() {
        CFDictionary::<CFString, CFString>::from_CFType_pairs(&[])
    } else {
        let key = unsafe { CFString::wrap_under_get_rule(sys::kCGPDFContextTitle) };
        CFDictionary::from_CFType_pairs(&[(key, CFString::new(title))])
    };
    let raw = unsafe { sys::CGPDFContextCreateWithURL(url.as_concrete_TypeRef(), &media, info.as_concrete_TypeRef()) };
    if raw.is_null() {
        return Err(format!("could not create a PDF at {}", out.display()));
    }
    // The context was created for us (+1): the wrapper releases it.
    let ctx = unsafe { CGContext::from_ptr(raw) };
    let mut painter = Painter::new(&ctx);
    let content_width = (setup.width - setup.left - setup.right) as f64;
    let content_height = (setup.height - setup.top - setup.bottom) as f64;
    let mut top = 0.0;
    for &end in ends {
        unsafe { sys::CGPDFContextBeginPage(ctx.as_ptr(), std::ptr::null()) };
        ctx.save();
        // The page in points, y down from its top-left corner, then the margin box, then the
        // document's own px.
        ctx.translate(0.0, setup.height as CGFloat);
        ctx.scale(1.0, -1.0);
        ctx.translate(setup.left as CGFloat, setup.top as CGFloat);
        ctx.clip_to_rect(CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(content_width, ((end - top) * fit).min(content_height))));
        ctx.scale(fit, fit);
        ctx.translate(0.0, -top);
        painter.page(scene, extents, top, end);
        ctx.restore();
        unsafe { sys::CGPDFContextEndPage(ctx.as_ptr()) };
        top = end;
    }
    unsafe { sys::CGPDFContextClose(ctx.as_ptr()) };
    drop(painter);
    drop(ctx);
    match pdf_page_count(out) {
        Some(n) if n == ends.len() => Ok(()),
        Some(n) => Err(format!("the PDF at {} has {n} pages instead of {}", out.display(), ends.len())),
        None => Err(format!("could not write the PDF at {}", out.display())),
    }
}

/// The number of pages of the PDF at `path`, or `None` when it can't be read as a PDF.
pub(crate) fn pdf_page_count(path: &Path) -> Option<usize> {
    let url = CFURL::from_path(path, false)?;
    let document = unsafe { sys::CGPDFDocumentCreateWithURL(url.as_concrete_TypeRef()) };
    if document.is_null() {
        return None;
    }
    let pages = unsafe { sys::CGPDFDocumentGetNumberOfPages(document) };
    unsafe { sys::CGPDFDocumentRelease(document) };
    Some(pages)
}

/// The shared print info's paper and margins, or `None` when it gives no usable page. A print
/// info without margins (as macOS 27 gives without a printer set up) gets AppKit's classic
/// ones (those of [`PageSetup::a4`]), so the text doesn't run to the paper's edge, where
/// printers can't print.
pub(crate) fn system_page_setup() -> Option<PageSetup> {
    let mut v = [0f64; 6];
    unsafe { sys::waft_print_page_setup(v.as_mut_ptr()) };
    if !v.iter().all(|x| x.is_finite() && *x >= 0.0) {
        return None;
    }
    let mut setup = PageSetup {
        width: v[0] as f32,
        height: v[1] as f32,
        top: v[2] as f32,
        right: v[3] as f32,
        bottom: v[4] as f32,
        left: v[5] as f32,
    };
    if v[2..].iter().all(|m| *m == 0.0) {
        let classic = PageSetup::a4();
        (setup.top, setup.right, setup.bottom, setup.left) = (classic.top, classic.right, classic.bottom, classic.left);
    }
    (setup.width - setup.left - setup.right >= 72.0 && setup.height - setup.top - setup.bottom >= 72.0).then_some(setup)
}

/// Shows the system print panel for the PDF at `pdf`.
pub(crate) fn show_print_panel(pdf: &Path, job_title: &str) -> Result<(), String> {
    if unsafe { sys::pthread_main_np() } == 0 {
        return Err("the print panel can only be shown from the main thread".to_owned());
    }
    let path = pdf.to_str().ok_or_else(|| format!("{} is not a UTF-8 path", pdf.display()))?;
    let path = CString::new(path).map_err(|_| "the PDF's path contains a NUL byte".to_owned())?;
    let title = CString::new(job_title.replace('\0', "")).expect("NUL bytes were removed");
    match unsafe { sys::waft_print_pdf_panel(path.as_ptr(), title.as_ptr()) } {
        0 => Ok(()),
        1 => Err(format!("{} could not be opened as a PDF", pdf.display())),
        _ => Err(format!("{} can't be printed", pdf.display())),
    }
}

/// How far an extent may overlap a page without being drawn on it: a line that only touches
/// the page's edge belongs to the neighbouring page.
const TOUCH: f64 = 0.01;

/// Replays recorded commands into a Quartz context whose user space is the document's (y down).
struct Painter<'a> {
    ctx: &'a CGContext,
    srgb: CGColorSpace,
    fonts: Fonts,
    /// Pictures by blob id, made once and shared by every page that shows them (the PDF then
    /// holds each once).
    images: HashMap<u64, Option<CGImage>>,
    /// Whether each open layer began a transparency group (to end at its pop).
    layers: Vec<bool>,
    /// One-character lines by font (its pointer; fonts live as long as `fonts`) and character
    /// (see [`Fonts::replacements`]).
    lines: HashMap<(usize, char), Option<CTLine>>,
}

impl<'a> Painter<'a> {
    fn new(ctx: &'a CGContext) -> Self {
        let srgb = unsafe { CGColorSpace::create_with_name(kCGColorSpaceSRGB) }.unwrap_or_else(CGColorSpace::create_device_rgb);
        Self { ctx, srgb, fonts: Fonts::default(), images: HashMap::new(), layers: Vec::new(), lines: HashMap::new() }
    }

    /// Draws the commands that reach into `[top, bottom)`, and every layer (clips must nest the
    /// same way on every page).
    fn page(&mut self, scene: &Scene, extents: &[Option<Band>], top: f64, bottom: f64) {
        for (command, extent) in scene.commands.iter().zip(extents) {
            if let Some(e) = extent {
                if e.bottom <= top + TOUCH || e.top >= bottom - TOUCH {
                    continue;
                }
            }
            self.command(command);
        }
        while !self.layers.is_empty() {
            self.pop_layer();
        }
    }

    fn command(&mut self, command: &RenderCommand) {
        let ctx = self.ctx;
        match command {
            RenderCommand::PushLayer(layer) => {
                ctx.save();
                self.clip(&layer.clip, layer.transform, layer.fill);
                let mode = blend_mode(layer.blend.mix);
                let group = layer.alpha < 1.0 || !matches!(layer.blend.mix, Mix::Normal);
                if group {
                    ctx.set_alpha(layer.alpha.clamp(0.0, 1.0) as CGFloat);
                    ctx.set_blend_mode(mode);
                    unsafe { sys::CGContextBeginTransparencyLayer(ctx.as_ptr(), std::ptr::null()) };
                }
                self.layers.push(group);
            }
            RenderCommand::PushClipLayer(clip) => {
                ctx.save();
                self.clip(&clip.clip, clip.transform, clip.fill);
                self.layers.push(false);
            }
            // A mask's luminance or alpha is not applied: its shape clips.
            RenderCommand::PushMaskLayer(mask) => {
                ctx.save();
                self.clip(&mask.clip, mask.transform, mask.fill);
                self.layers.push(false);
            }
            RenderCommand::PopLayer => self.pop_layer(),
            RenderCommand::Fill(fill) => {
                self.fill(&fill.shape, fill.fill, &fill.brush, fill.transform, fill.brush_transform);
            }
            RenderCommand::Stroke(stroke) => {
                self.stroke(&stroke.shape, &stroke.style, &stroke.brush, stroke.transform, stroke.brush_transform);
            }
            RenderCommand::GlyphRun(run) => self.glyph_run(run),
            RenderCommand::BoxShadow(shadow) => {
                if !matches!(shadow.kind, BoxShadowKind::Inset) {
                    self.outset_shadow(
                        shadow.transform,
                        &shadow.box_shape.to_path(0.1),
                        &shadow.box_shape.spread(shadow.spread).to_path(0.1),
                        shadow.offset,
                        shadow.std_dev,
                        shadow.color,
                        matches!(shadow.kind, BoxShadowKind::Outset),
                    );
                }
            }
        }
    }

    fn pop_layer(&mut self) {
        if let Some(group) = self.layers.pop() {
            if group {
                unsafe { sys::CGContextEndTransparencyLayer(self.ctx.as_ptr()) };
            }
            self.ctx.restore();
        }
    }

    /// Intersects the clip with `path` as `transform` places it, without changing the CTM.
    fn clip(&self, path: &BezPath, transform: Affine, rule: Fill) {
        let placed = transform * path.clone();
        if !add_path(self.ctx, &placed) {
            self.ctx.clip_to_rect(CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(0.0, 0.0)));
            return;
        }
        match rule {
            Fill::NonZero => self.ctx.clip(),
            Fill::EvenOdd => self.ctx.eo_clip(),
        }
    }

    fn fill(&mut self, shape: &BezPath, rule: Fill, brush: &Paint, transform: Affine, brush_transform: Option<Affine>) {
        let ctx = self.ctx;
        if let Paint::Solid(color) = brush {
            if color.components[3] <= 0.0 {
                return;
            }
            let placed = transform * shape.clone();
            if add_path(ctx, &placed) {
                self.set_fill(*color, 1.0);
                match rule {
                    Fill::NonZero => ctx.fill_path(),
                    Fill::EvenOdd => ctx.eo_fill_path(),
                }
            }
            return;
        }
        ctx.save();
        self.clip(shape, transform, rule);
        ctx.concat_ctm(cg_affine(transform * brush_transform.unwrap_or(Affine::IDENTITY)));
        // The shape in the brush's space, for the tiles a repeating picture needs.
        let area = brush_transform
            .unwrap_or(Affine::IDENTITY)
            .inverse()
            .transform_rect_bbox(shape.bounding_box());
        self.paint(brush, area);
        ctx.restore();
    }

    /// Fills the current clip with `brush` (not solid), in the brush's space; `area` is what
    /// the clip covers there.
    fn paint(&mut self, brush: &Paint, area: kurbo::Rect) {
        match brush {
            Paint::Gradient(gradient) => self.gradient(gradient, area),
            Paint::Image(image) => self.image(image, area),
            Paint::Solid(color) => {
                self.set_fill(*color, 1.0);
                self.ctx.fill_rect(cg_rect(area));
            }
            // Not produced by the mail renderer.
            Paint::Resource(_) | Paint::Custom(_) | Paint::Pattern(_) => {}
        }
    }

    fn stroke(&mut self, shape: &BezPath, style: &kurbo::Stroke, brush: &Paint, transform: Affine, brush_transform: Option<Affine>) {
        let ctx = self.ctx;
        ctx.save();
        // Strokes are drawn in the shape's own space, so a scaled shape's line is scaled too.
        ctx.concat_ctm(cg_affine(transform));
        if !add_path(ctx, shape) {
            ctx.restore();
            return;
        }
        ctx.set_line_width(style.width);
        ctx.set_line_join(match style.join {
            kurbo::Join::Bevel => CGLineJoin::CGLineJoinBevel,
            kurbo::Join::Miter => CGLineJoin::CGLineJoinMiter,
            kurbo::Join::Round => CGLineJoin::CGLineJoinRound,
        });
        ctx.set_miter_limit(style.miter_limit);
        ctx.set_line_cap(match style.start_cap {
            kurbo::Cap::Butt => CGLineCap::CGLineCapButt,
            kurbo::Cap::Square => CGLineCap::CGLineCapSquare,
            kurbo::Cap::Round => CGLineCap::CGLineCapRound,
        });
        if !style.dash_pattern.is_empty() {
            ctx.set_line_dash(style.dash_offset, &style.dash_pattern[..]);
        }
        match brush {
            Paint::Solid(color) => {
                self.set_stroke(*color, 1.0);
                ctx.stroke_path();
            }
            _ => {
                // The stroke's outline is filled with the brush.
                ctx.replace_path_with_stroked_path();
                let area = shape.bounding_box().inflate(style.width, style.width);
                ctx.clip();
                let brush_transform = brush_transform.unwrap_or(Affine::IDENTITY);
                ctx.concat_ctm(cg_affine(brush_transform));
                self.paint(brush, brush_transform.inverse().transform_rect_bbox(area));
            }
        }
        ctx.restore();
    }

    /// Fills the clip with `gradient` (in the current space); `area` is what the clip covers.
    ///
    /// Quartz writes a gradient into a PDF without its alpha. A gradient that isn't opaque is
    /// drawn opaque through a soft mask of its alpha: a grey image of it over `area` (at twice
    /// the printed size), so its colours stay vector and only its transparency is a picture.
    fn gradient(&mut self, gradient: &peniko::Gradient, area: kurbo::Rect) {
        let ctx = self.ctx;
        let stops: Vec<(f32, Color)> = gradient.stops.iter().map(|s| (s.offset, s.color.to_alpha_color())).collect();
        let Some(&(_, first)) = stops.first() else { return };
        // Quartz has no conic gradient: its first colour.
        if let peniko::GradientKind::Sweep(_) = gradient.kind {
            self.set_fill(first, 1.0);
            ctx.fill_rect(ctx.clip_bounding_box());
            return;
        }
        let opaque = stops.iter().all(|(_, c)| c.components[3] >= 1.0);
        ctx.save();
        if !opaque {
            let Some((mask, rect)) = gradient_mask(ctx, gradient, &stops, area) else {
                ctx.restore();
                return;
            };
            ctx.clip_to_mask(rect, &mask);
        }
        let mut components = Vec::with_capacity(stops.len() * 8);
        let mut locations = Vec::with_capacity(stops.len() * 2);
        for (offset, [r, g, b]) in colour_stops(&stops) {
            components.extend([r as CGFloat, g as CGFloat, b as CGFloat, 1.0]);
            locations.push(offset as CGFloat);
        }
        let cg = CGGradient::create_with_color_components(&self.srgb, &components, &locations, locations.len());
        let options = CGGradientDrawingOptions::CGGradientDrawsBeforeStartLocation
            | CGGradientDrawingOptions::CGGradientDrawsAfterEndLocation;
        match gradient.kind {
            peniko::GradientKind::Linear(line) => {
                ctx.draw_linear_gradient(&cg, cg_point(line.start), cg_point(line.end), options);
            }
            peniko::GradientKind::Radial(radial) => {
                ctx.draw_radial_gradient(
                    &cg,
                    cg_point(radial.start_center),
                    radial.start_radius as CGFloat,
                    cg_point(radial.end_center),
                    radial.end_radius as CGFloat,
                    options,
                );
            }
            peniko::GradientKind::Sweep(_) => {}
        }
        ctx.restore();
    }

    /// Draws a picture at its natural size at the origin of the current space (y down), tiled
    /// over `area` when it repeats.
    fn image(&mut self, brush: &ImageBrush, area: kurbo::Rect) {
        let ctx = self.ctx;
        let data = &brush.image;
        let Some(image) = self
            .images
            .entry(data.data.id())
            .or_insert_with(|| cg_image(data, &self.srgb))
            .clone()
        else {
            return;
        };
        let (w, h) = (data.width as f64, data.height as f64);
        let span = |repeat: bool, lo: f64, hi: f64, size: f64| -> (i64, i64) {
            if repeat {
                ((lo / size).floor() as i64, (hi / size).ceil() as i64)
            } else {
                (0, 1)
            }
        };
        let (x0, x1) = span(brush.sampler.x_extend == Extend::Repeat, area.x0, area.x1, w);
        let (y0, y1) = span(brush.sampler.y_extend == Extend::Repeat, area.y0, area.y1, h);
        // A pathological brush (tiles of a pixel over a page) is drawn once.
        let (x1, y1) = if (x1 - x0).saturating_mul(y1 - y0) > 10_000 { (x0 + 1, y0 + 1) } else { (x1, y1) };
        ctx.save();
        ctx.set_alpha(brush.sampler.alpha.clamp(0.0, 1.0) as CGFloat);
        for ty in y0..y1 {
            for tx in x0..x1 {
                ctx.save();
                // Quartz draws pictures upright in a y-up space.
                ctx.translate(tx as f64 * w, (ty + 1) as f64 * h);
                ctx.scale(1.0, -1.0);
                ctx.draw_image(CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(w, h)), &image);
                ctx.restore();
            }
        }
        ctx.restore();
    }

    fn glyph_run(&mut self, run: &GlyphRunCommand) {
        let ctx = self.ctx;
        let color = match &run.brush {
            Paint::Solid(color) => *color,
            // Text painted with a gradient: its first colour.
            Paint::Gradient(g) => match g.stops.first() {
                Some(stop) => stop.color.to_alpha_color(),
                None => return,
            },
            _ => Color::BLACK,
        };
        if color.components[3] * run.brush_alpha <= 0.0 || run.glyphs.is_empty() {
            return;
        }
        let Some(font) = self.fonts.font(&run.font_data, &run.normalized_coords, run.font_size, &run.glyphs) else {
            return;
        };
        ctx.save();
        ctx.concat_ctm(cg_affine(run.transform));
        self.set_fill(color, run.brush_alpha);
        self.set_stroke(color, run.brush_alpha);
        let embolden = run.embolden.x.max(run.embolden.y);
        match &run.style {
            peniko::Style::Stroke(stroke) => {
                ctx.set_text_drawing_mode(CGTextDrawingMode::CGTextStroke);
                ctx.set_line_width(stroke.width);
            }
            // Synthetic bold: the outline is stroked as well, its line as wide as the outline
            // grows on both sides.
            peniko::Style::Fill(_) if embolden > 0.0 => {
                ctx.set_text_drawing_mode(CGTextDrawingMode::CGTextFillStroke);
                ctx.set_line_width(2.0 * embolden);
            }
            peniko::Style::Fill(_) => ctx.set_text_drawing_mode(CGTextDrawingMode::CGTextFill),
        }
        let ids: Vec<u16> = run.glyphs.iter().map(|g| g.id.min(u16::MAX as u32) as u16).collect();
        let replaced = self.fonts.replacements(&run.font_data);
        // Glyphs Quartz names right are drawn together; each one it doesn't, by CoreText as
        // its character (Quartz then writes that character as the glyph's text).
        let mut start = 0;
        while start < ids.len() {
            let line = replaced
                .get(&run.glyphs[start].id)
                .and_then(|&c| self.lines.entry((font.as_concrete_TypeRef() as usize, c)).or_insert_with(|| char_line(&font, c, ids[start])).clone());
            let end = if line.is_some() {
                start + 1
            } else {
                (start + 1..ids.len()).find(|&i| replaced.contains_key(&run.glyphs[i].id)).unwrap_or(ids.len())
            };
            match line {
                Some(line) => draw_line(ctx, &line, &run.glyphs[start], run.glyph_transform),
                None => draw_glyphs(ctx, &font, &run.glyphs[start..end], &ids[start..end], run.glyph_transform),
            }
            start = end;
        }
        ctx.restore();
    }

    /// An outer `box-shadow`: the box grown by its spread (`shadow`), moved by `offset` and
    /// blurred, painted outside `box_path` (and under it too when `clip_to_outside` is false).
    /// Quartz's shadow of a shape drawn far to the left, offset back into place, so that only
    /// the shadow is painted.
    #[allow(clippy::too_many_arguments)]
    fn outset_shadow(
        &mut self,
        transform: Affine,
        box_path: &BezPath,
        shadow: &BezPath,
        offset: kurbo::Vec2,
        std_dev: f64,
        color: Color,
        clip_to_outside: bool,
    ) {
        let ctx = self.ctx;
        if color.components[3] <= 0.0 {
            return;
        }
        ctx.save();
        ctx.concat_ctm(cg_affine(transform));
        if clip_to_outside {
            // Everything but the box: the box inside a rectangle far larger, even-odd.
            let far = box_path.bounding_box().inflate(1e5, 1e5);
            let mut outside = far.to_path(0.1);
            outside.extend(box_path.iter());
            if add_path(ctx, &outside) {
                ctx.eo_clip();
            }
        }
        // Quartz's shadow parameters are in the page's own (y-up) space, not in the CTM's.
        let away = shadow.bounding_box().width() + 6.0 * std_dev + 1e4;
        let ctm = ctx.get_ctm();
        let (dx, dy) = (away + offset.x, offset.y);
        let shift = CGSize::new(ctm.a * dx + ctm.c * dy, ctm.b * dx + ctm.d * dy);
        let scale = (ctm.a * ctm.d - ctm.b * ctm.c).abs().sqrt();
        let cg = srgb_color(color, 1.0);
        // CSS's blur radius is twice the standard deviation; Quartz's blur is about a radius.
        ctx.set_shadow_with_color(shift, 2.0 * std_dev * scale, &cg);
        let moved = Affine::translate((-away, 0.0)) * shadow.clone();
        if add_path(ctx, &moved) {
            // The shape itself is drawn opaque (the shadow takes its alpha from the shadow's
            // colour) and lands outside the page.
            ctx.set_rgb_fill_color(0.0, 0.0, 0.0, 1.0);
            ctx.fill_path();
        }
        ctx.restore();
    }

    fn set_fill(&self, color: Color, alpha: f32) {
        let cg = srgb_color(color, alpha);
        unsafe { sys::CGContextSetFillColorWithColor(self.ctx.as_ptr(), cg.as_concrete_TypeRef()) };
    }

    fn set_stroke(&self, color: Color, alpha: f32) {
        let cg = srgb_color(color, alpha);
        unsafe { sys::CGContextSetStrokeColorWithColor(self.ctx.as_ptr(), cg.as_concrete_TypeRef()) };
    }
}

/// Draws `glyphs` (with their ids `ids`) in the run's space (y down), each through
/// `glyph_transform` if any.
fn draw_glyphs(ctx: &CGContext, font: &CTFont, glyphs: &[Glyph], ids: &[u16], glyph_transform: Option<Affine>) {
    match glyph_transform {
        None => {
            // Glyphs are drawn upright in a y-up space: flip it, and the positions with it.
            ctx.save();
            ctx.scale(1.0, -1.0);
            let positions: Vec<CGPoint> = glyphs.iter().map(|g| CGPoint::new(g.x as f64, -(g.y as f64))).collect();
            reset_text_matrix(ctx);
            unsafe { sys::CTFontDrawGlyphs(font.as_concrete_TypeRef(), ids.as_ptr(), positions.as_ptr(), ids.len(), ctx.as_ptr()) };
            ctx.restore();
        }
        Some(glyph_transform) => {
            // Each glyph through its own transform (a synthetic slant), at its position.
            let origin = [CGPoint::new(0.0, 0.0)];
            for (glyph, id) in glyphs.iter().zip(ids) {
                ctx.save();
                ctx.translate(glyph.x as f64, glyph.y as f64);
                ctx.concat_ctm(cg_affine(glyph_transform));
                ctx.scale(1.0, -1.0);
                reset_text_matrix(ctx);
                unsafe { sys::CTFontDrawGlyphs(font.as_concrete_TypeRef(), id, origin.as_ptr(), 1, ctx.as_ptr()) };
                ctx.restore();
            }
        }
    }
}

/// A line of the single character `c` in `font`, if CoreText draws it as glyph `id` of that
/// font (as the layout did).
fn char_line(font: &CTFont, c: char, id: u16) -> Option<CTLine> {
    let mut string = CFMutableAttributedString::new();
    string.replace_str(&CFString::new(&c.to_string()), CFRange::init(0, 0));
    let range = CFRange::init(0, string.char_len());
    unsafe {
        string.set_attribute(range, kCTFontAttributeName, font);
        string.set_attribute(range, kCTForegroundColorFromContextAttributeName, &CFBoolean::true_value());
    }
    let line = CTLine::new_with_attributed_string(string.as_concrete_TypeRef());
    let runs = line.glyph_runs();
    let run = match runs.len() {
        1 => runs.get(0)?,
        _ => return None,
    };
    let same_font = run
        .attributes()
        .and_then(|a| a.find(unsafe { kCTFontAttributeName }).map(|f| *f == font.as_CFType()))
        .unwrap_or(false);
    (same_font && run.glyphs().as_ref() == [id]).then_some(line)
}

/// Draws a one-character `line` at `glyph`'s position in the run's space (y down), through
/// `glyph_transform` if any.
fn draw_line(ctx: &CGContext, line: &CTLine, glyph: &Glyph, glyph_transform: Option<Affine>) {
    ctx.save();
    ctx.translate(glyph.x as f64, glyph.y as f64);
    if let Some(t) = glyph_transform {
        ctx.concat_ctm(cg_affine(t));
    }
    ctx.scale(1.0, -1.0);
    reset_text_matrix(ctx);
    line.draw(ctx);
    ctx.restore();
}

/// Puts text at the origin of the user space, unscaled. The text matrix is not part of the
/// graphics state (saving and restoring it leaves it), and drawing text moves it: drawing a
/// line leaves the text position after the line's last glyph.
fn reset_text_matrix(ctx: &CGContext) {
    ctx.set_text_matrix(&CGAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0 });
}

/// A gradient's colours without their alpha, as CSS blends them (premultiplied): a transparent
/// stop takes the colour of the stop before it up to its offset and of the stop after it from
/// there, instead of fading through its own (often black) colour.
fn colour_stops(stops: &[(f32, Color)]) -> Vec<(f32, [f32; 3])> {
    let rgb = |c: &Color| [c.components[0], c.components[1], c.components[2]];
    let mut out = Vec::with_capacity(stops.len() * 2);
    for (i, (offset, color)) in stops.iter().enumerate() {
        if color.components[3] > 0.0 {
            out.push((*offset, rgb(color)));
            continue;
        }
        let before = stops[..i].iter().rev().find(|(_, c)| c.components[3] > 0.0);
        let after = stops[i + 1..].iter().find(|(_, c)| c.components[3] > 0.0);
        match (before, after) {
            (None, None) => out.push((*offset, rgb(color))),
            (Some((_, b)), None) => out.push((*offset, rgb(b))),
            (None, Some((_, a))) => out.push((*offset, rgb(a))),
            (Some((_, b)), Some((_, a))) => {
                out.push((*offset, rgb(b)));
                out.push((*offset, rgb(a)));
            }
        }
    }
    out
}

/// The alpha of `stops` at position `t` along a gradient, `extend`ed past its ends.
fn alpha_at(stops: &[(f32, Color)], t: f32, extend: Extend) -> f32 {
    let t = match extend {
        Extend::Pad => t,
        Extend::Repeat => t - t.floor(),
        Extend::Reflect => {
            let m = t.rem_euclid(2.0);
            if m > 1.0 { 2.0 - m } else { m }
        }
    };
    let a = |i: usize| stops[i].1.components[3];
    if t <= stops[0].0 {
        return a(0);
    }
    for i in 1..stops.len() {
        let (t0, t1) = (stops[i - 1].0, stops[i].0);
        if t <= t1 {
            return if t1 > t0 { a(i - 1) + (a(i) - a(i - 1)) * (t - t0) / (t1 - t0) } else { a(i) };
        }
    }
    a(stops.len() - 1)
}

/// The soft mask of a gradient's alpha over `area` of the current space: a grey image and the
/// rectangle it covers. Its resolution is twice the area's printed size,
/// up to 1024 pixels a side.
fn gradient_mask(ctx: &CGContext, gradient: &peniko::Gradient, stops: &[(f32, Color)], area: kurbo::Rect) -> Option<(CGImage, CGRect)> {
    if !(area.width() > 0.0 && area.height() > 0.0 && area.is_finite()) {
        return None;
    }
    // The area's size on the page, in points.
    let ctm = ctx.get_ctm();
    let printed = |dx: f64, dy: f64| (ctm.a * dx + ctm.c * dy).hypot(ctm.b * dx + ctm.d * dy);
    let size = |points: f64| (points * 2.0).ceil().clamp(2.0, 1024.0) as usize;
    let (w, h) = (size(printed(area.width(), 0.0)), size(printed(0.0, area.height())));
    let t_at: Box<dyn Fn(kurbo::Point) -> f32> = match gradient.kind {
        peniko::GradientKind::Linear(line) => {
            let d = line.end - line.start;
            let len2 = d.hypot2().max(1e-12);
            Box::new(move |p: kurbo::Point| ((p - line.start).dot(d) / len2) as f32)
        }
        // CSS's radial gradients are concentric; another one is taken about its end circle.
        peniko::GradientKind::Radial(radial) => {
            let (r0, r1) = (radial.start_radius as f64, radial.end_radius as f64);
            let span = if (r1 - r0).abs() > 1e-12 { r1 - r0 } else { 1e-12 };
            Box::new(move |p: kurbo::Point| (((p - radial.end_center).hypot() - r0) / span) as f32)
        }
        peniko::GradientKind::Sweep(_) => return None,
    };
    let mut pixels = vec![0u8; w * h];
    for row in 0..h {
        // Row 0 of an image is drawn at the top of its rectangle in a y-up space: at its
        // largest y.
        let y = area.y1 - (row as f64 + 0.5) / h as f64 * area.height();
        for col in 0..w {
            let x = area.x0 + (col as f64 + 0.5) / w as f64 * area.width();
            let a = alpha_at(stops, t_at(kurbo::Point::new(x, y)), gradient.extend);
            pixels[row * w + col] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    let provider = CGDataProvider::from_buffer(Arc::new(pixels));
    let gray = CGColorSpace::create_device_gray();
    let image = CGImage::new(w, h, 8, 8, w, &gray, kCGImageAlphaNone, &provider, true, kCGRenderingIntentDefault);
    Some((image, cg_rect(area)))
}

/// Adds `path` to the context's current path; false when it has no segment (nothing to fill
/// or clip by).
fn add_path(ctx: &CGContext, path: &BezPath) -> bool {
    let mut any = false;
    ctx.begin_path();
    for element in path.iter() {
        match element {
            PathEl::MoveTo(p) => ctx.move_to_point(p.x, p.y),
            PathEl::LineTo(p) => {
                ctx.add_line_to_point(p.x, p.y);
                any = true;
            }
            PathEl::QuadTo(c, p) => {
                ctx.add_quad_curve_to_point(c.x, c.y, p.x, p.y);
                any = true;
            }
            PathEl::CurveTo(c1, c2, p) => {
                ctx.add_curve_to_point(c1.x, c1.y, c2.x, c2.y, p.x, p.y);
                any = true;
            }
            PathEl::ClosePath => ctx.close_path(),
        }
    }
    any
}

fn srgb_color(color: Color, alpha: f32) -> CGColor {
    let [r, g, b, a] = color.components;
    let components = [r as CGFloat, g as CGFloat, b as CGFloat, (a * alpha).clamp(0.0, 1.0) as CGFloat];
    let srgb = unsafe { CGColorSpace::create_with_name(kCGColorSpaceSRGB) }.unwrap_or_else(CGColorSpace::create_device_rgb);
    unsafe { CGColor::wrap_under_create_rule(sys::CGColorCreate(srgb.as_ptr(), components.as_ptr())) }
}

/// A picture's pixels as a Quartz image (without copying them).
fn cg_image(data: &peniko::ImageData, srgb: &CGColorSpace) -> Option<CGImage> {
    let (w, h) = (data.width as usize, data.height as usize);
    if w == 0 || h == 0 || data.data.data().len() < w * h * 4 {
        return None;
    }
    let premultiplied = data.alpha_type == ImageAlphaType::AlphaPremultiplied;
    let info = match (data.format, premultiplied) {
        (ImageFormat::Rgba8, false) => kCGImageAlphaLast | kCGBitmapByteOrder32Big,
        (ImageFormat::Rgba8, true) => kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big,
        // B, G, R, A in memory: a little-endian A, R, G, B word.
        (ImageFormat::Bgra8, false) => kCGImageAlphaFirst | kCGBitmapByteOrder32Little,
        (ImageFormat::Bgra8, true) => kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little,
        // A format added to peniko since: not drawn.
        _ => return None,
    };
    let provider = CGDataProvider::from_buffer(Arc::new(Pixels(data.data.clone())));
    Some(CGImage::new(w, h, 8, 32, w * 4, srgb, info, &provider, true, kCGRenderingIntentDefault))
}

/// A picture's bytes, kept alive by Quartz for as long as it uses them.
struct Pixels(peniko::Blob<u8>);

impl AsRef<[u8]> for Pixels {
    fn as_ref(&self) -> &[u8] {
        self.0.data()
    }
}

fn blend_mode(mix: Mix) -> CGBlendMode {
    match mix {
        Mix::Normal => CGBlendMode::Normal,
        Mix::Multiply => CGBlendMode::Multiply,
        Mix::Screen => CGBlendMode::Screen,
        Mix::Overlay => CGBlendMode::Overlay,
        Mix::Darken => CGBlendMode::Darken,
        Mix::Lighten => CGBlendMode::Lighten,
        Mix::ColorDodge => CGBlendMode::ColorDodge,
        Mix::ColorBurn => CGBlendMode::ColorBurn,
        Mix::HardLight => CGBlendMode::HardLight,
        Mix::SoftLight => CGBlendMode::SoftLight,
        Mix::Difference => CGBlendMode::Difference,
        Mix::Exclusion => CGBlendMode::Exclusion,
        Mix::Hue => CGBlendMode::Hue,
        Mix::Saturation => CGBlendMode::Saturation,
        Mix::Color => CGBlendMode::Color,
        Mix::Luminosity => CGBlendMode::Luminosity,
    }
}

fn cg_affine(a: Affine) -> CGAffineTransform {
    let [a, b, c, d, tx, ty] = a.as_coeffs();
    CGAffineTransform { a, b, c, d, tx, ty }
}

fn cg_point(p: kurbo::Point) -> CGPoint {
    CGPoint::new(p.x, p.y)
}

fn cg_rect(r: kurbo::Rect) -> CGRect {
    CGRect::new(&CGPoint::new(r.x0, r.y0), &CGSize::new(r.width(), r.height()))
}
