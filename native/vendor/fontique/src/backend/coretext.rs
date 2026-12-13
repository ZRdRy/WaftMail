// Copyright 2024 the Parley Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::{
    FallbackKey, FamilyId, FamilyInfo, FamilyNameMap, GenericFamily, GenericFamilyMap, ScriptExt,
    scan,
};
use alloc::format;
use alloc::string::ToString;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use hashbrown::{HashMap, HashSet};
use objc2_core_foundation::{
    CFArray, CFDictionary, CFNumber, CFRange, CFRetained, CFString, CFType, CFURL,
    CFURLPathStyle,
};
use objc2_core_text::{
    CTFont, CTFontCollection, CTFontDescriptor, CTFontUIFontType, kCTFontFamilyNameAttribute,
    kCTFontURLAttribute, kCTFontWeightTrait,
};
use objc2_foundation::{
    NSSearchPathDirectory, NSSearchPathDomainMask, NSSearchPathForDirectoriesInDomains,
};
use parlance::Script;
use std::path::{Path, PathBuf};

const DEFAULT_GENERIC_FAMILIES: &[(GenericFamily, &[&str])] = &[
    (GenericFamily::Serif, &["Times", "Times New Roman"]),
    (GenericFamily::SansSerif, &["Helvetica"]),
    (GenericFamily::Monospace, &["Courier", "Courier New"]),
    (GenericFamily::Cursive, &["Apple Chancery"]),
    (GenericFamily::Fantasy, &["Papyrus"]),
    (GenericFamily::SystemUi, &["System Font", ".SF NS"]),
    // WAFTMAIL: the `ui-*` families WebKit maps to the system font designs
    (GenericFamily::UiSansSerif, &["System Font", ".SF NS"]),
    (GenericFamily::UiMonospace, &[".SF NS Mono", "SF Mono", "Menlo"]),
    (GenericFamily::UiSerif, &[".New York", "New York", "Times"]),
    (GenericFamily::UiRounded, &[".SF NS Rounded", "SF Pro Rounded"]),
    (GenericFamily::Emoji, &["Apple Color Emoji"]),
    (GenericFamily::Math, &["STIX Two Math"]),
];

pub(crate) struct SystemFonts {
    pub(crate) name_map: Arc<FamilyNameMap>,
    pub(crate) generic_families: Arc<GenericFamilyMap>,
    /// WAFTMAIL: see `ScannedCollection::face_names`.
    pub(crate) face_names: Arc<HashMap<alloc::string::String, scan::FaceName>>,
    family_map: HashMap<FamilyId, FamilyInfo>,
}

impl SystemFonts {
    pub(crate) fn new() -> Self {
        let scanned = scan_system_fonts().unwrap_or_default();
        let name_map = scanned.family_names;
        let mut generic_families = GenericFamilyMap::default();
        for (family, names) in DEFAULT_GENERIC_FAMILIES {
            generic_families.set(
                *family,
                names
                    .iter()
                    .filter_map(|name| name_map.get(name))
                    .map(|name| name.id()),
            );
        }
        Self {
            name_map: Arc::new(name_map),
            generic_families: Arc::new(generic_families),
            face_names: Arc::new(scanned.face_names),
            family_map: scanned.families,
        }
    }

    pub(crate) fn family(&mut self, id: FamilyId) -> Option<FamilyInfo> {
        self.family_map.get(&id).cloned()
    }

    pub(crate) fn fallback(&mut self, key: impl Into<FallbackKey>) -> Option<FamilyId> {
        const HANI: Script = Script::from_bytes(*b"Hani");
        const HANT: Script = Script::from_bytes(*b"Hant");
        const HANS: Script = Script::from_bytes(*b"Hans");
        let key = key.into();
        let script = key.script();
        let font = create_fallback_font_for_text(script.sample()?, key.locale_str(), false)?;
        let family_name = unsafe { font.family_name() };
        if let Some(family) = self.name_map.get(&family_name.to_string()) {
            return Some(family.id());
        }
        // HACK: if we don't have a usable PingFangUI due to our inability
        // to render hvgl outlines then try another font
        let name = match script {
            HANI | HANS => "Heiti SC",
            HANT => "Heiti TC",
            _ => return None,
        };
        self.name_map.get(name).map(|family| family.id())
    }
}

/// Discover system fonts by combining CoreText enumeration with a directory scan of all
/// Library/Fonts paths, then index them through the shared scan pipeline.
fn scan_system_fonts() -> Option<scan::ScannedCollection> {
    // SAFETY: Calls into CoreText. If anything fails we return None and use the fallback scan.
    let collection = unsafe { CTFontCollection::from_available_fonts(None) };
    let descriptors = unsafe { collection.matching_font_descriptors()? };
    let descriptors: CFRetained<CFArray<CTFontDescriptor>> =
        unsafe { CFRetained::cast_unchecked(descriptors) };

    // Collect unique font file paths to avoid redundant scanning.
    let mut paths: HashSet<PathBuf> = HashSet::new();
    for index in 0..descriptors.len() {
        let Some(descriptor) = descriptors.get(index) else {
            continue;
        };

        let Some(url_cf): Option<CFRetained<CFType>> =
            (unsafe { descriptor.attribute(kCTFontURLAttribute) })
        else {
            continue;
        };

        // The attribute is typed as CFType; attempt to downcast to CFURL.
        let Ok(url_cf): Result<CFRetained<CFURL>, _> = url_cf.downcast::<CFURL>() else {
            continue;
        };

        // Convert the file URL into a POSIX path.
        let Some(path_cf): Option<CFRetained<CFString>> =
            url_cf.file_system_path(CFURLPathStyle::CFURLPOSIXPathStyle)
        else {
            continue;
        };

        let path = PathBuf::from(path_cf.to_string());
        if path.exists() {
            paths.insert(path);
        }
    }

    // Apple hides certain fonts from CTFontCollection (notably SFNS.ttf, the San Francisco
    // system UI font). Scanning Library/Fonts directories catches what CoreText omits.
    paths.extend(library_font_files());

    if paths.is_empty() {
        return None;
    }

    Some(scan::ScannedCollection::from_paths(paths.iter(), 0))
}

fn library_font_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in NSSearchPathForDirectoriesInDomains(
        NSSearchPathDirectory::LibraryDirectory,
        NSSearchPathDomainMask::AllDomainsMask,
        true,
    ) {
        let font_dir = PathBuf::from(format!("{dir}/Fonts"));
        if font_dir.is_dir() {
            collect_files(&font_dir, 8, 0, &mut files);
        }
    }
    files
}

fn collect_files(dir: &Path, max_depth: u32, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if path.is_dir() {
            if depth < max_depth {
                collect_files(&path, max_depth, depth + 1, out);
            }
        } else {
            out.push(path);
        }
    }
}

fn create_base_font(prefer_ui_font: bool) -> CFRetained<CTFont> {
    if prefer_ui_font
        && let Some(font) =
            unsafe { CTFont::new_ui_font_for_language(CTFontUIFontType::System, 0.0, None) }
    {
        return font;
    }
    unsafe {
        let attrs = CFDictionary::new(None, null_mut(), null_mut(), 0, null(), null());
        let desc = CTFontDescriptor::with_attributes(&attrs.unwrap());
        CTFont::with_font_descriptor(&desc, 0.0, null())
    }
}

fn create_fallback_font_for_text(
    text: &str,
    locale: Option<&str>,
    prefer_ui_font: bool,
) -> Option<CFRetained<CTFont>> {
    let text = CFString::from_str(text);
    let text_range = CFRange {
        location: 0,
        length: text.length(),
    };
    let locale = locale.map(CFString::from_str);
    let base_font = create_base_font(prefer_ui_font);
    let font = unsafe {
        if let Some(locale) = locale {
            CTFont::for_string_with_language(&base_font, &text, text_range, Some(&locale))
        } else {
            CTFont::for_string(&base_font, &text, text_range)
        }
    };
    Some(font)
}

/// WAFTMAIL: the family CoreText finds for the family name `name` (as WebKit's font database
/// asks it: matching descriptors on `kCTFontFamilyNameAttribute`), cached. CoreText knows some
/// localized names (宋体-简 for Songti SC) and not others (苹方-简 for PingFang SC).
pub(crate) fn coretext_family_name(name: &str) -> Option<alloc::string::String> {
    use std::collections::HashMap as StdHashMap;
    std::thread_local! {
        static FAMILIES: core::cell::RefCell<StdHashMap<alloc::string::String, Option<alloc::string::String>>> =
            core::cell::RefCell::new(StdHashMap::new());
    }
    if let Some(found) = FAMILIES.with(|cache| cache.borrow().get(name).cloned()) {
        return found;
    }
    let found = (|| {
        let key = unsafe { kCTFontFamilyNameAttribute };
        let value = CFString::from_str(name);
        let attributes = CFDictionary::<CFString, CFString>::from_slices(&[key], &[&*value]);
        let descriptor = unsafe { CTFontDescriptor::with_attributes(attributes.as_opaque()) };
        let mut values = [(key as *const CFString).cast::<core::ffi::c_void>()];
        // SAFETY: one valid CFString, retained by the set's CFType callbacks.
        let mandatory = unsafe {
            objc2_core_foundation::CFSet::new(
                None,
                values.as_mut_ptr(),
                1,
                &objc2_core_foundation::kCFTypeSetCallBacks,
            )
        }?;
        let matches = unsafe { descriptor.matching_font_descriptor(Some(&mandatory)) }?;
        let family = unsafe { matches.attribute(key) }?;
        Some(family.downcast::<CFString>().ok()?.to_string())
    })();
    FAMILIES.with(|cache| cache.borrow_mut().insert(name.into(), found.clone()));
    found
}

/// WAFTMAIL: the weights CoreText gives the face named `postscript_name`:
/// - the CSS weight WebKit's font database matches faces by (`CTFontCSSWeightAttribute`):
///   mostly the OS/2 weight class, but PingFang SC Regular is a 400 (OS/2: 500), and all of
///   Lantinghei SC's faces are 400s;
/// - its normalized weight trait, which CoreText picks the face it falls back to by,
///   interpolated between CoreText's named weights (UltraLight -0.8 = 100, Thin -0.6, Light
///   -0.4, Regular 0, Medium 0.23, Semibold 0.3, Bold 0.4, Heavy 0.56, Black 0.62 = 900):
///   Lucida Grande's regular face, a CSS 500, is a Regular there (0, i.e. 400).
pub(crate) fn coretext_face_weights(postscript_name: &str) -> Option<(Option<f32>, Option<f32>)> {
    // Hidden system faces (".SFNS-Regular") can't be created by name: CoreText substitutes
    // Times New Roman and logs a note for each request.
    if postscript_name.starts_with('.') {
        return None;
    }
    let name = CFString::from_str(postscript_name);
    let font = unsafe { CTFont::with_name(&name, 0.0, null()) };
    // CoreText substitutes another font for a name it doesn't know.
    if unsafe { font.post_script_name() }.to_string() != postscript_name {
        return None;
    }
    let number = |value: CFRetained<CFType>| -> Option<f32> {
        Some(value.downcast::<CFNumber>().ok()?.as_f64()? as f32)
    };
    let css = unsafe {
        font.font_descriptor()
            .attribute(&CFString::from_static_str("CTFontCSSWeightAttribute"))
    }
    .and_then(number);
    let traits = unsafe { font.traits() };
    // SAFETY: the traits dictionary maps CFString keys to CFType values.
    let traits: CFRetained<CFDictionary<CFString, CFType>> =
        unsafe { CFRetained::cast_unchecked(traits) };
    let value = traits.get(unsafe { kCTFontWeightTrait }).and_then(number);
    const NAMED: [(f32, f32); 9] = [
        (-0.8, 100.0),
        (-0.6, 200.0),
        (-0.4, 300.0),
        (0.0, 400.0),
        (0.23, 500.0),
        (0.3, 600.0),
        (0.4, 700.0),
        (0.56, 800.0),
        (0.62, 900.0),
    ];
    let from_trait = value.map(|value| {
        if value <= NAMED[0].0 {
            return NAMED[0].1;
        }
        for pair in NAMED.windows(2) {
            let ((t0, w0), (t1, w1)) = (pair[0], pair[1]);
            if value <= t1 {
                return w0 + (value - t0) / (t1 - t0) * (w1 - w0);
            }
        }
        NAMED[NAMED.len() - 1].1
    });
    Some((css, from_trait))
}

/// WAFTMAIL: whether `name` is a family of the system UI font.
fn is_ui_font_name(name: &str) -> bool {
    name == "System Font" || name.starts_with(".SF") || name.starts_with(".AppleSystemUIFont")
}

/// WAFTMAIL: the system UI font made for `locale` (the user's languages when `None`), as
/// WebKit makes `system-ui` for an element's locale.
fn ui_font_for_language(locale: Option<&str>) -> Option<CFRetained<CTFont>> {
    let locale = locale.map(CFString::from_str);
    unsafe { CTFont::new_ui_font_for_language(CTFontUIFontType::System, 0.0, locale.as_deref()) }
}

/// WAFTMAIL: whether the system UI font made for `locale` has no glyph for `ch`. Made for
/// Chinese or Japanese (also when `locale` is `None` and the user's first language is one of
/// them), it hides `[`, `]`, `·`, `“`, `”`, `①` and a few more, which CoreText's cascade then
/// gives the hidden CJK Symbols Fallback face, and WebKit draws them so. Cached per locale.
pub(crate) fn coretext_ui_font_lacks(ch: char, locale: Option<&str>) -> bool {
    use core::cell::RefCell;
    use std::string::String;
    std::thread_local! {
        static LACKS: RefCell<(Option<Option<String>>, Option<CFRetained<CTFont>>, HashMap<char, bool>)> =
            RefCell::new((None, None, HashMap::new()));
    }
    LACKS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let (key, font, lacks) = &mut *cache;
        if key.as_ref().map(|key| key.as_deref()) != Some(locale) {
            *key = Some(locale.map(String::from));
            *font = ui_font_for_language(locale);
            lacks.clear();
        }
        let Some(font) = font.as_ref() else {
            return false;
        };
        *lacks.entry(ch).or_insert_with(|| {
            let mut units = [0_u8; 4];
            !font_covers(font, ch.encode_utf8(&mut units))
        })
    })
}

// Declared here: objc2-core-text binds these only with its CoreGraphics feature (a CGFont is
// only passed through, as an opaque pointer).
unsafe extern "C-unwind" {
    fn CTFontGetGlyphsForCharacters(
        font: &CTFont,
        characters: *const u16,
        glyphs: *mut u16,
        count: isize,
    ) -> bool;
    fn CTFontCopyGraphicsFont(
        font: &CTFont,
        attributes: *mut *const CTFontDescriptor,
    ) -> Option<core::ptr::NonNull<core::ffi::c_void>>;
    fn CTFontCreateWithGraphicsFont(
        graphics_font: core::ptr::NonNull<core::ffi::c_void>,
        size: f64,
        matrix: *const core::ffi::c_void,
        attributes: *const CTFontDescriptor,
    ) -> Option<core::ptr::NonNull<CTFont>>;
    fn CFRelease(cf: core::ptr::NonNull<core::ffi::c_void>);
}

/// WAFTMAIL: whether `font` has a glyph for every character of `text`, as CoreText maps them
/// (a virtual cascade font only maps the characters it stands in for).
fn font_covers(font: &CTFont, text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.is_empty() {
        return false;
    }
    let mut glyphs = alloc::vec![0_u16; units.len()];
    // SAFETY: both buffers hold `units.len()` elements.
    let found = unsafe {
        CTFontGetGlyphsForCharacters(
            font,
            units.as_ptr(),
            glyphs.as_mut_ptr(),
            units.len() as isize,
        )
    };
    // A surrogate pair maps to one glyph followed by a zero.
    let mut pairs = text.chars().map(|ch| ch.len_utf16());
    let mut index = 0;
    found
        && core::iter::from_fn(|| {
            let len = pairs.next()?;
            let glyph = glyphs[index];
            index += len;
            Some(glyph)
        })
        .all(|glyph| glyph != 0)
}

/// WAFTMAIL: the family name and file of `font`. A virtual font of the system UI font's
/// cascade list (".AppleJapaneseFont", ".AppleSimplifiedChineseFont") has no file: it draws
/// with one real face (".Hiragino Kaku Gothic Interface", ".PingFang UI SC"), which its
/// graphics font is.
fn family_and_path(font: &CTFont) -> (alloc::string::String, Option<PathBuf>) {
    let path_of = |font: &CTFont| unsafe {
        font.font_descriptor()
            .attribute(kCTFontURLAttribute)
            .and_then(|url| url.downcast::<CFURL>().ok())
            .and_then(|url| url.file_system_path(CFURLPathStyle::CFURLPOSIXPathStyle))
            .map(|path| PathBuf::from(path.to_string()))
    };
    if let Some(path) = path_of(font) {
        return (unsafe { font.family_name() }.to_string(), Some(path));
    }
    // SAFETY: "Copy" and "Create" functions return retained objects, released or adopted here.
    let real = unsafe {
        CTFontCopyGraphicsFont(font, null_mut()).and_then(|graphics| {
            let real = CTFontCreateWithGraphicsFont(graphics, 0.0, null(), null());
            CFRelease(graphics);
            real.map(|real| CFRetained::from_raw(real))
        })
    };
    match real {
        Some(real) => (unsafe { real.family_name() }.to_string(), path_of(&real)),
        None => (unsafe { font.family_name() }.to_string(), None),
    }
}

/// WAFTMAIL: the first font of CoreText's default cascade list for the system UI font made
/// for `locale` (the user's languages when `None`) that has every character of `text`, as
/// its family name and file (see `family_and_path`). WebKit expands `system-ui` into the UI
/// font followed by this list (`SystemFontDatabaseCoreText::cascadeList`), ahead of the
/// families after it, so Devanagari takes Kohinoor Devanagari there (CoreText's own
/// fallback from the UI font is SF Devanagari), kana and ✂ Hiragino's interface face, and
/// ❤ Menlo. The lists are cached per locale.
pub(crate) fn coretext_ui_list_font(
    text: &str,
    locale: Option<&str>,
) -> Option<(alloc::string::String, Option<PathBuf>)> {
    use alloc::rc::Rc;
    use alloc::string::String;
    use core::cell::RefCell;
    std::thread_local! {
        static LISTS: RefCell<HashMap<Option<String>, Rc<Vec<CFRetained<CTFont>>>>> =
            RefCell::new(HashMap::new());
    }
    let list = LISTS.with(|lists| {
        lists
            .borrow_mut()
            .entry(locale.map(String::from))
            .or_insert_with(|| {
                let Some(ui) = ui_font_for_language(locale) else {
                    return Rc::new(Vec::new());
                };
                let languages = locale.map(|locale| {
                    CFArray::<CFString>::from_retained_objects(&[CFString::from_str(locale)])
                });
                // SAFETY: the array, when given, holds CFStrings.
                let Some(descriptors) = (unsafe {
                    ui.default_cascade_list_for_languages(
                        languages.as_deref().map(|languages| languages.as_opaque()),
                    )
                }) else {
                    return Rc::new(Vec::new());
                };
                // SAFETY: the cascade list holds font descriptors.
                let descriptors: CFRetained<CFArray<CTFontDescriptor>> =
                    unsafe { CFRetained::cast_unchecked(descriptors) };
                Rc::new(
                    (0..descriptors.len())
                        .filter_map(|index| descriptors.get(index))
                        .map(|descriptor| unsafe {
                            CTFont::with_font_descriptor(&descriptor, 16.0, null())
                        })
                        .collect(),
                )
            })
            .clone()
    });
    let font = list.iter().find(|font| font_covers(font, text))?;
    let found = family_and_path(font);
    if unsafe { font.family_name() }.to_string() != found.0 {
        VIRTUAL_FAMILIES.with(|names| names.borrow_mut().insert(found.0.clone()));
    }
    Some(found)
}

std::thread_local! {
    static VIRTUAL_FAMILIES: core::cell::RefCell<HashSet<alloc::string::String>> =
        core::cell::RefCell::new(HashSet::new());
}

/// WAFTMAIL: whether the family named `name` was found behind a virtual font of the system
/// UI font's cascade list (see `coretext_ui_list_font`). A virtual font has no variation
/// axes, so WebKit applies no variations to it (no `opsz` for `font-optical-sizing`): SF
/// Bangla behind ".AppleIndicFont" stays at its default optical size, 28, where SF Hebrew,
/// a list entry itself, gets 17 at 16px.
pub(crate) fn coretext_is_virtual_cascade_family(name: &str) -> bool {
    VIRTUAL_FAMILIES.with(|names| names.borrow().contains(name))
}

/// WAFTMAIL: the font CoreText's cascade list picks for `text` after `primary`, as WebKit's
/// `FontCache::systemFallbackForCharacters` does: `CTFontCreateForStringWithLanguage` on the
/// primary font. `primary` is a family name; `None` means WebKit's default standard font
/// (Times), and the system UI font names map to the UI font. Returns the family name and
/// the font's file.
pub(crate) fn coretext_cascade(
    primary: Option<&str>,
    text: &str,
    locale: Option<&str>,
) -> Option<(alloc::string::String, Option<PathBuf>)> {
    if primary.is_some_and(is_ui_font_name)
        && let Some(found) = coretext_ui_list_font(text, locale)
    {
        return Some(found);
    }
    let base = match primary {
        Some(name) if is_ui_font_name(name) => match ui_font_for_language(locale) {
            Some(font) => font,
            None => create_base_font(true),
        },
        Some(name) => unsafe { CTFont::with_name(&CFString::from_str(name), 0.0, null()) },
        None => unsafe { CTFont::with_name(&CFString::from_str("Times"), 0.0, null()) },
    };
    let string = CFString::from_str(text);
    let range = CFRange { location: 0, length: string.length() };
    let font = unsafe {
        match locale {
            Some(locale) => CTFont::for_string_with_language(
                &base,
                &string,
                range,
                Some(&CFString::from_str(locale)),
            ),
            None => CTFont::for_string(&base, &string, range),
        }
    };
    Some(family_and_path(&font))
}
