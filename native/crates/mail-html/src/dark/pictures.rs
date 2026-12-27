//! What the pictures and gradients of a mail look like, as far as the dark reader needs to know:
//! which colours are seen where, without painting anything.

use std::sync::OnceLock;

use blitz_dom::node::{ImageData, RasterImageData, Status};
use blitz_dom::{BaseDocument, BoundingRect, Node, NodeId};
use regex::Regex;
use style::color::{AbsoluteColor, ColorSpace};
use style::properties::{style_structs::Background, ComputedValues};
use style::servo_arc::Arc as ServoArc;
use style::url::ComputedUrl;
use style::values::computed::{Color, Gradient, Image, Length, LengthPercentage};
use style::values::generics::background::BackgroundSize;
use style::values::generics::image::{GenericGradient, GenericGradientItem};
use style::values::generics::length::GenericLengthPercentageOrAuto as Lpa;
use style::values::specified::background::BackgroundRepeatKeyword;

use super::{clamp01, clamp255, format_css_color, Rgba, CLEAR, DARK};

/// Pictures are looked at in so many points across, and as many down.
pub(super) const SIDE: usize = 24;

/// The background pictures and gradients of an element as its sender wrote them, the one on top
/// first.
pub(super) struct Layers {
    styles: ServoArc<ComputedValues>,
    list: Vec<Layer>,
    /// The other lists of the background, which go along with that of the pictures.
    others: Vec<(&'static str, Vec<String>)>,
}

struct Layer {
    /// As it is written in `background-image`.
    css: String,
    source: Source,
}

enum Source {
    /// The colours of a gradient, in the order they are written in.
    Gradient(Vec<Rgba>),
    /// A picture, once it is there.
    Picture(Option<ImageData>),
    Nothing,
}

/// What a layer adds to the box it is in.
pub(super) enum Look<'a> {
    /// A gradient or a picture in a single colour, as one colour from afar.
    Colour(Rgba),
    /// A picture that is more than a colour.
    Picture(Picture<'a>),
    /// One in less than half of the box: behind some of the words, or beside them.
    Part(Picture<'a>),
    /// The same in a single light colour, like paper.
    Patch,
    /// Something that is not there.
    Nothing,
}

impl Layers {
    /// `None` for an element without any.
    pub fn of(doc: &BaseDocument, id: NodeId, styles: &ServoArc<ComputedValues>) -> Option<Self> {
        let images = &styles.get_background().background_image.0;
        if images.iter().all(|image| matches!(image, Image::None)) {
            return None;
        }
        let written = listed(&doc.resolved_style_value(id, "background-image"));
        let list = images.iter().zip(written).map(|(image, css)| {
            let source = match image {
                Image::Gradient(gradient) => Source::Gradient(stops(gradient, styles)),
                Image::Url(_) => Source::Picture(None),
                _ => Source::Nothing,
            };
            Layer { css, source }
        });
        let others = ["background-size", "background-repeat", "background-position"];
        let others = others.map(|property| (property, listed(&doc.resolved_style_value(id, property))));
        Some(Self { list: list.collect(), others: others.into(), styles: styles.clone() })
    }

    /// Keeps the pictures that came in since: an element forgets the ones it no longer shows.
    pub fn take_pictures(&mut self, node: &Node) {
        let Some(element) = node.element_data() else { return };
        let images = &self.styles.get_background().background_image.0;
        for (layer, image) in self.list.iter_mut().zip(images.iter()) {
            let (Source::Picture(picture @ None), Image::Url(ComputedUrl::Valid(url))) = (&mut layer.source, image) else { continue };
            let loaded = element.background_images.iter().flatten().find(|loaded| loaded.status == Status::Ok && *loaded.url == **url);
            *picture = loaded.map(|loaded| loaded.image.clone());
        }
    }

    /// The colour from afar of the gradient on top.
    pub fn shade(&self) -> Option<Rgba> {
        self.list.iter().find_map(|layer| if let Source::Gradient(stops) = &layer.source { Some(blended(stops)) } else { None })
    }

    pub fn has_pictures(&self) -> bool {
        self.list.iter().any(|layer| matches!(layer.source, Source::Picture(Some(_))))
    }

    /// What each of them adds to a box in this place; pictures only once the place is known.
    pub fn looks(&self, place: Option<&BoundingRect>) -> Vec<Look<'_>> {
        let look = |(at, layer)| match (&layer as &Layer, place) {
            (Layer { source: Source::Gradient(stops), .. }, _) => Look::Colour(blended(stops)),
            (Layer { source: Source::Picture(Some(ImageData::Raster(image))), .. }, Some(place)) => {
                look_at(Picture::placed(image, place, self.styles.get_background(), at), place)
            }
            _ => Look::Nothing,
        };
        self.list.iter().enumerate().map(look).collect()
    }

    /// The `background-image` of the box in other colours: those of its gradients, and of the
    /// pictures that are in a single one. Light patches are taken away.
    pub fn recoloured(&self, looks: &[Look<'_>], change: impl Fn(&Rgba) -> Rgba) -> Vec<String> {
        let recoloured = |(layer, look): (&Layer, &Look<'_>)| match (&layer.source, look) {
            (Source::Gradient(stops), _) => with_stops(&layer.css, &stops.iter().map(&change).collect::<Vec<_>>()),
            (Source::Picture(_), Look::Colour(shade)) => Some(filled_with(&change(shade))),
            (Source::Picture(_), Look::Patch) => Some("none".to_owned()),
            _ => None,
        };
        self.list.iter().zip(looks).map(|both| recoloured(both).unwrap_or_else(|| both.0.css.clone())).collect()
    }

    /// The other lists of the background, once a gradient that fills the box is put on top.
    pub fn with_another_on_top(&self) -> impl Iterator<Item = (&'static str, String)> + '_ {
        self.others.iter().zip(["auto", "repeat", "0% 0%"]).map(|((property, values), first)| {
            let layers = values.iter().map(String::as_str).cycle().take(self.list.len());
            (*property, std::iter::once(first).chain(layers).collect::<Vec<_>>().join(", "))
        })
    }
}

/// What a picture is for the words in its box.
fn look_at<'a>(picture: Picture<'a>, place: &BoundingRect) -> Look<'a> {
    let pixels: Vec<Rgba> = picture.pixels_in(place).flatten().collect();
    let from_afar = FromAfar::of(&pixels);
    let is_a_colour = from_afar.is_plain && !from_afar.has_holes;
    match pixels.len() {
        0 => Look::Nothing,
        n if n * 2 > SIDE * SIDE => if is_a_colour { Look::Colour(from_afar.shade) } else { Look::Picture(picture) },
        _ if is_a_colour && from_afar.shade.a > 0.5 && from_afar.shade.brightness() >= DARK => Look::Patch,
        _ => Look::Part(picture),
    }
}

/// What can be told from the pixels of a picture.
pub(super) struct FromAfar {
    /// All of them as one colour.
    pub shade: Rgba,
    pub has_holes: bool,
    /// Whether they are in a single colour, or in none but greys.
    pub is_plain: bool,
    pub is_grey: bool,
}

impl FromAfar {
    pub fn of(pixels: &[Rgba]) -> Self {
        let shade = blended(pixels);
        let has_many = |test: &dyn Fn(&&Rgba) -> bool| pixels.iter().filter(test).count() * 100 > pixels.len() * 3;
        let differs = |p: &Rgba| [p.r - shade.r, p.g - shade.g, p.b - shade.b].iter().any(|part| part.abs() * p.a > 30.0);
        Self {
            shade,
            has_holes: has_many(&|p| (p.a - shade.a).abs() > 0.2),
            is_plain: !has_many(&|p| differs(p)),
            is_grey: !has_many(&|p| p.spread() * p.a > 30.0),
        }
    }
}

/// Many colours as one, as if they were seen from afar.
pub(super) fn blended(colors: &[Rgba]) -> Rgba {
    let a: f64 = colors.iter().map(|c| c.a).sum();
    let mean = |part: fn(&Rgba) -> f64| if a > 0.0 { colors.iter().map(|c| part(c) * c.a).sum::<f64>() / a } else { 0.0 };
    Rgba { r: mean(|c| c.r), g: mean(|c| c.g), b: mean(|c| c.b), a: a / colors.len().max(1) as f64 }
}

/// A picture as it lies on the page.
pub(super) struct Picture<'a> {
    image: &'a RasterImageData,
    /// Where it lies, or one of its copies.
    tile: BoundingRect,
    /// Whether there are copies beside it, and whether there are above and below.
    repeats: [bool; 2],
}

impl<'a> Picture<'a> {
    /// The picture of a background's layer in a box.
    fn placed(image: &'a RasterImageData, place: &BoundingRect, background: &Background, at: usize) -> Self {
        fn layer<T>(list: &[T], at: usize) -> &T {
            &list[at % list.len()]
        }
        let length = |length: &LengthPercentage, whole: f64| f64::from(length.resolve(Length::new(whole as f32)).px());
        let [width, height] = [image.width, image.height].map(f64::from);
        let scaled = |scale: f64| (width * scale, height * scale);
        let (across, down) = (place.width / width, place.height / height);
        let (width, height) = match layer(&background.background_size.0, at) {
            BackgroundSize::Cover => scaled(across.max(down)),
            BackgroundSize::Contain => scaled(across.min(down)),
            BackgroundSize::ExplicitSize { width: across, height: down } => match (across, down) {
                (Lpa::Auto, Lpa::Auto) => (width, height),
                (Lpa::LengthPercentage(across), Lpa::Auto) => scaled(length(&across.0, place.width) / width),
                (Lpa::Auto, Lpa::LengthPercentage(down)) => scaled(length(&down.0, place.height) / height),
                (Lpa::LengthPercentage(across), Lpa::LengthPercentage(down)) => {
                    (length(&across.0, place.width), length(&down.0, place.height))
                }
            },
        };
        let tile = BoundingRect {
            x: place.x + length(layer(&background.background_position_x.0, at), place.width - width),
            y: place.y + length(layer(&background.background_position_y.0, at), place.height - height),
            width,
            height,
        };
        let repeat = layer(&background.background_repeat.0, at);
        Self { image, tile, repeats: [repeat.0, repeat.1].map(|along| along != BackgroundRepeatKeyword::NoRepeat) }
    }

    /// A picture that fills its place, as an `<img>` does.
    pub fn filling(image: &'a RasterImageData, place: BoundingRect) -> Self {
        Self { image, tile: place, repeats: [false; 2] }
    }

    /// What is seen of it at points spread evenly over a part of the page; `None` beside it.
    pub fn pixels_in(&self, place: &BoundingRect) -> impl Iterator<Item = Option<Rgba>> + '_ {
        // The row or column of pixels at a point so far into the picture.
        let pixel_at = |distance: f64, length: f64, repeats: bool, count: u32| {
            let share = if repeats { (distance / length).rem_euclid(1.0) } else { distance / length };
            (0.0..1.0).contains(&share).then_some((share * f64::from(count)) as usize)
        };
        let BoundingRect { x, y, width, height } = *place;
        (0..SIDE * SIDE).map(move |n| {
            let [across, down] = [n % SIDE, n / SIDE].map(|n| (n as f64 + 0.5) / SIDE as f64);
            let column = pixel_at(x + width * across - self.tile.x, self.tile.width, self.repeats[0], self.image.width)?;
            let row = pixel_at(y + height * down - self.tile.y, self.tile.height, self.repeats[1], self.image.height)?;
            let pixel = self.image.data.data().get((row * self.image.width as usize + column) * 4..)?;
            let [r, g, b, a] = pixel.first_chunk::<4>()?.map(f64::from);
            Some(Rgba { r, g, b, a: a / 255.0 })
        })
    }

    /// Its colour from afar in one part of the page.
    pub fn shade_in(&self, place: &BoundingRect) -> Rgba {
        blended(&self.pixels_in(place).map(|pixel| pixel.unwrap_or(CLEAR)).collect::<Vec<_>>())
    }
}

/// A colour of a style in numbers.
pub(super) fn srgb(color: &AbsoluteColor) -> Rgba {
    let [r, g, b, a] = color.to_color_space(ColorSpace::Srgb).raw_components().map(f64::from);
    Rgba { r: clamp255(r * 255.0), g: clamp255(g * 255.0), b: clamp255(b * 255.0), a: clamp01(a) }
}

/// A `background-image` in one colour.
pub(super) fn filled_with(color: &Rgba) -> String {
    let color = format_css_color(color);
    format!("linear-gradient({color}, {color})")
}

fn stops(gradient: &Gradient, styles: &ComputedValues) -> Vec<Rgba> {
    fn colors<T>(items: &[GenericGradientItem<Color, T>], text: &AbsoluteColor) -> Vec<Rgba> {
        let color = |item: &GenericGradientItem<Color, T>| match item {
            GenericGradientItem::SimpleColorStop(color) | GenericGradientItem::ComplexColorStop { color, .. } => {
                Some(srgb(&color.resolve_to_absolute(text)))
            }
            GenericGradientItem::InterpolationHint(_) => None,
        };
        items.iter().filter_map(color).collect()
    }
    let text = &styles.get_inherited_text().color;
    match gradient {
        GenericGradient::Linear { items, .. } | GenericGradient::Radial { items, .. } => colors(items, text),
        GenericGradient::Conic { items, .. } => colors(items, text),
    }
}

/// A gradient in other colours. `None` when its own cannot be found in it.
fn with_stops(gradient: &str, stops: &[Rgba]) -> Option<String> {
    static COLOR: OnceLock<Regex> = OnceLock::new();
    let color = COLOR.get_or_init(|| Regex::new(r"\b(?:rgba?|lab|lch|oklab|oklch|color)\([^()]*\)").unwrap());
    let mut new = stops.iter().map(format_css_color);
    let changed = color.replace_all(gradient, |_: &regex::Captures<'_>| new.next().unwrap_or_default());
    (color.find_iter(gradient).count() == stops.len()).then(|| changed.into_owned())
}

/// A list in a style value, taken apart at the commas that are not inside of anything.
fn listed(value: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let (mut depth, mut is_quoted, mut is_escaped) = (0, false, false);
    for c in value.chars() {
        match c {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '"' => is_quoted = !is_quoted,
            '(' if !is_quoted => depth += 1,
            ')' if !is_quoted => depth -= 1,
            ',' if !is_quoted && depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(part) = parts.last_mut() {
            part.push(c);
        }
    }
    parts.into_iter().map(|part| part.trim().to_owned()).collect()
}
