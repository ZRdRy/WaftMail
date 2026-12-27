//! A mail on dark paper.
//!
//! [`DarkMail`] reads the colours of every element once, as the sender wrote them, and paints them
//! anew from there:
//!
//! - light boxes, gradients and pictures in a single light colour turn dark, in the same hue; what
//!   is dark or strongly coloured stays as it is, with the words on it;
//! - words, lines and shadows follow the ground they stand on now;
//! - a picture behind words stays, but for one that is nearly as light as paper, or on which they
//!   would be harder to read than by day: that is dimmed as far as they need it;
//! - logos, icons and codes that would be lost on their ground are helped, see [`drawings`].
//!
//! It runs at every layout, as pictures come in. The reader on the phone goes by much the same
//! rules (`mobile/ios/Shared/Mail/mail-dark.js`), so that a mail looks alike on both.
//!
//! [`drawings`]: super::drawings

use std::collections::HashMap;
use std::ops::Deref;

use blitz_dom::{local_name, ns, BaseDocument, BoundingRect, Node, NodeId, QualName};
use style::computed_values::visibility::T as Visibility;
use style::properties::ComputedValues;
use style::servo_arc::Arc as ServoArc;
use style::values::computed::BorderStyle;
use style::values::specified::box_::{DisplayInside, DisplayOutside};

use super::drawings::{Drawing, Help};
use super::pictures::{filled_with, srgb, Layers, Look};
use super::{
    clamp255, composite_over, contrast_ratio, element_children, format_css_color, hsl_to_rgb, lift_foreground_for_background,
    relative_luminance, rgb_to_hsl, Rgba, BLACK, CLEAR, DARK, DEFAULT_DARK_CANVAS, WHITE,
};
use crate::sanitize::style::InlineStyle;

/// The contrast words need to be read (WCAG AA).
const READABLE: f64 = 4.5;
/// The contrast that black words get on dark paper, and that colourful ones get.
const AS_BLACK: f64 = 11.2;
const COLOURFUL: f64 = 5.6;
/// A picture that is brighter than this is like paper.
const PAPER_LIKE: f64 = 215.0;

/// The colours of the reader itself for words and links (see `frame.rs`), and what they are by day.
const OURS: [(Rgba, Rgba); 2] = [
    (Rgba { r: 236.0, g: 238.0, b: 242.0, a: 1.0 }, Rgba { r: 24.0, g: 24.0, b: 28.0, a: 1.0 }),
    (Rgba { r: 124.0, g: 179.0, b: 255.0, a: 1.0 }, Rgba { r: 29.0, g: 78.0, b: 216.0, a: 1.0 }),
];

type Properties = Vec<(&'static str, String)>;

#[derive(Default)]
pub(crate) struct DarkMail {
    /// Every element that was shown so far.
    parts: HashMap<NodeId, Part>,
    needs_places: bool,
}

/// An element as its sender painted it, and what became of it.
struct Part {
    parent: Option<NodeId>,
    ink: Rgba,
    /// Whether nothing is said about its words, so that they are like those around it.
    inherits_ink: bool,
    /// Whether they are filled with a colour of their own (`-webkit-text-fill-color`).
    is_filled: bool,
    has_shadow: bool,
    has_words: bool,
    back: Rgba,
    layers: Option<Box<Layers>>,
    /// Whether its background was meant to be seen through its words only. The words then get the
    /// colour of it, as the engine would paint a bar behind them instead.
    is_inked: bool,
    /// Its borders, as far as they are seen: top, right, bottom and left.
    edges: [Option<Rgba>; 4],
    /// Whether it is a stretch of a line of text.
    is_inline: bool,
    /// Whether its words are too small for anybody to read.
    is_tiny: bool,
    has_transitions: bool,
    /// Of the words that stand on it: how many letters there are, and how bright they are in all.
    letters: f64,
    light: f64,
    /// Whether there are other boxes in it.
    holds_boxes: bool,

    ground: Ground,
    /// What blocks in it stand on: what is painted behind a line of text is not behind those.
    ground_of_blocks: Ground,
    new_ink: Rgba,
    /// What it was given, and its `style` attribute without that.
    painted: Properties,
    written_style: Option<String>,
    /// The picture of an `<img>`, once it is there.
    drawing: Option<Drawing>,
}

/// What an element stands on.
#[derive(Clone, Copy)]
struct Ground {
    /// Its colour as the sender meant it, and what it is now.
    meant: Rgba,
    color: Rgba,
    /// Whether it was left as it is.
    stays: bool,
    /// Whether there is a picture in it, so that its colour tells little about any one place.
    has_picture: bool,
}

/// By day, the reader's paper is white.
const PAPER: Ground = Ground { meant: WHITE, color: DEFAULT_DARK_CANVAS, stays: false, has_picture: false };

/// What an element is to be given.
struct Paint {
    ground: Ground,
    ink: Rgba,
    properties: Properties,
    turns_picture: bool,
    /// Whether this may change once its place on the page is known.
    needs_place: bool,
}

/// Words of one element.
struct Words {
    ink: Rgba,
    place: BoundingRect,
    /// The translucent boxes under them, on the element they stand on; the lowest first.
    boxes: Vec<Rgba>,
}

impl DarkMail {
    /// Gives the elements of a styled document their colours. Returns whether anything changed; the
    /// caller then styles it again.
    pub fn paint(&mut self, doc: &mut BaseDocument, is_laid_out: bool) -> bool {
        let shown = self.read(doc);
        self.needs_places = false;
        let mut changed = Vec::new();
        for id in shown {
            let paint = self.paint_for(doc, id, is_laid_out);
            self.needs_places |= paint.needs_place;
            let outer = self.around(id).map_or(PAPER, |parent| parent.ground_of_blocks);
            let Some(part) = self.parts.get_mut(&id) else { continue };
            part.ground = paint.ground;
            part.ground_of_blocks = if part.is_inline { outer } else { paint.ground };
            part.new_ink = paint.ink;
            if let Some(drawing) = &mut part.drawing {
                let shown = doc.get_node_mut(id).and_then(Node::element_data_mut).and_then(|element| element.image_data_mut());
                shown.into_iter().for_each(|shown| drawing.show_in(shown, paint.turns_picture));
            }
            if part.painted != paint.properties {
                part.painted = paint.properties;
                changed.push(id);
            }
        }
        for id in &changed {
            if let Some(part) = self.parts.get_mut(id) {
                part.write(doc, *id);
            }
        }
        !changed.is_empty()
    }

    /// Whether nothing was painted yet.
    pub fn is_new(&self) -> bool {
        self.parts.is_empty()
    }

    /// Whether there is something that can only be painted once the document is laid out.
    pub fn needs_places(&self) -> bool {
        self.needs_places
    }

    // ----- what the sender painted -----------------------------------------------------------------

    /// Every element that is shown, each after the one it is in. Reads those that are new.
    fn read(&mut self, doc: &BaseDocument) -> Vec<NodeId> {
        let mut shown = Vec::new();
        let mut open = vec![(doc.root_element().id, None)];
        while let Some((id, parent)) = open.pop() {
            let Some(node) = doc.get_node(id) else { continue };
            let Some(styles) = shown_styles(node) else { continue };
            if !self.parts.contains_key(&id) {
                let part = self.part(doc, node, &styles, parent);
                self.parts.insert(id, part);
                self.tell_box(node);
            }
            if let Some(part) = self.parts.get_mut(&id) {
                part.take_pictures(node);
            }
            shown.push(id);
            open.extend(element_children(doc, id).into_iter().rev().map(|child| (child, Some(id))));
        }
        shown
    }

    fn part(&self, doc: &BaseDocument, node: &Node, styles: &ServoArc<ComputedValues>, parent: Option<NodeId>) -> Part {
        let text = styles.get_inherited_text();
        let around = parent.and_then(|id| self.parts.get(&id));
        let styles_around = parent.and_then(|id| doc.get_node(id)?.primary_styles());
        let inherits_ink = styles_around.is_some_and(|around| std::ptr::eq(around.get_inherited_text(), text));
        let ink = srgb(&text._webkit_text_fill_color.resolve_to_absolute(&text.color));
        // What shows up later may be in an element that has its new colours already.
        let ink = around.filter(|around| inherits_ink || ink == around.new_ink).map_or(ink, |around| around.ink);

        let border = styles.get_border();
        let edges = [
            (&border.border_top_color, border.border_top_style),
            (&border.border_right_color, border.border_right_style),
            (&border.border_bottom_color, border.border_bottom_style),
            (&border.border_left_color, border.border_left_style),
        ];
        let layers = Layers::of(doc, node.id, styles).map(Box::new);
        let is_inked = layers.is_some() && doc.resolved_style_value(node.id, "background-clip").contains("text");
        let ink = layers.as_ref().filter(|_| is_inked).and_then(|layers| layers.shade()).unwrap_or(ink);
        let display = styles.get_box().display;
        Part {
            parent,
            ink,
            inherits_ink,
            is_filled: !text._webkit_text_fill_color.is_currentcolor(),
            has_shadow: !text.text_shadow.0.is_empty(),
            has_words: has_words(node, styles),
            back: srgb(&styles.get_background().background_color.resolve_to_absolute(&text.color)),
            is_inked,
            layers,
            edges: edges.map(|(color, style)| {
                let is_seen = !matches!(style, BorderStyle::None | BorderStyle::Hidden);
                is_seen.then(|| srgb(&color.resolve_to_absolute(&text.color)))
            }),
            is_inline: display.outside() == DisplayOutside::Inline && display.inside() == DisplayInside::Flow,
            is_tiny: styles.get_font().font_size.computed_size().px() < 4.0,
            has_transitions: styles.get_ui().specifies_transitions(),
            letters: 0.0,
            light: 0.0,
            holds_boxes: false,
            ground: PAPER,
            ground_of_blocks: PAPER,
            new_ink: ink,
            painted: Vec::new(),
            written_style: None,
            drawing: None,
        }
    }

    /// Has the box an element stands on know of the element, and of its words.
    fn tell_box(&mut self, node: &Node) {
        let part = &self.parts[&node.id];
        let words = node.children.iter().filter_map(|child| Some(node.with(*child).text_data()?.content.trim().chars().count()));
        let letters = if part.has_words { words.sum::<usize>() as f64 } else { 0.0 };
        let light = letters * by_day(&part.ink).unwrap_or(part.ink).brightness();
        let is_box = part.is_box();
        if let Some(outer) = self.box_around(part.parent) {
            outer.holds_boxes |= is_box;
        }
        if let Some(own) = self.box_around(Some(node.id)) {
            own.letters += letters;
            own.light += light;
        }
    }

    /// The nearest box, from an element on outwards.
    fn box_around(&mut self, mut id: Option<NodeId>) -> Option<&mut Part> {
        while let Some(part) = id.and_then(|id| self.parts.get(&id)) {
            if part.is_box() {
                break;
            }
            id = part.parent;
        }
        self.parts.get_mut(&id?)
    }

    /// The element that one is in.
    fn around(&self, id: NodeId) -> Option<&Part> {
        self.parts.get(&self.parts.get(&id)?.parent?)
    }

    /// The words that stand on an element, its own and those in it with no picture, gradient or
    /// solid box of their own behind them.
    fn words_on(&self, doc: &BaseDocument, id: NodeId) -> Vec<Words> {
        let mut found = Vec::new();
        let mut open = vec![(id, Vec::new())];
        while let Some((at, mut boxes)) = open.pop() {
            let Some(part) = self.parts.get(&at) else { continue };
            if at != id && part.is_box() {
                if part.back.a > 0.9 || part.layers.is_some() {
                    continue;
                }
                boxes.push(part.back);
            }
            open.extend(element_children(doc, at).into_iter().map(|child| (child, boxes.clone())));
            if part.has_words && part.ink.a > 0.15 {
                found.extend(place_of_words(doc, at).map(|place| Words { ink: part.ink, place, boxes }));
            }
        }
        found
    }

    // ----- what becomes of it ----------------------------------------------------------------------

    fn paint_for(&self, doc: &BaseDocument, id: NodeId, is_laid_out: bool) -> Paint {
        let part = &self.parts[&id];
        let parent = self.around(id);
        let outer = parent.map_or(PAPER, |parent| if part.is_inline { parent.ground } else { parent.ground_of_blocks });
        let has_pictures = part.drawing.is_some() || part.layers.as_ref().is_some_and(|layers| layers.has_pictures());
        let needs_place = has_pictures || part.may_be_a_line(&outer);
        let place = (needs_place && is_laid_out).then(|| doc.get_client_bounding_rect(id)).flatten();
        let place = place.filter(|place| place.width >= 1.0 && place.height >= 1.0);

        let mut properties = Properties::new();
        let ground = if part.is_box() { self.paint_box(doc, id, &outer, place.as_ref(), &mut properties) } else { outer };

        // Tiny words in the colour of the paper are for machines, and would be specks in the dark.
        let is_hidden = part.is_tiny && legibility(&part.ink, &ground.meant) < 1.1;
        let ink = if is_hidden { ground.color } else { ink_on(&part.ink, &ground) };
        let (was, is) = parent.map_or((part.ink, part.ink), |parent| (parent.ink, parent.new_ink));
        let is_right = if part.inherits_ink { ink == is } else { ink == part.ink && was == is };
        if part.is_inked {
            properties.push(("background-image", "none".to_owned()));
            properties.push(("background-color", format_css_color(&CLEAR)));
            properties.push(("background-clip", "border-box".to_owned()));
        }
        if part.is_inked || !is_right {
            properties.push(("color", format_css_color(&ink)));
            if part.is_filled {
                properties.push(("-webkit-text-fill-color", format_css_color(&ink)));
            }
        }
        if part.has_shadow && ink != part.ink {
            properties.push(("text-shadow", "none".to_owned()));
        }
        for (side, edge) in ["border-top-color", "border-right-color", "border-bottom-color", "border-left-color"].into_iter().zip(part.edges) {
            let Some(edge) = edge else { continue };
            let new = part.edge_on(&edge, &outer, &ground);
            if new != edge {
                properties.push((side, format_css_color(&new)));
            }
        }
        let drawing = part.drawing.as_ref().zip(place).filter(|_| !ground.stays);
        let help = drawing.and_then(|(drawing, place)| drawing.help_on(place.height, &ground.meant, &ground.color));
        if let Some(Help::Pad(edge)) = help {
            let ground = format_css_color(&ground.meant);
            properties.push(("box-shadow", format!("0 0 0 {edge}px {ground}")));
            properties.push(("background-color", ground));
        }
        if part.has_transitions && !properties.is_empty() {
            properties.push(("transition", "none".to_owned()));
        }
        Paint { ground, ink, properties, turns_picture: help == Some(Help::Turned), needs_place: needs_place && !is_laid_out }
    }

    /// Paints the background of an element. Returns what the words in it stand on.
    fn paint_box(
        &self,
        doc: &BaseDocument,
        id: NodeId,
        outer: &Ground,
        place: Option<&BoundingRect>,
        properties: &mut Properties,
    ) -> Ground {
        let part = &self.parts[&id];
        let looks = part.layers.as_ref().map_or_else(Vec::new, |layers| layers.looks(place));
        let has_picture = looks.iter().any(|look| matches!(look, Look::Picture(_)));
        let has_parts = looks.iter().any(|look| matches!(look, Look::Part(_)));
        // What is seen of the box as a whole, or in the place of some of its words.
        let seen = |words: Option<&Words>, below: &Rgba, shown: &dyn Fn(&Rgba) -> Rgba| {
            looks.iter().rev().fold(composite_over(&shown(&part.back), below), |below, look| {
                let shade = match (look, words.map(|words| &words.place)) {
                    (Look::Colour(shade), _) => shown(shade),
                    (Look::Picture(picture), at) => at.or(place).map_or(CLEAR, |place| picture.shade_in(place)),
                    (Look::Part(picture), Some(place)) => picture.shade_in(place),
                    _ => CLEAR,
                };
                composite_over(&shade, &below)
            })
        };
        let as_written = |color: &Rgba| *color;
        // What is dark already helps the words on a picture.
        let in_the_dark = |color: &Rgba| if has_picture && color.brightness() < DARK { *color } else { dimmed(color) };

        let meant = seen(None, &outer.meant, &as_written);
        if place.is_some_and(|place| place.width <= 4.0 || place.height <= 4.0) && part.may_be_a_line(outer) {
            let color = part.back.turned();
            properties.push(("background-color", format_css_color(&color)));
            return Ground { meant, color: composite_over(&color, &outer.color), ..PAPER };
        }

        let light = meant.brightness();
        let has_light_words = part.light > part.letters * (light + 30.0);
        let is_bare = part.letters == 0.0 && !part.holds_boxes;
        let is_strong = light < DARK || (light < 190.0 && has_light_words) || (is_bare && meant.spread() > 120.0);
        let words = if has_picture || has_parts { self.words_on(doc, id) } else { Vec::new() };
        // What some of the words stand on.
        let under = |words: &Words, below: &Rgba, shown: &dyn Fn(&Rgba) -> Rgba, strength: u8| {
            let ground = composite_over(&veil(strength), &seen(Some(words), below, shown));
            words.boxes.iter().fold(ground, |below, color| composite_over(&shown(color), &below))
        };
        let are_read_as_it_is = || {
            let ground = Ground { meant, color: seen(None, &outer.color, &as_written), stays: true, has_picture };
            words.iter().all(|words| {
                let meant = under(words, &outer.meant, &as_written, 0);
                let now = under(words, &outer.color, &as_written, 0);
                legibility(&ink_on(&words.ink, &ground), &now) >= enough(&words.ink, &Ground { meant, ..ground })
            })
        };
        let are_read_under = |strength: u8| {
            words.iter().all(|words| can_read(&lifted(&words.ink, &DEFAULT_DARK_CANVAS), &under(words, &outer.color, &in_the_dark, strength)))
        };
        let stays = if has_picture { words.is_empty() || (light < PAPER_LIKE && are_read_as_it_is()) } else { is_strong };
        // As much of the dark paper on top as the words need.
        let strength = if stays { 0 } else { (0..20).find(|strength| are_read_under(*strength)).unwrap_or(20) };

        let shown: &dyn Fn(&Rgba) -> Rgba = if stays { &as_written } else { &in_the_dark };
        let color = composite_over(&veil(strength), &seen(None, &outer.color, shown));
        let mut back = shown(&part.back);
        if back.same_rgb(&outer.color) {
            // A box in the colour of what it lies on is none.
            back.a = 0.0;
        }
        if part.back.a > 0.0 && back != part.back {
            properties.push(("background-color", format_css_color(&back)));
        }
        if let Some(layers) = part.layers.as_ref().filter(|_| !stays) {
            let mut images = layers.recoloured(&looks, in_the_dark);
            if strength > 0 {
                properties.extend(layers.with_another_on_top());
                images.insert(0, filled_with(&veil(strength)));
            }
            properties.push(("background-image", images.join(", ")));
        }
        let is_solid = part.back.a > 0.9 || looks.iter().any(|look| matches!(look, Look::Colour(shade) if shade.a > 0.9));
        Ground { meant, color, stays, has_picture: has_picture || (outer.has_picture && !is_solid) }
    }
}

impl Part {
    fn is_box(&self) -> bool {
        !self.is_inked && (self.back.a > 0.0 || self.layers.is_some())
    }

    /// Whether it is a dark box without words that cannot be seen any more. If it is thin, it was a line.
    fn may_be_a_line(&self, outer: &Ground) -> bool {
        self.letters == 0.0
            && self.layers.is_none()
            && self.back.a > 0.5
            && self.back.brightness() < DARK
            && !outer.stays
            && contrast_ratio(&composite_over(&self.back, &outer.color), &outer.color) < 1.5
    }

    /// The colour of one of its borders.
    fn edge_on(&self, edge: &Rgba, outer: &Ground, ground: &Ground) -> Rgba {
        let is_part_of_box = self.back.a > 0.0 && edge.same_rgb(&self.back);
        if by_day(edge).is_some() || edge.a == 0.0 {
            return *edge;
        }
        if !outer.stays && contrast_ratio(&composite_over(edge, &outer.meant), &outer.meant) < 1.05 {
            // Not to be seen by day either.
            return outer.color;
        }
        if ground.stays {
            return *edge;
        }
        if is_part_of_box {
            return ground.color;
        }
        let is_colourful = edge.spread() > 60.0 && edge.brightness() < 190.0;
        if is_colourful && contrast_ratio(&composite_over(edge, &outer.color), &outer.color) >= 2.0 { *edge } else { edge.turned() }
    }

    /// Notes the pictures that came in since.
    fn take_pictures(&mut self, node: &Node) {
        if let Some(layers) = &mut self.layers {
            layers.take_pictures(node);
        }
        let shown = node.element_data().and_then(|element| element.image_data());
        if let Some(shown) = shown.filter(|shown| self.drawing.as_ref().is_none_or(|drawing| !drawing.is_shown_as(shown))) {
            self.drawing = Some(Drawing::new(shown));
        }
    }

    /// Puts what it was given in its `style` attribute, above everything else in the mail.
    fn write(&mut self, doc: &mut BaseDocument, id: NodeId) {
        let Some(element) = doc.get_node(id).and_then(Node::element_data) else { return };
        let written = self.written_style.get_or_insert_with(|| element.attr(local_name!("style")).unwrap_or_default().to_owned());
        let style = if written.contains('!') {
            // The reader document is in standards mode: quirks parsing only for SVG and MathML.
            let mut style = InlineStyle::parse(Some(written), element.name.ns != ns!(html));
            for (name, value) in &self.painted {
                style.set(name, value, true);
            }
            style.css_text()
        } else {
            let ours: String = self.painted.iter().map(|(name, value)| format!("{name}: {value} !important; ")).collect();
            ours + written
        };
        doc.mutate().set_attribute(id, QualName::new(None, ns!(), local_name!("style")), &style);
    }
}

/// The styles of an element that can be seen.
fn shown_styles(node: &Node) -> Option<impl Deref<Target = ServoArc<ComputedValues>> + '_> {
    node.primary_styles().filter(|styles| !styles.get_box().display.is_none() && styles.get_effects().opacity > 0.0)
}

/// Whether an element has words of its own that can be seen, or stands for a picture that is not
/// there with the words it has for it.
fn has_words(node: &Node, styles: &ComputedValues) -> bool {
    let is_text = |child: &NodeId| node.with(*child).text_data().is_some_and(|text| !text.content.trim().is_empty());
    let is_alt = || node.element_data().and_then(|element| element.broken_image.as_ref()).is_some_and(|image| image.alt.is_some());
    matches!(styles.get_inherited_box().visibility, Visibility::Visible)
        && styles.get_font().font_size.computed_size().px() > 0.0
        && (node.children.iter().any(is_text) || is_alt())
}

/// Where the words of an element are on the page: its lines, if it has any of its own, or all of it.
fn place_of_words(doc: &BaseDocument, id: NodeId) -> Option<BoundingRect> {
    let place = doc.get_client_bounding_rect(id)?;
    let node = doc.get_node(id)?;
    let Some(text) = node.element_data()?.inline_layout_data.as_ref() else { return Some(place) };
    let lines = text.layout.lines().map(|line| {
        let line = line.metrics();
        let start = f64::from(line.offset + line.inline_min_coord);
        let [top, bottom] = [line.block_min_coord, line.block_max_coord].map(f64::from);
        BoundingRect { x: start, y: top, width: f64::from(line.advance - line.hanging_advance), height: bottom - top }
    });
    let Some(lines) = lines.filter(|line| line.width >= 1.0).reduce(BoundingRect::union) else { return Some(place) };
    let (layout, scale) = (node.final_layout(), f64::from(text.layout.scale().max(1e-3)));
    let left = place.x + f64::from(layout.border.left + layout.padding.left);
    let top = place.y + f64::from(layout.border.top + layout.padding.top + text.block_offset);
    Some(BoundingRect {
        x: left + lines.x / scale,
        y: top + lines.y / scale,
        width: lines.width / scale,
        height: lines.height / scale,
    })
}

// ----- colours -------------------------------------------------------------------------------------

/// What a colour of the reader itself is by day.
fn by_day(color: &Rgba) -> Option<Rgba> {
    OURS.iter().find(|(ours, _)| ours == color).map(|(_, by_day)| *by_day)
}

fn legibility(ink: &Rgba, ground: &Rgba) -> f64 {
    contrast_ratio(&composite_over(ink, ground), ground)
}

fn can_read(ink: &Rgba, ground: &Rgba) -> bool {
    legibility(ink, ground) >= READABLE
}

/// The colour for words on a ground: on one that stays the sender's own, if they can be read there
/// about as well as they were meant to be.
fn ink_on(ink: &Rgba, ground: &Ground) -> Rgba {
    if ink.a <= 0.15 {
        // Hardly to be seen, or not at all.
        return if ink.a > 0.0 && !ground.stays { ink.turned() } else { *ink };
    }
    if !ground.stays {
        return lifted(ink, &ground.color);
    }
    if legibility(ink, &ground.color) >= enough(ink, ground) {
        return *ink;
    }
    by_day(ink).filter(|by_day| can_read(by_day, &ground.color)).unwrap_or_else(|| lifted(ink, &ground.color))
}

/// The contrast that words need where their ground stays: about what they were meant to have. That
/// says nothing where the reader's own words were not made for this ground, or where the words are
/// lost on it by day as well, since the box they were made for is missing. Those on a picture are
/// where they belong, and those in the very colour of their ground are hidden on purpose.
fn enough(ink: &Rgba, ground: &Ground) -> f64 {
    let by_day_legible = legibility(ink, &ground.meant);
    let is_lost = !ground.has_picture && (1.1..1.7).contains(&by_day_legible);
    if is_lost || by_day(ink).is_some() { READABLE } else { READABLE.min(by_day_legible * 0.95) }
}

/// A colour for words made light enough for a dark ground, or dark enough for a light one.
fn lifted(ink: &Rgba, ground: &Rgba) -> Rgba {
    let [hue, saturation, light] = rgb_to_hsl(ink.r, ink.g, ink.b);
    if saturation < 0.42 || relative_luminance(ground) >= 0.35 {
        return lift_foreground_for_background(ink, ground, None);
    }
    let contrast = legibility(ink, ground);
    let wanted = COLOURFUL.min(READABLE.max(contrast_ratio(&WHITE, ground) * 0.92));
    if contrast >= wanted || (light >= 0.72 && contrast >= READABLE) {
        return *ink;
    }
    // Words that are all but black are not meant to be colourful: they keep a hint of their hue.
    if ink.spread() < 77.0 && relative_luminance(ink) < 0.04 {
        let turned = ink.turned();
        let mut paler = (0..30).map(|n| turned.towards(&BLACK, f64::from(n) / 100.0));
        if let Some(color) = paler.find(|color| legibility(color, ground) <= AS_BLACK).filter(|color| can_read(color, ground)) {
            return color;
        }
    }
    // The others get as light as they need to be. More would have them glow.
    let lighter = |n: u8| {
        let [r, g, b] = hsl_to_rgb(hue, (saturation * 0.95).min(0.92), light + (0.96 - light) * f64::from(n) / 50.0);
        Rgba { r, g, b, a: ink.a }
    };
    (1..50).map(lighter).find(|color| legibility(color, ground) >= wanted).unwrap_or(lighter(50))
}

/// A light ground turned dark, in the same hue: white is the dark paper itself. Dark enough for the
/// words that turn light on it.
fn dimmed(color: &Rgba) -> Rgba {
    let turned = color.turned();
    if color.a < 0.95 {
        return if color.a > 0.0 { turned } else { *color };
    }
    if color.brightness() < DARK {
        return *color;
    }
    let (white, light) = (WHITE.turned(), color.brightness() / 255.0);
    let like_paper = |part: fn(&Rgba) -> f64| clamp255(part(&turned) + (part(&DEFAULT_DARK_CANVAS) - part(&white)) * light);
    let ground = Rgba { r: like_paper(|c| c.r), g: like_paper(|c| c.g), b: like_paper(|c| c.b), a: color.a };
    let words = BLACK.turned();
    (0..10).map(|n| ground.towards(&BLACK, f64::from(n) / 10.0)).find(|ground| can_read(&words, ground)).unwrap_or(BLACK)
}

/// The dark paper, seen through: nothing of it at 0, all of it at 20.
fn veil(strength: u8) -> Rgba {
    Rgba { a: f64::from(strength) / 20.0, ..DEFAULT_DARK_CANVAS }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(r: u8, g: u8, b: u8) -> Rgba {
        Rgba { r: r.into(), g: g.into(), b: b.into(), a: 1.0 }
    }

    #[test]
    fn white_becomes_the_dark_paper_and_tints_stay_faint() {
        assert_eq!(dimmed(&WHITE), DEFAULT_DARK_CANVAS);
        for light in [rgb(245, 245, 245), rgb(255, 253, 245), rgb(245, 243, 255), rgb(240, 253, 244)] {
            let dark = dimmed(&light);
            assert!(dark.brightness() < 45.0 && dark.spread() < 25.0, "{light:?} became {dark:?}");
        }
        // One that is dark already stays.
        assert_eq!(dimmed(&rgb(11, 31, 58)), rgb(11, 31, 58));
    }

    #[test]
    fn all_but_black_words_do_not_become_colourful() {
        for ink in [rgb(0, 0, 15), rgb(10, 37, 64), rgb(30, 27, 75), rgb(74, 44, 10), rgb(0, 61, 41)] {
            let light = lifted(&ink, &DEFAULT_DARK_CANVAS);
            assert!(light.spread() < 60.0 && legibility(&light, &DEFAULT_DARK_CANVAS) > 7.0, "{ink:?} became {light:?}");
        }
        // Blue words stay blue.
        assert!(lifted(&rgb(17, 85, 204), &DEFAULT_DARK_CANVAS).spread() > 100.0);
    }
}
