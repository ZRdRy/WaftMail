//! The scene's two fonts, made as WebKit makes them for the canvas, and text set with them.
//!
//! - The wordmark is `600 46u px ui-rounded`: the system font's rounded design with its weight
//!   axis at 600 (WebKit sets a variable font's `wght` to the CSS weight itself, not to the
//!   nearest named instance, 590.8 for Semibold).
//! - The tagline is `500 15.5u px -apple-system`: San Francisco with `wght` 500 and `opsz` at
//!   the font size. Characters it lacks take the first font of the system font's default
//!   cascade list that has them, in its face of the same weight, as WebKit's font cascade does
//!   (PingFang's interface face for Chinese, Hiragino's Medium interface face for kana). CoreText's own fallback from that
//!   instance would give kana to the CJK Symbols Fallback face, which WebKit doesn't use.
//!
//! WebKit keeps font sizes and measured widths as `float`, and so does this module.

use crate::canvas::{Canvas, Color, Ref};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::attributed_string::CFMutableAttributedString;
use core_foundation::base::{CFRange, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::geometry::CGPoint;
use core_text::font::{CTFont, CTFontRef};
use core_text::font_descriptor::{
    kCTFontFamilyNameAttribute, kCTFontTraitsAttribute, kCTFontVariationAttribute, kCTFontWeightTrait, CTFontDescriptor,
    CTFontDescriptorRef,
};
use core_text::line::CTLine;
use core_text::string_attributes::{kCTFontAttributeName, kCTForegroundColorFromContextAttributeName};
use std::collections::HashMap;
use std::sync::OnceLock;

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontCreateUIFontForLanguage(ui_type: u32, size: f64, language: CFStringRef) -> CTFontRef;
    fn CTFontCreateCopyWithAttributes(font: CTFontRef, size: f64, matrix: *const c_void, attributes: CTFontDescriptorRef) -> CTFontRef;
    fn CTFontCreateWithFontDescriptor(descriptor: CTFontDescriptorRef, size: f64, matrix: *const c_void) -> CTFontRef;
    fn CTFontDescriptorCreateWithAttributes(attributes: CFDictionaryRef) -> CTFontDescriptorRef;
    fn CTFontCopyDefaultCascadeListForLanguages(font: CTFontRef, languages: CFArrayRef) -> CFArrayRef;
    fn CTFontGetGlyphsForCharacters(font: CTFontRef, characters: *const u16, glyphs: *mut u16, count: isize) -> bool;
    static kCTLanguageAttributeName: CFStringRef;
}
use std::ffi::c_void;

const UI_FONT_SYSTEM: u32 = 2;
const WGHT: i64 = 0x7767_6874;
const OPSZ: i64 = 0x6F70_737A;

fn variation(font: &CTFont, size: f64, axes: &[(i64, f64)]) -> CTFont {
    let pairs: Vec<(CFNumber, CFNumber)> = axes.iter().map(|&(tag, v)| (CFNumber::from(tag), CFNumber::from(v))).collect();
    let variations = CFDictionary::from_CFType_pairs(&pairs);
    let key = unsafe { CFString::wrap_under_get_rule(kCTFontVariationAttribute) };
    let attributes = CFDictionary::from_CFType_pairs(&[(key, variations.as_CFType())]);
    unsafe {
        let descriptor = CTFontDescriptor::wrap_under_create_rule(CTFontDescriptorCreateWithAttributes(
            attributes.as_concrete_TypeRef(),
        ));
        CTFont::wrap_under_create_rule(CTFontCreateCopyWithAttributes(
            font.as_concrete_TypeRef(),
            size,
            std::ptr::null(),
            descriptor.as_concrete_TypeRef(),
        ))
    }
}

/// `600 <size>px ui-rounded`.
pub(crate) fn rounded_font(size: f64) -> CTFont {
    let size = size as f32 as f64;
    // The system font's rounded design ("NSCTFontUIFontDesignRounded", the descriptor AppKit's
    // `withDesign(.rounded)` makes), then its weight axis set to the CSS weight.
    let traits = CFDictionary::from_CFType_pairs(&[(
        CFString::from_static_string("NSCTFontUIFontDesignTrait"),
        CFString::from_static_string("NSCTFontUIFontDesignRounded").as_CFType(),
    )]);
    let key = unsafe { CFString::wrap_under_get_rule(kCTFontTraitsAttribute) };
    let attributes = CFDictionary::from_CFType_pairs(&[(key, traits.as_CFType())]);
    let base = unsafe {
        let descriptor = CTFontDescriptor::wrap_under_create_rule(CTFontDescriptorCreateWithAttributes(
            attributes.as_concrete_TypeRef(),
        ));
        CTFont::wrap_under_create_rule(CTFontCreateWithFontDescriptor(
            descriptor.as_concrete_TypeRef(),
            size,
            std::ptr::null(),
        ))
    };
    variation(&base, size, &[(WGHT, 600.0), (OPSZ, size)])
}

/// The system font's default cascade list (the fonts `-apple-system` falls back to), which is
/// the same at every size and weight.
fn cascade_list() -> &'static [CTFontDescriptor] {
    static LIST: OnceLock<Vec<CTFontDescriptor>> = OnceLock::new();
    LIST.get_or_init(|| unsafe {
        let ui = CTFont::wrap_under_create_rule(CTFontCreateUIFontForLanguage(UI_FONT_SYSTEM, 16.0, std::ptr::null()));
        let list = CTFontCopyDefaultCascadeListForLanguages(ui.as_concrete_TypeRef(), std::ptr::null());
        if list.is_null() {
            return Vec::new();
        }
        let list: CFArray<CTFontDescriptor> = CFArray::wrap_under_create_rule(list);
        list.iter().map(|d| d.clone()).collect()
    })
}

/// `500 <size>px -apple-system, …`, with the fonts it falls back to, made as needed.
pub(crate) struct SystemFont {
    size: f64,
    weight: f64,
    primary: CTFont,
    fallbacks: Vec<Option<CTFont>>,
}

impl SystemFont {
    pub fn new(size: f64, weight: f64) -> SystemFont {
        let size = size as f32 as f64;
        let ui = unsafe { CTFont::wrap_under_create_rule(CTFontCreateUIFontForLanguage(UI_FONT_SYSTEM, size, std::ptr::null())) };
        let primary = variation(&ui, size, &[(WGHT, weight), (OPSZ, size)]);
        SystemFont { size, weight, primary, fallbacks: vec![None; cascade_list().len()] }
    }

    /// The font a character is drawn in: the primary font if it has it, else the first font
    /// of the cascade list that does.
    fn font_for(&mut self, ch: char) -> CTFont {
        if has_glyphs(&self.primary, ch) {
            return self.primary.clone();
        }
        let list = cascade_list();
        for i in 0..list.len() {
            let font = self.fallbacks[i].get_or_insert_with(|| fallback_font(&list[i], self.size, self.weight));
            if has_glyphs(font, ch) {
                return font.clone();
            }
        }
        self.primary.clone()
    }
}

/// The face of a cascade-list font at the CSS `weight`: the family's face of that weight
/// (Hiragino's interface family has a Medium face for 500, with the same advances as its
/// Regular but heavier, wider-set strokes), with a variable font's weight axis set to it too
/// (PingFang's interface face is variable).
fn fallback_font(descriptor: &CTFontDescriptor, size: f64, weight: f64) -> CTFont {
    let plain = unsafe {
        CTFont::wrap_under_create_rule(CTFontCreateWithFontDescriptor(descriptor.as_concrete_TypeRef(), size, std::ptr::null()))
    };
    // AppKit's weights for the CSS ones (NSFontWeightRegular, Medium, …).
    let trait_weight = match weight as u32 {
        0..=149 => -0.8,
        150..=249 => -0.6,
        250..=349 => -0.4,
        350..=449 => 0.0,
        450..=549 => 0.23,
        550..=649 => 0.3,
        650..=749 => 0.4,
        750..=849 => 0.56,
        _ => 0.62,
    };
    let traits = CFDictionary::from_CFType_pairs(&[(
        unsafe { CFString::wrap_under_get_rule(kCTFontWeightTrait) },
        CFNumber::from(trait_weight).as_CFType(),
    )]);
    let attributes = CFDictionary::from_CFType_pairs(&[
        (unsafe { CFString::wrap_under_get_rule(kCTFontFamilyNameAttribute) }, CFString::new(&plain.family_name()).as_CFType()),
        (unsafe { CFString::wrap_under_get_rule(kCTFontTraitsAttribute) }, traits.as_CFType()),
    ]);
    let weighted = unsafe {
        let d = CTFontDescriptor::wrap_under_create_rule(CTFontDescriptorCreateWithAttributes(attributes.as_concrete_TypeRef()));
        CTFont::wrap_under_create_rule(CTFontCreateWithFontDescriptor(d.as_concrete_TypeRef(), size, std::ptr::null()))
    };
    // Matching by family can land elsewhere for a family it doesn't know; keep the plain face then.
    let base = if weighted.family_name() == plain.family_name() { weighted } else { plain };
    variation(&base, size, &[(WGHT, weight)])
}

fn has_glyphs(font: &CTFont, ch: char) -> bool {
    let mut units = [0u16; 2];
    let units = ch.encode_utf16(&mut units);
    let mut glyphs = [0u16; 2];
    unsafe {
        CTFontGetGlyphsForCharacters(font.as_concrete_TypeRef(), units.as_ptr(), glyphs.as_mut_ptr(), units.len() as isize)
            && glyphs[..units.len()].iter().all(|&g| g != 0)
    }
}

/// A run of text laid out with kerning and ligatures, as `measureText`/`fillText` set it.
pub(crate) struct Line {
    /// The advance width, as `measureText(text).width` (a `float`).
    pub width: f64,
    runs: Vec<(CTFont, Vec<u16>, Vec<CGPoint>)>,
}

/// Where the font for each character isn't given, the whole text is set in `font`.
pub(crate) enum Fonts<'a> {
    One(&'a CTFont),
    Cascade(&'a mut SystemFont),
}

pub(crate) fn line(text: &str, fonts: Fonts) -> Line {
    if text.is_empty() {
        return Line { width: 0.0, runs: Vec::new() };
    }
    let mut string = CFMutableAttributedString::new();
    string.replace_str(&CFString::new(text), CFRange::init(0, 0));
    let from_context = CFBoolean::true_value();
    // An explicit, undetermined language: without one Core Text takes the language from a
    // Chinese or Japanese font and squeezes CJK punctuation at the ends of the line ("、" set
    // alone is 8.44 px wide instead of its 16.58 px advance), which WebKit's canvas doesn't do.
    let language = CFString::from_static_string("und");
    let set = |string: &mut CFMutableAttributedString, start: isize, end: isize, font: &CTFont| {
        let range = CFRange::init(start, end - start);
        string.set_attribute(range, unsafe { kCTFontAttributeName }, font);
        string.set_attribute(range, unsafe { kCTForegroundColorFromContextAttributeName }, &from_context);
        string.set_attribute(range, unsafe { kCTLanguageAttributeName }, &language);
    };
    match fonts {
        Fonts::One(font) => {
            let len = string.char_len();
            set(&mut string, 0, len, font)
        }
        Fonts::Cascade(system) => {
            // Consecutive characters in the same font share a run.
            let mut start = 0isize;
            let mut current: Option<CTFont> = None;
            let mut at = 0isize;
            for ch in text.chars() {
                let font = system.font_for(ch);
                let same = current.as_ref().is_some_and(|c| c.as_concrete_TypeRef() == font.as_concrete_TypeRef());
                if !same {
                    if let Some(c) = current.take() {
                        set(&mut string, start, at, &c);
                    }
                    start = at;
                    current = Some(font);
                }
                at += ch.len_utf16() as isize;
            }
            if let Some(c) = current {
                set(&mut string, start, at, &c);
            }
        }
    }
    let line = CTLine::new_with_attributed_string(string.as_concrete_TypeRef());
    let width = line.get_typographic_bounds().width as f32 as f64;
    let font_key = unsafe { CFString::wrap_under_get_rule(kCTFontAttributeName) };
    let runs = line
        .glyph_runs()
        .iter()
        .filter_map(|run| {
            let font = run.attributes()?.find(&font_key)?.downcast::<CTFont>()?;
            Some((font, run.glyphs().into_owned(), run.positions().into_owned()))
        })
        .collect();
    Line { width, runs }
}

impl Line {

    /// `fillText` at (x, y) on the alphabetic baseline, left-aligned.
    pub fn draw(&self, canvas: &Canvas, x: f64, y: f64, color: Color) {
        for (font, glyphs, positions) in &self.runs {
            canvas.draw_glyphs(font.as_concrete_TypeRef() as Ref, glyphs, positions, x, y, color);
        }
    }
}

/// The fonts and laid-out text of the wordmark and the tagline, kept from frame to frame: they
/// change only with the window's size or the tagline.
#[derive(Default)]
pub(crate) struct TextCache {
    word: Option<(u64, CTFont)>,
    system: Option<(u64, SystemFont)>,
    /// (tagline?, font size bits, text) → line.
    lines: HashMap<(bool, u64, String), Line>,
}

impl TextCache {
    /// `text` set in `600 <size>px ui-rounded`.
    pub fn wordmark(&mut self, size: f64, text: &str) -> &Line {
        let bits = size.to_bits();
        if self.word.as_ref().map(|w| w.0) != Some(bits) {
            self.word = Some((bits, rounded_font(size)));
            self.lines.retain(|key, _| key.0);
        }
        let font = &self.word.as_ref().unwrap().1;
        Self::cached(&mut self.lines, (false, bits, text), || line(text, Fonts::One(font)))
    }

    /// `text` set in `500 <size>px -apple-system` and the fonts it falls back to.
    pub fn tagline(&mut self, size: f64, text: &str) -> &Line {
        let bits = size.to_bits();
        if self.system.as_ref().map(|s| s.0) != Some(bits) {
            self.system = Some((bits, SystemFont::new(size, 500.0)));
            self.lines.retain(|key, _| !key.0);
        }
        let system = &mut self.system.as_mut().unwrap().1;
        Self::cached(&mut self.lines, (true, bits, text), || line(text, Fonts::Cascade(system)))
    }

    fn cached<'a>(lines: &'a mut HashMap<(bool, u64, String), Line>, key: (bool, u64, &str), make: impl FnOnce() -> Line) -> &'a Line {
        let key = (key.0, key.1, key.2.to_owned());
        if !lines.contains_key(&key) {
            // Taglines come and go with the interface language; don't keep them all.
            if lines.len() >= 256 {
                lines.clear();
            }
            let made = make();
            lines.insert(key.clone(), made);
        }
        &lines[&key]
    }
}
