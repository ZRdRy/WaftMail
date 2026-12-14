use anyhow::anyhow;
use core_foundation::{
    array::{CFArray, CFArrayRef},
    attributed_string::CFMutableAttributedString,
    base::{CFRange, CFType, TCFType},
    number::CFNumber,
    string::CFString,
};
use core_graphics::{
    base::{CGFloat, CGGlyph, kCGImageAlphaPremultipliedLast},
    color_space::CGColorSpace,
    context::{CGContext, CGTextDrawingMode},
    geometry::CGPoint,
};
use core_text::{
    font::CTFont,
    font_collection::CTFontCollectionRef,
    font_descriptor::{
        CTFontDescriptor, kCTFontSlantTrait, kCTFontSymbolicTrait, kCTFontWeightTrait,
        kCTFontWidthTrait,
    },
    line::CTLine,
    string_attributes::{kCTFontAttributeName, kCTParagraphStyleAttributeName},
};
use font_kit::{
    error::SelectionError,
    family_handle::FamilyHandle,
    font::Font as FontKitFont,
    handle::Handle,
    metrics::Metrics,
    properties::{Style as FontkitStyle, Weight as FontkitWeight},
    sources::mem::MemSource,
};
use gpui::{
    Bounds, DevicePixels, Font, FontFallbacks, FontFeatures, FontId, FontMetrics, FontRun,
    FontStyle, FontWeight, GlyphId, LineLayout, Pixels, PlatformTextSystem, RenderGlyphParams,
    Result, SUBPIXEL_VARIANTS_X, ShapedGlyph, ShapedGlyphs, ShapedRun, SharedString, Size,
    TextRenderingMode, point, px, size, swap_rgba_pa_to_bgra,
};
use gpui_util::collections::{FxHashMap, FxHashSet};
use objc2_core_text::{CTParagraphStyle, CTParagraphStyleSetting, CTParagraphStyleSpecifier};
use parking_lot::{RwLock, RwLockUpgradableReadGuard};
use pathfinder_geometry::{
    rect::{RectF, RectI},
    transform2d::Transform2F,
    vector::Vector2F,
};
use smallvec::SmallVec;
use std::{borrow::Cow, char, convert::TryFrom, ptr::NonNull, sync::Arc};

#[cfg(target_os = "macos")]
use {
    gpui::{Hsla, Rgba},
    std::sync::OnceLock,
};

use crate::open_type::apply_features_and_fallbacks;

#[allow(non_upper_case_globals)]
const kCGImageAlphaOnly: u32 = 7;

/// Apple text system using CoreText for font shaping.
pub struct AppleTextSystem(RwLock<AppleTextSystemState>);

#[derive(Clone, PartialEq, Eq, Hash)]
struct FontKey {
    font_family: SharedString,
    font_features: FontFeatures,
    font_fallbacks: Option<FontFallbacks>,
}

struct TabParagraphStyle(CFType);

// This contains only immutable CTParagraphStyle objects, which Core Text permits
// sharing across threads.
unsafe impl Send for TabParagraphStyle {}
unsafe impl Sync for TabParagraphStyle {}

struct AppleTextSystemState {
    memory_source: MemSource,
    fonts: Vec<FontKitFont>,
    font_selections: FxHashMap<Font, FontId>,
    font_ids_by_postscript_name: FxHashMap<String, FontId>,
    /// WAFTMAIL: fonts made from a variable font with its weight axis set to a CSS weight,
    /// by (the font they were made from, the weight's bits).
    weighted_variants: FxHashMap<(FontId, u32), FontId>,
    /// WAFTMAIL: each weighted variant of the system UI font, with the face it was made from
    /// and its weight, which `sized_font` sets at each size as WebKit does.
    system_ui_weights: FxHashMap<FontId, (FontId, f32)>,
    /// WAFTMAIL: each family's faces as read from CoreText, by (family name, content
    /// language), with their PostScript names: read once, not again for each set of features
    /// and fallbacks asked of the family (each set made every face of the family again, and
    /// kept them all: thousands of CTFonts after a while).
    family_faces: FxHashMap<(String, Option<String>), std::sync::Arc<Vec<(FontKitFont, String)>>>,
    /// WAFTMAIL: by (font key, index of the face in its family), that face with the key's
    /// features and fallbacks. Only the face a font resolves to is made.
    featured_faces: FxHashMap<(FontKey, usize), FontId>,
    /// WAFTMAIL: the font keys asked for so far, and by `native_font_key` of a face, the
    /// face (family, index) with the key last asked for of a family holding it. A run CoreText
    /// shapes with such a face (a fallback, another weight) is drawn from it with that key's
    /// features and fallbacks, as when each new key made all its family's faces and their
    /// PostScript names led to the latest.
    font_keys_seen: FxHashSet<FontKey>,
    run_faces: FxHashMap<String, ((String, Option<String>), usize, FontKey)>,
    has_color_glyphs: Vec<bool>,
    tab_paragraph_styles: FxHashMap<(FontId, Pixels), TabParagraphStyle>,
    /// CoreText rebuilds its glyph advance cache for every new `CTFont`, so `layout_line`
    /// keeps the fonts it sets instead of making a fresh one for each run of each line.
    sized_fonts: FxHashMap<(FontId, u32), CTFont>,
    /// WAFTMAIL: the content language the system UI font is made for (`set_language`).
    language: Option<String>,
    /// WAFTMAIL: the faces of the system UI font (`load_family`), whose kana take the
    /// Japanese UI font as in WebKit (see `KanaFallback`).
    system_ui_faces: FxHashSet<FontId>,
    /// WAFTMAIL: by (system UI face, size bits), the font its kana fall back to, if WebKit's
    /// differs from CoreText's (see `KanaFallback`).
    kana_fallbacks: FxHashMap<(FontId, u32), Option<KanaFallback>>,
    /// WAFTMAIL: by (system UI face, size bits), where its CJK characters fall back to, as
    /// WebKit falls back (see `CjkFallback`).
    cjk_fallbacks: FxHashMap<(FontId, u32), Option<CjkFallback>>,
}

/// WAFTMAIL: where Chinese characters and CJK punctuation fall back from the system UI font.
/// WebKit gives a character `-apple-system` lacks the first font of the UI font's cascade list
/// for the element's language that has it (see `KanaFallback`): for Chinese the virtual
/// Chinese UI font (".AppleSimplifiedChineseFont"), which draws from PingFang's interface Text
/// face at every size. A line CoreText lays out in the system UI font falls back to the same
/// face up to 19pt and to PingFang's Display face from 20pt, whose ideographs are 0.940em
/// before tracking against the Text face's 0.973em: a 20px semibold "您" is 0.958em there and
/// 0.991em in WebKit, so a 20px subject of ten ideographs comes out 6.6px short. Such a
/// character is set in the cascade font wherever CoreText would lay it out in another face.
struct CjkFallback {
    /// The cascade list, at the size.
    cascade: Vec<CTFont>,
    /// For each CJK character seen, the cascade font it takes, if not CoreText's own fallback.
    chars: FxHashMap<char, Option<usize>>,
}

/// WAFTMAIL: the blocks whose characters may take a cascade font in a system UI font run
/// (`CjkFallback`): CJK radicals, CJK Symbols and Punctuation, Bopomofo, enclosed CJK and
/// compatibility, the Unified Ideographs and their extensions, compatibility ideographs,
/// vertical and compatibility forms, and the fullwidth forms (halfwidth kana are `KanaFallback`'s).
fn is_cjk_block(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x2FDF | 0x3000..=0x303F | 0x3100..=0x312F | 0x31A0..=0x31BF | 0x3200..=0x33FF
        | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFE10..=0xFE1F | 0xFE30..=0xFE4F
        | 0xFF00..=0xFF64 | 0xFFE0..=0xFFEF | 0x20000..=0x3FFFF)
}

/// WAFTMAIL: the PostScript name of the face a line CoreText lays out `c` in `font` draws it
/// from: the fallback face if `font` lacks it, the real face behind a virtual cascade font.
fn line_face(font: &CTFont, c: char) -> Option<String> {
    let mut string = CFMutableAttributedString::new();
    string.replace_str(&CFString::new(c.encode_utf8(&mut [0; 4])), CFRange::init(0, 0));
    unsafe {
        string.set_attribute(CFRange::init(0, string.char_len()), kCTFontAttributeName, font);
    }
    let line = CTLine::new_with_attributed_string(string.as_concrete_TypeRef());
    let runs = line.glyph_runs();
    let run = runs.into_iter().next()?;
    let attributes = run.attributes()?;
    let font = unsafe { attributes.get(kCTFontAttributeName).downcast::<CTFont>()? };
    Some(font.postscript_name())
}

/// WAFTMAIL: where kana fall back from the system UI font. WebKit makes `-apple-system` the
/// UI font followed by the fonts of its cascade list for the element's language
/// (`CTFontCopyDefaultCascadeListForLanguages`, `FontCascadeDescription::effectiveFamilyAt`)
/// and gives a character the first of them that has it. For every language but Japanese and
/// Korean that is the Japanese UI font (Hiragino's interface face, 0.923em) for kana, as for
/// Japanese, where a line laid out by CoreText takes them from the CJK Symbols Fallback face
/// (0.949em). So a kana character that neither the run's font nor a cascade font before the
/// Japanese one has is set in the font CoreText falls back to for Japanese (the same face and
/// glyphs as the Japanese cascade font, which is virtual).
struct KanaFallback {
    /// The cascade fonts before the Japanese one, at the size.
    before: Vec<CTFont>,
    /// The Japanese face, at the size.
    font: CTFont,
    /// Whether each kana character seen takes `font`.
    chars: FxHashMap<char, bool>,
}

/// WAFTMAIL: the blocks whose characters may take the Japanese UI font in a system UI font run
/// (`KanaFallback`): Hiragana, Katakana, Katakana Phonetic Extensions, halfwidth Katakana and
/// the Kana Supplement and Extended blocks.
fn is_kana_block(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF65..=0xFF9F | 0x1B000..=0x1B16F)
}

fn has_char(font: &CTFont, c: char) -> bool {
    let mut utf16 = [0u16; 2];
    let utf16 = c.encode_utf16(&mut utf16);
    let mut glyphs = [0 as CGGlyph; 2];
    unsafe {
        font.get_glyphs_for_characters(utf16.as_ptr(), glyphs.as_mut_ptr(), utf16.len() as _)
    }
}

/// Font sizes can animate, so the cache is cleared rather than left to grow.
const MAX_SIZED_FONTS: usize = 256;

impl AppleTextSystem {
    /// Create a new AppleTextSystem.
    pub fn new() -> Self {
        Self(RwLock::new(AppleTextSystemState {
            memory_source: MemSource::empty(),
            fonts: Vec::new(),
            font_selections: FxHashMap::default(),
            font_ids_by_postscript_name: FxHashMap::default(),
            weighted_variants: FxHashMap::default(),
            system_ui_weights: FxHashMap::default(),
            family_faces: FxHashMap::default(),
            featured_faces: FxHashMap::default(),
            font_keys_seen: FxHashSet::default(),
            run_faces: FxHashMap::default(),
            has_color_glyphs: Vec::new(),
            tab_paragraph_styles: FxHashMap::default(),
            sized_fonts: FxHashMap::default(),
            language: None,
            system_ui_faces: FxHashSet::default(),
            kana_fallbacks: FxHashMap::default(),
            cjk_fallbacks: FxHashMap::default(),
        }))
    }
}

impl Default for AppleTextSystem {
    fn default() -> Self {
        Self::new()
    }
}

// Both family discovery and single-family lookups need the Create rule.
// core-text 21's get_descriptors retains the result a second time.
fn matching_descriptors(
    collection: &core_text::font_collection::CTFontCollection,
) -> Option<CFArray<CTFontDescriptor>> {
    unsafe extern "C" {
        fn CTFontCollectionCreateMatchingFontDescriptors(
            collection: CTFontCollectionRef,
        ) -> CFArrayRef;
    }
    // SAFETY: the collection stays alive during the call. A non-null result
    // is an owned array of font descriptors, released once by CFArray.
    unsafe {
        let array = CTFontCollectionCreateMatchingFontDescriptors(collection.as_concrete_TypeRef());
        (!array.is_null()).then(|| CFArray::wrap_under_create_rule(array))
    }
}

// Match zed-font-kit's CoreTextSource query, face order and native handle
// representation. Its family lookup otherwise calls get_descriptors too.
fn system_family(name: &str) -> std::result::Result<FamilyHandle, SelectionError> {
    let attributes = core_foundation::dictionary::CFDictionary::from_CFType_pairs(&[(
        CFString::new("NSFontFamilyAttribute"),
        CFString::new(name).as_CFType(),
    )]);
    let query = core_text::font_descriptor::new_from_attributes(&attributes);
    let collection =
        core_text::font_collection::new_from_descriptors(&CFArray::from_CFTypes(&[query]));
    let faces = matching_descriptors(&collection).ok_or(SelectionError::NotFound)?;
    if faces.is_empty() {
        return Err(SelectionError::NotFound);
    }
    Ok(FamilyHandle::from_font_handles(faces.iter().map(|face| {
        let native = core_text::font::new_from_descriptor(&face, 16.);
        Handle::Native {
            inner: Arc::new(native),
        }
    })))
}

impl PlatformTextSystem for AppleTextSystem {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.0.write().add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        let collection = core_text::font_collection::create_for_all_families();
        let descriptors = matching_descriptors(&collection);
        let Some(descriptors) = descriptors else {
            return names;
        };
        for descriptor in descriptors.into_iter() {
            names.extend(lenient_font_attributes::family_name(&descriptor));
        }
        if let Ok(fonts_in_memory) = self.0.read().memory_source.all_families() {
            names.extend(fonts_in_memory);
        }
        names
    }

    fn font_id(&self, font: &Font) -> Result<FontId> {
        let font_key = FontKey {
            font_family: font.family.clone(),
            font_features: font.features.clone(),
            font_fallbacks: font.fallbacks.clone(),
        };
        let name = gpui::font_name_with_fallbacks(&font.family, ".AppleSystemUIFont");
        // WAFTMAIL: a system family not loaded yet is read from CoreText before the lock is
        // taken. Reading its faces asks the font daemon for each, 10–60 ms a family and ~200 ms
        // for the reader's (`sample` of a start on a loaded machine), and a frame laying out
        // text meanwhile waited for all of it; only keeping them is done under the lock now.
        let mut read = None;
        {
            let lock = self.0.read();
            if let Some(font_id) = lock.font_selections.get(font) {
                return Ok(*font_id);
            }
            if !lock.family_faces.contains_key(&(name.to_owned(), lock.language.clone()))
                && lock.memory_source.select_family_by_name(name).is_err()
            {
                let language = lock.language.clone();
                drop(lock);
                let family = system_family(name)?;
                let faces = family_faces(name, &family, language.as_deref())?;
                read = Some((language, faces));
            }
        }
        let lock = self.0.upgradable_read();
        if let Some(font_id) = lock.font_selections.get(font) {
            return Ok(*font_id);
        }
        let mut lock = RwLockUpgradableReadGuard::upgrade(lock);
        let family_key = (name.to_owned(), lock.language.clone());
        let faces = match lock.family_faces.get(&family_key) {
            Some(faces) => faces.clone(),
            None => {
                let faces = match read {
                    // Unless the language changed meanwhile (`set_language`).
                    Some((language, faces)) if language == lock.language => faces,
                    _ => lock.read_family(name)?,
                };
                let faces = std::sync::Arc::new(faces);
                lock.family_faces.insert(family_key.clone(), faces.clone());
                faces
            }
        };

        // Features and fallbacks leave a face's traits as they are: the best match is the
        // same among the faces as read as among them with the features set.
        let candidate_properties = faces
            .iter()
            .map(|(face, _)| face.properties())
            .collect::<SmallVec<[_; 4]>>();
        let ix = font_kit::matching::find_best_match(
            &candidate_properties,
            &font_kit::properties::Properties {
                style: fontkit_style(font.style),
                weight: fontkit_weight(font.weight),
                stretch: Default::default(),
            },
        )?;
        // A new key: its family's faces' PostScript names lead to this key's faces from now
        // on (made when a run asks for one, `face_for_run`).
        if lock.font_keys_seen.insert(font_key.clone()) {
            for (face_ix, (face, postscript_name)) in faces.iter().enumerate() {
                let key = native_font_key(&face.native_font(), postscript_name.clone());
                lock.font_ids_by_postscript_name.remove(&key);
                lock.run_faces.insert(key, (family_key.clone(), face_ix, font_key.clone()));
            }
            // TEMPORARY-FACES-AB: every face made at once, as before the cache (A/B check).
            if std::env::var_os("WAFT_TEMP_FONT_ALL_FACES").is_some() {
                for (face_ix, (face, postscript_name)) in faces.iter().enumerate() {
                    let mut face = face.clone();
                    apply_features_and_fallbacks(&mut face, &font.features, font.fallbacks.as_ref())?;
                    let font_id = lock.register_face(name, face, postscript_name.clone());
                    lock.featured_faces.insert((font_key.clone(), face_ix), font_id);
                }
            }
        }
        let base = match lock.featured_faces.get(&(font_key.clone(), ix)) {
            Some(font_id) => *font_id,
            None => {
                let (face, postscript_name) = &faces[ix];
                let mut face = face.clone();
                apply_features_and_fallbacks(&mut face, &font.features, font.fallbacks.as_ref())?;
                let font_id = lock.register_face(name, face, postscript_name.clone());
                lock.featured_faces.insert((font_key, ix), font_id);
                font_id
            }
        };
        // WAFTMAIL: as WebKit does, a variable font's weight axis is set to the CSS
        // weight itself rather than the nearest named instance: 500 in the system font
        // is not Regular (CSS matching skips Medium, whose 510 is above 500) nor Medium.
        let font_id = lock.weighted_variant(base, font.weight);
        // WAFTMAIL: a weighted variant of the system UI font is sized as WebKit sizes it
        // (see `sized_font`). 400 and 700 make no variant (the Regular and Bold faces are
        // at those weights), so they stay the UI font itself, as in WebKit.
        if font_id != base
            && name == ".AppleSystemUIFont"
            && let Some(weight) = wght_variation(&lock.fonts[font_id.0].native_font())
        {
            lock.system_ui_weights.insert(font_id, (base, weight));
        }
        lock.font_selections.insert(font.clone(), font_id);
        Ok(font_id)
    }

    fn forget_layout_caches(&self) {
        let mut state = self.0.write();
        state.sized_fonts = FxHashMap::default();
        state.kana_fallbacks = FxHashMap::default();
        state.cjk_fallbacks = FxHashMap::default();
        state.tab_paragraph_styles = FxHashMap::default();
    }

    /// WAFTMAIL: the system UI font made for `language` from now on (see
    /// `font_for_language`). Fonts already resolved keep their ids; families are loaded
    /// again for the new language.
    fn set_language(&self, language: Option<&str>) {
        let mut lock = self.0.write();
        if lock.language.as_deref() == language {
            return;
        }
        lock.language = language.map(str::to_owned);
        lock.font_selections.clear();
        lock.family_faces.clear();
        lock.featured_faces.clear();
        lock.font_keys_seen.clear();
        lock.run_faces.clear();
        lock.kana_fallbacks.clear();
        lock.cjk_fallbacks.clear();
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        font_kit_metrics_to_metrics(self.0.read().fonts[font_id.0].metrics())
    }

    fn typographic_bounds(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Bounds<f32>> {
        Ok(bounds_from_rect(
            self.0.read().fonts[font_id.0].typographic_bounds(glyph_id.0)?,
        ))
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        self.0.read().advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.0.read().glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        self.0.read().raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        glyph_id: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        self.0.read().rasterize_glyph(glyph_id, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, font_runs: &[FontRun]) -> LineLayout {
        self.0.write().layout_line(text, font_size, font_runs)
    }

    fn recommended_rendering_mode(
        &self,
        _font_id: FontId,
        _font_size: Pixels,
    ) -> TextRenderingMode {
        TextRenderingMode::Grayscale
    }

    #[cfg(target_os = "macos")]
    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        // When font smoothing is enabled, CoreGraphics thickens glyph strokes by an amount that
        // depends on the foreground color's luminance. We replicate the logic used by CoreGraphics
        // to select between the different levels of dilation.
        if !font_smoothing_allowed_by_user() {
            return 0;
        }
        let rgba: Rgba = color.into();
        let luminance = 0.2126 * rgba.r + 0.7152 * rgba.g + 0.0722 * rgba.b;
        let level = ((4.0 * luminance) + 0.5).floor() as i32;
        level.clamp(0, 4) as u8
    }
}

#[cfg(target_os = "macos")]
fn font_smoothing_allowed_by_user() -> bool {
    static ALLOWED: OnceLock<bool> = OnceLock::new();
    *ALLOWED.get_or_init(|| {
        use core_foundation_sys::preferences::{
            CFPreferencesCopyAppValue, kCFPreferencesCurrentApplication,
        };

        let key = CFString::new("AppleFontSmoothing");
        let value_ref = unsafe {
            CFPreferencesCopyAppValue(key.as_concrete_TypeRef(), kCFPreferencesCurrentApplication)
        };
        if value_ref.is_null() {
            return true;
        }
        let value = unsafe { CFType::wrap_under_create_rule(value_ref) };
        let Some(number) = value.downcast_into::<CFNumber>() else {
            return true;
        };
        // Only an explicit value of `0` means that font smoothing is disabled.
        number.to_i64() != Some(0)
    })
}

impl AppleTextSystemState {
    fn add_fonts(&mut self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        let fonts = fonts
            .into_iter()
            .map(|bytes| match bytes {
                Cow::Borrowed(embedded_font) => {
                    let data_provider = unsafe {
                        core_graphics::data_provider::CGDataProvider::from_slice(embedded_font)
                    };
                    let font = core_graphics::font::CGFont::from_data_provider(data_provider)
                        .map_err(|()| anyhow!("Could not load an embedded font."))?;
                    let font = font_kit::loaders::core_text::Font::from_core_graphics_font(font);
                    Ok(Handle::from_native(&font))
                }
                Cow::Owned(bytes) => Ok(Handle::from_memory(Arc::new(bytes), 0)),
            })
            .collect::<Result<Vec<_>>>()?;
        self.memory_source.add_fonts(fonts.into_iter())?;
        Ok(())
    }

    /// WAFTMAIL: a family's faces, from the fonts registered in memory or the system's
    /// (`load_family` before the faces were kept apart from their features).
    fn read_family(&self, name: &str) -> Result<Vec<(FontKitFont, String)>> {
        let family = self
            .memory_source
            .select_family_by_name(name)
            .or_else(|_| system_family(name))?;
        family_faces(name, &family, self.language.as_deref())
    }

    /// WAFTMAIL: a face with its features set, given an id (`register_faces` for one face).
    fn register_face(&mut self, name: &str, font: FontKitFont, postscript_name: String) -> FontId {
        let font_id = FontId(self.fonts.len());
        if name.starts_with(".AppleSystemUIFont") {
            self.system_ui_faces.insert(font_id);
        }
        self.font_ids_by_postscript_name
            .insert(native_font_key(&font.native_font(), postscript_name), font_id);
        self.has_color_glyphs.push(has_color_glyphs(&font));
        self.fonts.push(font);
        font_id
    }

    /// WAFTMAIL: the face of a family already read whose `native_font_key` is `key`, with
    /// the features and fallbacks of the key the family was last asked with, given an id.
    fn face_for_run(&mut self, key: &str) -> Option<FontId> {
        let (family_key, ix, font_key) = self.run_faces.get(key)?.clone();
        if let Some(font_id) = self.featured_faces.get(&(font_key.clone(), ix)) {
            let font_id = *font_id;
            self.font_ids_by_postscript_name.insert(key.to_owned(), font_id);
            return Some(font_id);
        }
        let (face, postscript_name) = self.family_faces[&family_key][ix].clone();
        let mut face = face;
        apply_features_and_fallbacks(&mut face, &font_key.font_features, font_key.font_fallbacks.as_ref()).ok()?;
        let font_id = self.register_face(&family_key.0, face, postscript_name);
        self.featured_faces.insert((font_key, ix), font_id);
        Some(font_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> Result<Size<f32>> {
        Ok(size_from_vector2f(
            self.fonts[font_id.0].advance(glyph_id.0)?,
        ))
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.fonts[font_id.0].glyph_for_char(ch).map(GlyphId)
    }

    fn id_for_native_font(&mut self, requested_font: CTFont) -> FontId {
        // WAFTMAIL: keyed by the weight axis as well, so a run shaped with a weighted
        // variant (which keeps the PostScript name of the font it came from) is drawn with
        // that variant's outlines rather than the original's.
        let weight = wght_variation(&requested_font);
        let key = native_font_key(&requested_font, requested_font.postscript_name());
        if let Some(font_id) = self.font_ids_by_postscript_name.get(&key) {
            *font_id
        } else if let Some(font_id) = self.face_for_run(&key) {
            // WAFTMAIL: a face of a family already read (a CoreText fallback such as the
            // reader's PingFang SC Semibold) is drawn from that face, as when every face of
            // a read family was registered, rather than from a Core Graphics copy of the run's
            // font, whose glyphs rasterise differently.
            font_id
        } else {
            let font_id = FontId(self.fonts.len());
            self.font_ids_by_postscript_name.insert(key, font_id);
            let font = if weight.is_some() {
                // A Core Graphics copy would keep the variation but lose the features; the
                // native font keeps both.
                unsafe { font_kit::font::Font::from_native_font(&requested_font) }
            } else {
                font_kit::font::Font::from_core_graphics_font(requested_font.copy_to_CGFont())
            };
            self.has_color_glyphs.push(has_color_glyphs(&font));
            self.fonts.push(font);
            font_id
        }
    }

    /// WAFTMAIL: `base` with its weight axis set to `weight`, or `base` itself when it has no
    /// weight axis or is already at that weight.
    fn weighted_variant(&mut self, base: FontId, weight: FontWeight) -> FontId {
        let native = self.fonts[base.0].native_font();
        let Some((min, max, default)) = wght_axis(&native) else {
            return base;
        };
        let want = weight.0.clamp(min, max);
        let current = wght_variation(&native).unwrap_or(default);
        if (current - want).abs() < 0.5 {
            return base;
        }
        let key = (base, want.to_bits());
        if let Some(id) = self.weighted_variants.get(&key) {
            return *id;
        }
        let variant = unsafe {
            let descriptor = native.copy_descriptor();
            let tag = CFNumber::from(WGHT_TAG);
            let descriptor = core_text::font_descriptor::CTFontDescriptorCreateCopyWithVariation(
                descriptor.as_concrete_TypeRef(),
                tag.as_concrete_TypeRef(),
                want as CGFloat,
            );
            let descriptor = CTFontDescriptor::wrap_under_create_rule(descriptor);
            core_text::font::new_from_descriptor(&descriptor, native.pt_size())
        };
        let font = unsafe { font_kit::font::Font::from_native_font(&variant) };
        let id = FontId(self.fonts.len());
        self.font_ids_by_postscript_name
            .insert(native_font_key(&variant, variant.postscript_name()), id);
        self.has_color_glyphs.push(has_color_glyphs(&font));
        self.fonts.push(font);
        self.weighted_variants.insert(key, id);
        id
    }

    fn is_emoji(&self, font_id: FontId) -> bool {
        self.has_color_glyphs
            .get(font_id.0)
            .copied()
            .unwrap_or(false)
    }

    fn raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        // WAFTMAIL: the glyph's bounding box in the font made at the size it is drawn at, as
        // `rasterize_glyph` draws it. font-kit measured it in the font at the size it was loaded
        // at, and a font with an optical-size axis has other outlines there: San Francisco made
        // at 16pt is at `opsz` 17, where bold "r" starts 146 units right of its origin, against
        // 95 at 29pt. The stem's first column (1.44 device px further left at 29px on a 2x
        // display) fell outside the bitmap, so the h1 of a mail drew "r", "m", "n", "p", "l"
        // and "’" with their left edge cut off.
        let sized = self.fonts[params.font_id.0]
            .native_font()
            .clone_with_font_size(f32::from(params.font_size) as CGFloat);
        let rect = sized.get_bounding_rects_for_glyphs(
            core_text::font_descriptor::kCTFontDefaultOrientation,
            &[params.glyph_id.0 as CGGlyph],
        );
        // Points with y up, to device pixels with y down, rounded out (as font-kit does).
        let typographic = RectF::new(
            Vector2F::new(rect.origin.x as f32, -(rect.origin.y + rect.size.height) as f32),
            Vector2F::new(rect.size.width as f32, rect.size.height as f32),
        );
        let scale = Transform2F::from_scale(params.scale_factor);
        let bounds: Bounds<DevicePixels> =
            bounds_from_rect_i((scale * typographic).round_out().to_i32());

        // Expand the bounds by 1 pixel on each side to give CG room for anti-aliasing.
        Ok(bounds.dilate(DevicePixels(1)))
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        glyph_bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        if glyph_bounds.size.width.0 == 0 || glyph_bounds.size.height.0 == 0 {
            anyhow::bail!("glyph bounds are empty");
        } else {
            // Add an extra pixel when the subpixel variant isn't zero to make room for anti-aliasing.
            let mut bitmap_size = glyph_bounds.size;
            if params.subpixel_variant.x > 0 {
                bitmap_size.width += DevicePixels(1);
            }
            if params.subpixel_variant.y > 0 {
                bitmap_size.height += DevicePixels(1);
            }
            let bitmap_size = bitmap_size;

            let mut bytes;
            let cx;
            if params.is_emoji {
                bytes = vec![0; bitmap_size.width.0 as usize * 4 * bitmap_size.height.0 as usize];
                cx = CGContext::create_bitmap_context(
                    Some(bytes.as_mut_ptr() as *mut _),
                    bitmap_size.width.0 as usize,
                    bitmap_size.height.0 as usize,
                    8,
                    bitmap_size.width.0 as usize * 4,
                    &CGColorSpace::create_device_rgb(),
                    kCGImageAlphaPremultipliedLast,
                );
            } else {
                bytes = vec![0; bitmap_size.width.0 as usize * bitmap_size.height.0 as usize];
                cx = CGContext::create_bitmap_context(
                    Some(bytes.as_mut_ptr() as *mut _),
                    bitmap_size.width.0 as usize,
                    bitmap_size.height.0 as usize,
                    8,
                    bitmap_size.width.0 as usize,
                    &CGColorSpace::create_device_gray(),
                    kCGImageAlphaOnly,
                );
            }

            // Move the origin to bottom left and account for scaling, this
            // makes drawing text consistent with the font-kit's raster_bounds.
            cx.translate(
                -glyph_bounds.origin.x.0 as CGFloat,
                (glyph_bounds.origin.y.0 + glyph_bounds.size.height.0) as CGFloat,
            );
            cx.scale(
                params.scale_factor as CGFloat,
                params.scale_factor as CGFloat,
            );

            let subpixel_shift = params
                .subpixel_variant
                .map(|v| v as f32 / SUBPIXEL_VARIANTS_X as f32);
            cx.set_text_drawing_mode(CGTextDrawingMode::CGTextFill);
            cx.set_allows_antialiasing(true);
            cx.set_should_antialias(true);
            cx.set_allows_font_subpixel_positioning(true);
            cx.set_should_subpixel_position_fonts(true);
            cx.set_allows_font_subpixel_quantization(false);
            cx.set_should_subpixel_quantize_fonts(false);

            if params.dilation == gpui::NO_FONT_SMOOTHING {
                // WAFTMAIL: font smoothing off (`-webkit-font-smoothing: antialiased`). A bitmap
                // context smooths by default, which thickens every stem by about 0.16 device
                // pixels (0.32 at 2x), so it is turned off as WebKit turns it off.
                cx.set_should_smooth_fonts(false);
                cx.set_gray_fill_color(0.0, 1.0);
            } else if cfg!(target_os = "macos") && params.dilation > 0 {
                let luminance = params.dilation as f64 * 0.25;
                cx.set_should_smooth_fonts(true);
                cx.set_gray_fill_color(luminance, 1.0);
            } else {
                cx.set_gray_fill_color(0.0, 1.0);
            }
            self.fonts[params.font_id.0]
                .native_font()
                .clone_with_font_size(f32::from(params.font_size) as CGFloat)
                .draw_glyphs(
                    &[params.glyph_id.0 as CGGlyph],
                    &[CGPoint::new(
                        (subpixel_shift.x / params.scale_factor) as CGFloat,
                        (subpixel_shift.y / params.scale_factor) as CGFloat,
                    )],
                    cx,
                );

            if params.is_emoji {
                // Convert from RGBA with premultiplied alpha to BGRA with straight alpha.
                for pixel in bytes.chunks_exact_mut(4) {
                    swap_rgba_pa_to_bgra(pixel);
                }
            }

            Ok((bitmap_size, bytes))
        }
    }

    fn sized_font(&mut self, font_id: FontId, size: Pixels) -> CTFont {
        let key = (font_id, f32::from(size).to_bits());
        if let Some(font) = self.sized_fonts.get(&key) {
            return font.clone();
        }
        if self.sized_fonts.len() >= MAX_SIZED_FONTS {
            self.sized_fonts.clear();
        }
        // WAFTMAIL: the system UI font at a weight other than its faces' is made at each size
        // as WebKit makes it (`system_ui_font_at`), which at most sizes is San Francisco itself
        // rather than the UI font for the user's language.
        let font = match self.system_ui_weights.get(&font_id) {
            Some(&(base, weight)) => {
                system_ui_font_at(&self.fonts[base.0].native_font(), weight, f32::from(size))
            }
            None => self.fonts[font_id.0]
                .native_font()
                .clone_with_font_size(size.into()),
        };
        self.sized_fonts.insert(key, font.clone());
        font
    }

    /// WAFTMAIL: the UTF-16 ranges of `text`, a run in `font_id` at `size`, whose kana take the
    /// Japanese UI font, and that font (see `KanaFallback`).
    fn kana_ranges(
        &mut self,
        font_id: FontId,
        size: Pixels,
        text: &str,
    ) -> Option<(CTFont, SmallVec<[(isize, isize); 2]>)> {
        if !text.chars().any(is_kana_block) {
            return None;
        }
        let key = (font_id, f32::from(size).to_bits());
        if !self.kana_fallbacks.contains_key(&key) {
            if self.kana_fallbacks.len() >= MAX_SIZED_FONTS {
                self.kana_fallbacks.clear();
            }
            let fallback = self.kana_fallback(font_id, size);
            self.kana_fallbacks.insert(key, fallback);
        }
        let run_font = self.sized_font(font_id, size);
        let fallback = self.kana_fallbacks.get_mut(&key)?.as_mut()?;
        let mut ranges = SmallVec::<[(isize, isize); 2]>::new();
        let mut offset = 0isize;
        for c in text.chars() {
            let len = c.len_utf16() as isize;
            let takes = is_kana_block(c)
                && *fallback.chars.entry(c).or_insert_with(|| {
                    !has_char(&run_font, c)
                        && !fallback.before.iter().any(|font| has_char(font, c))
                        && has_char(&fallback.font, c)
                });
            if takes {
                match ranges.last_mut() {
                    Some((_, end)) if *end == offset => *end += len,
                    _ => ranges.push((offset, offset + len)),
                }
            }
            offset += len;
        }
        (!ranges.is_empty()).then(|| (fallback.font.clone(), ranges))
    }

    /// WAFTMAIL: the cascade fonts the CJK characters of `text`, a run in `font_id` at `size`,
    /// take, with the UTF-16 ranges each takes (see `CjkFallback`).
    fn cjk_ranges(
        &mut self,
        font_id: FontId,
        size: Pixels,
        text: &str,
    ) -> SmallVec<[(CTFont, isize, isize); 2]> {
        let mut ranges = SmallVec::<[(CTFont, isize, isize); 2]>::new();
        if !text.chars().any(is_cjk_block) {
            return ranges;
        }
        let key = (font_id, f32::from(size).to_bits());
        if !self.cjk_fallbacks.contains_key(&key) {
            if self.cjk_fallbacks.len() >= MAX_SIZED_FONTS {
                self.cjk_fallbacks.clear();
            }
            let fallback = self.cjk_fallback(font_id, size);
            self.cjk_fallbacks.insert(key, fallback);
        }
        let run_font = self.sized_font(font_id, size);
        let Some(fallback) = self.cjk_fallbacks.get_mut(&key).and_then(Option::as_mut) else {
            return ranges;
        };
        let mut offset = 0isize;
        let mut last: Option<usize> = None;
        for c in text.chars() {
            let len = c.len_utf16() as isize;
            let takes = if is_cjk_block(c) {
                *fallback.chars.entry(c).or_insert_with(|| {
                    if has_char(&run_font, c) {
                        return None;
                    }
                    let index = fallback.cascade.iter().position(|font| has_char(font, c))?;
                    let face = line_face(&fallback.cascade[index], c)?;
                    (line_face(&run_font, c).as_ref() != Some(&face)).then_some(index)
                })
            } else {
                None
            };
            match (takes, ranges.last_mut()) {
                (Some(index), Some((_, _, end))) if last == Some(index) && *end == offset => {
                    *end += len
                }
                (Some(index), _) => ranges.push((fallback.cascade[index].clone(), offset, offset + len)),
                (None, _) => {}
            }
            last = takes;
            offset += len;
        }
        ranges
    }

    /// WAFTMAIL: the cascade list CJK characters of `font_id` at `size` fall back through, if
    /// it is a system UI face (see `CjkFallback`).
    fn cjk_fallback(&mut self, font_id: FontId, size: Pixels) -> Option<CjkFallback> {
        let system_ui = self.system_ui_faces.contains(&font_id)
            || self.system_ui_weights.contains_key(&font_id)
            || self
                .weighted_variants
                .iter()
                .any(|(&(base, _), &id)| id == font_id && self.system_ui_faces.contains(&base));
        if !system_ui {
            return None;
        }
        let font = self.sized_font(font_id, size);
        let languages: CFArray<CFString> = match &self.language {
            Some(language) => CFArray::from_CFTypes(&[CFString::new(language)]),
            None => unsafe {
                CFArray::wrap_under_create_rule(core_foundation_sys::locale::CFLocaleCopyPreferredLanguages())
            },
        };
        let cascade = core_text::font::cascade_list_for_languages(&font, &languages)
            .iter()
            .map(|descriptor| core_text::font::new_from_descriptor(&descriptor, f32::from(size) as f64))
            .collect();
        Some(CjkFallback { cascade, chars: FxHashMap::default() })
    }

    /// WAFTMAIL: where the kana of `font_id` at `size` fall back to, if it is a system UI
    /// face made for a language whose cascade gives kana the Japanese UI font and CoreText
    /// would not (see `KanaFallback`).
    fn kana_fallback(&mut self, font_id: FontId, size: Pixels) -> Option<KanaFallback> {
        let system_ui = self.system_ui_faces.contains(&font_id)
            || self.system_ui_weights.contains_key(&font_id)
            || self
                .weighted_variants
                .iter()
                .any(|(&(base, _), &id)| id == font_id && self.system_ui_faces.contains(&base));
        // For Japanese CoreText's fallback is the Japanese UI font already.
        if !system_ui || self.language.as_deref().is_some_and(|l| l == "ja" || l.starts_with("ja-")) {
            return None;
        }
        let font = self.sized_font(font_id, size);
        if has_char(&font, 'あ') {
            return None;
        }
        let languages: CFArray<CFString> = match &self.language {
            Some(language) => CFArray::from_CFTypes(&[CFString::new(language)]),
            None => unsafe {
                CFArray::wrap_under_create_rule(core_foundation_sys::locale::CFLocaleCopyPreferredLanguages())
            },
        };
        let cascade = core_text::font::cascade_list_for_languages(&font, &languages);
        let mut before = Vec::new();
        for descriptor in cascade.iter() {
            let entry = core_text::font::new_from_descriptor(&descriptor, f32::from(size) as f64);
            if has_char(&entry, 'あ') {
                if !entry.postscript_name().starts_with(".AppleJapaneseFont") {
                    return None;
                }
                let japanese = CFString::new("ja");
                let sample = CFString::new("あ");
                let face = unsafe {
                    CTFont::wrap_under_create_rule(CTFontCreateForStringWithLanguage(
                        font.as_concrete_TypeRef(),
                        sample.as_concrete_TypeRef(),
                        CFRange::init(0, 1),
                        japanese.as_concrete_TypeRef(),
                    ))
                };
                return Some(KanaFallback { before, font: face, chars: FxHashMap::default() });
            }
            before.push(entry);
        }
        None
    }

    fn layout_line(&mut self, text: &str, font_size: Pixels, font_runs: &[FontRun]) -> LineLayout {
        // Construct the attributed string, converting UTF8 ranges to UTF16 ranges.
        let mut string = CFMutableAttributedString::new();
        let mut max_ascent = 0.0f32;
        let mut max_descent = 0.0f32;

        {
            let mut text = text;
            // CoreText merges adjacent runs that end up in equal fonts, including runs of
            // different fonts that fall back to the same one, so every other run that inserts
            // text is set a hair larger to keep ligatures from forming across them. The first
            // run keeps its exact size: SF tracks by its exact point size, and a nudged size
            // draws wider or narrower than AppKit sets the same text.
            let mut break_ligature = false;
            for run in font_runs {
                let text_run;
                (text_run, text) = text.split_at(run.len);

                let utf16_start = string.char_len(); // insert at end of string
                // note: replace_str may silently ignore codepoints it dislikes (e.g., BOM at start of string)
                string.replace_str(&CFString::new(text_run), CFRange::init(utf16_start, 0));
                let utf16_end = string.char_len();

                let length = utf16_end - utf16_start;
                let cf_range = CFRange::init(utf16_start, length);
                let font = &self.fonts[run.font_id.0];

                let font_metrics = font.metrics();
                let font_scale = f32::from(font_size) / font_metrics.units_per_em as f32;
                max_ascent = max_ascent.max(font_metrics.ascent * font_scale);
                max_descent = max_descent.max(-font_metrics.descent * font_scale);

                let font_size = if break_ligature {
                    px(f32::from(font_size).next_up())
                } else {
                    font_size
                };
                unsafe {
                    string.set_attribute(
                        cf_range,
                        kCTFontAttributeName,
                        &self.sized_font(run.font_id, font_size),
                    );
                }
                // WAFTMAIL: CJK characters in the font WebKit falls back to (see
                // `CjkFallback`).
                for (cjk_font, start, end) in self.cjk_ranges(run.font_id, font_size, text_run) {
                    unsafe {
                        string.set_attribute(
                            CFRange::init(utf16_start + start, end - start),
                            kCTFontAttributeName,
                            &cjk_font,
                        );
                    }
                }
                // WAFTMAIL: kana in the Japanese UI font, as WebKit sets them (see
                // `KanaFallback`).
                if let Some((kana_font, ranges)) = self.kana_ranges(run.font_id, font_size, text_run) {
                    for (start, end) in ranges {
                        unsafe {
                            string.set_attribute(
                                CFRange::init(utf16_start + start, end - start),
                                kCTFontAttributeName,
                                &kana_font,
                            );
                        }
                    }
                }
                if length > 0 {
                    break_ligature = !break_ligature;
                }
            }
        }
        if let Some(first_run) = font_runs.first() {
            let key = (first_run.font_id, font_size);
            if self.tab_paragraph_styles.len() >= MAX_SIZED_FONTS
                && !self.tab_paragraph_styles.contains_key(&key)
            {
                self.tab_paragraph_styles.clear();
            }
            let paragraph_style = self
                .tab_paragraph_styles
                .entry(key)
                .or_insert_with(|| {
                    let mut space = CFMutableAttributedString::new();
                    space.replace_str(&CFString::new(" "), CFRange::init(0, 0));
                    let font = &self.fonts[first_run.font_id.0];
                    unsafe {
                        space.set_attribute(
                            CFRange::init(0, 1),
                            kCTFontAttributeName,
                            &font.native_font().clone_with_font_size(font_size.into()),
                        );
                    }
                    let space = CTLine::new_with_attributed_string(space.as_concrete_TypeRef());
                    let interval = 4.0 * space.get_typographic_bounds().width;
                    let tab_stops = CFArray::<CFType>::from_CFTypes(&[]);
                    let tab_stops = tab_stops.as_concrete_TypeRef();
                    let settings = [
                        CTParagraphStyleSetting {
                            spec: CTParagraphStyleSpecifier::TabStops,
                            valueSize: std::mem::size_of_val(&tab_stops),
                            value: NonNull::from(&tab_stops).cast(),
                        },
                        CTParagraphStyleSetting {
                            spec: CTParagraphStyleSpecifier::DefaultTabInterval,
                            valueSize: std::mem::size_of_val(&interval),
                            value: NonNull::from(&interval).cast(),
                        },
                    ];
                    let paragraph_style =
                        unsafe { CTParagraphStyle::new(settings.as_ptr(), settings.len()) };
                    // WAFTMAIL: no CJK composition, as in WebKit (see the function).
                    set_composition_language_none(&*paragraph_style as *const CTParagraphStyle);
                    TabParagraphStyle(unsafe {
                        CFType::wrap_under_get_rule(
                            (&*paragraph_style as *const CTParagraphStyle).cast(),
                        )
                    })
                });
            unsafe {
                string.set_attribute(
                    CFRange::init(0, string.char_len()),
                    kCTParagraphStyleAttributeName,
                    &paragraph_style.0,
                );
            }
        }
        // Retrieve the glyphs from the shaped line, converting UTF16 offsets to UTF8 offsets.
        let line = CTLine::new_with_attributed_string(string.as_concrete_TypeRef());
        let glyph_runs = line.glyph_runs();
        let mut runs = <Vec<ShapedRun>>::with_capacity(glyph_runs.len() as usize);
        let mut ix_converter = StringIndexConverter::new(text);
        for run in glyph_runs.into_iter() {
            let attributes = run.attributes().unwrap();
            let font = unsafe {
                attributes
                    .get(kCTFontAttributeName)
                    .downcast::<CTFont>()
                    .unwrap()
            };
            let font_id = self.id_for_native_font(font);

            let glyphs = match runs.last_mut() {
                Some(run) if run.font_id == font_id => &mut run.glyphs,
                _ => {
                    runs.push(ShapedRun {
                        font_id,
                        glyphs: ShapedGlyphs::with_capacity(
                            run.glyph_count().try_into().unwrap_or(0),
                        ),
                    });
                    &mut runs.last_mut().unwrap().glyphs
                }
            };
            for ((&glyph_id, position), &glyph_utf16_ix) in run
                .glyphs()
                .iter()
                .zip(run.positions().iter())
                .zip(run.string_indices().iter())
            {
                let glyph_utf16_ix = usize::try_from(glyph_utf16_ix).unwrap();
                if ix_converter.utf16_ix > glyph_utf16_ix {
                    // We cannot reuse current index converter, as it can only seek forward. Restart the search.
                    ix_converter = StringIndexConverter::new(text);
                }
                ix_converter.advance_to_utf16_ix(glyph_utf16_ix);
                glyphs.push(ShapedGlyph {
                    id: GlyphId(glyph_id as u32),
                    position: point(position.x as f32, position.y as f32).map(px),
                    index: ix_converter.utf8_ix,
                    is_emoji: self.is_emoji(font_id),
                });
            }
        }
        let typographic_bounds = line.get_typographic_bounds();
        LineLayout {
            runs,
            font_size,
            width: typographic_bounds.width.into(),
            ascent: max_ascent.into(),
            descent: max_descent.into(),
            len: text.len(),
        }
    }
}

#[derive(Debug, Clone)]
struct StringIndexConverter<'a> {
    text: &'a str,
    /// Index in UTF-8 bytes
    utf8_ix: usize,
    /// Index in UTF-16 code units
    utf16_ix: usize,
}

impl<'a> StringIndexConverter<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            utf8_ix: 0,
            utf16_ix: 0,
        }
    }

    fn advance_to_utf16_ix(&mut self, utf16_target: usize) {
        for (ix, c) in self.text[self.utf8_ix..].char_indices() {
            if self.utf16_ix >= utf16_target {
                self.utf8_ix += ix;
                return;
            }
            self.utf16_ix += c.len_utf16();
        }
        self.utf8_ix = self.text.len();
    }
}

fn has_color_glyphs(font: &FontKitFont) -> bool {
    const fn tag(bytes: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*bytes)
    }

    let font = font.native_font();
    font.get_font_table(tag(b"COLR")).is_some()
        || font.get_font_table(tag(b"CBDT")).is_some()
        || font.get_font_table(tag(b"sbix")).is_some()
}

fn font_kit_metrics_to_metrics(metrics: Metrics) -> FontMetrics {
    FontMetrics {
        units_per_em: metrics.units_per_em,
        ascent: metrics.ascent,
        descent: metrics.descent,
        line_gap: metrics.line_gap,
        underline_position: metrics.underline_position,
        underline_thickness: metrics.underline_thickness,
        cap_height: metrics.cap_height,
        x_height: metrics.x_height,
        bounding_box: bounds_from_rect(metrics.bounding_box),
    }
}

fn bounds_from_rect(rect: RectF) -> Bounds<f32> {
    Bounds {
        origin: point(rect.origin_x(), rect.origin_y()),
        size: size(rect.width(), rect.height()),
    }
}

fn bounds_from_rect_i(rect: RectI) -> Bounds<DevicePixels> {
    Bounds {
        origin: point(DevicePixels(rect.origin_x()), DevicePixels(rect.origin_y())),
        size: size(DevicePixels(rect.width()), DevicePixels(rect.height())),
    }
}

// impl From<Vector2I> for Size<DevicePixels> {
//     fn from(value: Vector2I) -> Self {
//         size(value.x().into(), value.y().into())
//     }
// }

// impl From<RectI> for Bounds<i32> {
//     fn from(rect: RectI) -> Self {
//         Bounds {
//             origin: point(rect.origin_x(), rect.origin_y()),
//             size: size(rect.width(), rect.height()),
//         }
//     }
// }

// impl From<Point<u32>> for Vector2I {
//     fn from(size: Point<u32>) -> Self {
//         Vector2I::new(size.x as i32, size.y as i32)
//     }
// }

fn size_from_vector2f(vec: Vector2F) -> Size<f32> {
    size(vec.x(), vec.y())
}

/// WAFTMAIL: `kCTCompositionLanguageNone` (`CTCompositionLanguage` in WebKit's
/// `CoreTextSPI.h`: unset, none, Japanese, Simplified Chinese, Traditional Chinese).
const COMPOSITION_LANGUAGE_NONE: u8 = 1;

/// WAFTMAIL: turns off CoreText's CJK composition for lines laid out with `style`, as WebKit
/// turns it off for every line it lays out with CoreText (`getCFStringAttributes` in
/// `SimpleFontDataCoreText.cpp` sets a paragraph style made with
/// `CTParagraphStyleSetCompositionLanguage(style, kCTCompositionLanguageNone)`; its simple
/// path shapes each font's run with `CTFontShapeGlyphs`, which never composes).
///
/// A paragraph style's composition language is unset by default, and CoreText then composes
/// for the line's language, which without a language attribute is the user's first one. For
/// Chinese it swaps full-width punctuation for its half-width forms and spaces it itself
/// ("（" alone is 0.48em, not 1em; "文（" is 0.18em narrower), adds 1/8em on each side of "/"
/// or "①" between ideographs, up to 1/8em between an ideograph and a letter or digit, and
/// about 0.1em before "“" and "‘". WebKit does none of this; the interface's
/// `text-autospace` is added on its own (gpui's `waftmail_autospace.rs`).
///
/// It is SPI, so it is looked up at run time; where it doesn't exist nothing changes.
fn set_composition_language_none(style: *const CTParagraphStyle) {
    type SetCompositionLanguage = unsafe extern "C" fn(*const std::ffi::c_void, u8);
    static SET: std::sync::OnceLock<Option<SetCompositionLanguage>> = std::sync::OnceLock::new();
    let set = SET.get_or_init(|| {
        let symbol = unsafe {
            libc::dlsym(libc::RTLD_DEFAULT, c"CTParagraphStyleSetCompositionLanguage".as_ptr())
        };
        (!symbol.is_null()).then(|| unsafe {
            std::mem::transmute::<*mut std::ffi::c_void, SetCompositionLanguage>(symbol)
        })
    });
    if let Some(set) = set {
        unsafe { set(style.cast(), COMPOSITION_LANGUAGE_NONE) };
    }
}

/// WAFTMAIL: the OpenType `wght` axis tag.
const WGHT_TAG: i64 = 0x7767_6874;

unsafe extern "C" {
    fn CTFontCopyVariation(font: core_text::font::CTFontRef) -> core_foundation::dictionary::CFDictionaryRef;
    static kCTFontVariationAxisIdentifierKey: core_foundation::string::CFStringRef;
    static kCTFontVariationAxisMinimumValueKey: core_foundation::string::CFStringRef;
    static kCTFontVariationAxisMaximumValueKey: core_foundation::string::CFStringRef;
    static kCTFontVariationAxisDefaultValueKey: core_foundation::string::CFStringRef;
}

/// WAFTMAIL: the weight axis's minimum, maximum and default, if the font is variable in weight.
fn wght_axis(font: &CTFont) -> Option<(f32, f32, f32)> {
    let axes = font.get_variation_axes()?;
    let number = |axis: &core_foundation::dictionary::CFDictionary<CFString, CFType>, key| {
        let key = unsafe { CFString::wrap_under_get_rule(key) };
        axis.find(&key).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_f64())
    };
    axes.iter().find_map(|axis| {
        let id = number(&axis, unsafe { kCTFontVariationAxisIdentifierKey })?;
        (id as i64 == WGHT_TAG).then_some(())?;
        Some((
            number(&axis, unsafe { kCTFontVariationAxisMinimumValueKey })? as f32,
            number(&axis, unsafe { kCTFontVariationAxisMaximumValueKey })? as f32,
            number(&axis, unsafe { kCTFontVariationAxisDefaultValueKey })? as f32,
        ))
    })
}

/// WAFTMAIL: the OpenType `opsz` axis tag.
const OPSZ_TAG: i64 = 0x6F70_737A;

// WAFTMAIL: the font CoreText falls back to for a string in a language (`KanaFallback`).
unsafe extern "C" {
    fn CTFontCreateForStringWithLanguage(
        current_font: core_text::font::CTFontRef,
        string: core_foundation::string::CFStringRef,
        range: CFRange,
        language: core_foundation::string::CFStringRef,
    ) -> core_text::font::CTFontRef;
}

// WAFTMAIL: core-text binds this privately, and only with a null descriptor
// (`clone_with_font_size`).
unsafe extern "C" {
    fn CTFontCreateCopyWithAttributes(
        font: core_text::font::CTFontRef,
        size: CGFloat,
        matrix: *const core_graphics::geometry::CGAffineTransform,
        attributes: core_text::font_descriptor::CTFontDescriptorRef,
    ) -> core_text::font::CTFontRef;
}

/// WAFTMAIL: the system UI font's face `font` at `weight` and `size`, made as WebKit makes the
/// font of `system-ui` at a CSS weight (`UnrealizedCoreTextFont::realize`): a copy of the face
/// with its variation set to that `wght` and to an `opsz` of the font size. Given both,
/// CoreText makes San Francisco itself (".SFNS-Regular_wdth_opsz110000_GRAD_wght1F40000"),
/// not the UI font made for the user's language, which for Chinese or Japanese has no glyph
/// for `[ ] · ‚ “ ” „`, ①–⑨ ⓪, ❶–❾ and ➊–➒ and falls back to the hidden CJK Symbols Fallback
/// face for them ("·" is 0.48em there, 0.32em in San Francisco at 500). Where CoreText keeps
/// the UI font (at 17px) so does WebKit. Made from the face itself: CoreText takes a copy of a
/// face already set to a weight back to the face's own weight.
fn system_ui_font_at(font: &CTFont, weight: f32, size: f32) -> CTFont {
    let variation = core_foundation::dictionary::CFDictionary::from_CFType_pairs(&[
        (CFNumber::from(WGHT_TAG), CFNumber::from(weight)),
        (CFNumber::from(OPSZ_TAG), CFNumber::from(size)),
    ]);
    let key = unsafe {
        CFString::wrap_under_get_rule(core_text::font_descriptor::kCTFontVariationAttribute)
    };
    let attributes =
        core_foundation::dictionary::CFDictionary::from_CFType_pairs(&[(key, variation.as_CFType())]);
    let descriptor = core_text::font_descriptor::new_from_attributes(&attributes);
    unsafe {
        CTFont::wrap_under_create_rule(CTFontCreateCopyWithAttributes(
            font.as_concrete_TypeRef(),
            size as CGFloat,
            std::ptr::null(),
            descriptor.as_concrete_TypeRef(),
        ))
    }
}

/// WAFTMAIL: `font`, a face of the system UI font, made for `language` (a BCP 47 tag), as
/// `CTFontCreateUIFontForLanguage` makes the UI font and WebKit makes `-apple-system` for an
/// element's `lang` (`SystemFontDatabaseCoreText::createSystemUIFont`): the copy's descriptor
/// carries the language (`CTFontDescriptorLanguageAttribute`, the attribute that function
/// sets), and CoreText's cascade from it is the language's. Without it the UI font is made for
/// the user's first language. With `ja`, kana and kanji fall back to Hiragino's interface face
/// (`.HiraKakuInterface-W4`, 0.923em), as in WebKit, not to PingFang UI (0.992em) and the CJK
/// Symbols Fallback face (0.949em) of a Chinese system; with `zh-Hant` to PingFang UI TC; with
/// `en`, `fr` or `es` San Francisco draws `[ ] · “ ”` itself, as WebKit does, where the UI font
/// made for Chinese takes them from the CJK Symbols Fallback face. Copies of the face (sizes,
/// weights) keep the language.
/// WAFTMAIL: the faces of `family` (named `name`) made for the content language and with the
/// features and fallbacks, those that can be drawn with, each with its PostScript name (the
/// start of `load_family`). Only CoreText is asked, so it runs without the lock (`font_id`).
/// WAFTMAIL: a family's faces as read, without features or fallbacks (those are set on the
/// face a font resolves to, `font_id`), skipping a face whose PostScript name came before in
/// the family (issue #55472) as `register_faces` skipped it.
fn family_faces(
    name: &str,
    family: &font_kit::family_handle::FamilyHandle,
    language: Option<&str>,
) -> Result<Vec<(FontKitFont, String)>> {
    let mut faces: Vec<(FontKitFont, String)> = Vec::new();
    let mut postscript_names_seen = FxHashSet::default();
    for font in family.fonts() {
        let mut font = font.load()?;
        // WAFTMAIL: the system UI font made for the content language, as WebKit makes
        // `-apple-system` for the element's `lang`.
        if let Some(language) = language
            && name.starts_with(".AppleSystemUIFont")
        {
            font = font_for_language(&font, language);
        }

        // This block contains a precautionary fix to guard against loading fonts
        // that might cause panics due to `.unwrap()`s up the chain.
        {
            // We use the 'm' character for text measurements in various spots
            // (e.g., the editor). However, at time of writing some of those usages
            // will panic if the font has no 'm' glyph.
            //
            // Therefore, we check up front that the font has the necessary glyph.
            let has_m_glyph = font.glyph_for_char('m').is_some();

            // HACK: The 'Segoe Fluent Icons' font does not have an 'm' glyph,
            // but we need to be able to load it for rendering Windows icons in
            // the Storybook (on macOS).
            let is_segoe_fluent_icons = font.full_name() == "Segoe Fluent Icons";

            if !has_m_glyph && !is_segoe_fluent_icons {
                // I spent far too long trying to track down why a font missing the 'm'
                // character wasn't loading. This log statement will hopefully save
                // someone else from suffering the same fate.
                log::warn!(
                    "font '{}' has no 'm' character and was not loaded",
                    font.full_name()
                );
                continue;
            }
        }

        // We've seen a number of panics in production caused by calling font.properties()
        // which unwraps a downcast to CFNumber. This is an attempt to avoid the panic,
        // and to try and identify the incalcitrant font.
        let traits = font.native_font().all_traits();
        if unsafe {
            !(traits
                .get(kCTFontSymbolicTrait)
                .downcast::<CFNumber>()
                .is_some()
                && traits
                    .get(kCTFontWidthTrait)
                    .downcast::<CFNumber>()
                    .is_some()
                && traits
                    .get(kCTFontWeightTrait)
                    .downcast::<CFNumber>()
                    .is_some()
                && traits
                    .get(kCTFontSlantTrait)
                    .downcast::<CFNumber>()
                    .is_some())
        } {
            log::error!(
                "Failed to read traits for font {:?} (PostScript name {:?})",
                font.full_name(),
                font.postscript_name(),
            );
            continue;
        }

        let Some(postscript_name) = font.postscript_name() else {
            log::warn!(
                "font {:?} in family {:?} has no PostScript name; skipping",
                font.full_name(),
                name,
            );
            continue;
        };
        if !postscript_names_seen.insert(postscript_name.clone()) {
            log::warn!(
                "skipping duplicate font {:?} with PostScript name {:?} in family {:?}",
                font.full_name(),
                postscript_name,
                name,
            );
            continue;
        }
        faces.push((font, postscript_name));
    }
    Ok(faces)
}

fn font_for_language(font: &FontKitFont, language: &str) -> FontKitFont {
    let native = font.native_font();
    let attributes = core_foundation::dictionary::CFDictionary::from_CFType_pairs(&[(
        CFString::new("CTFontDescriptorLanguageAttribute"),
        CFString::new(language).as_CFType(),
    )]);
    let descriptor = core_text::font_descriptor::new_from_attributes(&attributes);
    let copy = unsafe {
        CTFont::wrap_under_create_rule(CTFontCreateCopyWithAttributes(
            native.as_concrete_TypeRef(),
            native.pt_size(),
            std::ptr::null(),
            descriptor.as_concrete_TypeRef(),
        ))
    };
    unsafe { FontKitFont::from_native_font(&copy) }
}

/// WAFTMAIL: the weight the font's variation sets, if it sets one.
fn wght_variation(font: &CTFont) -> Option<f32> {
    unsafe {
        let dict = CTFontCopyVariation(font.as_concrete_TypeRef());
        if dict.is_null() {
            return None;
        }
        let dict = core_foundation::dictionary::CFDictionary::<CFNumber, CFNumber>::wrap_under_create_rule(dict);
        dict.find(CFNumber::from(WGHT_TAG)).and_then(|v| v.to_f64()).map(|v| v as f32)
    }
}

/// WAFTMAIL: how a native font is looked up: its PostScript name, plus the weight its
/// variation sets (a weighted variant keeps the name of the font it was made from).
fn native_font_key(font: &CTFont, postscript_name: String) -> String {
    match wght_variation(font) {
        Some(w) => format!("{postscript_name}#wght={w}"),
        None => postscript_name,
    }
}

fn fontkit_weight(value: FontWeight) -> FontkitWeight {
    FontkitWeight(value.0)
}

fn fontkit_style(style: FontStyle) -> FontkitStyle {
    match style {
        FontStyle::Normal => FontkitStyle::Normal,
        FontStyle::Italic => FontkitStyle::Italic,
        FontStyle::Oblique => FontkitStyle::Oblique,
    }
}

// Some fonts may have no attributes despite `core_text` requiring them (and panicking).
// This is the same version as `core_text` has without `expect` calls.
mod lenient_font_attributes {
    use core_foundation::{
        base::{CFRetain, CFType, TCFType},
        string::{CFString, CFStringRef},
    };
    use core_text::font_descriptor::{
        CTFontDescriptor, CTFontDescriptorCopyAttribute, kCTFontFamilyNameAttribute,
    };

    pub fn family_name(descriptor: &CTFontDescriptor) -> Option<String> {
        unsafe { get_string_attribute(descriptor, kCTFontFamilyNameAttribute) }
    }

    fn get_string_attribute(
        descriptor: &CTFontDescriptor,
        attribute: CFStringRef,
    ) -> Option<String> {
        unsafe {
            let value = CTFontDescriptorCopyAttribute(descriptor.as_concrete_TypeRef(), attribute);
            if value.is_null() {
                return None;
            }

            let value = CFType::wrap_under_create_rule(value);
            assert!(value.instance_of::<CFString>());
            let s = wrap_under_get_rule(value.as_CFTypeRef() as CFStringRef);
            Some(s.to_string())
        }
    }

    unsafe fn wrap_under_get_rule(reference: CFStringRef) -> CFString {
        unsafe {
            assert!(!reference.is_null(), "Attempted to create a NULL object.");
            let reference = CFRetain(reference as *const ::std::os::raw::c_void) as CFStringRef;
            TCFType::wrap_under_create_rule(reference)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MAX_SIZED_FONTS;
    use crate::AppleTextSystem;
    use core_foundation::base::TCFType;
    use gpui::{
        FontFallbacks, FontFeatures, FontId, FontRun, GlyphId, PlatformTextSystem, font, px,
    };
    use std::sync::Arc;

    #[test]
    fn family_lookup_keeps_font_kit_face_order_and_missing_families() {
        let names = |family: super::FamilyHandle| {
            family
                .fonts()
                .iter()
                .map(|handle| handle.load().unwrap().postscript_name())
                .collect::<Vec<_>>()
        };
        let original = font_kit::source::SystemSource::new();
        for name in [
            "Helvetica",
            ".AppleSystemUIFont",
            "PingFang SC",
            "Apple Color Emoji",
            "Waft Missing Family 00000",
        ] {
            let expected = original.select_family_by_name(name).ok().map(names);
            assert_eq!(
                super::system_family(name).ok().map(names),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn color_glyph_support_is_detected_from_tables() {
        let fonts = AppleTextSystem::new();
        fonts
            .add_fonts(vec![
                std::borrow::Cow::Borrowed(include_bytes!(
                    "../../../assets/fonts/lilex/Lilex-Regular.ttf"
                )),
                std::borrow::Cow::Borrowed(include_bytes!(
                    "../../gpui/test_fonts/GpuiTestColor.ttf"
                )),
            ])
            .unwrap();

        let monochrome_id = fonts.font_id(&font("Lilex")).unwrap();
        let color_id = fonts.font_id(&font("GpuiTestColor")).unwrap();
        let state = fonts.0.read();
        assert!(!state.is_emoji(monochrome_id));
        assert!(state.is_emoji(color_id));
    }

    #[test]
    fn test_reload_family_with_features_and_fallbacks() {
        let fonts = AppleTextSystem::new();
        let mut font = font("Helvetica");
        let original_id = fonts.font_id(&font).unwrap();
        font.features = FontFeatures::disable_ligatures();
        font.fallbacks = Some(FontFallbacks(Arc::new(vec!["Times".into()])));
        let configured_id = fonts.font_id(&font).unwrap();
        assert_ne!(original_id, configured_id);
        assert_eq!(fonts.font_id(&font).unwrap(), configured_id);
        assert!(fonts.glyph_for_char(configured_id, 'm').is_some());
        let layout = fonts.layout_line(
            "office",
            px(16.),
            &[FontRun { letter_spacing: Default::default(),
                font_id: configured_id,
                len: 6,
            }],
        );
        assert_eq!(layout.len, 6);
        assert!(!layout.runs.is_empty());
    }

    #[test]
    fn test_layout_line_sets_a_lone_run_at_its_exact_size() {
        use core_foundation::attributed_string::CFMutableAttributedString;
        use core_foundation::base::{CFRange, TCFType};
        use core_foundation::string::CFString;
        use core_text::line::CTLine;
        use core_text::string_attributes::kCTFontAttributeName;

        let fonts = AppleTextSystem::new();
        let font_id = fonts.font_id(&font(".SystemUIFont")).unwrap();
        let text = "Hamburgefonstiv 0123 Wafer";
        let bom = "\u{feff}";
        let with_bom = format!("{bom}{text}");
        for size in [11., 17., 22.] {
            let exact = fonts.0.read().fonts[font_id.0]
                .native_font()
                .clone_with_font_size(size as f64);
            let mut string = CFMutableAttributedString::new();
            string.replace_str(&CFString::new(text), CFRange::init(0, 0));
            let range = CFRange::init(0, string.char_len());
            unsafe { string.set_attribute(range, kCTFontAttributeName, &exact) };
            let line = CTLine::new_with_attributed_string(string.as_concrete_TypeRef());
            let width = line.get_typographic_bounds().width as f32;

            let layout = fonts.layout_line(
                text,
                px(size),
                &[FontRun { letter_spacing: Default::default(),
                    font_id,
                    len: text.len(),
                }],
            );
            assert_eq!(f32::from(layout.width), width, "{size} px");

            // replace_str drops a leading BOM, so its run must not count as the previous run.
            let layout = fonts.layout_line(
                &with_bom,
                px(size),
                &[
                    FontRun { letter_spacing: Default::default(),
                        font_id,
                        len: bom.len(),
                    },
                    FontRun { letter_spacing: Default::default(),
                        font_id,
                        len: text.len(),
                    },
                ],
            );
            assert_eq!(f32::from(layout.width), width, "{size} px after a BOM run");
        }
    }

    #[test]
    fn test_tab_paragraph_styles_are_cached_by_font_and_size() {
        let fonts = AppleTextSystem::new();
        let font_ids = [
            fonts.font_id(&font("Helvetica")).unwrap(),
            fonts.font_id(&font("Times")).unwrap(),
        ];
        let mut entry_count = 0;
        for font_id in font_ids {
            for font_size in [px(12.), px(24.)] {
                fonts.layout_line("abc", font_size, &[FontRun { letter_spacing: Default::default(), font_id, len: 3 }]);
                entry_count += 1;
                let style = {
                    let state = fonts.0.read();
                    assert_eq!(state.tab_paragraph_styles.len(), entry_count);
                    state
                        .tab_paragraph_styles
                        .get(&(font_id, font_size))
                        .map(|style| style.0.as_CFTypeRef())
                };
                assert!(style.is_some());
                for text in ["def", "\t", "a\tb"] {
                    fonts.layout_line(
                        text,
                        font_size,
                        &[FontRun { letter_spacing: Default::default(),
                            font_id,
                            len: text.len(),
                        }],
                    );
                    let state = fonts.0.read();
                    assert_eq!(state.tab_paragraph_styles.len(), entry_count);
                    assert_eq!(
                        state
                            .tab_paragraph_styles
                            .get(&(font_id, font_size))
                            .map(|style| style.0.as_CFTypeRef()),
                        style
                    );
                }
            }
        }
    }

    #[test]
    fn test_layout_line_tabs_use_four_space_intervals_at_font_size() {
        let fonts = AppleTextSystem::new();
        let font_id = fonts.font_id(&font("Helvetica")).unwrap();
        for size in [12., 24.] {
            let space = fonts.layout_line(" ", px(size), &[FontRun { letter_spacing: Default::default(), font_id, len: 1 }]);
            let interval = 4. * f32::from(space.width);
            let position_after_tabs = |text: &str| {
                let layout = fonts.layout_line(
                    text,
                    px(size),
                    &[FontRun { letter_spacing: Default::default(),
                        font_id,
                        len: text.len(),
                    }],
                );
                let marker_index = text.find('X').unwrap();
                let marker = layout
                    .runs
                    .iter()
                    .flat_map(|run| &run.glyphs)
                    .find(|glyph| glyph.index == marker_index)
                    .unwrap();
                f32::from(marker.position.x)
            };
            assert!((position_after_tabs("\tX") - interval).abs() < 0.01);
            assert!((position_after_tabs("\t\tX") - 2. * interval).abs() < 0.01);
            assert!((position_after_tabs(" \tX") - interval).abs() < 0.01);

            let trailing = fonts.layout_line("\t\t", px(size), &[FontRun { letter_spacing: Default::default(), font_id, len: 2 }]);
            assert!((f32::from(trailing.width) - 2. * interval).abs() < 0.01);
        }
    }

    #[test]
    fn test_layout_line_tabs_use_initial_font_across_runs() {
        let fonts = AppleTextSystem::new();
        let first = fonts.font_id(&font("Helvetica")).unwrap();
        let second = fonts.font_id(&font("Times")).unwrap();
        let size = px(18.);
        let first_space = fonts.layout_line(
            " ",
            size,
            &[FontRun { letter_spacing: Default::default(),
                font_id: first,
                len: 1,
            }],
        );
        let second_space = fonts.layout_line(
            " ",
            size,
            &[FontRun { letter_spacing: Default::default(),
                font_id: second,
                len: 1,
            }],
        );
        assert!((f32::from(first_space.width) - f32::from(second_space.width)).abs() > 0.01);

        let text = " \t\tX";
        let layout = fonts.layout_line(
            text,
            size,
            &[
                FontRun { letter_spacing: Default::default(),
                    font_id: first,
                    len: 1,
                },
                FontRun { letter_spacing: Default::default(),
                    font_id: second,
                    len: text.len() - 1,
                },
            ],
        );
        let marker = layout
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .find(|glyph| glyph.index == text.find('X').unwrap())
            .unwrap();
        assert!((f32::from(marker.position.x) - 8. * f32::from(first_space.width)).abs() < 0.01);
    }

    #[test]
    fn test_layout_line_breaks_ligatures_between_runs() {
        let fonts = AppleTextSystem::new();
        fonts
            .add_fonts(vec![
                include_bytes!("../../../assets/fonts/lilex/Lilex-Regular.ttf")
                    .as_slice()
                    .into(),
            ])
            .unwrap();
        let glyphs = |text: &str, runs: &[(FontId, usize)]| -> Vec<GlyphId> {
            let runs = runs
                .iter()
                .map(|&(font_id, len)| FontRun { letter_spacing: Default::default(), font_id, len })
                .collect::<Vec<_>>();
            fonts
                .layout_line(text, px(16.), &runs)
                .runs
                .iter()
                .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.id))
                .collect()
        };

        let lilex = fonts.font_id(&font("Lilex")).unwrap();
        let gt = glyphs(">", &[(lilex, 1)])[0];
        assert_ne!(glyphs(">>>", &[(lilex, 3)]), vec![gt; 3], ">>> as one run");
        assert_eq!(
            glyphs(">>>", &[(lilex, 1), (lilex, 1), (lilex, 1)]),
            vec![gt; 3]
        );
        let mut split = glyphs(">>", &[(lilex, 2)]);
        split.push(gt);
        assert_eq!(glyphs(">>>", &[(lilex, 2), (lilex, 1)]), split);
        let mut split = vec![gt];
        split.extend(glyphs(">>", &[(lilex, 2)]));
        assert_eq!(glyphs(">>>", &[(lilex, 1), (lilex, 2)]), split);

        // Distinct font ids that resolve to the same font.
        let zed_mono = fonts.font_id(&font(".ZedMono")).unwrap();
        let mut no_fallbacks = font("Lilex");
        no_fallbacks.fallbacks = Some(FontFallbacks(Arc::new(Vec::new())));
        let no_fallbacks = fonts.font_id(&no_fallbacks).unwrap();
        for other in [zed_mono, no_fallbacks] {
            assert_ne!(lilex, other);
            assert_eq!(
                glyphs(">>>", &[(lilex, 1), (other, 1), (lilex, 1)]),
                vec![gt; 3]
            );
        }

        // Empty runs between two runs of one font.
        let times = fonts.font_id(&font("Times")).unwrap();
        let helvetica = fonts.font_id(&font("Helvetica")).unwrap();
        let system = fonts.font_id(&font(".SystemUIFont")).unwrap();
        let mut split = glyphs("f", &[(times, 1)]);
        split.extend(glyphs("i", &[(times, 1)]));
        assert_ne!(glyphs("fi", &[(times, 2)]), split, "fi as one run");
        assert_eq!(
            glyphs("fi", &[(times, 1), (helvetica, 0), (system, 0), (times, 1)]),
            split
        );

        // Runs of different fonts that both fall back to Geeza Pro for Arabic.
        assert_eq!(glyphs("لا", &[(helvetica, 4)]).len(), 1, "لا as one run");
        assert_eq!(glyphs("لا", &[(helvetica, 2), (times, 2)]).len(), 2);
    }

    #[test]
    fn test_layout_line_reuses_sized_fonts() {
        let fonts = AppleTextSystem::new();
        let font_id = fonts.font_id(&font("Helvetica")).unwrap();
        let runs = [FontRun { letter_spacing: Default::default(), font_id, len: 2 }, FontRun { letter_spacing: Default::default(), font_id, len: 3 }];
        fonts.layout_line("fi fl", px(16.), &runs);
        let first = fonts.0.read().sized_fonts.clone();
        fonts.layout_line("fi fl", px(16.), &runs);
        let second = fonts.0.read().sized_fonts.clone();

        // The exact size and its `next_up()` neighbour for the second run.
        assert_eq!(first.len(), 2);
        for (key, font) in &first {
            // `CTFont`'s `==` is `CFEqual`, which holds for a rebuilt copy too.
            assert_eq!(
                font.as_concrete_TypeRef(),
                second[key].as_concrete_TypeRef()
            );
        }
    }

    #[test]
    fn test_layout_line_bounds_its_sized_fonts() {
        let fonts = AppleTextSystem::new();
        let font_id = fonts.font_id(&font("Helvetica")).unwrap();
        for step in 0..MAX_SIZED_FONTS + 10 {
            let size = px(10. + step as f32 / 64.);
            fonts.layout_line("a", size, &[FontRun { letter_spacing: Default::default(), font_id, len: 1 }]);
        }
        assert!(fonts.0.read().sized_fonts.len() <= MAX_SIZED_FONTS);
        assert!(fonts.0.read().tab_paragraph_styles.len() <= MAX_SIZED_FONTS);
    }

    #[test]
    fn forgetting_size_caches_preserves_existing_font_ids_and_metrics() {
        let fonts = AppleTextSystem::new();
        let font_id = fonts.font_id(&font("Helvetica")).unwrap();
        let text = "a\t邮件かな";
        let runs = [FontRun { letter_spacing: Default::default(), font_id, len: text.len() }];
        let before = fonts.layout_line(text, px(16.), &runs);
        assert!(!fonts.0.read().sized_fonts.is_empty());
        fonts.forget_layout_caches();
        {
            let state = fonts.0.read();
            assert!(state.sized_fonts.is_empty());
            assert!(state.kana_fallbacks.is_empty());
            assert!(state.cjk_fallbacks.is_empty());
            assert!(state.tab_paragraph_styles.is_empty());
        }
        let after = fonts.layout_line(text, px(16.), &runs);
        assert_eq!(after.width, before.width);
    }

    #[test]
    fn test_layout_line_bom_char() {
        let fonts = AppleTextSystem::new();
        let font_id = fonts.font_id(&font("Helvetica")).unwrap();
        let line = "\u{feff}";
        let mut style = FontRun { letter_spacing: Default::default(),
            font_id,
            len: line.len(),
        };

        let layout = fonts.layout_line(line, px(16.), &[style]);
        assert_eq!(layout.len, line.len());
        assert!(layout.runs.is_empty());

        let line = "a\u{feff}b";
        style.len = line.len();
        let layout = fonts.layout_line(line, px(16.), &[style]);
        assert_eq!(layout.len, line.len());
        assert_eq!(layout.runs.len(), 1);
        assert_eq!(layout.runs[0].glyphs.len(), 2);
        assert_eq!(layout.runs[0].glyphs[0].id, GlyphId(68u32)); // a
        // There's no glyph for \u{feff}
        assert_eq!(layout.runs[0].glyphs[1].id, GlyphId(69u32)); // b

        let line = "\u{feff}ab";
        let font_runs = &[
            FontRun { letter_spacing: Default::default(),
                len: "\u{feff}".len(),
                font_id,
            },
            FontRun { letter_spacing: Default::default(),
                len: "ab".len(),
                font_id,
            },
        ];
        let layout = fonts.layout_line(line, px(16.), font_runs);
        assert_eq!(layout.len, line.len());
        assert_eq!(layout.runs.len(), 1);
        assert_eq!(layout.runs[0].glyphs.len(), 2);
        // There's no glyph for \u{feff}
        assert_eq!(layout.runs[0].glyphs[0].id, GlyphId(68u32)); // a
        assert_eq!(layout.runs[0].glyphs[1].id, GlyphId(69u32)); // b
    }

    #[test]
    fn test_layout_line_zwnj_insertion() {
        let fonts = AppleTextSystem::new();
        let font_id = fonts.font_id(&font("Helvetica")).unwrap();

        let text = "hello world";
        let font_runs = &[
            FontRun { letter_spacing: Default::default(), font_id, len: 5 }, // "hello"
            FontRun { letter_spacing: Default::default(), font_id, len: 6 }, // " world"
        ];

        let layout = fonts.layout_line(text, px(16.), font_runs);
        assert_eq!(layout.len, text.len());

        for run in &layout.runs {
            for glyph in &run.glyphs {
                assert!(
                    glyph.index < text.len(),
                    "Glyph index {} is out of bounds for text length {}",
                    glyph.index,
                    text.len()
                );
            }
        }

        // Test with different font runs - should not insert ZWNJ
        let font_id2 = fonts.font_id(&font("Times")).unwrap_or(font_id);
        let font_runs_different = &[
            FontRun { letter_spacing: Default::default(), font_id, len: 5 }, // "hello"
            // " world"
            FontRun { letter_spacing: Default::default(),
                font_id: font_id2,
                len: 6,
            },
        ];

        let layout2 = fonts.layout_line(text, px(16.), font_runs_different);
        assert_eq!(layout2.len, text.len());

        for run in &layout2.runs {
            for glyph in &run.glyphs {
                assert!(
                    glyph.index < text.len(),
                    "Glyph index {} is out of bounds for text length {}",
                    glyph.index,
                    text.len()
                );
            }
        }
    }

    #[test]
    fn test_layout_line_zwnj_edge_cases() {
        let fonts = AppleTextSystem::new();
        let font_id = fonts.font_id(&font("Helvetica")).unwrap();

        let text = "hello";
        let font_runs = &[FontRun { letter_spacing: Default::default(), font_id, len: 5 }];
        let layout = fonts.layout_line(text, px(16.), font_runs);
        assert_eq!(layout.len, text.len());

        let text = "abc";
        let font_runs = &[
            FontRun { letter_spacing: Default::default(), font_id, len: 1 }, // "a"
            FontRun { letter_spacing: Default::default(), font_id, len: 1 }, // "b"
            FontRun { letter_spacing: Default::default(), font_id, len: 1 }, // "c"
        ];
        let layout = fonts.layout_line(text, px(16.), font_runs);
        assert_eq!(layout.len, text.len());

        for run in &layout.runs {
            for glyph in &run.glyphs {
                assert!(
                    glyph.index < text.len(),
                    "Glyph index {} is out of bounds for text length {}",
                    glyph.index,
                    text.len()
                );
            }
        }

        // Test with empty text
        let text = "";
        let font_runs = &[];
        let layout = fonts.layout_line(text, px(16.), font_runs);
        assert_eq!(layout.len, 0);
        assert!(layout.runs.is_empty());
    }
}
