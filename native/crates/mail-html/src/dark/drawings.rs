//! Logos, icons and codes without a ground of their own. They were drawn for light paper, and
//! where that turns dark they may be lost on it.

use std::sync::{Arc, OnceLock};

use anyrender::recording::{RenderCommand, Scene};
use anyrender::Paint;
use anyrender_svg::{render_svg_tree, usvg};
use blitz_dom::node::{ImageData, RasterImageData, SvgImageData};
use blitz_dom::BoundingRect;
use kurbo::{Affine, BezPath, PathEl, Point, StrokeOpts};
use peniko::color::Srgb;
use peniko::Fill;
use regex::Regex;

use super::pictures::{blended, FromAfar, Picture, SIDE};
use super::{contrast_ratio, Rgba, CLEAR};

/// The picture of an `<img>`.
pub(super) struct Drawing {
    written: ImageData,
    /// The same in other colours, once it was shown like that.
    turned: Option<ImageData>,
    /// The colours it is drawn in, one for each point that is not a hole. None for a picture with
    /// a ground of its own.
    drawn: Vec<Rgba>,
    /// Whether it still is itself in other colours: small, and in a single one or in greys.
    can_turn: bool,
}

/// What a drawing needs where it is lost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Help {
    /// Its colours turned like those of words.
    Turned,
    /// The ground it was made for, and so many pixels of it around.
    Pad(f64),
}

impl Drawing {
    pub fn new(image: &ImageData) -> Self {
        let whole = BoundingRect { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };
        let (pixels, is_small) = match image {
            ImageData::Raster(image) => {
                let pixels = Picture::filling(image, whole).pixels_in(&whole).flatten().collect();
                (pixels, u64::from(image.width) * u64::from(image.height) <= 1_000_000)
            }
            ImageData::Svg(image) => (sketched(&image.tree), true),
            ImageData::None => (Vec::new(), false),
        };
        let from_afar = FromAfar::of(&pixels);
        let has_ground = !from_afar.has_holes || from_afar.shade.a >= 0.75;
        Self {
            written: image.clone(),
            turned: None,
            drawn: if has_ground { Vec::new() } else { pixels.into_iter().filter(|pixel| pixel.a > 0.3).collect() },
            can_turn: is_small && (from_afar.is_plain || from_afar.is_grey),
        }
    }

    /// Whether this is the picture an element shows, in whatever colours.
    pub fn is_shown_as(&self, shown: &ImageData) -> bool {
        is_same(&self.written, shown) || self.turned.as_ref().is_some_and(|turned| is_same(turned, shown))
    }

    /// Has an element show it as it came, or turned.
    pub fn show_in(&mut self, shown: &mut ImageData, is_turned: bool) {
        let picture = if is_turned { self.turned.get_or_insert_with(|| turned(&self.written)) } else { &self.written };
        if !is_same(picture, shown) {
            *shown = picture.clone();
        }
    }

    /// The help it needs, `height` pixels high on the page, made for one ground and now on another.
    /// `None` where enough of it can still be seen.
    pub fn help_on(&self, height: f64, meant: &Rgba, now: &Rgba) -> Option<Help> {
        let lost_on = |ground: &Rgba| self.drawn.iter().filter(|color| contrast_ratio(color, ground) < 2.0).count();
        let lost = lost_on(now);
        if lost * 5 < self.drawn.len() || lost <= lost_on(meant) {
            return None;
        }
        let is_low = height <= 48.0;
        Some(if self.can_turn && is_low { Help::Turned } else { Help::Pad((height / 12.0).ceil().clamp(1.0, 4.0)) })
    }
}

fn is_same(one: &ImageData, other: &ImageData) -> bool {
    match (one, other) {
        (ImageData::Raster(one), ImageData::Raster(other)) => one.data.id() == other.data.id(),
        (ImageData::Svg(one), ImageData::Svg(other)) => Arc::ptr_eq(&one.tree, &other.tree),
        _ => false,
    }
}

/// A picture with its colours turned.
fn turned(image: &ImageData) -> ImageData {
    match image {
        ImageData::Raster(image) => {
            let pixels = image.data.data().chunks_exact(4).flat_map(|pixel| {
                let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(f64::from);
                let new = Rgba { r, g, b, a: 1.0 }.turned();
                [new.r as u8, new.g as u8, new.b as u8, pixel[3]]
            });
            ImageData::Raster(RasterImageData::new(image.width, image.height, Arc::new(pixels.collect())))
        }
        ImageData::Svg(svg) => {
            static COLOR: OnceLock<Regex> = OnceLock::new();
            let color = COLOR.get_or_init(|| Regex::new("\"#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})\"").unwrap());
            let text = svg.tree.to_string(&usvg::WriteOptions::default());
            let text = color.replace_all(&text, |written: &regex::Captures<'_>| {
                let [r, g, b] = [1, 2, 3].map(|n| u8::from_str_radix(&written[n], 16).map_or(0.0, f64::from));
                let new = Rgba { r, g, b, a: 1.0 }.turned();
                format!("\"#{:02x}{:02x}{:02x}\"", new.r as u8, new.g as u8, new.b as u8)
            });
            match usvg::Tree::from_str(&text, &usvg::Options::default(), &usvg::Resolvers::default()) {
                Ok(tree) => ImageData::Svg(SvgImageData { tree: Arc::new(tree), intrinsic_dimensions: svg.intrinsic_dimensions }),
                Err(_) => image.clone(),
            }
        }
        ImageData::None => ImageData::None,
    }
}

// ----- SVG -------------------------------------------------------------------------------------

/// The colours of an SVG at points spread evenly over it, worked out from its shapes. Pictures in
/// it are left out.
fn sketched(svg: &usvg::Tree) -> Vec<Rgba> {
    let side = SIDE as f64;
    let (width, height) = (f64::from(svg.size().width()), f64::from(svg.size().height()));
    let mut scene = Scene::new();
    render_svg_tree(&mut scene, svg, Affine::scale_non_uniform(side / width, side / height));

    let mut points = vec![CLEAR; SIDE * SIDE];
    // How strong each point of what is drawn now will be seen, for each layer that is open.
    let mut layers = vec![vec![1.0; SIDE * SIDE]];
    let mut lay = |color: Rgba, covered: Vec<usize>, strengths: &[f64]| {
        for at in covered {
            points[at] = laid_on(&Rgba { a: color.a * strengths[at], ..color }, &points[at]);
        }
    };
    for command in &scene.commands {
        let strengths = layers.last().map_or(&[][..], Vec::as_slice);
        let within = |clip: &BezPath, placed: Affine, rule: Fill, strength: f64| {
            let mut inner = vec![0.0; SIDE * SIDE];
            covered(clip, placed, rule).into_iter().for_each(|at| inner[at] = strengths[at] * strength);
            inner
        };
        match command {
            RenderCommand::PushLayer(layer) => layers.push(within(&layer.clip, layer.transform, layer.fill, layer.alpha.into())),
            RenderCommand::PushClipLayer(layer) => layers.push(within(&layer.clip, layer.transform, layer.fill, 1.0)),
            // What is drawn in one is not seen itself.
            RenderCommand::PushMaskLayer(_) => layers.push(vec![0.0; SIDE * SIDE]),
            RenderCommand::PopLayer if layers.len() > 1 => drop(layers.pop()),
            RenderCommand::Fill(fill) => {
                let Some(color) = color_of(&fill.brush) else { continue };
                lay(color, covered(&fill.shape, fill.transform, fill.fill), strengths);
            }
            RenderCommand::Stroke(stroke) => {
                let Some(color) = color_of(&stroke.brush) else { continue };
                let outline = kurbo::stroke(stroke.shape.iter(), &stroke.style, &StrokeOpts::default(), 0.1);
                lay(color, covered(&outline, stroke.transform, Fill::NonZero), strengths);
            }
            _ => {}
        }
    }
    points
}

fn color_of(brush: &Paint) -> Option<Rgba> {
    let color = |[r, g, b, a]: [f32; 4]| Rgba { r: f64::from(r) * 255.0, g: f64::from(g) * 255.0, b: f64::from(b) * 255.0, a: a.into() };
    match brush {
        Paint::Solid(solid) => Some(color(solid.components)),
        Paint::Gradient(gradient) => {
            let stops = gradient.stops.iter().map(|stop| color(stop.color.to_alpha_color::<Srgb>().components));
            Some(blended(&stops.collect::<Vec<_>>()))
        }
        _ => None,
    }
}

/// One colour on another, which may be a hole.
fn laid_on(top: &Rgba, below: &Rgba) -> Rgba {
    let a = top.a + below.a * (1.0 - top.a);
    let part = |top_part: f64, below_part: f64| if a > 0.0 { (top_part * top.a + below_part * below.a * (1.0 - top.a)) / a } else { 0.0 };
    Rgba { r: part(top.r, below.r), g: part(top.g, below.g), b: part(top.b, below.b), a }
}

/// The points, a unit apart from each other, that lie in a shape.
fn covered(shape: &BezPath, placed: Affine, rule: Fill) -> Vec<usize> {
    // Where its outline crosses each row, and whether it goes down there or up.
    let mut crossings = vec![Vec::new(); SIDE];
    let mut line = |from: Point, to: Point| {
        for (row, crossings) in crossings.iter_mut().enumerate() {
            let y = row as f64 + 0.5;
            if (from.y <= y) != (to.y <= y) {
                crossings.push((from.x + (y - from.y) * (to.x - from.x) / (to.y - from.y), if from.y <= y { 1 } else { -1 }));
            }
        }
    };
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    kurbo::flatten(placed * shape.clone(), 0.1, |element| match element {
        PathEl::MoveTo(point) => {
            line(last, start);
            (start, last) = (point, point);
        }
        PathEl::LineTo(point) => {
            line(last, point);
            last = point;
        }
        PathEl::ClosePath => {
            line(last, start);
            last = start;
        }
        PathEl::QuadTo(..) | PathEl::CurveTo(..) => {}
    });
    line(last, start);

    let is_in = |at: &usize| {
        let (row, x) = (at / SIDE, (at % SIDE) as f64 + 0.5);
        let before = crossings[row].iter().filter(|(crossing, _)| *crossing < x);
        match rule {
            Fill::NonZero => before.map(|(_, way)| way).sum::<i32>() != 0,
            Fill::EvenOdd => before.count() % 2 == 1,
        }
    };
    (0..SIDE * SIDE).filter(is_in).collect()
}

#[cfg(test)]
mod tests {
    use super::super::{DEFAULT_DARK_CANVAS, WHITE};
    use super::*;

    fn drawing(svg: &str) -> Drawing {
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24">{svg}</svg>"#);
        let image = SvgImageData::from_data(svg.as_bytes(), &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
        Drawing::new(&ImageData::Svg(image))
    }

    #[test]
    fn an_svg_is_seen_as_it_is_drawn() {
        // A ring: the hole in it, and what is around it, are not drawn.
        let ring = drawing(r##"<circle cx="12" cy="12" r="8" fill="none" stroke="#101010" stroke-width="4"/>"##);
        let share = ring.drawn.len() as f64 / (SIDE * SIDE) as f64;
        let ring_share = std::f64::consts::PI * (10.0 * 10.0 - 6.0 * 6.0) / (24.0 * 24.0);
        assert!((share - ring_share).abs() < 0.04, "{share} instead of {ring_share}");
        assert_eq!(ring.help_on(24.0, &WHITE, &DEFAULT_DARK_CANVAS), Some(Help::Turned));
        // Where it can be seen it is left alone, and so is one on a ground of its own.
        assert_eq!(ring.help_on(24.0, &WHITE, &WHITE), None);
        let badge = drawing(r##"<rect width="24" height="24" fill="#fff"/><path d="M4 4h16v16H4z"/>"##);
        assert_eq!(badge.help_on(24.0, &WHITE, &DEFAULT_DARK_CANVAS), None);
    }

    #[test]
    fn a_small_svg_is_shown_in_other_colours() {
        let mut icon = drawing(r##"<path d="M4 4h16v16H4z" fill="#000"/>"##);
        let mut shown = icon.written.clone();
        icon.show_in(&mut shown, true);
        assert!(!is_same(&shown, &icon.written) && icon.is_shown_as(&shown));
        let light = Drawing::new(&shown);
        assert!(light.drawn.len() == icon.drawn.len() && light.drawn.iter().all(|color| color.brightness() > 200.0));
        icon.show_in(&mut shown, false);
        assert!(is_same(&shown, &icon.written));
    }

    #[test]
    fn a_large_or_colourful_one_gets_its_ground_back() {
        let logo = drawing(r##"<circle cx="6" cy="6" r="4" fill="#10a37f"/><path d="M12 4h10v16H12z" fill="#111"/>"##);
        assert_eq!(logo.help_on(30.0, &WHITE, &DEFAULT_DARK_CANVAS), Some(Help::Pad(3.0)));
        let icon = drawing(r#"<path d="M4 4h16v16H4z"/>"#);
        assert_eq!(icon.help_on(96.0, &WHITE, &DEFAULT_DARK_CANVAS), Some(Help::Pad(4.0)));
    }
}
