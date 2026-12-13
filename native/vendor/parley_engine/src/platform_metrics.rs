// WAFTMAIL: line metrics as the platform browser engine reads them, so `line-height: normal`
// and baseline placement match the WebView reader this replaces.
//
// macOS (WebKit on CoreText): CoreText takes ascent, descent and leading from `hhea`, whatever
// OS/2's USE_TYPO_METRICS says (HarfBuzz, which Parley follows otherwise, honours that bit, and
// fonts such as PingFang set it). WebKit then adds 15% of the em box to the ascent of Times,
// Helvetica and Courier, and moves part of Hiragino's large line gap into its descent
// (`Font::platformInit` in WebCore's FontCoreText.cpp). The line spacing WebKit uses for
// `line-height: normal` is round(ascent) + round(descent) + round(gap) taken before the
// Hiragino change. Parley sums the rounded values it is given, so `line_metrics` leaves the
// Hiragino change out and line heights stay exact; the change is the separate
// `content_descent`, from which Parley sizes text boxes and shares out the leading.
//
// Two CoreText adjustments were measured against `CTFontGetAscent`/`Descent`/`Leading` on
// macOS 27 (native/docs: line metrics): the hidden CJK and emoji variants CoreText cascades to
// from the system UI font (".PingFang UI SC", ".Hiragino Kaku Gothic Interface", ".Apple
// Color Emoji UI", and ".CJK Symbols Fallback SC" for kana) report the system font's metrics
// (0.9668 / 0.2109 em, its hhea), not their own; elsewhere Apple Color Emoji reports its hhea
// at the size it is drawn at (`apple_emoji_size`). Every other font the system UI font
// cascades to reports its own hhea (".SF Hebrew", ".ThonburiUI", ".SF Devanagari", Noto Sans
// Myanmar, Zapf Dingbats...), the ".SF" script faces with no line gap (".SF Arabic"'s hhea
// has one), and so does the CJK Symbols Fallback face given the symbols the UI font made for
// Chinese or Japanese hides (`[`, `“`, `①`). WebKit makes the line box from those, so
// Hebrew after the system font makes a 19px line at 16px, Thai 22px.
//
// Other platforms keep Parley's HarfBuzz metrics for now.

use std::cell::RefCell;
use std::collections::HashMap;
use std::vec::Vec;

#[derive(Clone, Copy)]
struct UnitMetrics {
    units_per_em: f32,
    ascender: f32,
    descender: f32,
    line_gap: f32,
    family: Family,
}

#[derive(Clone, Copy, PartialEq)]
enum Family {
    /// Times, Helvetica or Courier: WebKit pads the ascent.
    PaddedClassic,
    Hiragino,
    /// A hidden CJK or emoji variant of the system UI font's cascade: CoreText gives it the
    /// system UI font's metrics.
    SystemUiCascade,
    /// A hidden San Francisco script face (".SF Hebrew", ".SF Arabic", ".SF Devanagari"):
    /// CoreText reports its hhea ascent and descent and no line gap.
    SfScript,
    /// The hidden CJK Symbols Fallback faces. Reached through the system UI font's cascade
    /// (for kana), CoreText gives them the UI font's metrics; given the symbols the UI font
    /// made for Chinese or Japanese hides (`[`, `·`, `“`, `①`; shaped with `ui_cascade`
    /// off), their own (0.952 / 0.241 em).
    CjkSymbolsFallback,
    AppleColorEmoji,
    Other,
}

std::thread_local! {
    static CACHE: RefCell<HashMap<(usize, usize, u32), Option<UnitMetrics>>> =
        RefCell::new(HashMap::new());
}

fn unit_metrics(data: &[u8], index: u32) -> Option<UnitMetrics> {
    let key = (data.as_ptr() as usize, data.len(), index);
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() > 512 {
            cache.clear();
        }
        *cache.entry(key).or_insert_with(|| read_unit_metrics(data, index))
    })
}

/// WAFTMAIL: the descent WebKit gives the font's text boxes, given the font's line metrics: as
/// `descent`, except that WebKit makes a Hiragino face's descent 3px when it is less and the
/// line gap is at least 3px, taking the difference from the line gap ("allow room for marked
/// text underlines", `Font::platformInit`). The line spacing stays as it was; the text box's
/// content area grows (a 15px Hiragino text box is 16.2px tall, not 15px).
pub(crate) fn content_descent(
    data: &[u8],
    index: u32,
    ui_cascade: bool,
    descent: f32,
    line_gap: f32,
) -> f32 {
    if !cfg!(target_os = "macos") || ui_cascade {
        return descent;
    }
    match unit_metrics(data, index) {
        Some(unit) if unit.family == Family::Hiragino && descent < 3. && line_gap >= 3. => 3.,
        _ => descent,
    }
}

/// (ascent, descent, line gap) in px for the font at `font_size`, all positive, or `None` to
/// keep the HarfBuzz metrics.
pub(crate) fn line_metrics(
    data: &[u8],
    index: u32,
    font_size: f32,
    ui_cascade: bool,
) -> Option<(f32, f32, f32)> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let unit = unit_metrics(data, index);
    if ui_cascade && unit.is_none_or(|unit| unit.family == Family::CjkSymbolsFallback) {
        // The San Francisco hhea: 1980 / 432 / 0 in 2048 units.
        return Some((font_size * 1980.0 / 2048.0, font_size * 432.0 / 2048.0, 0.0));
    }
    let unit = unit?;
    if unit.family == Family::SystemUiCascade {
        // The San Francisco hhea: 1980 / 432 / 0 in 2048 units.
        return Some((font_size * 1980.0 / 2048.0, font_size * 432.0 / 2048.0, 0.0));
    }
    let scale = if unit.family == Family::AppleColorEmoji {
        apple_emoji_size(font_size)
    } else {
        font_size
    } / unit.units_per_em;
    let mut ascent = unit.ascender * scale;
    let descent = unit.descender * scale;
    let gap = if unit.family == Family::SfScript { 0.0 } else { unit.line_gap * scale };
    match unit.family {
        Family::PaddedClassic => ascent += ((ascent + descent) * 0.15 + 0.5).floor(),
        Family::Hiragino
        | Family::SystemUiCascade
        | Family::SfScript
        | Family::CjkSymbolsFallback
        | Family::AppleColorEmoji
        | Family::Other => {}
    }
    Some((ascent, descent, gap))
}

/// WAFTMAIL: the size CoreText draws Apple Color Emoji at for `font_size`.
///
/// Measured on macOS 27 with `CTFontGetBoundingRectsForGlyphs` and `CTFontGetAscent` at every
/// half pixel from 2px to 60px: up to 24px CoreText draws the bitmaps (and, for Apple Color
/// Emoji itself, takes ascent and descent) at a larger size than asked for -- 1.25 times the
/// size up to 16px, then 20px at 16px rising to 24px at 24px. The hidden UI variant the system
/// UI font cascades to (".Apple Color Emoji UI") is drawn the same, but keeps the system
/// font's ascent and descent.
pub(crate) fn apple_emoji_size(font_size: f32) -> f32 {
    if font_size <= 16.0 {
        font_size * 1.25
    } else if font_size <= 24.0 {
        20.0 + (font_size - 16.0) / 2.0
    } else {
        font_size
    }
}

/// An Apple Color Emoji face's units per em and its `trak` table's normal track.
struct AppleEmoji {
    units_per_em: f32,
    /// (size, tracking in font units), by size.
    track: Vec<(f32, f32)>,
}

impl AppleEmoji {
    fn read(data: &[u8], index: u32) -> Option<Self> {
        use read_fonts::{TableProvider, types::NameId};
        let font = read_fonts::FontRef::from_index(data, index).ok()?;
        let name = font.name().ok()?;
        let strings = name.string_data();
        let is_apple_emoji = name.name_record().iter().any(|record| {
            record.name_id() == NameId::FAMILY_NAME
                && record.string(strings).is_ok_and(|value| {
                    let value: std::string::String = value.chars().collect();
                    matches!(value.as_str(), "Apple Color Emoji" | ".Apple Color Emoji UI")
                })
        });
        if !is_apple_emoji {
            return None;
        }
        let units_per_em = f32::from(font.head().ok()?.units_per_em());
        if units_per_em <= 0.0 {
            return None;
        }
        let mut track = Vec::new();
        if let Ok(trak) = font.trak()
            && let Some(Ok(horiz)) = trak.horiz()
        {
            let offset_data = trak.offset_data();
            let entries = horiz.track_table();
            // The normal track (0), or the font's only one: Apple Color Emoji's sole track is
            // named -1, and CoreText applies it.
            let entry = entries
                .iter()
                .find(|entry| entry.track().to_f32() == 0.0)
                .or_else(|| (entries.len() == 1).then(|| &entries[0]));
            if let (Some(entry), Some(sizes)) = (entry, horiz.size_table(offset_data))
                && let Some(values) = entry.per_size_values(offset_data, horiz.n_sizes())
            {
                track = sizes
                    .iter()
                    .zip(values)
                    .map(|(size, value)| (size.get().to_f32(), f32::from(value.get())))
                    .collect();
            }
        }
        Some(Self { units_per_em, track })
    }

    /// The tracking at `font_size` in font units: interpolated between the table's sizes,
    /// clamped to its first and last, and truncated to a whole unit (see harfrust's `aat::trak`).
    fn tracking(&self, font_size: f32) -> f32 {
        let (Some(&(first_size, first)), Some(&(last_size, last))) =
            (self.track.first(), self.track.last())
        else {
            return 0.0;
        };
        let value = if font_size <= first_size {
            first
        } else if font_size >= last_size {
            last
        } else {
            self.track
                .windows(2)
                .find(|pair| font_size <= pair[1].0)
                .map_or(last, |pair| {
                    let ((a, va), (b, vb)) = (pair[0], pair[1]);
                    if b > a { va + (vb - va) * (font_size - a) / (b - a) } else { vb }
                })
        };
        value.trunc()
    }
}

std::thread_local! {
    static APPLE_EMOJI: RefCell<HashMap<(usize, usize, u32), Option<std::rc::Rc<AppleEmoji>>>> =
        RefCell::new(HashMap::new());
}

fn apple_emoji(data: &[u8], index: u32) -> Option<std::rc::Rc<AppleEmoji>> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let key = (data.as_ptr() as usize, data.len(), index);
    APPLE_EMOJI.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() > 512 {
            cache.clear();
        }
        cache
            .entry(key)
            .or_insert_with(|| AppleEmoji::read(data, index).map(std::rc::Rc::new))
            .clone()
    })
}

/// WAFTMAIL: give an Apple Color Emoji run the advances CoreText gives it.
///
/// A glyph's advance is its `hmtx` advance plus the face's `trak` value at the font size,
/// scaled to the size the glyph is drawn at ([`apple_emoji_size`]) and rounded to a whole
/// pixel: 21px at 16px for Apple Color Emoji, 23px for its UI variant (whose tracking is
/// larger), where the font's own advance is 16px. Matches `CTFontGetAdvancesForGlyphs` at every
/// half pixel from 2px to 60px for both faces (macOS 27). `positions` must come from shaping
/// without `trak` ([`applies_tracking`] turns it off for these faces); other fonts are left as
/// they are.
pub(crate) fn apple_emoji_advances(
    data: &[u8],
    index: u32,
    font_size: f32,
    positions: &mut [harfrust::GlyphPosition],
) {
    if font_size <= 0.0 {
        return;
    }
    let Some(emoji) = apple_emoji(data, index) else {
        return;
    };
    let drawn = apple_emoji_size(font_size);
    let tracking = emoji.tracking(font_size);
    for position in positions.iter_mut().filter(|position| position.x_advance != 0) {
        let advance =
            (drawn * (position.x_advance as f32 + tracking) / emoji.units_per_em + 0.5).floor();
        // Back in font units at the layout's scale (font size / units per em).
        position.x_advance = (advance * emoji.units_per_em / font_size).round() as i32;
    }
}

std::thread_local! {
    static HIDDEN: RefCell<HashMap<(usize, usize, u32), TrackingInfo>> =
        RefCell::new(HashMap::new());
}

/// WAFTMAIL: whether shaping applies the font's AAT `trak` (size-specific tracking) table.
///
/// CoreText applies `trak` to the hidden system UI fonts it uses for `system-ui` (".SF NS",
/// ".PingFang UI SC"), and to a variable font asked for a `wght` other than that of the
/// instance it was created as. WebKit asks every font it finds by family name, and every
/// fallback font, for the CSS weight (`UnrealizedCoreTextFont::modifyFromContext`); a font
/// found by its PostScript or full name is left as it is. Measured on macOS 27 with PingFang
/// SC at 14px, where `trak` adds 0.02em to every glyph:
/// - `font-family: PingFang SC` gives the Regular instance (400): tracked at any weight but
///   400 (weights above 600 are clamped to the axis, but 600 is still not 400);
/// - `font-family: PingFangSC-Semibold` is never tracked;
/// - CJK after Arial or Helvetica falls back to the instance CoreText picks for the primary
///   face's weight (Regular after ArialMT, Light after Helvetica-Light, Semibold after
///   Arial-BoldMT), so bold text (700, clamped to 600) after a bold face is not tracked,
///   while `font-weight: 500` after ArialMT is.
///
/// (WebKit caches the fallback font per primary font and character, so a document whose
/// first use of a fallback is at another weight than later ones keeps the first one's
/// tracking; that order dependence is not modelled.)
///
/// `instance_weight` is the weight of the instance the font was created as: `None` for the
/// regular instance a family name gives. Elsewhere the browser engines shape with HarfBuzz,
/// which applies `trak` to any font with `trak` and `STAT` tables, as HarfRust does.
pub(crate) fn applies_tracking(
    data: &[u8],
    index: u32,
    synthesis: &parlance::Synthesis,
    named_instance: bool,
    instance_weight: Option<f32>,
) -> bool {
    if !cfg!(target_os = "macos") {
        return true;
    }
    // Apple Color Emoji's tracking is part of the advances `apple_emoji_advances` gives it.
    if apple_emoji(data, index).is_some() {
        return false;
    }
    let key = (data.as_ptr() as usize, data.len(), index);
    let info = HIDDEN.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() > 512 {
            cache.clear();
        }
        cache
            .entry(key)
            .or_insert_with(|| TrackingInfo::read(data, index))
            .clone()
    });
    if info.hidden {
        return true;
    }
    let Some(axis) = info.weight_axis else {
        return false;
    };
    if named_instance {
        return false;
    }
    let requested = synthesis
        .variation_settings()
        .find(|(tag, _)| tag.to_bytes() == *b"wght")
        .map_or(axis.default, |(_, value)| value);
    let instance = info.instance_weight(instance_weight.unwrap_or(400.0));
    (requested.clamp(axis.min, axis.max) - instance).abs() > 0.5
}

#[derive(Clone, Copy)]
struct WeightAxis {
    min: f32,
    default: f32,
    max: f32,
}

#[derive(Clone)]
struct TrackingInfo {
    hidden: bool,
    weight_axis: Option<WeightAxis>,
    /// The `wght` of each named instance.
    instances: Vec<f32>,
}

impl TrackingInfo {
    fn read(data: &[u8], index: u32) -> Self {
        use read_fonts::{TableProvider, types::Tag};
        let hidden = is_hidden_system_font(data, index);
        let empty = Self {
            hidden,
            weight_axis: None,
            instances: Vec::new(),
        };
        let Ok(font) = read_fonts::FontRef::from_index(data, index) else {
            return empty;
        };
        let Ok(fvar) = font.fvar() else {
            return empty;
        };
        let Ok(axes) = fvar.axes() else {
            return empty;
        };
        let Some(position) = axes
            .iter()
            .position(|axis| axis.axis_tag() == Tag::new(b"wght"))
        else {
            return empty;
        };
        let axis = &axes[position];
        let weight_axis = WeightAxis {
            min: axis.min_value().to_f32(),
            default: axis.default_value().to_f32(),
            max: axis.max_value().to_f32(),
        };
        let instances = fvar
            .instances()
            .map(|instances| {
                instances
                    .iter()
                    .filter_map(|instance| instance.ok())
                    .filter_map(|instance| instance.coordinates.get(position).map(|c| c.get().to_f32()))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            hidden,
            weight_axis: Some(weight_axis),
            instances,
        }
    }

    /// The named instance nearest `weight` (CoreText's pick of a face for a weight), or
    /// `weight` within the axis if the font has none.
    fn instance_weight(&self, weight: f32) -> f32 {
        let nearest = self.instances.iter().copied().min_by(|a, b| {
            (a - weight)
                .abs()
                .partial_cmp(&(b - weight).abs())
                .unwrap_or(core::cmp::Ordering::Equal)
                // On a tie, the lighter instance.
                .then(a.partial_cmp(b).unwrap_or(core::cmp::Ordering::Equal))
        });
        match (nearest, self.weight_axis) {
            (Some(nearest), _) => nearest,
            (None, Some(axis)) => weight.clamp(axis.min, axis.max),
            (None, None) => weight,
        }
    }
}

/// A hidden system font: its family name starts with a period.
fn is_hidden_system_font(data: &[u8], index: u32) -> bool {
    use read_fonts::{TableProvider, types::NameId};
    let Ok(font) = read_fonts::FontRef::from_index(data, index) else {
        return false;
    };
    let Ok(name) = font.name() else {
        return false;
    };
    let strings = name.string_data();
    name.name_record().iter().any(|record| {
        record.name_id() == NameId::FAMILY_NAME
            && record
                .string(strings)
                .is_ok_and(|value| value.chars().next() == Some('.'))
    })
}

fn read_unit_metrics(data: &[u8], index: u32) -> Option<UnitMetrics> {
    use read_fonts::{TableProvider, types::NameId};
    let font = read_fonts::FontRef::from_index(data, index).ok()?;
    let units_per_em = f32::from(font.head().ok()?.units_per_em());
    let hhea = font.hhea().ok()?;
    let ascender = f32::from(hhea.ascender().to_i16());
    let descender = -f32::from(hhea.descender().to_i16());
    let line_gap = f32::from(hhea.line_gap().to_i16()).max(0.0);
    if units_per_em <= 0.0 || (ascender == 0.0 && descender == 0.0) {
        return None;
    }
    let mut family = Family::Other;
    if let Ok(name) = font.name() {
        let strings = name.string_data();
        for record in name.name_record() {
            if record.name_id() != NameId::FAMILY_NAME {
                continue;
            }
            let Ok(value) = record.string(strings) else { continue };
            let value: std::string::String = value.chars().collect();
            if matches!(value.as_str(), "Times" | "Helvetica" | "Courier") {
                family = Family::PaddedClassic;
                break;
            }
            if value.starts_with("Hiragino") {
                family = Family::Hiragino;
                break;
            }
            if value == "Apple Color Emoji" {
                family = Family::AppleColorEmoji;
                break;
            }
            if value.starts_with(".CJK Symbols Fallback") {
                family = Family::CjkSymbolsFallback;
                break;
            }
            if value.starts_with(".PingFang")
                || value.starts_with(".Hiragino")
                || value.starts_with(".Apple Color Emoji")
            {
                family = Family::SystemUiCascade;
                break;
            }
            if value.starts_with(".SF ") && value != ".SF NS" {
                family = Family::SfScript;
                break;
            }
        }
    }
    Some(UnitMetrics { units_per_em, ascender, descender, line_gap, family })
}
