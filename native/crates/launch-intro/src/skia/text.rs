//! The scene's text where Core Text isn't there, in the fonts the WebView picks from the scene's
//! lists among the system's fonts:
//!
//! - the wordmark, `600 <size>px ui-rounded, "SF Pro Rounded", "Segoe UI Variable Display",
//!   "Segoe UI", system-ui, -apple-system, sans-serif`;
//! - the tagline, `500 <size>px -apple-system, BlinkMacSystemFont, "PingFang SC",
//!   "Hiragino Sans GB", "Microsoft YaHei", "Segoe UI", sans-serif`.
//!
//! Neither engine knows `ui-rounded`, `-apple-system` or `BlinkMacSystemFont`. Windows has
//! Segoe UI (Segoe UI Variable on Windows 11) and Microsoft YaHei, so Chromium sets the wordmark
//! in the first and the tagline, Latin included, in the second. On Linux the named families are
//! usually missing and WebKitGTK falls to the desktop's interface font (`system-ui`) and
//! fontconfig's sans-serif. A family is matched by weight as CSS matches it; a variable font
//! gets its `wght` axis set to the weight and `opsz` to the size (`font-optical-sizing: auto`),
//! and a face lighter than a bold request is emboldened as Skia does. Characters a font lacks
//! come from the next font in the list that has them, then from the system's fallbacks.
//!
//! Text is shaped with HarfRust (kerning and ligatures on, as `fillText` sets text), and each
//! glyph is filled from its outline.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use harfrust::{Buffer, ShapeOptions, ShaperFont};
use read_fonts::model::glyph::outline::{DrawMemory, DrawOptions, PathSink};
use read_fonts::model::Font;
use read_fonts::types::GlyphId;
use tiny_skia::PathBuilder;

use super::canvas::{Canvas, Color};

/// The system's fonts, read once.
fn database() -> &'static fontdb::Database {
    static DB: OnceLock<fontdb::Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    })
}

/// Reads the system's font list ahead of the first frame (it takes a moment on a system with
/// many fonts).
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) fn warm_up() {
    let _ = database();
}

/// What `system-ui` is on this system: the interface font.
fn system_ui() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["Segoe UI"]
    } else if cfg!(target_os = "macos") {
        &["Helvetica Neue", "Helvetica"]
    } else {
        // GNOME's, Ubuntu's, KDE's and the usual distribution defaults.
        &["Cantarell", "Ubuntu", "Noto Sans", "DejaVu Sans", "Liberation Sans"]
    }
}

/// What `sans-serif` is: Chromium's default on Windows, fontconfig's usual choice on Linux.
fn sans_serif() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["Arial"]
    } else if cfg!(target_os = "macos") {
        &["Helvetica"]
    } else {
        &["DejaVu Sans", "Noto Sans", "Liberation Sans", "FreeSans"]
    }
}

/// Where characters go that the listed fonts lack (Chinese and Japanese, mostly).
fn fallbacks() -> &'static [&'static str] {
    if cfg!(target_os = "windows") {
        &["Microsoft YaHei UI", "Microsoft YaHei", "Yu Gothic UI", "Meiryo UI", "Meiryo", "SimSun", "Segoe UI Symbol"]
    } else if cfg!(target_os = "macos") {
        &["PingFang SC", "Hiragino Sans", "Apple Symbols"]
    } else {
        &[
            "Noto Sans CJK SC",
            "Noto Sans SC",
            "Source Han Sans SC",
            "WenQuanYi Micro Hei",
            "WenQuanYi Zen Hei",
            "Noto Sans CJK JP",
            "Droid Sans Fallback",
            "AR PL UMing CN",
        ]
    }
}

/// The wordmark's families, as this system's WebView resolves them.
fn wordmark_families() -> Vec<&'static str> {
    // "Segoe UI Variable" is the file's own family name where the Display family isn't listed.
    let mut list = vec!["SF Pro Rounded", "Segoe UI Variable Display", "Segoe UI Variable", "Segoe UI"];
    list.extend(system_ui());
    list.extend(sans_serif());
    list
}

fn tagline_families() -> Vec<&'static str> {
    let mut list = vec!["PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Segoe UI"];
    list.extend(sans_serif());
    list
}

/// A face of the system's, loaded: its data at the location set for a weight and size.
struct Face {
    font: Font,
    upem: f32,
    /// The face's own weight is lighter than asked for 600 or more: Skia emboldens it.
    fake_bold: bool,
}

/// Face data by fontdb id, shared by every size and weight drawn.
fn face_data(id: fontdb::ID) -> Option<(Font, u16)> {
    static LOADED: OnceLock<Mutex<HashMap<fontdb::ID, Option<Font>>>> = OnceLock::new();
    let db = database();
    let weight = db.face(id)?.weight.0;
    let mut loaded = LOADED.get_or_init(Default::default).lock().ok()?;
    let font = loaded
        .entry(id)
        .or_insert_with(|| db.with_face_data(id, |data, index| Font::new(data.to_vec(), index)).flatten())
        .clone()?;
    Some((font, weight))
}

impl Face {
    fn load(id: fontdb::ID, weight: f32, size: f32) -> Option<Face> {
        let (font, face_weight) = face_data(id)?;
        let variable_weight = font.axes().iter().any(|a| a.tag() == read_fonts::types::Tag::new(b"wght"));
        let font = font.instance_builder().variations([("wght", weight), ("opsz", size)]).build();
        let upem = font.units_per_em() as f32;
        let fake_bold = weight >= 600.0 && !variable_weight && face_weight < 600;
        Some(Face { font, upem, fake_bold })
    }

    fn has(&self, ch: char) -> bool {
        self.font.charmap().map_unicode(ch as u32).is_some_and(|g| g.to_u32() != 0)
    }
}

/// The first of `families` the database has, matched by weight as CSS matches it.
fn find(families: &[&str], weight: u16) -> Option<fontdb::ID> {
    let db = database();
    families.iter().find_map(|family| {
        db.query(&fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            weight: fontdb::Weight(weight),
            stretch: fontdb::Stretch::Normal,
            style: fontdb::Style::Normal,
        })
    })
}

/// Whether a face of the system's has `ch`, read from its file without loading it.
fn covers(id: fontdb::ID, ch: char) -> bool {
    use read_fonts::TableProvider;
    database()
        .with_face_data(id, |data, index| {
            read_fonts::FontRef::from_index(data, index)
                .ok()
                .and_then(|font| font.cmap().ok())
                .and_then(|cmap| cmap.map_codepoint(ch))
                .is_some_and(|g| g.to_u32() != 0)
        })
        .unwrap_or(false)
}

/// A font list at one size and weight: the faces it resolves to, loaded as needed.
struct FontList {
    size: f32,
    weight: f32,
    /// The listed families that are installed, in order, then the fallbacks.
    ids: Vec<fontdb::ID>,
    faces: Vec<Option<Option<Face>>>,
    /// Characters none of them has, and the face found for each.
    extra: HashMap<char, Option<usize>>,
}

impl FontList {
    fn new(families: &[&str], size: f32, weight: f32) -> FontList {
        let mut ids: Vec<fontdb::ID> = Vec::new();
        for family in families.iter().chain(fallbacks()) {
            if let Some(id) = find(&[family], weight as u16) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        let faces = (0..ids.len()).map(|_| None).collect();
        FontList { size, weight, ids, faces, extra: HashMap::new() }
    }

    fn face(&mut self, i: usize) -> Option<&Face> {
        let (id, size, weight) = (self.ids[i], self.size, self.weight);
        self.faces[i].get_or_insert_with(|| Face::load(id, weight, size)).as_ref()
    }

    /// The face a character is drawn in: the first in the list that has it, then any face on
    /// the system that has it; the first face when none does.
    fn index_for(&mut self, ch: char) -> Option<usize> {
        for i in 0..self.ids.len() {
            if self.face(i).is_some_and(|f| f.has(ch)) {
                return Some(i);
            }
        }
        if let Some(&found) = self.extra.get(&ch) {
            return found.or(if self.ids.is_empty() { None } else { Some(0) });
        }
        let db = database();
        let weight = self.weight as u16;
        let found = db
            .faces()
            .filter(|f| f.style == fontdb::Style::Normal)
            .map(|f| f.id)
            .find(|&id| covers(id, ch))
            .map(|id| {
                // That face's family at the weight asked for.
                let family = db.face(id).and_then(|f| f.families.first().map(|(n, _)| n.clone()));
                let id = family.and_then(|name| find(&[name.as_str()], weight)).unwrap_or(id);
                self.ids.push(id);
                self.faces.push(None);
                self.ids.len() - 1
            });
        self.extra.insert(ch, found);
        found.or(if self.ids.is_empty() { None } else { Some(0) })
    }
}

/// A glyph laid out: its outline in pixels (y down, origin at 0, 0) and where its origin goes.
struct Glyph {
    outline: Option<Arc<tiny_skia::Path>>,
    x: f64,
    y: f64,
    embolden: f32,
}

/// A run of text laid out with kerning and ligatures, as `measureText`/`fillText` set it.
pub(crate) struct Line {
    /// The advance width, as `measureText(text).width` (a `float`).
    pub width: f64,
    glyphs: Vec<Glyph>,
}

/// Builds a glyph's outline as tiny-skia wants it: y flipped to grow down.
struct Outline(PathBuilder);

impl PathSink for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(cx0, -cy0, x, -y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.cubic_to(cx0, -cy0, cx1, -cy1, x, -y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

fn outline(face: &Face, glyph: u32, size: f32) -> Option<Arc<tiny_skia::Path>> {
    let outline = face.font.outline_glyphs().get(GlyphId::new(glyph))?;
    let mut sink = Outline(PathBuilder::new());
    outline.draw(&DrawOptions::new().with_ppem(Some(size)), DrawMemory::Scratch, &mut sink).ok()?;
    sink.0.finish().map(Arc::new)
}

/// Skia's fake bold: the outline grows by a share of the size (1/24 at 9px down to 1/32 at 36px
/// and beyond), applied as a stroke of that width.
fn embolden(size: f32) -> f32 {
    let t = ((size - 9.0) / 27.0).clamp(0.0, 1.0);
    size * (1.0 / 24.0 + t * (1.0 / 32.0 - 1.0 / 24.0))
}

/// Shapes `text` in the faces of `list`, a run per face.
fn line(text: &str, list: &mut FontList) -> Line {
    let size = list.size;
    let mut runs: Vec<(Option<usize>, String)> = Vec::new();
    for ch in text.chars() {
        let i = list.index_for(ch);
        match runs.last_mut() {
            Some((last, run)) if *last == i => run.push(ch),
            _ => runs.push((i, ch.to_string())),
        }
    }
    let mut pen = 0.0f32;
    let mut glyphs = Vec::new();
    for (i, run) in runs {
        let Some(face) = i.and_then(|i| list.face(i)) else { continue };
        let scale = size / face.upem;
        let shaper = ShaperFont::new(&face.font);
        let mut buffer = Buffer::new();
        buffer.push_str(&run);
        buffer.guess_segment_properties();
        if harfrust::shape(&shaper, &mut buffer, ShapeOptions::new()).is_err() {
            continue;
        }
        let bold = if face.fake_bold { embolden(size) } else { 0.0 };
        for (info, pos) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
            glyphs.push(Glyph {
                outline: outline(face, info.glyph_id, size),
                x: (pen + pos.x_offset as f32 * scale) as f64,
                y: -(pos.y_offset as f32 * scale) as f64,
                embolden: bold,
            });
            pen += pos.x_advance as f32 * scale;
        }
    }
    Line { width: pen as f64, glyphs }
}

impl Line {
    /// `fillText` at (x, y) on the alphabetic baseline, left-aligned.
    pub fn draw(&self, canvas: &Canvas, x: f64, y: f64, color: Color) {
        for glyph in &self.glyphs {
            if let Some(outline) = &glyph.outline {
                canvas.fill_glyph(outline, x + glyph.x, y + glyph.y, color, glyph.embolden);
            }
        }
    }
}

/// The fonts and laid-out text of the wordmark and the tagline, kept from frame to frame: they
/// change only with the window's size or the tagline.
#[derive(Default)]
pub(crate) struct TextCache {
    word: Option<(u64, FontList)>,
    system: Option<(u64, FontList)>,
    /// (tagline?, font size bits, text) → line.
    lines: HashMap<(bool, u64, String), Line>,
}

impl TextCache {
    /// `text` set in the wordmark's font.
    pub fn wordmark(&mut self, size: f64, text: &str) -> &Line {
        let bits = size.to_bits();
        if self.word.as_ref().map(|w| w.0) != Some(bits) {
            self.word = Some((bits, FontList::new(&wordmark_families(), size as f32, 600.0)));
            self.lines.retain(|key, _| key.0);
        }
        let list = &mut self.word.as_mut().unwrap().1;
        Self::cached(&mut self.lines, (false, bits, text), || line(text, list))
    }

    /// `text` set in the tagline's font and the fonts it falls back to.
    pub fn tagline(&mut self, size: f64, text: &str) -> &Line {
        let bits = size.to_bits();
        if self.system.as_ref().map(|s| s.0) != Some(bits) {
            self.system = Some((bits, FontList::new(&tagline_families(), size as f32, 500.0)));
            self.lines.retain(|key, _| !key.0);
        }
        let list = &mut self.system.as_mut().unwrap().1;
        Self::cached(&mut self.lines, (true, bits, text), || line(text, list))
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
