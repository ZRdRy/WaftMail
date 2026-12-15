//! Replays a recorded mail body scene with GPUI's native primitives.
//!
//! Text is drawn glyph by glyph through GPUI's platform text system (CoreText on macOS,
//! DirectWrite on Windows, the Linux text system elsewhere), using the glyph ids and positions
//! Parley computed, so the result is native text, selectable and crisp at any scale. Boxes become
//! GPUI quads, other shapes GPUI paths, images GPUI image sprites. Only commands that intersect
//! the visible region are drawn.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    point, px, size, App, Bounds, BoxShadow, ContentMask, Corners, FillOptions, FillRule, Font, PathStyle,
    FontFeatures, FontId, FontStyle, FontWeight, GlyphId, Hsla, PathBuilder, Pixels, Point,
    ChannelOrder, RenderImage, Rgba, SharedPixels, Window,
};
use smallvec::SmallVec;
use waftmail_mail_html::kurbo::{self, Affine, BezPath, PathEl, Shape};
use waftmail_mail_html::peniko::{self, Color, ImageAlphaType, ImageFormat};
use waftmail_mail_html::skrifa::{
    self, instance::LocationRef, raw::TableProvider, string::StringId, MetadataProvider, Tag,
};
use waftmail_mail_html::{Glyph, Paint, RenderCommand, Scene};

/// A scene with a precomputed bounding box per command, for culling.
pub struct PreparedScene {
    pub scene: Arc<Scene>,
    /// Decoded pixels shared by the document and GPUI. Count repeated tiles only once.
    pub(crate) image_bytes: usize,
    bounds: Vec<Option<kurbo::Rect>>,
    /// The pieces of each underline that skips the glyph ink it crosses (by command index): from
    /// and to, along the line's own x axis (see [`underline_pieces`]).
    underlines: HashMap<usize, Vec<(f64, f64)>>,
}

impl PreparedScene {
    pub fn new(scene: Arc<Scene>) -> Self {
        waftmail_mail_html::perf::time("waft:mail-prepare", || Self::prepare(scene))
    }

    fn prepare(scene: Arc<Scene>) -> Self {
        let mut blobs = std::collections::HashSet::new();
        let mut image_bytes = 0usize;
        let mut count_image = |brush: &Paint| {
            if let Paint::Image(image) = brush {
                let data = &image.image.data;
                if blobs.insert(data.id()) {
                    image_bytes = image_bytes.saturating_add(data.data().len());
                }
            }
        };
        let bounds = scene
            .commands
            .iter()
            .map(|cmd| match cmd {
                RenderCommand::Fill(f) => {
                    count_image(&f.brush);
                    Some(f.transform.transform_rect_bbox(f.shape.bounding_box()))
                }
                RenderCommand::Stroke(s) => {
                    count_image(&s.brush);
                    Some(s.transform.transform_rect_bbox(s.shape.bounding_box()).inflate(s.style.width, s.style.width))
                }
                RenderCommand::GlyphRun(g) => {
                    let mut rect: Option<kurbo::Rect> = None;
                    let fs = g.font_size as f64;
                    for glyph in &g.glyphs {
                        let p = g.transform * kurbo::Point::new(glyph.x as f64, glyph.y as f64);
                        let r = kurbo::Rect::new(p.x - fs, p.y - fs * 1.5, p.x + fs * 2.0, p.y + fs);
                        rect = Some(rect.map_or(r, |acc| acc.union(r)));
                    }
                    rect
                }
                RenderCommand::BoxShadow(b) => {
                    let r = b.box_shape.rect;
                    let grow = b.spread.abs() + b.std_dev * 3.0 + b.offset.hypot();
                    Some(b.transform.transform_rect_bbox(r).inflate(grow, grow))
                }
                _ => None,
            })
            .collect();
        let underlines = underline_pieces(&scene);
        Self { scene, image_bytes, bounds, underlines }
    }
}

/// A decoration line Blitz draws (`text_decorations::draw_decoration_line`, solid and double
/// lines): a horizontal line stroked with butt caps and no dashes, under a scale and a
/// translation. Its start and end x and its y, in its own coordinates.
fn decoration_line(s: &waftmail_mail_html::StrokeCommand) -> Option<(f64, f64, f64)> {
    let [a, b, c, d, _, _] = s.transform.as_coeffs();
    if b != 0.0 || c != 0.0 || a <= 0.0 || d <= 0.0 {
        return None;
    }
    if s.style.start_cap != kurbo::Cap::Butt || s.style.end_cap != kurbo::Cap::Butt || !s.style.dash_pattern.is_empty() {
        return None;
    }
    match s.shape.elements() {
        [PathEl::MoveTo(p0), PathEl::LineTo(p1)] if p0.y == p1.y && p1.x > p0.x => Some((p0.x, p1.x, p0.y)),
        _ => None,
    }
}

/// Where each underline of `scene` is drawn, skipping the glyph ink it crosses as WebKit's
/// default `text-decoration-skip-ink: auto` does ([`crate::skip_ink`]). An underline is a
/// [`decoration_line`] below the baseline of the glyphs over it (less than ¾ em below: a
/// line-through or an overline is above the baseline, the next line's text far below); the
/// glyphs whose origin is within its length are the text it decorates. Lines that cross no
/// ink are left whole and not listed. The second line of a `double` underline (the next
/// command, as long, as thick and lower) has the first one's gaps, as in WebKit, which
/// finds them for the first line and draws both with them.
fn underline_pieces(scene: &Scene) -> HashMap<usize, Vec<(f64, f64)>> {
    struct Run<'a> {
        index: usize,
        baseline: f64,
        em: f64,
        glyph: &'a waftmail_mail_html::GlyphRunCommand,
    }
    let lines: Vec<(usize, (f64, f64, f64))> = scene
        .commands
        .iter()
        .enumerate()
        .filter_map(|(i, cmd)| match cmd {
            RenderCommand::Stroke(s) => decoration_line(s).map(|l| (i, l)),
            _ => None,
        })
        .collect();
    let mut out = HashMap::new();
    if lines.is_empty() {
        return out;
    }
    let runs: Vec<Run> = scene
        .commands
        .iter()
        .enumerate()
        .filter_map(|(index, cmd)| match cmd {
            RenderCommand::GlyphRun(g) if !g.glyphs.is_empty() => {
                let [_, _, _, d, _, _] = g.transform.as_coeffs();
                let baseline = (g.transform * kurbo::Point::new(0.0, g.glyphs[0].y as f64)).y;
                Some(Run { index, baseline, em: g.font_size as f64 * d.abs(), glyph: g })
            }
            _ => None,
        })
        .collect();
    // Glyph outlines and whether a glyph's character is drawn through, per run and glyph.
    let mut outlines: HashMap<(usize, usize), Option<BezPath>> = HashMap::new();
    let mut through: HashMap<(u64, u32, u32), bool> = HashMap::new();
    let mut previous: Option<(usize, (f64, f64, f64), f64, Affine)> = None;
    for (i, (x0, x1, y)) in lines {
        let RenderCommand::Stroke(s) = &scene.commands[i] else { continue };
        let first = previous.replace((i, (x0, x1, y), s.style.width, s.transform));
        if let Some((j, (px0, px1, py), width, transform)) = first {
            if j + 1 == i && px0 == x0 && px1 == x1 && width == s.style.width && transform == s.transform && y > py {
                if let Some(pieces) = out.get(&j).cloned() {
                    out.insert(i, pieces);
                }
                previous = None;
                continue;
            }
        }
        let [a, _, _, d, e, f] = s.transform.as_coeffs();
        let (left, right) = (a * x0 + e, a * x1 + e);
        let half = s.style.width * d / 2.0;
        let (top, bottom) = (d * y + f - half, d * y + f + half);
        let centre = (top + bottom) / 2.0;
        let mut extents: Vec<(f64, f64)> = Vec::new();
        for run in runs.iter().filter(|r| r.baseline < centre && centre - r.baseline < 0.75 * r.em) {
            let g = run.glyph;
            let coords: SmallVec<[skrifa::instance::NormalizedCoord; 4]> =
                g.normalized_coords.iter().map(|c| skrifa::instance::NormalizedCoord::from_bits(*c)).collect();
            let mut unmapped: Vec<u32> = Vec::new();
            let mut crossing: Vec<(u32, (f64, f64))> = Vec::new();
            for (k, glyph) in g.glyphs.iter().enumerate() {
                let origin = g.transform * kurbo::Point::new(glyph.x as f64, glyph.y as f64);
                if origin.x < left - 0.5 || origin.x >= right {
                    continue;
                }
                let path = outlines
                    .entry((run.index, k))
                    .or_insert_with(|| glyph_outlines(&g.font_data, &coords, g.font_size, g.transform, std::slice::from_ref(glyph)).pop());
                let Some(path) = path else { continue };
                if let Some(extent) = crate::skip_ink::ink_extent(path.elements().iter().copied(), top, bottom) {
                    let key = (g.font_data.data.id(), g.font_data.index, glyph.id);
                    if !through.contains_key(&key) && !unmapped.contains(&glyph.id) {
                        unmapped.push(glyph.id);
                    }
                    crossing.push((glyph.id, extent));
                }
            }
            if !unmapped.is_empty() {
                let found = glyph_chars(&g.font_data, &unmapped);
                for (id, ch) in unmapped.iter().zip(found) {
                    through.insert((g.font_data.data.id(), g.font_data.index, *id), ch.is_some_and(crate::skip_ink::draws_through));
                }
            }
            for (id, (from, to)) in crossing {
                if !through.get(&(g.font_data.data.id(), g.font_data.index, id)).copied().unwrap_or(false) {
                    extents.push((from - left, to - left));
                }
            }
        }
        if extents.is_empty() {
            continue;
        }
        let pieces = crate::skip_ink::segments(&extents, bottom - top, right - left);
        out.insert(i, pieces.into_iter().map(|(p, q)| (x0 + p / a, x0 + q / a)).collect());
    }
    out
}

/// The character each of `glyphs` shows in `font`, through its character map (`None` for
/// glyphs only shaping makes, such as ligatures).
fn glyph_chars(font: &peniko::FontData, glyphs: &[u32]) -> Vec<Option<char>> {
    let mut out = vec![None; glyphs.len()];
    let Ok(face) = skrifa::FontRef::from_index(font.data.data(), font.index) else { return out };
    let mut left = glyphs.len();
    for (cp, gid) in face.charmap().mappings() {
        if let Some(slot) = glyphs.iter().position(|g| *g == gid.to_u32()) {
            if out[slot].is_none() {
                out[slot] = char::from_u32(cp);
                left -= 1;
                if left == 0 {
                    break;
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy)]
struct ResolvedFont {
    /// The platform font, or `None` to draw the glyphs' outlines as paths.
    id: Option<FontId>,
    color: bool,
}

/// Whether these font bytes are new to the platform text system (and are now recorded): the
/// fonts registered so far in this process, by content (two differently keyed 64-bit hashes
/// and the length).
fn register_font_once(bytes: &[u8]) -> bool {
    use std::hash::Hasher;
    static REGISTERED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<(u64, u64, usize)>>> =
        std::sync::LazyLock::new(Default::default);
    let hash = |salt: u64| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        hasher.write_u64(salt);
        hasher.write(bytes);
        hasher.finish()
    };
    let key = (hash(0), hash(0x9e37_79b9_7f4a_7c15), bytes.len());
    REGISTERED.lock().map(|mut set| set.insert(key)).unwrap_or(true)
}

/// Maps Parley font faces (file bytes + collection index + variation coordinates) to GPUI
/// font ids. A mapping is only accepted when GPUI's face has the same units-per-em and glyph
/// advances as the face Parley shaped with, so glyph ids are guaranteed to refer to the same
/// outlines.
#[derive(Default)]
pub struct FontMap {
    fonts: HashMap<(u64, u32, Vec<i16>), Option<ResolvedFont>>,
    registered_blobs: std::collections::HashSet<u64>,
    /// Faces whose text can't be drawn at all.
    pub unresolved: Vec<String>,
    /// Faces drawn as outlines because no platform font matches them.
    pub outlined: Vec<String>,
}

impl FontMap {
    /// `glyphs` is the run being drawn: the characters they show are what the platform
    /// cascades to the face for, if it has to be found that way.
    fn resolve(
        &mut self,
        font: &peniko::FontData,
        coords: &[skrifa::instance::NormalizedCoord],
        font_size: f32,
        glyphs: &[Glyph],
        window: &Window,
        cx: &App,
    ) -> Option<ResolvedFont> {
        let key = (
            font.data.id(),
            font.index,
            coords.iter().map(|c| c.to_bits()).collect::<Vec<_>>(),
        );
        if let Some(found) = self.fonts.get(&key) {
            return *found;
        }
        let resolved = self.resolve_uncached(font, coords, font_size, glyphs, window, cx);
        self.fonts.insert(key, resolved);
        resolved
    }

    fn resolve_uncached(
        &mut self,
        font: &peniko::FontData,
        coords: &[skrifa::instance::NormalizedCoord],
        font_size: f32,
        glyphs: &[Glyph],
        window: &Window,
        cx: &App,
    ) -> Option<ResolvedFont> {
        let bytes = font.data.data();
        let face = skrifa::FontRef::from_index(bytes, font.index).ok()?;
        let family = face
            .localized_strings(StringId::TYPOGRAPHIC_FAMILY_NAME)
            .english_or_first()
            .or_else(|| face.localized_strings(StringId::FAMILY_NAME).english_or_first())
            .map(|s| s.to_string())
            .unwrap_or_default();
        if std::env::var_os("WAFT_NATIVE_FONT_DEBUG").is_some() {
            let plain = face.localized_strings(StringId::FAMILY_NAME).english_or_first().map(|s| s.to_string());
            eprintln!("[font-debug] resolving {family:?} (family name {plain:?}) blob {} index {} coords {coords:?}", font.data.id(), font.index);
        }
        let attrs = face.attributes();
        let mut weight = attrs.weight.value();
        // Variable faces (e.g. the system UI font) carry their weight in the coordinates.
        for (index, (axis, coord)) in face.axes().iter().zip(coords.iter()).enumerate() {
            if axis.tag() == Tag::new(b"wght") {
                let c = unmap_avar(&face, index, coord.to_f32());
                weight = if c >= 0.0 {
                    axis.default_value() + c * (axis.max_value() - axis.default_value())
                } else {
                    axis.default_value() + c * (axis.default_value() - axis.min_value())
                };
            }
        }
        let style = match attrs.style {
            skrifa::attribute::Style::Normal => FontStyle::Normal,
            skrifa::attribute::Style::Italic => FontStyle::Italic,
            skrifa::attribute::Style::Oblique(_) => FontStyle::Oblique,
        };
        let color = [b"sbix", b"COLR", b"CBDT"]
            .iter()
            .any(|t| face.table_data(Tag::new(t)).is_some());
        let upem = face.head().ok()?.units_per_em() as u32;
        // Compare at the size the text is drawn at: optical-size axes make advances depend on it.
        let probe_size = font_size.clamp(6.0, 96.0);
        let probe = probe_glyphs(&face, coords, probe_size);
        // Advances can't tell apart faces whose widths are identical (a monospace family's
        // upright and italic faces), so a tall glyph's horizontal ink extent is compared too:
        // the slant moves it by a fifth of an em.
        let shape = if color { None } else { probe_shape(&face, coords, probe_size) };
        // A variable face (the system UI font) can only be asked of the platform by weight and
        // style, not at the exact variation coordinates it was laid out with: CoreText picks its
        // optical size from its own nominal size, so its advances differ by up to ~5% from the
        // laid-out ones. The face is still the same (same units per em and glyph order).
        let variable = face.axes().len() > 0;
        let relative = if variable { 0.06 } else { 0.02 };
        let same_metrics = |id: FontId| -> bool {
            let tolerance = (probe_size * relative).max(0.35);
            if let Some((ch, x_min, x_max)) = shape {
                if let Ok(bounds) = window.text_system().typographic_bounds(id, px(probe_size), ch) {
                    let gpui_min = f32::from(bounds.origin.x);
                    let gpui_max = gpui_min + f32::from(bounds.size.width);
                    if (gpui_min - x_min).abs() > tolerance * 2.0
                        || (gpui_max - x_max).abs() > tolerance * 2.0
                    {
                        return false;
                    }
                }
            }
            // The glyph's own advance: a shaped width would include the size-specific
            // tracking CoreText gives system fonts (-0.43px at 17px for San Francisco), which
            // the face's advances don't have.
            !probe.is_empty()
                && probe.iter().all(|(ch, advance)| {
                    window
                        .text_system()
                        .advance(id, px(probe_size), *ch)
                        .is_ok_and(|gpui| (f32::from(gpui.width) - advance).abs() <= tolerance)
                })
        };
        // The same glyphs: the platform face must give each probe character the glyph this face
        // has for it. Equal widths alone aren't enough: ".SF Arabic" carries San Francisco's
        // Latin letters (same advances, same units per em) under different glyph ids.
        let charmap = face.charmap();
        let same_glyph = |platform: Option<u32>, ch: char| {
            let own = charmap.map(ch).map(|g| g.to_u32());
            own.is_some_and(|g| g != 0 && platform == Some(g))
        };
        let same_glyphs = |font: &Font, id: FontId| -> bool {
            !probe.is_empty()
                && probe.iter().all(|(ch, _)| {
                    let text: gpui::SharedString = ch.to_string().into();
                    let run = gpui::TextRun { letter_spacing: Default::default(),
                        len: text.len(),
                        font: font.clone(),
                        color: gpui::black(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line = window.text_system().shape_line(text, px(probe_size), &[run], None);
                    line.runs.iter().any(|run| {
                        run.font_id == id && same_glyph(run.glyphs.first().map(|g| g.id.0), *ch)
                    })
                })
        };
        let verify = |font: &Font, id: FontId| {
            window.text_system().units_per_em(id) == upem && same_metrics(id) && same_glyphs(font, id)
        };

        // 1. By family name (and the platform UI font for the system face).
        let mut candidates: Vec<String> = Vec::new();
        if !family.is_empty() {
            candidates.push(family.clone());
        }
        let system_face = family.is_empty()
            || family.starts_with('.')
            || family == "System Font"
            || family.starts_with("SF Pro")
            || family.starts_with("SF NS");
        if system_face {
            candidates.push(".SystemUIFont".to_owned());
        }
        // The platform's font matching may weigh the face differently from its own tables
        // (GPUI's gives Helvetica Neue Medium a 530): ask with that weight too.
        let mut weights = vec![weight];
        if !variable {
            if let Some(platform) = platform_match_weight(&face) {
                if (platform - weight).abs() > 0.5 {
                    weights.push(platform);
                }
            }
        }
        let lookup = |name: &str| -> Option<FontId> {
            weights.iter().find_map(|&weight| {
                let font = Font {
                    family: name.to_owned().into(),
                    features: FontFeatures::default(),
                    fallbacks: None,
                    weight: FontWeight(weight),
                    style,
                };
                let id = window.text_system().resolve_font(&font);
                verify(&font, id).then_some(id)
            })
        };
        let debug = std::env::var_os("WAFT_NATIVE_FONT_DEBUG").is_some();
        for name in &candidates {
            if let Some(id) = lookup(name) {
                if debug {
                    eprintln!("[font-debug] {family:?} w{weight} {style:?} -> by name {name:?} shape {shape:?}");
                }
                return Some(ResolvedFont { id: Some(id), color });
            }
        }

        // 2. Through the platform's own fallback: shape a character this face covers and take
        //    the face the platform picked (covers colour emoji and faces hidden from family
        //    lists, without copying any font file). Characters the system font lacks come
        //    first: they make the platform cascade to the hidden face that covers them (such as
        //    ".PingFang UI SC" for CJK in the system font), which Latin probes never reach.
        //    The characters the run draws come first: the layout picked this face for them from
        //    the platform's cascade list, so the platform picks it for them again.
        let mut fallback_probes = drawn_chars(&face, glyphs, 3);
        fallback_probes.extend(
            ['中', 'あ', '한', 'ก', 'א', 'ا', 'अ', 'ক', 'த', 'ქ', 'Ա', 'ሀ']
                .into_iter()
                .filter(|ch| charmap.map(*ch).is_some_and(|gid| gid.to_u32() != 0)),
        );
        fallback_probes.extend(probe.iter().map(|(ch, _)| *ch));
        fallback_probes.dedup();
        // The cascade depends on the font it starts from: the system UI font's reaches its
        // hidden variants, Helvetica's and Times's the faces a Latin web font falls back to.
        // A colour face is only told apart by its units per em, which Apple Color Emoji and its
        // hidden UI variant (".Apple Color Emoji UI", drawn ~1px further right) share: start
        // from the cascade that reaches the one laid out.
        let cascade_from = if color && !family.starts_with('.') {
            ["Helvetica", "Times", ".SystemUIFont"]
        } else {
            [".SystemUIFont", "Helvetica", "Times"]
        };
        if debug {
            eprintln!("[font-debug] {family:?} w{weight} {style:?} fallback probes {fallback_probes:?} (glyphs {:?})", glyphs.iter().take(8).map(|g| g.id).collect::<Vec<_>>());
        }
        // Every glyph the platform shapes into face `id` for `chars` (through the same cascade)
        // is this face's glyph for that character, and there are at least two of them.
        let cascade_glyphs_match = |chars: &[char], font: &Font, id: FontId| -> bool {
            let text: String = chars.iter().collect();
            let run = gpui::TextRun { letter_spacing: Default::default(),
                len: text.len(),
                font: font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text.clone().into(), px(probe_size), &[run], None);
            let mut matched = 0;
            for run in line.runs.iter().filter(|run| run.font_id == id) {
                for glyph in run.glyphs.iter() {
                    let Some(ch) = text.get(glyph.index..).and_then(|rest| rest.chars().next()) else {
                        return false;
                    };
                    if !same_glyph(Some(glyph.id.0), ch) {
                        return false;
                    }
                    matched += 1;
                }
            }
            matched >= 2.min(chars.len())
        };
        for (ch, from) in fallback_probes
            .iter()
            .flat_map(|ch| cascade_from.iter().map(move |from| (ch, *from)))
        {
            let text: gpui::SharedString = ch.to_string().into();
            let font = Font {
                family: from.to_owned().into(),
                features: FontFeatures::default(),
                fallbacks: None,
                weight: FontWeight(weight),
                style,
            };
            let run = gpui::TextRun { letter_spacing: Default::default(),
                len: text.len(),
                font: font.clone(),
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(text, px(probe_size), &[run], None);
            for run in &line.runs {
                // Colour (bitmap) emoji faces: CoreText widens their advances at small sizes,
                // so only the face identity (units per em) is compared; glyph positions still
                // come from Parley.
                let same_face = if color {
                    window.text_system().units_per_em(run.font_id) == upem
                } else {
                    // The glyph the platform shaped for the character must be this face's, and
                    // the advances the same. Units per em may differ: PingFang UI's Text,
                    // Display and Watch faces share one glyph set under different units per em,
                    // and the platform picks Display for large text (as WebKit draws it).
                    same_glyph(run.glyphs.first().map(|g| g.id.0), *ch)
                        && same_metrics(run.font_id)
                        && (window.text_system().units_per_em(run.font_id) == upem
                            || cascade_glyphs_match(&fallback_probes, &font, run.font_id))
                };
                if debug && !same_face {
                    let got: Vec<(char, f32, Option<f32>)> = probe
                        .iter()
                        .map(|(c, adv)| (*c, *adv, window.text_system().advance(run.font_id, px(probe_size), *c).ok().map(|s| f32::from(s.width))))
                        .collect();
                    eprintln!("[font-debug]   {ch:?} from {from:?}: upem {} probes {got:?} size {probe_size}", window.text_system().units_per_em(run.font_id));
                }
                if same_face {
                    if debug {
                        eprintln!("[font-debug] {family:?} w{weight} {style:?} -> platform fallback for {ch:?} from {from:?} shape {shape:?}");
                    }
                    return Some(ResolvedFont { id: Some(run.font_id), color });
                }
            }
        }

        // 3. Web fonts (@font-face) are small and not installed: register their bytes once.
        //    System font files can be hundreds of megabytes and are never copied. The platform
        //    keeps what it is given for the life of the process, and a body made again (another
        //    theme, another mail with the same font) loads the font into a new blob, so the
        //    bytes are registered once per content, not per blob.
        const MAX_REGISTERED_FONT: usize = 8 * 1024 * 1024;
        if bytes.len() <= MAX_REGISTERED_FONT && self.registered_blobs.insert(font.data.id()) {
            if register_font_once(bytes) {
                let _ = cx.text_system().add_fonts(vec![Cow::Owned(bytes.to_vec())]);
            }
            for name in &candidates {
                if let Some(id) = lookup(name) {
                    if debug {
                        eprintln!("[font-debug] {family:?} w{weight} {style:?} -> registered bytes as {name:?} shape {shape:?} italic-angle {:?}", face.post().map(|p| p.italic_angle().to_f32()).ok());
                    }
                    return Some(ResolvedFont { id: Some(id), color });
                }
            }
        }

        if std::env::var_os("WAFT_NATIVE_FONT_DEBUG").is_some() {
            for name in &candidates {
                let id = window.text_system().resolve_font(&Font {
                    family: name.clone().into(),
                    features: FontFeatures::default(),
                    fallbacks: None,
                    weight: FontWeight(weight),
                    style,
                });
                let got: Vec<(char, f32, f32)> = probe
                    .iter()
                    .map(|(ch, adv)| (*ch, *adv, f32::from(window.text_system().layout_width(id, px(probe_size), *ch))))
                    .collect();
                eprintln!(
                    "[font-debug] {family:?} as {name:?}: upem parley {upem} gpui {} probes (char, parley, gpui) {got:?} coords {coords:?}",
                    window.text_system().units_per_em(id)
                );
            }
        }
        // 4. Draw the outlines: the face's own glyphs at the laid-out variation coordinates,
        //    as filled paths (without the platform's hinting and subpixel rendering, but the
        //    text is there). Colour glyphs have no outlines to draw.
        if !color && face.outline_glyphs().iter().next().is_some() {
            if debug {
                eprintln!("[font-debug] {family:?} w{weight} {style:?} -> outlines");
            }
            self.outlined.push(format!("{family} w{weight} {style:?}"));
            return Some(ResolvedFont { id: None, color });
        }
        self.unresolved.push(format!("{family} w{weight} {style:?}"));
        eprintln!("[reader] could not map font face {family:?} (weight {weight}) to a GPUI font");
        None
    }
}

/// The normalized coordinate on axis `axis_index` before the face's `avar` mapping, which layout
/// coordinates have been through, so that a weight read back from it is the one asked for.
/// PingFang SC's Regular (wght 400 on an axis from 100 to 600, default 500) is -0.25, but -0.3
/// after `avar`: read as a weight that is 380, for which the platform picks the Light face.
fn unmap_avar(face: &skrifa::FontRef, axis_index: usize, coord: f32) -> f32 {
    let Ok(avar) = face.avar() else {
        return coord;
    };
    let Some(Ok(map)) = avar.axis_segment_maps().iter().nth(axis_index) else {
        return coord;
    };
    let pairs: SmallVec<[(f32, f32); 8]> = map
        .axis_value_maps()
        .iter()
        .map(|pair| (pair.from_coordinate().to_f32(), pair.to_coordinate().to_f32()))
        .collect();
    for window in pairs.windows(2) {
        let ((from0, to0), (from1, to1)) = (window[0], window[1]);
        if (to0..=to1).contains(&coord) {
            return if to1 > to0 {
                from0 + (coord - to0) * (from1 - from0) / (to1 - to0)
            } else {
                from0
            };
        }
    }
    coord
}

/// The outlines of `glyphs` (positioned in the run, in scene coordinates) at `font_size`.
fn glyph_outlines(
    font: &peniko::FontData,
    coords: &[skrifa::instance::NormalizedCoord],
    font_size: f32,
    transform: Affine,
    glyphs: &[Glyph],
) -> Vec<BezPath> {
    struct Pen(BezPath);
    impl skrifa::outline::OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) { self.0.move_to((x as f64, -y as f64)); }
        fn line_to(&mut self, x: f32, y: f32) { self.0.line_to((x as f64, -y as f64)); }
        fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
            self.0.quad_to((cx0 as f64, -cy0 as f64), (x as f64, -y as f64));
        }
        fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
            self.0.curve_to((cx0 as f64, -cy0 as f64), (cx1 as f64, -cy1 as f64), (x as f64, -y as f64));
        }
        fn close(&mut self) { self.0.close_path(); }
    }
    let Ok(face) = skrifa::FontRef::from_index(font.data.data(), font.index) else {
        return Vec::new();
    };
    let outlines = face.outline_glyphs();
    let size = skrifa::instance::Size::new(font_size);
    glyphs
        .iter()
        .filter_map(|glyph| {
            let outline = outlines.get(skrifa::GlyphId::new(glyph.id))?;
            let mut pen = Pen(BezPath::new());
            let settings = skrifa::outline::DrawSettings::unhinted(size, LocationRef::new(coords));
            outline.draw(settings, &mut pen).ok()?;
            if pen.0.elements().is_empty() {
                return None;
            }
            Some(transform * Affine::translate((glyph.x as f64, glyph.y as f64)) * pen.0)
        })
        .collect()
}

/// The weight GPUI's font matching (font-kit) gives a face on macOS: CoreText's normalized
/// weight trait mapped onto 100-1000 through font-kit's own table, which puts Helvetica Neue
/// Medium (trait 0.23) at 530 and Heavy (0.56) at 780, so asking for the face's CSS weight
/// (500, 800) can get a neighbour.
#[cfg(target_os = "macos")]
fn platform_match_weight(face: &skrifa::FontRef) -> Option<f32> {
    use core_text::font_descriptor::TraitAccessors;
    let postscript = face
        .localized_strings(StringId::POSTSCRIPT_NAME)
        .english_or_first()?
        .to_string();
    // Hidden system faces (".AppleColorEmojiUI") can't be created by name: CoreText
    // substitutes Times New Roman and logs a note for each request.
    if postscript.starts_with('.') {
        return None;
    }
    let font = core_text::font::new_from_name(&postscript, 16.0).ok()?;
    // CoreText substitutes another font for a name it doesn't know.
    if font.postscript_name() != postscript {
        return None;
    }
    let value = font.all_traits().normalized_weight() as f32;
    const MAPPING: [f32; 9] = [-0.7, -0.5, -0.23, 0.0, 0.2, 0.3, 0.4, 0.6, 0.8];
    let upper = MAPPING.partition_point(|&v| v < value);
    let index = if MAPPING.get(upper) == Some(&value) || upper == 0 || upper >= MAPPING.len() {
        upper as f32
    } else {
        let (lower_value, upper_value) = (MAPPING[upper - 1], MAPPING[upper]);
        (upper - 1) as f32 + (value - lower_value) / (upper_value - lower_value)
    };
    Some(index * 100.0 + 100.0)
}

#[cfg(not(target_os = "macos"))]
fn platform_match_weight(_face: &skrifa::FontRef) -> Option<f32> {
    None
}

/// Up to `limit` characters that `glyphs` show in `face` (through its character map; glyphs
/// that only shaping produces, such as ligatures, have none).
fn drawn_chars(face: &skrifa::FontRef, glyphs: &[Glyph], limit: usize) -> Vec<char> {
    let mut wanted: Vec<u32> = Vec::new();
    for glyph in glyphs {
        if glyph.id != 0 && !wanted.contains(&glyph.id) {
            wanted.push(glyph.id);
            if wanted.len() >= 16 {
                break;
            }
        }
    }
    if wanted.is_empty() {
        return Vec::new();
    }
    // A glyph can have several code points (文 is also the Kangxi radical ⽂, U+2F42, and Arabic
    // letters have presentation forms); the ordinary one is the one the platform's cascade
    // lists are made for.
    let secondary = |cp: u32| {
        matches!(
            cp,
            0x2E80..=0x2FDF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
                | 0xE000..=0xF8FF | 0xF0000..
        )
    };
    let mut best: Vec<Option<char>> = vec![None; wanted.len()];
    for (cp, gid) in face.charmap().mappings() {
        let Some(slot) = wanted.iter().position(|g| *g == gid.to_u32()) else { continue };
        let Some(ch) = char::from_u32(cp).filter(|c| !c.is_control() && !c.is_whitespace()) else {
            continue;
        };
        match best[slot] {
            Some(have) if !secondary(have as u32) || secondary(cp) => {}
            _ => best[slot] = Some(ch),
        }
    }
    let mut out: Vec<char> = Vec::new();
    for ch in best.into_iter().flatten() {
        if !out.contains(&ch) {
            out.push(ch);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

/// A few (char, advance at `size`) pairs that identify a face.
fn probe_glyphs(
    face: &skrifa::FontRef,
    coords: &[skrifa::instance::NormalizedCoord],
    size: f32,
) -> Vec<(char, f32)> {
    let charmap = face.charmap();
    let metrics = face.glyph_metrics(skrifa::instance::Size::new(size), LocationRef::new(coords));
    let mut out = Vec::new();
    let preferred = ['a', 'W', 'g', '1', '中', '国', 'あ', 'Ж', '€', '😀', '❤', '★'];
    for ch in preferred {
        if let Some(gid) = charmap.map(ch) {
            if gid.to_u32() != 0 {
                if let Some(adv) = metrics.advance_width(gid) {
                    out.push((ch, adv));
                }
            }
        }
        if out.len() >= 3 {
            return out;
        }
    }
    // Faces without any of those characters: take whatever they map first.
    for (cp, gid) in charmap.mappings() {
        if out.len() >= 3 {
            break;
        }
        let Some(ch) = char::from_u32(cp) else { continue };
        if ch.is_control() || ch.is_whitespace() || gid.to_u32() == 0 {
            continue;
        }
        if let Some(adv) = metrics.advance_width(gid) {
            out.push((ch, adv));
        }
    }
    out
}

/// A tall glyph and its horizontal ink extent (min x, max x) at `size`.
fn probe_shape(
    face: &skrifa::FontRef,
    coords: &[skrifa::instance::NormalizedCoord],
    size: f32,
) -> Option<(char, f32, f32)> {
    struct Extent(f32, f32);
    impl skrifa::outline::OutlinePen for Extent {
        fn move_to(&mut self, x: f32, _y: f32) { self.0 = self.0.min(x); self.1 = self.1.max(x); }
        fn line_to(&mut self, x: f32, _y: f32) { self.0 = self.0.min(x); self.1 = self.1.max(x); }
        fn quad_to(&mut self, _cx0: f32, _cy0: f32, x: f32, _y: f32) { self.0 = self.0.min(x); self.1 = self.1.max(x); }
        fn curve_to(&mut self, _cx0: f32, _cy0: f32, _cx1: f32, _cy1: f32, x: f32, _y: f32) {
            self.0 = self.0.min(x);
            self.1 = self.1.max(x);
        }
        fn close(&mut self) {}
    }
    let charmap = face.charmap();
    let outlines = face.outline_glyphs();
    for ch in ['l', 'I', 'd', 'h', '|', '1'] {
        let Some(gid) = charmap.map(ch).filter(|g| g.to_u32() != 0) else { continue };
        let Some(glyph) = outlines.get(gid) else { continue };
        let mut extent = Extent(f32::MAX, f32::MIN);
        let settings = skrifa::outline::DrawSettings::unhinted(
            skrifa::instance::Size::new(size),
            LocationRef::new(coords),
        );
        if glyph.draw(settings, &mut extent).is_ok() && extent.0 < extent.1 {
            return Some((ch, extent.0, extent.1));
        }
    }
    None
}

/// A decoded picture's bytes, as GPUI's shared pixels hold them.
struct BlobBytes(peniko::Blob<u8>);

impl AsRef<[u8]> for BlobBytes {
    fn as_ref(&self) -> &[u8] {
        self.0.data()
    }
}

/// Images decoded by Blitz, uploaded once per image blob.
#[derive(Default)]
pub struct ImageMap {
    images: HashMap<u64, Arc<RenderImage>>,
}

impl ImageMap {
    fn get(&mut self, image: &peniko::ImageData) -> Option<Arc<RenderImage>> {
        if let Some(found) = self.images.get(&image.data.id()) {
            return Some(found.clone());
        }
        // The decoded pixels are shared, not copied: GPUI converts them to its BGRA only while
        // uploading them to the atlas (vendor/gpui, `SharedPixels`), so a picture is held once
        // on the CPU, by the document, and goes with it.
        let order = match image.format {
            ImageFormat::Rgba8 => ChannelOrder::Rgba,
            ImageFormat::Bgra8 => ChannelOrder::Bgra,
            _ => return None,
        };
        let pixels = SharedPixels::new(
            image.width,
            image.height,
            Arc::new(BlobBytes(image.data.clone())),
            order,
            image.alpha_type == ImageAlphaType::AlphaPremultiplied,
        )?;
        let render = Arc::new(RenderImage::from_shared(pixels));
        self.images.insert(image.data.id(), render.clone());
        Some(render)
    }
}

pub struct Painter<'a> {
    pub origin: Point<Pixels>,
    pub fonts: &'a mut FontMap,
    pub images: &'a mut ImageMap,
}

struct Layer {
    clip: Option<Bounds<Pixels>>,
    /// The clip's shape when it is a rectangle with rounded corners.
    rounded: Option<RoundedClip>,
    alpha: f32,
}

/// A clip that is a rectangle with rounded corners, in document coordinates: an element's
/// `border-radius` around its own image (CSS clips replaced content to the curve of its content
/// box) or around its content with `overflow: hidden`. GPUI clips to rectangles only, so a quad
/// or image drawn into such a clip takes the clip's radius at each corner it reaches, which is
/// the same drawing when it fills the corner.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RoundedClip {
    rect: kurbo::Rect,
    /// Top left, top right, bottom right, bottom left. GPUI's corners are circular, so an
    /// elliptical corner takes its smaller radius.
    radii: [f64; 4],
}

impl RoundedClip {
    /// The clip a `transform`ed `path` makes when that is a rounded rectangle (one closed outline
    /// with its corners on the bounding box's edges and the area of quarter-ellipse corners) and
    /// the transform keeps it one: a translation and a uniform scale.
    fn from_path(path: &BezPath, transform: Affine) -> Option<Self> {
        let [a, b, c, d, _, _] = transform.as_coeffs();
        if b.abs() > 1e-9 || c.abs() > 1e-9 || a <= 0.0 || (a - d).abs() > 1e-9 {
            return None;
        }
        let mut points: SmallVec<[kurbo::Point; 16]> = SmallVec::new();
        for (i, el) in path.elements().iter().enumerate() {
            match *el {
                PathEl::MoveTo(p) if i == 0 => points.push(p),
                PathEl::MoveTo(_) => return None,
                PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => points.push(p),
                PathEl::ClosePath => {}
            }
        }
        let rect = path.bounding_box();
        let (w, h) = (rect.width(), rect.height());
        if points.len() < 4 || w <= 0.0 || h <= 0.0 {
            return None;
        }
        const EPS: f64 = 1e-3;
        let on = |v: f64, edge: f64| (v - edge).abs() < EPS;
        let xs_on = |y: f64| points.iter().filter(move |p| on(p.y, y)).map(|p| p.x);
        let ys_on = |x: f64| points.iter().filter(move |p| on(p.x, x)).map(|p| p.y);
        let min = |it: &mut dyn Iterator<Item = f64>| it.fold(f64::INFINITY, f64::min);
        let max = |it: &mut dyn Iterator<Item = f64>| it.fold(f64::NEG_INFINITY, f64::max);
        // Each corner's horizontal and vertical radius: how far along the two edges it meets
        // the outline first reaches them.
        let corners = [
            (min(&mut xs_on(rect.y0)) - rect.x0, min(&mut ys_on(rect.x0)) - rect.y0),
            (rect.x1 - max(&mut xs_on(rect.y0)), min(&mut ys_on(rect.x1)) - rect.y0),
            (rect.x1 - max(&mut xs_on(rect.y1)), rect.y1 - max(&mut ys_on(rect.x1))),
            (min(&mut xs_on(rect.y1)) - rect.x0, rect.y1 - max(&mut ys_on(rect.x0))),
        ];
        if corners.iter().any(|&(rx, ry)| !rx.is_finite() || !ry.is_finite() || rx < -EPS || ry < -EPS) {
            return None;
        }
        if corners.iter().all(|&(rx, ry)| rx.max(ry) < EPS) {
            return None;
        }
        // A rectangle less its corners' areas outside their quarter ellipses.
        let expected = w * h
            - corners.iter().map(|&(rx, ry)| (1.0 - std::f64::consts::FRAC_PI_4) * rx * ry).sum::<f64>();
        if (path.area().abs() - expected).abs() > 0.01 * w * h + 0.5 {
            return None;
        }
        let rect = transform.transform_rect_bbox(rect);
        let radii = corners.map(|(rx, ry)| rx.min(ry).max(0.0) * a);
        Some(Self { rect, radii })
    }

    /// The radii the corners of `rect` (inside the clip) take from this clip: those of the
    /// clip's corners they lie on.
    fn corners_of(&self, rect: kurbo::Rect) -> [f64; 4] {
        const EPS: f64 = 0.5;
        let near = |a: f64, b: f64| (a - b).abs() < EPS;
        let c = self.rect;
        [
            if near(rect.x0, c.x0) && near(rect.y0, c.y0) { self.radii[0] } else { 0.0 },
            if near(rect.x1, c.x1) && near(rect.y0, c.y0) { self.radii[1] } else { 0.0 },
            if near(rect.x1, c.x1) && near(rect.y1, c.y1) { self.radii[2] } else { 0.0 },
            if near(rect.x0, c.x0) && near(rect.y1, c.y1) { self.radii[3] } else { 0.0 },
        ]
    }
}

/// `rect` cut to the rounded clips around it, and the radii its corners take from them.
fn round_to_clips(rect: kurbo::Rect, rounded: &[RoundedClip]) -> (kurbo::Rect, Corners<Pixels>) {
    let mut rect = rect;
    for clip in rounded {
        rect = rect.intersect(clip.rect);
    }
    let mut radii = [0.0f64; 4];
    for clip in rounded {
        for (r, c) in radii.iter_mut().zip(clip.corners_of(rect)) {
            *r = r.max(c);
        }
    }
    let corners = Corners {
        top_left: px(radii[0] as f32),
        top_right: px(radii[1] as f32),
        bottom_right: px(radii[2] as f32),
        bottom_left: px(radii[3] as f32),
    };
    (rect, corners)
}

/// A block can start half a pixel down even when every line advances a whole
/// number of pixels (e.g. a 1em margin at 14.5px). In the whole-pixel reader,
/// align a tied baseline to the same edge as its line box. GPUI normally
/// rounds ties towards zero, lifting every such line at 1x. Resolve only
/// exact ties, in device coordinates after scrolling, without moving the
/// layout, selection, or the other axis. Negative ties already round up.
#[inline]
fn reader_baseline(y: Pixels, scale: f32, whole: bool) -> Pixels {
    if whole {
        let device = f32::from(y) * scale;
        if device.fract() == 0.5 {
            return px(device.ceil() / scale);
        }
    }
    y
}

#[test]
fn preformatted_baselines_follow_the_pixel_grid_when_scrolled() {
    for line in 0..4 {
        let y = 18.5 + 16.0 + 24.0 * line as f32;
        assert_eq!(reader_baseline(px(y), 1.0, true), px(y + 0.5));
        assert_eq!(reader_baseline(px(y), 2.0, true), px(y));
        assert_eq!(reader_baseline(px(y), 1.0, false), px(y));
        for offset in [-1.0 / 64.0, 1.0 / 64.0, 0.5] {
            assert_eq!(reader_baseline(px(y + offset), 1.0, true), px(y + offset));
        }
    }
    assert_eq!(reader_baseline(px(-1.5), 1.0, true), px(-1.5));
    assert_eq!(reader_baseline(px(0.25), 2.0, true), px(0.5));
}

impl Painter<'_> {
    pub fn paint(&mut self, prepared: &PreparedScene, visible: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let whole = waftmail_mail_html::whole_css_metrics();
        let device_scale = window.scale_factor();
        let visible_doc = kurbo::Rect::new(
            f64::from(visible.origin.x - self.origin.x),
            f64::from(visible.origin.y - self.origin.y),
            f64::from(visible.origin.x - self.origin.x + visible.size.width),
            f64::from(visible.origin.y - self.origin.y + visible.size.height),
        );
        let mut layers: Vec<Layer> = Vec::new();
        for (index, (cmd, bounds)) in prepared.scene.commands.iter().zip(prepared.bounds.iter()).enumerate() {
            if let Some(b) = bounds {
                if b.intersect(visible_doc).is_zero_area() && !b.overlaps(visible_doc) {
                    continue;
                }
            }
            let clip = layers.iter().rev().find_map(|l| l.clip);
            let rounded: SmallVec<[RoundedClip; 2]> = layers.iter().filter_map(|l| l.rounded).collect();
            let alpha: f32 = layers.iter().map(|l| l.alpha).product();
            match cmd {
                RenderCommand::PushLayer(l) => {
                    let rect = self.to_bounds(l.transform.transform_rect_bbox(l.clip.bounding_box()));
                    layers.push(Layer {
                        clip: Some(intersect(clip, rect)),
                        rounded: RoundedClip::from_path(&l.clip, l.transform),
                        alpha: l.alpha,
                    });
                }
                RenderCommand::PushClipLayer(c) => {
                    let rect = self.to_bounds(c.transform.transform_rect_bbox(c.clip.bounding_box()));
                    layers.push(Layer {
                        clip: Some(intersect(clip, rect)),
                        rounded: RoundedClip::from_path(&c.clip, c.transform),
                        alpha: 1.0,
                    });
                }
                RenderCommand::PushMaskLayer(m) => {
                    let rect = self.to_bounds(m.transform.transform_rect_bbox(m.clip.bounding_box()));
                    layers.push(Layer { clip: Some(intersect(clip, rect)), rounded: None, alpha: 1.0 });
                }
                RenderCommand::PopLayer => {
                    layers.pop();
                }
                RenderCommand::Fill(f) => {
                    let mut path = f.shape.clone();
                    path.apply_affine(f.transform);
                    self.with_clip(clip, window, |this, window| {
                        this.fill(&path, &f.brush, f.brush_transform, f.transform, alpha, &rounded, window)
                    });
                }
                RenderCommand::Stroke(s) => {
                    // An underline around the ink it crosses: its pieces.
                    let pieces = prepared.underlines.get(&index).map(|pieces| {
                        let y = match s.shape.elements().first() {
                            Some(PathEl::MoveTo(p)) => p.y,
                            _ => 0.0,
                        };
                        let mut line = BezPath::new();
                        for &(from, to) in pieces {
                            line.move_to((from, y));
                            line.line_to((to, y));
                        }
                        line
                    });
                    let outline = kurbo::stroke(
                        pieces.as_ref().unwrap_or(&s.shape).iter(),
                        &s.style,
                        &kurbo::StrokeOpts::default(),
                        0.1,
                    );
                    let mut path = outline;
                    path.apply_affine(s.transform);
                    self.with_clip(clip, window, |this, window| {
                        this.fill(&path, &s.brush, s.brush_transform, s.transform, alpha, &[], window)
                    });
                }
                RenderCommand::GlyphRun(g) => {
                    let color = match &g.brush {
                        Paint::Solid(c) => to_hsla(*c, alpha * g.brush_alpha),
                        _ => continue,
                    };
                    let coords: SmallVec<[skrifa::instance::NormalizedCoord; 4]> = g
                        .normalized_coords
                        .iter()
                        .map(|c| skrifa::instance::NormalizedCoord::from_bits(*c))
                        .collect();
                    let Some(font) = self.fonts.resolve(&g.font_data, &coords, g.font_size, &g.glyphs, window, cx) else {
                        continue;
                    };
                    let scale = g.transform.as_coeffs()[0].abs().max(1e-6) as f32;
                    let font_size = px(g.font_size * scale);
                    let origin = self.origin;
                    let Some(font_id) = font.id else {
                        let outlines = glyph_outlines(&g.font_data, &coords, g.font_size, g.transform, &g.glyphs);
                        self.with_clip(clip, window, |this, window| {
                            for path in &outlines {
                                if let Some(p) = this.gpui_path_with(path, FillRule::NonZero) {
                                    window.paint_path(p, color);
                                }
                            }
                        });
                        continue;
                    };
                    self.with_clip(clip, window, |_, window| {
                        for glyph in &g.glyphs {
                            let p = g.transform * kurbo::Point::new(glyph.x as f64, glyph.y as f64);
                            let y = reader_baseline(origin.y + px(p.y as f32), device_scale, whole);
                            let at = point(origin.x + px(p.x as f32), y);
                            let id = GlyphId(glyph.id);
                            let _ = if font.color {
                                window.paint_emoji(at, font_id, id, font_size)
                            } else {
                                window.paint_glyph(at, font_id, id, font_size, color)
                            };
                        }
                    });
                }
                RenderCommand::BoxShadow(b) => {
                    let rect = self.to_bounds(b.transform.transform_rect_bbox(b.box_shape.rect));
                    let radii = b.box_shape.radii;
                    let corners = Corners {
                        top_left: px(radii.top_left.x.max(radii.top_left.y) as f32),
                        top_right: px(radii.top_right.x.max(radii.top_right.y) as f32),
                        bottom_right: px(radii.bottom_right.x.max(radii.bottom_right.y) as f32),
                        bottom_left: px(radii.bottom_left.x.max(radii.bottom_left.y) as f32),
                    };
                    let shadow = BoxShadow {
                        color: to_hsla(b.color, alpha),
                        offset: point(px(b.offset.x as f32), px(b.offset.y as f32)),
                        // GPUI's blur radius is the Gaussian's standard deviation, which is
                        // what Blitz hands over (half the CSS blur radius).
                        blur_radius: px(b.std_dev as f32),
                        spread_radius: px(b.spread as f32),
                        inset: matches!(b.kind, waftmail_mail_html::BoxShadowKind::Inset),
                    };
                    self.with_clip(clip, window, |_, window| {
                        if shadow.inset {
                            window.paint_inset_shadows(rect, corners, &[shadow]);
                        } else {
                            window.paint_drop_shadows(rect, corners, &[shadow]);
                        }
                    });
                }
            }
        }
    }

    fn with_clip(
        &mut self,
        clip: Option<Bounds<Pixels>>,
        window: &mut Window,
        f: impl FnOnce(&mut Self, &mut Window),
    ) {
        match clip {
            Some(bounds) => window.with_content_mask(Some(ContentMask { bounds }), |window| f(self, window)),
            None => f(self, window),
        }
    }

    fn to_bounds(&self, r: kurbo::Rect) -> Bounds<Pixels> {
        Bounds {
            origin: point(self.origin.x + px(r.x0 as f32), self.origin.y + px(r.y0 as f32)),
            size: size(px(r.width() as f32), px(r.height() as f32)),
        }
    }

    fn fill(
        &mut self,
        path: &BezPath,
        brush: &Paint,
        brush_transform: Option<Affine>,
        transform: Affine,
        alpha: f32,
        rounded: &[RoundedClip],
        window: &mut Window,
    ) {
        match brush {
            Paint::Solid(c) => {
                let color = to_hsla(*c, alpha);
                if color.a <= 0.0 {
                    return;
                }
                if let Some(rect) = axis_rect(path) {
                    let (rect, corners) = round_to_clips(rect, rounded);
                    if rect.is_zero_area() {
                        return;
                    }
                    window.paint_quad(gpui::fill(self.to_bounds(rect), color).corner_radii(corners));
                } else if let Some(p) = self.gpui_path(path) {
                    window.paint_path(p, color);
                }
            }
            Paint::Gradient(g) => self.fill_gradient(path, g, alpha, transform, window),
            Paint::Image(img) => {
                let Some(render) = self.images.get(&img.image) else { return };
                let (clip_rect, _) = round_to_clips(path.bounding_box(), rounded);
                if clip_rect.is_zero_area() {
                    return;
                }
                let clip = self.to_bounds(clip_rect);
                let full = transform * brush_transform.unwrap_or(Affine::IDENTITY);
                let dest = full.transform_rect_bbox(kurbo::Rect::new(
                    0.0,
                    0.0,
                    img.image.width as f64,
                    img.image.height as f64,
                ));
                let repeat_x = img.sampler.x_extend == peniko::Extend::Repeat;
                let repeat_y = img.sampler.y_extend == peniko::Extend::Repeat;
                let (tw, th) = (dest.width().max(0.5), dest.height().max(0.5));
                let pb = path.bounding_box();
                let (mut x0, mut y0) = (dest.x0, dest.y0);
                if repeat_x {
                    x0 -= ((x0 - pb.x0) / tw).ceil() * tw;
                }
                if repeat_y {
                    y0 -= ((y0 - pb.y0) / th).ceil() * th;
                }
                let mut y = y0;
                loop {
                    let mut x = x0;
                    loop {
                        let tile_rect = kurbo::Rect::new(x, y, x + tw, y + th);
                        let tile = self.to_bounds(tile_rect);
                        // GPUI rounds the visible part of the tile, so its corners are those
                        // of the tile cut to the clip.
                        let (_, corners) = round_to_clips(tile_rect.intersect(clip_rect), rounded);
                        let _ = window.paint_image(clip, tile, corners, render.clone(), 0, false);
                        x += tw;
                        if !repeat_x || x >= pb.x1 {
                            break;
                        }
                    }
                    y += th;
                    if !repeat_y || y >= pb.y1 {
                        break;
                    }
                }
            }
            _ => {}
        }
    }

    fn fill_gradient(
        &mut self,
        path: &BezPath,
        g: &peniko::Gradient,
        alpha: f32,
        transform: Affine,
        window: &mut Window,
    ) {
        let stops: Vec<(f32, Hsla)> = g
            .stops
            .iter()
            .map(|s| (s.offset, to_hsla(s.color.to_alpha_color(), alpha)))
            .collect();
        if stops.is_empty() {
            return;
        }
        let bbox = path.bounding_box();
        match g.kind {
            peniko::GradientKind::Linear(pos) => {
                let start = transform * pos.start;
                let end = transform * pos.end;
                let d = end - start;
                // CSS angle: 0deg points up, clockwise.
                let angle = (d.x.atan2(-d.y).to_degrees() as f32 + 360.0) % 360.0;
                let vertical = d.x.abs() < 1e-3;
                let horizontal = d.y.abs() < 1e-3;
                let rect_like = axis_rect(path).is_some();
                if (vertical || horizontal) && rect_like && stops.len() > 2 {
                    // Split into bands, each a two-stop gradient, so multi-stop CSS gradients
                    // keep every colour.
                    let len = if vertical { d.y } else { d.x };
                    let origin = if vertical { start.y } else { start.x };
                    for pair in stops.windows(2) {
                        let (o0, c0) = pair[0];
                        let (o1, c1) = pair[1];
                        let a = origin + len * o0 as f64;
                        let b = origin + len * o1 as f64;
                        let (lo, hi) = (a.min(b), a.max(b));
                        let band = if vertical {
                            kurbo::Rect::new(bbox.x0, lo.max(bbox.y0), bbox.x1, hi.min(bbox.y1))
                        } else {
                            kurbo::Rect::new(lo.max(bbox.x0), bbox.y0, hi.min(bbox.x1), bbox.y1)
                        };
                        if band.width() <= 0.0 || band.height() <= 0.0 {
                            continue;
                        }
                        let bg = gpui::linear_gradient(
                            angle,
                            gpui::linear_color_stop(c0, 0.0),
                            gpui::linear_color_stop(c1, 1.0),
                        );
                        window.paint_quad(gpui::fill(self.to_bounds(band), bg));
                    }
                    return;
                }
                let (o0, c0) = stops[0];
                let (o1, c1) = *stops.last().unwrap();
                let bg = gpui::linear_gradient(
                    angle,
                    gpui::linear_color_stop(c0, o0),
                    gpui::linear_color_stop(c1, o1),
                );
                if let Some(rect) = axis_rect(path) {
                    window.paint_quad(gpui::fill(self.to_bounds(rect), bg));
                } else if let Some(p) = self.gpui_path(path) {
                    window.paint_path(p, bg);
                }
            }
            _ => {
                // Radial and conic gradients: average colour until a native shader exists.
                let n = stops.len() as f32;
                let avg = stops.iter().fold(Hsla::default(), |acc, (_, c)| Hsla {
                    h: c.h,
                    s: acc.s + c.s / n,
                    l: acc.l + c.l / n,
                    a: acc.a + c.a / n,
                });
                if let Some(p) = self.gpui_path(path) {
                    window.paint_path(p, avg);
                }
            }
        }
    }

    fn gpui_path(&self, path: &BezPath) -> Option<gpui::Path> {
        self.gpui_path_with(path, FillRule::EvenOdd)
    }

    fn gpui_path_with(&self, path: &BezPath, fill_rule: FillRule) -> Option<gpui::Path> {
        let o = self.origin;
        let pt = |p: kurbo::Point| point(o.x + px(p.x as f32), o.y + px(p.y as f32));
        let mut builder =
            PathBuilder::fill().with_style(PathStyle::Fill(FillOptions { fill_rule }));
        for el in path.elements() {
            match *el {
                PathEl::MoveTo(p) => builder.move_to(pt(p)),
                PathEl::LineTo(p) => builder.line_to(pt(p)),
                PathEl::QuadTo(c, p) => builder.curve_to(pt(p), pt(c)),
                PathEl::CurveTo(c1, c2, p) => builder.cubic_bezier_to(pt(p), pt(c1), pt(c2)),
                PathEl::ClosePath => builder.close(),
            }
        }
        builder.build().ok()
    }
}

fn intersect(a: Option<Bounds<Pixels>>, b: Bounds<Pixels>) -> Bounds<Pixels> {
    match a {
        Some(a) => a.intersect(&b),
        None => b,
    }
}

/// Returns the rectangle if the path is an axis-aligned rectangle.
fn axis_rect(path: &BezPath) -> Option<kurbo::Rect> {
    let mut pts: SmallVec<[kurbo::Point; 5]> = SmallVec::new();
    for el in path.elements() {
        match *el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => pts.push(p),
            PathEl::ClosePath => {}
            _ => return None,
        }
        if pts.len() > 5 {
            return None;
        }
    }
    if pts.len() == 5 && (pts[4] - pts[0]).hypot() < 1e-6 {
        pts.pop();
    }
    if pts.len() != 4 {
        return None;
    }
    let rect = kurbo::Rect::from_points(pts[0], pts[2]);
    let on_edge = |p: kurbo::Point| {
        ((p.x - rect.x0).abs() < 1e-6 || (p.x - rect.x1).abs() < 1e-6)
            && ((p.y - rect.y0).abs() < 1e-6 || (p.y - rect.y1).abs() < 1e-6)
    };
    pts.iter().all(|p| on_edge(*p)).then_some(rect)
}

fn to_hsla(c: Color, alpha: f32) -> Hsla {
    let [r, g, b, a] = c.components;
    Rgba { r, g, b, a: a * alpha }.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(shape: impl Shape) -> BezPath {
        shape.to_path(0.1)
    }

    fn near_rect(a: kurbo::Rect, b: kurbo::Rect) -> bool {
        [a.x0 - b.x0, a.y0 - b.y0, a.x1 - b.x1, a.y1 - b.y1].iter().all(|d| d.abs() < 1e-9)
    }

    #[test]
    fn rounded_rect_clip_keeps_its_radii() {
        let shape = kurbo::RoundedRect::new(10.0, 20.0, 110.0, 70.0, (4.0, 8.0, 12.0, 16.0));
        let clip = RoundedClip::from_path(&path(shape), Affine::IDENTITY).expect("a rounded rect");
        assert!(near_rect(clip.rect, kurbo::Rect::new(10.0, 20.0, 110.0, 70.0)), "{:?}", clip.rect);
        for (got, want) in clip.radii.iter().zip([4.0, 8.0, 12.0, 16.0]) {
            assert!((got - want).abs() < 1e-6, "{:?}", clip.radii);
        }
    }

    #[test]
    fn circle_clip_is_fully_rounded() {
        // An avatar: `border-radius: 50%` on a 130px square image.
        let clip = RoundedClip::from_path(&path(kurbo::Circle::new((65.0, 65.0), 65.0)), Affine::IDENTITY)
            .expect("a circle");
        assert!(clip.radii.iter().all(|r| (r - 65.0).abs() < 1e-6), "{:?}", clip.radii);
    }

    #[test]
    fn translated_and_scaled_clip_moves_and_scales() {
        let shape = kurbo::RoundedRect::new(0.0, 0.0, 50.0, 20.0, 5.0);
        let transform = Affine::translate((100.0, 40.0)) * Affine::scale(2.0);
        let clip = RoundedClip::from_path(&path(shape), transform).expect("a rounded rect");
        assert!(near_rect(clip.rect, kurbo::Rect::new(100.0, 40.0, 200.0, 80.0)), "{:?}", clip.rect);
        assert!(clip.radii.iter().all(|r| (r - 10.0).abs() < 1e-6), "{:?}", clip.radii);
    }

    #[test]
    fn other_clips_are_not_rounded_rects() {
        // A plain rectangle is a rectangular clip already.
        assert!(RoundedClip::from_path(&path(kurbo::Rect::new(0.0, 0.0, 10.0, 10.0)), Affine::IDENTITY).is_none());
        // A triangle touches its bounding box's edges but isn't a rounded rect.
        let mut triangle = BezPath::new();
        triangle.move_to((0.0, 0.0));
        triangle.line_to((10.0, 10.0));
        triangle.line_to((0.0, 10.0));
        triangle.close_path();
        assert!(RoundedClip::from_path(&triangle, Affine::IDENTITY).is_none());
        // Rotated, GPUI couldn't round it.
        let shape = path(kurbo::RoundedRect::new(0.0, 0.0, 50.0, 20.0, 5.0));
        assert!(RoundedClip::from_path(&shape, Affine::rotate(0.3)).is_none());
    }

    #[test]
    fn quads_take_the_radii_of_the_corners_they_reach() {
        let clip = RoundedClip {
            rect: kurbo::Rect::new(0.0, 0.0, 200.0, 100.0),
            radii: [8.0, 8.0, 8.0, 8.0],
        };
        // A header band across the top of a rounded card: top corners rounded, cut to the card.
        let (rect, corners) = round_to_clips(kurbo::Rect::new(-5.0, -5.0, 205.0, 30.0), &[clip]);
        assert_eq!(rect, kurbo::Rect::new(0.0, 0.0, 200.0, 30.0));
        assert_eq!(
            [corners.top_left, corners.top_right, corners.bottom_right, corners.bottom_left],
            [px(8.0), px(8.0), px(0.0), px(0.0)]
        );
        // Content inside the card keeps square corners.
        let (_, corners) = round_to_clips(kurbo::Rect::new(20.0, 40.0, 180.0, 60.0), &[clip]);
        assert_eq!(corners, Corners::default());
    }

    #[test]
    fn web_font_bytes_are_registered_once_per_content() {
        // A body made again loads its @font-face into a new blob with the same bytes.
        let face = b"waftmail test font bytes, register once".to_vec();
        assert!(register_font_once(&face));
        assert!(!register_font_once(&face.clone()));
        // Other bytes, or the same bytes cut short, are another font.
        assert!(register_font_once(b"waftmail test font bytes, another face"));
        assert!(register_font_once(&face[..face.len() - 1]));
    }
}
