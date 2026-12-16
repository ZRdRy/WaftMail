//! The faces the layout used, as CoreText fonts, at the run's variation coordinates. Quartz
//! embeds a subset of each in the PDF, with the character map that makes its text extractable.
//!
//! The layout's faces are read from the system's font files (web fonts aside). A face is opened
//! from its installed file, recognized by its bytes among the system's font files or the files
//! of the system font's fallback for the run's characters: CoreText then shares the font it
//! already has, and some system faces can only be opened that way (on macOS 27 CoreText
//! refuses the PingFang UI collection, which Chinese text in the system font falls back to,
//! given as bytes; its outlines are in Apple's `hvgl` format). Other bytes (a web font) are
//! given to CoreText as they are.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use core_foundation::array::CFArray;
use core_foundation::base::{CFRange, TCFType};
use core_foundation::data::CFData;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_foundation::url::CFURL;
use core_graphics::base::CGFloat;
use core_text::font::{self as ct_font, CTFont};
use core_text::font_collection;
use core_text::font_descriptor::{CTFontDescriptor, CTFontDescriptorCreateCopyWithVariation};
use waftmail_mail_html::skrifa::{self, raw::TableProvider, string::StringId, MetadataProvider};
use waftmail_mail_html::{peniko, Glyph};

use super::sys;

#[derive(Default)]
pub(super) struct Fonts {
    /// The face of each font blob and collection index (`None`: CoreText can't read it).
    faces: HashMap<(u64, u32), Option<CTFontDescriptor>>,
    /// Fonts by face, variation coordinates and size (its bits).
    fonts: HashMap<(u64, u32, Vec<i16>, u32), Option<CTFont>>,
    /// The glyphs of each face that Quartz would name wrong in the PDF, with their text.
    replacements: HashMap<(u64, u32), Arc<HashMap<u32, char>>>,
}

impl Fonts {
    /// The font a run of `glyphs` is drawn with.
    pub fn font(&mut self, data: &peniko::FontData, coords: &[i16], size: f32, glyphs: &[Glyph]) -> Option<CTFont> {
        let key = (data.data.id(), data.index, coords.to_vec(), size.to_bits());
        if let Some(font) = self.fonts.get(&key) {
            return font.clone();
        }
        let face = self
            .faces
            .entry((data.data.id(), data.index))
            .or_insert_with(|| face_descriptor(data, glyphs))
            .clone();
        let font = face.map(|face| {
            let face = with_variations(&face, data, coords);
            ct_font::new_from_descriptor(&face, size as f64)
        });
        self.fonts.insert(key, font.clone());
        font
    }

    /// The glyphs of the face in `data` whose text Quartz would get wrong, with their text.
    ///
    /// For glyphs drawn by glyph id, Quartz writes each glyph's text into the PDF from the
    /// face's character map, read backwards; for a glyph that several characters map to it
    /// wrote the lowest of them in our tests (macOS 27). CJK faces map Kangxi and CJK radicals
    /// (U+2E80–U+2FDF) to the glyph of the ideograph they look like: "色" and "日" were copied
    /// out of the PDF as "⾊" (U+2FCA) and "⽇" (U+2F47).
    /// Such glyphs are drawn as their ideograph (or any character that isn't a radical or a
    /// compatibility ideograph) laid out by CoreText, which hands Quartz the character with
    /// the glyph.
    pub fn replacements(&mut self, data: &peniko::FontData) -> Arc<HashMap<u32, char>> {
        self.replacements
            .entry((data.data.id(), data.index))
            .or_insert_with(|| {
                let Ok(face) = skrifa::FontRef::from_index(data.data.data(), data.index) else {
                    return Arc::default();
                };
                // Per glyph: the lowest character (what Quartz writes) and the preferred one.
                let mut names: HashMap<u32, (u32, u32)> = HashMap::new();
                for (c, glyph) in face.charmap().mappings() {
                    let entry = names.entry(glyph.to_u32()).or_insert((c, c));
                    entry.0 = entry.0.min(c);
                    if (variant_rank(c), c) < (variant_rank(entry.1), entry.1) {
                        entry.1 = c;
                    }
                }
                Arc::new(
                    names
                        .into_iter()
                        .filter(|(_, (lowest, preferred))| lowest != preferred)
                        .filter_map(|(glyph, (_, preferred))| Some((glyph, char::from_u32(preferred)?)))
                        .collect(),
                )
            })
            .clone()
    }
}

/// 1 for the characters that only stand for another one (radicals and compatibility
/// ideographs, whose glyph is an ideograph's), 0 for the others.
fn variant_rank(c: u32) -> u8 {
    matches!(c, 0x2E80..=0x2FDF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F) as u8
}

/// The face at `data.index` of the font file in `data`; `glyphs` are some it draws.
fn face_descriptor(data: &peniko::FontData, glyphs: &[Glyph]) -> Option<CTFontDescriptor> {
    let bytes = data.data.data();
    let face = skrifa::FontRef::from_index(bytes, data.index).ok();
    let postscript = face
        .as_ref()
        .and_then(|face| face.localized_strings(StringId::POSTSCRIPT_NAME).english_or_first())
        .map(|name| name.to_string());
    let variable = face.as_ref().is_some_and(|face| !face.axes().is_empty());
    let installed = installed_file(bytes, || face.as_ref().map(|face| drawn_chars(face, glyphs)).unwrap_or_default())
        .and_then(|path| CFURL::from_path(&path, false))
        .and_then(|url| descriptors(unsafe { sys::CTFontManagerCreateFontDescriptorsFromURL(url.as_concrete_TypeRef()) }));
    // CoreText reads its own copy: a font made from the bytes may outlive the blob in its caches.
    let faces = installed.or_else(|| {
        descriptors(unsafe { sys::CTFontManagerCreateFontDescriptorsFromData(CFData::from_buffer(bytes).as_concrete_TypeRef()) })
    });
    let Some(faces) = faces else {
        if std::env::var_os("WAFT_PRINT_FONT_DEBUG").is_some() {
            eprintln!("[mail-print] no CoreText face for {postscript:?} ({} bytes, index {})", bytes.len(), data.index);
        }
        return None;
    };
    pick(&faces, postscript.as_deref(), variable, data.index)
}

/// The descriptors of a `CTFontManagerCreateFontDescriptorsFrom…` call; `None` for none.
fn descriptors(array: core_foundation::array::CFArrayRef) -> Option<CFArray<CTFontDescriptor>> {
    if array.is_null() {
        return None;
    }
    let faces: CFArray<CTFontDescriptor> = unsafe { CFArray::wrap_under_create_rule(array) };
    (!faces.is_empty()).then_some(faces)
}

/// The face among a file's `faces` that has PostScript name `postscript`. CoreText lists a
/// variable face as its named instances (`.SFNS-Regular`, `.SFNS-Bold`…), none of them
/// necessarily the face's own name (`.PingFangUITextSC-Default`): any instance of the face (the
/// same name before its last `-`) does, as every axis is then set. Else the face at `index`.
fn pick(faces: &CFArray<CTFontDescriptor>, postscript: Option<&str>, variable: bool, index: u32) -> Option<CTFontDescriptor> {
    if let Some(name) = postscript {
        if let Some(face) = faces.iter().find(|face| face.font_name() == name) {
            return Some(face.clone());
        }
        if variable {
            let prefix = |name: &str| name.rsplit_once('-').map_or(name.to_owned(), |(p, _)| p.to_owned());
            let wanted = prefix(name);
            if let Some(face) = faces.iter().find(|face| prefix(&face.font_name()) == wanted) {
                return Some(face.clone());
            }
        }
    }
    faces.get(index as isize).map(|face| face.clone())
}

/// Up to 8 characters that `face` maps to some of `glyphs`.
fn drawn_chars(face: &skrifa::FontRef, glyphs: &[Glyph]) -> Vec<char> {
    let wanted: HashSet<u32> = glyphs.iter().map(|g| g.id).collect();
    face.charmap()
        .mappings()
        .filter(|(_, glyph)| wanted.contains(&glyph.to_u32()))
        .filter_map(|(c, _)| char::from_u32(c))
        .take(8)
        .collect()
}

/// The installed font file whose bytes are `bytes`: one of the system's font files, or a file
/// the system's fallback picks for some characters of the face (`chars`), as the layout's font
/// list found it.
fn installed_file(bytes: &[u8], chars: impl FnOnce() -> Vec<char>) -> Option<PathBuf> {
    if let Some(path) = system_font_files().iter().find(|path| same_bytes(path, bytes)) {
        return Some(path.clone());
    }
    let text: String = chars().into_iter().collect();
    if text.is_empty() {
        return None;
    }
    fallback_files(&text).into_iter().find(|path| same_bytes(path, bytes))
}

/// The files of the fonts the system font falls back to for `text`, for no language in
/// particular and for each Han reading (the same characters are drawn from different faces).
fn fallback_files(text: &str) -> Vec<PathBuf> {
    let base = ct_font::new_ui_font_for_language(ct_font::kCTFontSystemFontType, 13.0, None);
    let string = CFString::new(text);
    let range = CFRange::init(0, string.char_len());
    let mut files = Vec::new();
    for language in [None, Some("zh-Hans"), Some("zh-Hant"), Some("zh-HK"), Some("ja"), Some("ko")] {
        let language = language.map(CFString::new);
        let font = unsafe {
            sys::CTFontCreateForStringWithLanguage(
                base.as_concrete_TypeRef(),
                string.as_concrete_TypeRef(),
                range,
                language.as_ref().map_or(std::ptr::null(), |l| l.as_concrete_TypeRef()),
            )
        };
        if font.is_null() {
            continue;
        }
        let font = unsafe { CTFont::wrap_under_create_rule(font) };
        // A virtual font of the cascade (".AppleSimplifiedChineseFont") has no file: the face it
        // draws with, its graphics font, has.
        let path = font
            .url()
            .or_else(|| ct_font::new_from_CGFont(&font.copy_to_CGFont(), 13.0).url())
            .and_then(|url| url.to_path());
        if let Some(path) = path {
            if !files.contains(&path) {
                files.push(path);
            }
        }
    }
    files
}

/// The files of the fonts CoreText lists, and those in the Library/Fonts folders (where the
/// system UI font is, which CoreText doesn't list), once per process.
fn system_font_files() -> &'static [PathBuf] {
    static FILES: OnceLock<Vec<PathBuf>> = OnceLock::new();
    FILES.get_or_init(|| {
        let mut files: Vec<PathBuf> = Vec::new();
        let mut seen = HashSet::new();
        if let Some(descriptors) = font_collection::create_for_all_families().get_descriptors() {
            for descriptor in descriptors.iter() {
                if let Some(path) = descriptor.font_path() {
                    if seen.insert(path.clone()) {
                        files.push(path);
                    }
                }
            }
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let dirs = [Some(PathBuf::from("/System/Library/Fonts")), Some(PathBuf::from("/Library/Fonts")), home.map(|h| h.join("Library/Fonts"))];
        for dir in dirs.into_iter().flatten() {
            collect_files(&dir, 4, &mut files, &mut seen);
        }
        files
    })
}

fn collect_files(dir: &Path, depth: u32, out: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                collect_files(&path, depth - 1, out, seen);
            }
        } else if seen.insert(path.clone()) {
            out.push(path);
        }
    }
}

/// Whether the file at `path` is `bytes`: the same length, and the same first 64 KiB (a font's
/// table directory, with each table's checksum, and its first tables).
fn same_bytes(path: &Path, bytes: &[u8]) -> bool {
    if std::fs::metadata(path).map(|m| m.len()).ok() != Some(bytes.len() as u64) {
        return false;
    }
    let n = bytes.len().min(64 * 1024);
    let mut head = vec![0; n];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && head == bytes[..n]
}

/// `face` at the variation coordinates the layout used. Every axis is set, so that CoreText
/// doesn't pick an optical size of its own from the point size.
fn with_variations(face: &CTFontDescriptor, data: &peniko::FontData, coords: &[i16]) -> CTFontDescriptor {
    let Ok(font) = skrifa::FontRef::from_index(data.data.data(), data.index) else {
        return face.clone();
    };
    let mut out = face.clone();
    for (index, axis) in font.axes().iter().enumerate() {
        let normalized = coords.get(index).map_or(0.0, |c| skrifa::instance::NormalizedCoord::from_bits(*c).to_f32());
        let value = user_value(&font, index, normalized, axis.min_value(), axis.default_value(), axis.max_value());
        let tag = CFNumber::from(u32::from_be_bytes(axis.tag().to_be_bytes()) as i64);
        let copy = unsafe { CTFontDescriptorCreateCopyWithVariation(out.as_concrete_TypeRef(), tag.as_concrete_TypeRef(), value as CGFloat) };
        if !copy.is_null() {
            out = unsafe { CTFontDescriptor::wrap_under_create_rule(copy) };
        }
    }
    out
}

/// The axis value (in the face's own units, a weight of 400 say) of normalized coordinate
/// `coord` on axis `index`: before the face's `avar` mapping, which layout coordinates have been
/// through, then scaled to the axis range.
fn user_value(face: &skrifa::FontRef, index: usize, coord: f32, min: f32, default: f32, max: f32) -> f32 {
    let coord = unmap_avar(face, index, coord);
    if coord >= 0.0 {
        default + coord * (max - default)
    } else {
        default + coord * (default - min)
    }
}

/// The normalized coordinate on axis `index` before the face's `avar` segment map, by linear
/// interpolation in the map read backwards.
fn unmap_avar(face: &skrifa::FontRef, index: usize, coord: f32) -> f32 {
    let Ok(avar) = face.avar() else {
        return coord;
    };
    let Some(Ok(map)) = avar.axis_segment_maps().iter().nth(index) else {
        return coord;
    };
    let pairs: Vec<(f32, f32)> = map
        .axis_value_maps()
        .iter()
        .map(|pair| (pair.from_coordinate().to_f32(), pair.to_coordinate().to_f32()))
        .collect();
    for window in pairs.windows(2) {
        let ((from0, to0), (from1, to1)) = (window[0], window[1]);
        if (to0..=to1).contains(&coord) {
            return if to1 > to0 { from0 + (coord - to0) * (from1 - from0) / (to1 - to0) } else { from0 };
        }
    }
    coord
}
