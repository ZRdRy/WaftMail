//! Pages drawn as pictures (tiny-skia), where there is no Quartz to write a vector PDF: Windows
//! sends them to the printer the user picked (`windows.rs`), Linux puts them in the PDF it
//! hands to the print portal (`image_pdf.rs`).
//!
//! The scene is replayed as the macOS writer replays it (`macos/mod.rs`), on white paper:
//! fills, strokes, clips and layers (opacity, blend modes) as tiny-skia paths, masks and
//! layers; gradients as tiny-skia gradients (a conic one as its first colour); pictures at
//! their natural size, tiled when they repeat. Text is each glyph's outline, from the very face
//! and variation the layout used (skrifa), filled (stroked too for synthetic bold). An outer
//! `box-shadow` is the box's shape blurred (three box blurs, about a Gaussian); an inset one is
//! not drawn, as on macOS. A mask layer clips by its shape only.
//!
//! What differs from the macOS PDF: text is pictures of its glyphs (sharp at the printer's
//! resolution, but not text a PDF reader can select), and a glyph without an outline (bitmap
//! emoji) is left out.

use std::collections::HashMap;

use tiny_skia::{
    BlendMode, FillRule, FilterQuality, GradientStop, LinearGradient, Mask, Paint as SkPaint, Path, PathBuilder, Pattern, Pixmap,
    PixmapPaint, RadialGradient, Rect, Shader, SpreadMode, Stroke, StrokeDash, Transform,
};
use waftmail_mail_html::kurbo::{self, Affine, BezPath, PathEl, Shape};
use waftmail_mail_html::peniko::{self, Color, Extend, Fill, ImageAlphaType, ImageBrush, ImageFormat, ImageQuality, Mix};
use waftmail_mail_html::skrifa::{self, MetadataProvider};
use waftmail_mail_html::{BoxShadowKind, GlyphRunCommand, Paint, RenderCommand, Scene};

use crate::paginate::Band;
use crate::PageSetup;

/// As in `macos/mod.rs`: a command that only touches a page's edge belongs to the neighbour.
const TOUCH: f64 = 0.01;

/// Glyph outlines in the glyph's own space (y down, at the run's size), by face, variation,
/// size and glyph.
type Outlines = HashMap<(u64, u32, Vec<i16>, u32, u32), Option<BezPath>>;

/// What stays the same from page to page: the pictures made from the scene's images and the
/// glyph outlines.
#[derive(Default)]
pub(crate) struct Cache {
    images: HashMap<u64, Option<Pixmap>>,
    outlines: Outlines,
}

/// Draws the page showing the document from `top` to `bottom` (its px), scaled by `fit`, in
/// `setup`'s margin box, on a white sheet `dots` pixels per point (the printer's resolution
/// over 72). The whole sheet, margins included.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_page(
    scene: &Scene,
    extents: &[Option<Band>],
    top: f64,
    bottom: f64,
    fit: f64,
    setup: &PageSetup,
    dots: f64,
    cache: &mut Cache,
) -> Option<Pixmap> {
    let (width, height) = ((setup.width as f64 * dots).round() as u32, (setup.height as f64 * dots).round() as u32);
    let mut page = Pixmap::new(width.max(1), height.max(1))?;
    page.fill(tiny_skia::Color::WHITE);
    // The margin box, as tall as what this page shows.
    let content = kurbo::Rect::new(
        setup.left as f64,
        setup.top as f64,
        (setup.width - setup.right) as f64,
        setup.top as f64 + ((bottom - top) * fit).min((setup.height - setup.top - setup.bottom) as f64),
    );
    let sheet = Affine::scale(dots);
    let mut margin = Mask::new(page.width(), page.height())?;
    margin.fill_path(&sk_path(&content.to_path(0.1))?, FillRule::Winding, true, sk_transform(sheet));
    let base = sheet * Affine::translate((setup.left as f64, setup.top as f64)) * Affine::scale(fit) * Affine::translate((0.0, -top));
    let mut painter = Painter { cache, base, page, stack: vec![Layer { mask: Some(margin), group: None }] };
    for (command, extent) in scene.commands.iter().zip(extents) {
        if let Some(e) = extent {
            if e.bottom <= top + TOUCH || e.top >= bottom - TOUCH {
                continue;
            }
        }
        painter.command(command);
    }
    while painter.stack.len() > 1 {
        painter.pop_layer();
    }
    Some(painter.page)
}

/// An open layer: the clip in effect inside it (the page's size; `None` clips nothing), and,
/// for a group (opacity or a blend mode), the picture its content is drawn into and how that is
/// then put on what is below.
struct Layer {
    mask: Option<Mask>,
    group: Option<(Pixmap, f32, BlendMode)>,
}

struct Painter<'a> {
    cache: &'a mut Cache,
    /// Device pixels from the document's px.
    base: Affine,
    page: Pixmap,
    stack: Vec<Layer>,
}

impl Painter<'_> {
    fn command(&mut self, command: &RenderCommand) {
        match command {
            RenderCommand::PushLayer(layer) => {
                let mask = self.clipped(&layer.clip, layer.transform, layer.fill);
                let group = (layer.alpha < 1.0 || !matches!(layer.blend.mix, Mix::Normal))
                    .then(|| Pixmap::new(self.page.width(), self.page.height()))
                    .flatten()
                    .map(|p| (p, layer.alpha.clamp(0.0, 1.0), blend_mode(layer.blend.mix)));
                self.stack.push(Layer { mask, group });
            }
            RenderCommand::PushClipLayer(clip) => {
                let mask = self.clipped(&clip.clip, clip.transform, clip.fill);
                self.stack.push(Layer { mask, group: None });
            }
            // A mask's luminance or alpha is not applied: its shape clips.
            RenderCommand::PushMaskLayer(mask) => {
                let clip = self.clipped(&mask.clip, mask.transform, mask.fill);
                self.stack.push(Layer { mask: clip, group: None });
            }
            RenderCommand::PopLayer => self.pop_layer(),
            RenderCommand::Fill(fill) => self.fill(&fill.shape, fill.fill, &fill.brush, fill.transform, fill.brush_transform),
            RenderCommand::Stroke(stroke) => self.stroke(&stroke.shape, &stroke.style, &stroke.brush, stroke.transform, stroke.brush_transform),
            RenderCommand::GlyphRun(run) => self.glyph_run(run),
            RenderCommand::BoxShadow(shadow) => {
                if !matches!(shadow.kind, BoxShadowKind::Inset) {
                    let box_path = shadow.box_shape.to_path(0.1);
                    let cast = Affine::translate(shadow.offset) * shadow.box_shape.spread(shadow.spread).to_path(0.1);
                    let outside = matches!(shadow.kind, BoxShadowKind::Outset);
                    self.outset_shadow(shadow.transform, &box_path, &cast, shadow.std_dev, shadow.color, outside);
                }
            }
        }
    }

    /// The clip in effect now.
    fn mask(&self) -> Option<&Mask> {
        self.stack.last().and_then(|l| l.mask.as_ref())
    }

    /// The picture drawn into now: the innermost group's, else the page.
    fn target(&mut self) -> &mut Pixmap {
        self.surface().0
    }

    /// The picture drawn into now and the clip in effect, together.
    fn surface(&mut self) -> (&mut Pixmap, Option<&Mask>) {
        let last = self.stack.len().saturating_sub(1);
        let (mut target, mut clip) = (None, None);
        for (index, layer) in self.stack.iter_mut().enumerate().rev() {
            let Layer { mask, group } = layer;
            if index == last {
                let mask: &Option<Mask> = mask;
                clip = mask.as_ref();
            }
            if target.is_none() {
                target = group.as_mut().map(|(pixmap, _, _)| pixmap);
            }
        }
        (target.unwrap_or(&mut self.page), clip)
    }

    /// The clip in effect now narrowed by `path` as `transform` places it.
    fn clipped(&self, path: &BezPath, transform: Affine, rule: Fill) -> Option<Mask> {
        let (w, h) = (self.page.width(), self.page.height());
        let Some(path) = sk_path(path) else {
            // An empty clip hides everything.
            return Mask::new(w, h);
        };
        let transform = sk_transform(self.base * transform);
        match self.mask() {
            Some(mask) => {
                let mut mask = mask.clone();
                mask.intersect_path(&path, fill_rule(rule), true, transform);
                Some(mask)
            }
            None => {
                let mut mask = Mask::new(w, h)?;
                mask.fill_path(&path, fill_rule(rule), true, transform);
                Some(mask)
            }
        }
    }

    fn pop_layer(&mut self) {
        if self.stack.len() <= 1 {
            return;
        }
        let Some(layer) = self.stack.pop() else { return };
        if let Some((pixmap, alpha, blend_mode)) = layer.group {
            let paint = PixmapPaint { opacity: alpha, blend_mode, quality: FilterQuality::Nearest };
            let mask = layer.mask;
            self.target().draw_pixmap(0, 0, pixmap.as_ref(), &paint, Transform::identity(), mask.as_ref());
        }
    }

    fn fill(&mut self, shape: &BezPath, rule: Fill, brush: &Paint, transform: Affine, brush_transform: Option<Affine>) {
        let Some(path) = sk_path(shape) else { return };
        let device = self.base * transform;
        if let Paint::Image(image) = brush {
            // At its natural size in the brush's space (tiled when it repeats), inside the shape.
            return self.image(image, &path, rule, device, brush_transform.unwrap_or(Affine::IDENTITY));
        }
        let Some(paint) = self.paint(brush, brush_transform, 1.0) else { return };
        let (target, mask) = self.surface();
        target.fill_path(&path, &paint, fill_rule(rule), sk_transform(device), mask);
    }

    fn stroke(&mut self, shape: &BezPath, style: &kurbo::Stroke, brush: &Paint, transform: Affine, brush_transform: Option<Affine>) {
        let Some(path) = sk_path(shape) else { return };
        let Some(paint) = self.paint(brush, brush_transform, 1.0) else { return };
        let stroke = sk_stroke(style);
        // In the shape's own space, so a scaled shape's line is scaled too.
        let device = sk_transform(self.base * transform);
        let (target, mask) = self.surface();
        target.stroke_path(&path, &paint, &stroke, device, mask);
    }

    /// A paint for `brush` (not a picture), `alpha` times as opaque; `None` draws nothing.
    fn paint(&self, brush: &Paint, brush_transform: Option<Affine>, alpha: f32) -> Option<SkPaint<'static>> {
        let shader = match brush {
            Paint::Solid(color) => {
                let color = sk_color(*color, alpha)?;
                Shader::SolidColor(color)
            }
            Paint::Gradient(gradient) => gradient_shader(gradient, brush_transform.unwrap_or(Affine::IDENTITY), alpha)?,
            // Pictures are drawn by `image`; the others are not produced by the mail renderer.
            _ => return None,
        };
        Some(SkPaint { shader, anti_alias: true, ..SkPaint::default() })
    }

    fn image(&mut self, brush: &ImageBrush, shape: &Path, rule: Fill, device: Affine, brush_transform: Affine) {
        let data = &brush.image;
        let id = data.data.id();
        if !self.cache.images.contains_key(&id) {
            self.cache.images.insert(id, image_pixmap(data));
        }
        let Some(Some(pixmap)) = self.cache.images.get(&id) else { return };
        let quality = match brush.sampler.quality {
            ImageQuality::Low => FilterQuality::Nearest,
            ImageQuality::Medium => FilterQuality::Bilinear,
            ImageQuality::High => FilterQuality::Bicubic,
        };
        let repeat = brush.sampler.x_extend == Extend::Repeat || brush.sampler.y_extend == Extend::Repeat;
        let opacity = brush.sampler.alpha.clamp(0.0, 1.0);
        // The shape narrows the clip; the picture is a rectangle in the brush's space.
        let mut mask = match self.mask() {
            Some(m) => m.clone(),
            None => {
                let mut m = match Mask::new(self.page.width(), self.page.height()) {
                    Some(m) => m,
                    None => return,
                };
                m.invert();
                m
            }
        };
        mask.intersect_path(shape, fill_rule(rule), true, sk_transform(device));
        // tiny-skia moves the shader with the path's transform: a tiled picture is placed in the
        // shape's space by the brush's transform; a single one is drawn as its own rectangle,
        // already placed by it.
        let pattern = Pattern::new(
            pixmap.as_ref(),
            if repeat { SpreadMode::Repeat } else { SpreadMode::Pad },
            quality,
            opacity,
            sk_transform(if repeat { brush_transform } else { Affine::IDENTITY }),
        );
        let paint = SkPaint { shader: pattern, anti_alias: true, ..SkPaint::default() };
        let target = match self.stack.iter_mut().rev().find_map(|l| l.group.as_mut()) {
            Some((target, _, _)) => target,
            None => &mut self.page,
        };
        if repeat {
            target.fill_path(shape, &paint, fill_rule(rule), sk_transform(device), Some(&mask));
        } else if let Some(rect) = Rect::from_xywh(0.0, 0.0, data.width as f32, data.height as f32) {
            target.fill_rect(rect, &paint, sk_transform(device * brush_transform), Some(&mask));
        }
    }

    fn glyph_run(&mut self, run: &GlyphRunCommand) {
        let color = match &run.brush {
            Paint::Solid(color) => *color,
            // Text painted with a gradient: its first colour (as on macOS).
            Paint::Gradient(g) => match g.stops.first() {
                Some(stop) => stop.color.to_alpha_color(),
                None => return,
            },
            _ => Color::BLACK,
        };
        if run.glyphs.is_empty() {
            return;
        }
        let Some(colour) = sk_color(color, run.brush_alpha) else { return };
        // The glyphs' outlines in the run's space.
        let coords: Vec<i16> = run.normalized_coords.to_vec();
        let font_key = (run.font_data.data.id(), run.font_data.index, coords.clone(), run.font_size.to_bits());
        let mut text = BezPath::new();
        for glyph in &run.glyphs {
            let key = (font_key.0, font_key.1, font_key.2.clone(), font_key.3, glyph.id);
            let outline = self
                .cache
                .outlines
                .entry(key)
                .or_insert_with(|| glyph_outline(&run.font_data, &coords, run.font_size, glyph.id));
            if let Some(outline) = outline {
                let placed = Affine::translate((glyph.x as f64, glyph.y as f64)) * run.glyph_transform.unwrap_or(Affine::IDENTITY);
                text.extend((placed * outline.clone()).iter());
            }
        }
        let Some(path) = sk_path(&text) else { return };
        let device = sk_transform(self.base * run.transform);
        let paint = SkPaint { shader: Shader::SolidColor(colour), anti_alias: true, ..SkPaint::default() };
        let embolden = run.embolden.x.max(run.embolden.y);
        let (target, mask) = self.surface();
        match &run.style {
            peniko::Style::Stroke(stroke) => target.stroke_path(&path, &paint, &sk_stroke(stroke), device, mask),
            peniko::Style::Fill(_) => {
                target.fill_path(&path, &paint, FillRule::Winding, device, mask);
                // Synthetic bold: the outline stroked as well, as wide as it grows on both sides.
                if embolden > 0.0 {
                    let stroke = Stroke { width: (2.0 * embolden) as f32, ..Stroke::default() };
                    target.stroke_path(&path, &paint, &stroke, device, mask);
                }
            }
        }
    }

    /// An outer `box-shadow`: `shadow` (the box grown by its spread and moved by its offset)
    /// blurred, painted outside `box_path` (and under it too when `outside_only` is false).
    fn outset_shadow(&mut self, transform: Affine, box_path: &BezPath, shadow: &BezPath, std_dev: f64, color: Color, outside_only: bool) {
        let Some(colour) = sk_color(color, 1.0) else { return };
        let device = self.base * transform;
        let scale = device.determinant().abs().sqrt();
        let sigma = std_dev * scale;
        let (w, h) = (self.page.width() as f64, self.page.height() as f64);
        let bounds = device.transform_rect_bbox(shadow.bounding_box()).inflate(3.0 * sigma + 1.0, 3.0 * sigma + 1.0);
        let area = bounds.intersect(kurbo::Rect::new(0.0, 0.0, w, h));
        if area.width() < 1.0 || area.height() < 1.0 {
            return;
        }
        let (x0, y0) = (area.x0.floor(), area.y0.floor());
        let (aw, ah) = ((area.x1.ceil() - x0) as u32, (area.y1.ceil() - y0) as u32);
        let Some(path) = sk_path(shadow) else { return };
        let Some(mut coverage) = Mask::new(aw, ah) else { return };
        coverage.fill_path(&path, FillRule::Winding, true, sk_transform(Affine::translate((-x0, -y0)) * device));
        blur(coverage.data_mut(), aw as usize, ah as usize, sigma);
        // The shadow's colour through its blurred coverage.
        let Some(mut picture) = Pixmap::new(aw, ah) else { return };
        let premultiplied = colour.premultiply().to_color_u8();
        for (pixel, a) in picture.pixels_mut().iter_mut().zip(coverage.data()) {
            let scale = |c: u8| ((c as u32 * *a as u32 + 127) / 255) as u8;
            if let Some(p) = tiny_skia::PremultipliedColorU8::from_rgba(
                scale(premultiplied.red()),
                scale(premultiplied.green()),
                scale(premultiplied.blue()),
                scale(premultiplied.alpha()),
            ) {
                *pixel = p;
            }
        }
        let mut mask = self.mask().cloned();
        if outside_only {
            // Everything but the box.
            if let Some(boxed) = sk_path(box_path) {
                let mut outside = match Mask::new(self.page.width(), self.page.height()) {
                    Some(m) => m,
                    None => return,
                };
                outside.fill_path(&boxed, FillRule::Winding, true, sk_transform(device));
                outside.invert();
                if let Some(m) = &mask {
                    for (o, c) in outside.data_mut().iter_mut().zip(m.data()) {
                        *o = ((*o as u32 * *c as u32 + 127) / 255) as u8;
                    }
                }
                mask = Some(outside);
            }
        }
        let paint = PixmapPaint::default();
        self.target().draw_pixmap(x0 as i32, y0 as i32, picture.as_ref(), &paint, Transform::identity(), mask.as_ref());
    }
}

/// A Gaussian blur of standard deviation `sigma` (pixels), approximated by three box blurs.
fn blur(data: &mut [u8], width: usize, height: usize, sigma: f64) {
    if sigma < 0.5 || width == 0 || height == 0 {
        return;
    }
    // Three boxes of width w = sqrt(12σ²/3 + 1), as SVG's feGaussianBlur specifies.
    let radius = (((12.0 * sigma * sigma / 3.0 + 1.0).sqrt() - 1.0) / 2.0).round().max(1.0) as usize;
    let mut line = vec![0u32; width.max(height)];
    for _ in 0..3 {
        for y in 0..height {
            box_line(data, y * width, 1, width, radius, &mut line);
        }
        for x in 0..width {
            box_line(data, x, width, height, radius, &mut line);
        }
    }
}

/// One box blur along a row or column of `count` values `step` apart from `start`.
fn box_line(data: &mut [u8], start: usize, step: usize, count: usize, radius: usize, line: &mut [u32]) {
    for (i, v) in line.iter_mut().take(count).enumerate() {
        *v = data[start + i * step] as u32;
    }
    let window = (2 * radius + 1) as u32;
    let at = |i: isize| -> u32 { if i < 0 || i as usize >= count { 0 } else { line[i as usize] } };
    let mut sum: u32 = (-(radius as isize)..=radius as isize).map(at).sum();
    for i in 0..count {
        data[start + i * step] = ((sum + window / 2) / window).min(255) as u8;
        sum = sum + at(i as isize + radius as isize + 1) - at(i as isize - radius as isize);
    }
}

/// A glyph's outline in its own space (y down, `size` px per em), at the variation `coords`.
fn glyph_outline(font: &peniko::FontData, coords: &[i16], size: f32, id: u32) -> Option<BezPath> {
    struct Pen(BezPath);
    impl skrifa::outline::OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.move_to((x as f64, -y as f64));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.line_to((x as f64, -y as f64));
        }
        fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
            self.0.quad_to((cx0 as f64, -cy0 as f64), (x as f64, -y as f64));
        }
        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            self.0.curve_to((cx0 as f64, -cy0 as f64), (cx1 as f64, -cy1 as f64), (x as f64, -y as f64));
        }
        fn close(&mut self) {
            self.0.close_path();
        }
    }
    let face = skrifa::FontRef::from_index(font.data.data(), font.index).ok()?;
    let coords: Vec<skrifa::instance::NormalizedCoord> = coords.iter().map(|c| skrifa::instance::NormalizedCoord::from_bits(*c)).collect();
    let outline = face.outline_glyphs().get(skrifa::GlyphId::new(id))?;
    let mut pen = Pen(BezPath::new());
    let settings = skrifa::outline::DrawSettings::unhinted(skrifa::instance::Size::new(size), skrifa::instance::LocationRef::new(&coords));
    outline.draw(settings, &mut pen).ok()?;
    (!pen.0.elements().is_empty()).then_some(pen.0)
}

/// A scene picture as a premultiplied tiny-skia picture.
fn image_pixmap(data: &peniko::ImageData) -> Option<Pixmap> {
    let (w, h) = (data.width, data.height);
    let bytes = data.data.data();
    if bytes.len() < w as usize * h as usize * 4 {
        return None;
    }
    let mut pixmap = Pixmap::new(w, h)?;
    for (pixel, src) in pixmap.pixels_mut().iter_mut().zip(bytes.chunks_exact(4)) {
        let (r, g, b, a) = match data.format {
            ImageFormat::Bgra8 => (src[2], src[1], src[0], src[3]),
            _ => (src[0], src[1], src[2], src[3]),
        };
        let p = match data.alpha_type {
            ImageAlphaType::AlphaPremultiplied => tiny_skia::PremultipliedColorU8::from_rgba(r.min(a), g.min(a), b.min(a), a),
            _ => Some(tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply()),
        };
        if let Some(p) = p {
            *pixel = p;
        }
    }
    Some(pixmap)
}

fn gradient_shader(gradient: &peniko::Gradient, transform: Affine, alpha: f32) -> Option<Shader<'static>> {
    let stops: Vec<GradientStop> = gradient
        .stops
        .iter()
        .filter_map(|s| Some(GradientStop::new(s.offset, sk_color_any(s.color.to_alpha_color(), alpha)?)))
        .collect();
    stops.first()?;
    let mode = match gradient.extend {
        Extend::Pad => SpreadMode::Pad,
        Extend::Repeat => SpreadMode::Repeat,
        Extend::Reflect => SpreadMode::Reflect,
    };
    let transform = sk_transform(transform);
    let point = |p: kurbo::Point| tiny_skia::Point::from_xy(p.x as f32, p.y as f32);
    let fallback = || {
        let c = gradient.stops.first().map(|s| s.color.to_alpha_color()).unwrap_or(Color::TRANSPARENT);
        sk_color_any(c, alpha).map(Shader::SolidColor)
    };
    match gradient.kind {
        peniko::GradientKind::Linear(line) => LinearGradient::new(point(line.start), point(line.end), stops, mode, transform).or_else(fallback),
        peniko::GradientKind::Radial(r) => {
            RadialGradient::new(point(r.start_center), r.start_radius, point(r.end_center), r.end_radius, stops, mode, transform).or_else(fallback)
        }
        // No conic gradient: its first colour (as on macOS).
        peniko::GradientKind::Sweep(_) => fallback(),
    }
}

/// A colour `alpha` times as opaque; `None` when it is invisible.
fn sk_color(color: Color, alpha: f32) -> Option<tiny_skia::Color> {
    let c = sk_color_any(color, alpha)?;
    (c.alpha() > 0.0).then_some(c)
}

fn sk_color_any(color: Color, alpha: f32) -> Option<tiny_skia::Color> {
    let [r, g, b, a] = color.components;
    tiny_skia::Color::from_rgba(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), (a * alpha).clamp(0.0, 1.0))
}

fn sk_transform(a: Affine) -> Transform {
    let [sx, ky, kx, sy, tx, ty] = a.as_coeffs();
    Transform::from_row(sx as f32, ky as f32, kx as f32, sy as f32, tx as f32, ty as f32)
}

fn sk_path(path: &BezPath) -> Option<Path> {
    let mut builder = PathBuilder::new();
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(p) => builder.move_to(p.x as f32, p.y as f32),
            PathEl::LineTo(p) => builder.line_to(p.x as f32, p.y as f32),
            PathEl::QuadTo(c, p) => builder.quad_to(c.x as f32, c.y as f32, p.x as f32, p.y as f32),
            PathEl::CurveTo(c0, c1, p) => builder.cubic_to(c0.x as f32, c0.y as f32, c1.x as f32, c1.y as f32, p.x as f32, p.y as f32),
            PathEl::ClosePath => builder.close(),
        }
    }
    builder.finish()
}

fn sk_stroke(style: &kurbo::Stroke) -> Stroke {
    Stroke {
        width: style.width as f32,
        miter_limit: style.miter_limit as f32,
        line_cap: match style.start_cap {
            kurbo::Cap::Butt => tiny_skia::LineCap::Butt,
            kurbo::Cap::Square => tiny_skia::LineCap::Square,
            kurbo::Cap::Round => tiny_skia::LineCap::Round,
        },
        line_join: match style.join {
            kurbo::Join::Bevel => tiny_skia::LineJoin::Bevel,
            kurbo::Join::Miter => tiny_skia::LineJoin::Miter,
            kurbo::Join::Round => tiny_skia::LineJoin::Round,
        },
        dash: (!style.dash_pattern.is_empty())
            .then(|| StrokeDash::new(style.dash_pattern.iter().map(|d| *d as f32).collect(), style.dash_offset as f32))
            .flatten(),
    }
}

fn fill_rule(rule: Fill) -> FillRule {
    match rule {
        Fill::NonZero => FillRule::Winding,
        Fill::EvenOdd => FillRule::EvenOdd,
    }
}

fn blend_mode(mix: Mix) -> BlendMode {
    match mix {
        Mix::Multiply => BlendMode::Multiply,
        Mix::Screen => BlendMode::Screen,
        Mix::Overlay => BlendMode::Overlay,
        Mix::Darken => BlendMode::Darken,
        Mix::Lighten => BlendMode::Lighten,
        Mix::ColorDodge => BlendMode::ColorDodge,
        Mix::ColorBurn => BlendMode::ColorBurn,
        Mix::HardLight => BlendMode::HardLight,
        Mix::SoftLight => BlendMode::SoftLight,
        Mix::Difference => BlendMode::Difference,
        Mix::Exclusion => BlendMode::Exclusion,
        Mix::Hue => BlendMode::Hue,
        Mix::Saturation => BlendMode::Saturation,
        Mix::Color => BlendMode::Color,
        Mix::Luminosity => BlendMode::Luminosity,
        _ => BlendMode::SourceOver,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_blur_spreads_a_line_and_keeps_its_ink() {
        // A vertical line down a square: blurred across, its middle row is the line's profile
        // (outside the picture counts as nothing).
        let (w, h) = (41, 41);
        let mut data = vec![0u8; w * h];
        for y in 0..h {
            data[y * w + 20] = 255;
        }
        let row = |d: &[u8]| d[20 * w..21 * w].to_vec();
        let before: u32 = row(&data).iter().map(|v| *v as u32).sum();
        blur(&mut data, w, h, 3.0);
        let middle = row(&data);
        let after: u32 = middle.iter().map(|v| *v as u32).sum();
        assert!(middle[20] < 100 && middle[17] > 0 && middle[23] > 0 && middle[0] == 0, "{middle:?}");
        assert!((after as i64 - before as i64).abs() < 40, "{before} {after}");
        // Symmetric around the line.
        assert_eq!(middle[15], middle[25]);
    }

    /// A PNG of `w` x `h` pixels, red and blue 8 px squares (red at the top left), as a
    /// `data:` URL.
    fn checkerboard(w: u32, h: u32) -> String {
        use base64::Engine as _;
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, w, h);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            let pixels: Vec<u8> = (0..h)
                .flat_map(|y| (0..w).flat_map(move |x| if (x / 8 + y / 8) % 2 == 0 { [220, 30, 30, 255] } else { [30, 60, 220, 255] }))
                .collect();
            writer.write_image_data(&pixels).unwrap();
        }
        format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
    }

    #[test]
    fn a_page_is_drawn_where_the_layout_puts_things() {
        // At 144 dpi (2 dots a point), the margin box's corner at (72, 90) pt.
        let html = format!(
            "<!doctype html><html><body style=\"margin:0\">\
             <div style=\"width:100px;height:50px;background:rgb(255,0,0)\"></div>\
             <div style=\"width:100px;height:50px;background:rgba(0,0,255,.5)\"></div>\
             <img src=\"{}\" width=\"64\" height=\"48\" style=\"display:block\">\
             <p style=\"margin:0;font:40px/50px sans-serif;color:#000\">HHHH</p>\
             <div style=\"width:300px;height:20px;background:#0a0\"></div></body></html>",
            checkerboard(64, 48)
        );
        let setup = PageSetup::a4();
        let (width, _) = setup.content_size();
        let laid = crate::lay_out(&html, width, true);
        let extents = crate::paginate::extents(&laid.scene);
        let page = draw_page(&laid.scene, &extents, 0.0, laid.height, 1.0, &setup, 2.0, &mut Cache::default()).unwrap();
        assert_eq!((page.width(), page.height()), (1191, 1684));
        let at = |x: f64, y: f64| {
            let p = page.pixel(((72.0 + x) * 2.0) as u32, ((90.0 + y) * 2.0) as u32).unwrap().demultiply();
            [p.red(), p.green(), p.blue()]
        };
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| (*x as i32 - y as i32).abs() <= 3);
        // The paper outside the margin box, and the boxes.
        assert_eq!(at(-30.0, -30.0), [255, 255, 255]);
        assert!(near(at(50.0, 25.0), [255, 0, 0]), "{:?}", at(50.0, 25.0));
        let commands = || {
            laid.scene
                .commands
                .iter()
                .map(|c| match c {
                    RenderCommand::PushLayer(l) => format!("layer alpha {} {:?}", l.alpha, l.blend.mix),
                    RenderCommand::PushClipLayer(_) => "clip".into(),
                    RenderCommand::PushMaskLayer(_) => "mask".into(),
                    RenderCommand::PopLayer => "pop".into(),
                    RenderCommand::Fill(f) => format!("fill {:?} {:?}", f.shape.bounding_box(), match &f.brush { Paint::Solid(c) => format!("{:?}", c.components), _ => "other".into() }),
                    RenderCommand::Stroke(_) => "stroke".into(),
                    RenderCommand::GlyphRun(_) => "glyphs".into(),
                    RenderCommand::BoxShadow(_) => "shadow".into(),
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let column: Vec<[u8; 3]> = (0..44).map(|i| at(50.0, i as f64 * 5.0)).collect();
        assert!(near(at(50.0, 75.0), [127, 127, 255]), "{:?}\ncolumn {column:?}\n{}", at(50.0, 75.0), commands());
        assert_eq!(at(150.0, 25.0), [255, 255, 255]);
        // The picture at its place, the right way round: red at the top left, blue beside it
        // and under it.
        assert!(near(at(4.0, 104.0), [220, 30, 30]), "{:?}", at(4.0, 104.0));
        assert!(near(at(12.0, 104.0), [30, 60, 220]), "{:?}", at(12.0, 104.0));
        assert!(near(at(4.0, 112.0), [30, 60, 220]), "{:?}", at(4.0, 112.0));
        assert_eq!(at(70.0, 104.0), [255, 255, 255]);
        // The text: ink in its line, none above it.
        let ink = |y0: f64, y1: f64| {
            let mut dark = 0;
            for y in (y0 as u32 * 2)..(y1 as u32 * 2) {
                for x in 0..300 {
                    let p = page.pixel(72 * 2 + x, 90 * 2 + y).unwrap();
                    dark += (p.red() < 128 && p.green() < 128 && p.blue() < 128) as usize;
                }
            }
            dark
        };
        assert!(ink(148.0, 198.0) > 1000, "{}", ink(148.0, 198.0));
        assert_eq!(ink(140.0, 148.0), 0);
        // (Nothing wider than the column: the reader's layout scales a wider body down to it.)
        assert!(near(at(150.0, 205.0), [0, 170, 0]), "{:?}", at(150.0, 205.0));
        assert_eq!(at(310.0, 205.0), [255, 255, 255]);
    }

    #[test]
    fn transforms_and_strokes_carry_over() {
        let t = sk_transform(Affine::new([2.0, 0.5, -0.5, 3.0, 10.0, 20.0]));
        assert_eq!((t.sx, t.ky, t.kx, t.sy, t.tx, t.ty), (2.0, 0.5, -0.5, 3.0, 10.0, 20.0));
        let mut style = kurbo::Stroke::new(2.5).with_caps(kurbo::Cap::Round).with_join(kurbo::Join::Bevel);
        style = style.with_dashes(1.0, [4.0, 2.0]);
        let s = sk_stroke(&style);
        assert_eq!((s.width, s.line_cap, s.line_join), (2.5, tiny_skia::LineCap::Round, tiny_skia::LineJoin::Bevel));
        assert!(s.dash.is_some());
        assert!(sk_path(&BezPath::new()).is_none());
    }
}
