//! A line of the app's own text whose underline skips the glyph ink it crosses, as WebKit draws
//! the React app's underlined links (`text-decoration-skip-ink: auto`, see [`crate::skip_ink`]).
//!
//! GPUI draws a text underline whole. [`SkipInkText`] shapes its text with the inherited text
//! style, paints it as GPUI paints a line, and paints each underline with
//! `Window::paint_underline_with_exclusions`, leaving out where the glyphs' ink crosses it: the
//! same position, thickness and colour, only the gaps added. The ink is found from the glyphs'
//! outlines in the system UI font (San Francisco, made at the text's weight and size as GPUI and
//! WebKit make it), the font the app's text uses; text in another font, and text on platforms
//! other than macOS, keeps a whole underline.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    ScaledPixels, ShapedLine, SharedString, Style, TextAlign, Window,
};
use waftmail_mail_html::kurbo::{BezPath, PathEl};

/// `text` on one line, its underline (from the inherited text style, `.underline()`) skipping ink.
pub fn skip_ink_text(text: impl Into<SharedString>) -> SkipInkText {
    SkipInkText { text: text.into() }
}

pub struct SkipInkText {
    text: SharedString,
}

pub struct Shaped {
    line: ShapedLine,
    line_height: Pixels,
    family: SharedString,
    weight: f32,
}

impl Element for SkipInkText {
    type RequestLayoutState = Shaped;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Shaped) {
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line_height = style.line_height_in_pixels(window.rem_size());
        let run = style.to_run(self.text.len());
        let (family, weight) = (run.font.family.clone(), run.font.weight.0);
        let line = window.text_system().shape_line(self.text.clone(), font_size, &[run], None);
        let mut layout = Style::default();
        layout.size.width = line.width.into();
        layout.size.height = line_height.into();
        (window.request_layout(layout, [], cx), Shaped { line, line_height, family, weight })
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _shaped: &mut Shaped,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        shaped: &mut Shaped,
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Shaped { line, line_height, family, weight } = shaped;
        let padding_top = (*line_height - line.ascent - line.descent) / 2.;
        let baseline = bounds.origin.y + padding_top + line.ascent;
        let system_font = matches!(family.as_ref(), ".SystemUIFont" | ".AppleSystemUIFont" | "system-ui");
        let font_size = f32::from(line.font_size);
        let glyphs: Vec<(usize, Pixels)> =
            line.runs.iter().flat_map(|run| run.glyphs.iter().map(|g| (g.index, g.position.x))).collect();
        let text = line.text.clone();
        let weight = *weight;
        let _ = line.paint_with_underline_handler(
            bounds.origin,
            *line_height,
            TextAlign::Left,
            None,
            window,
            cx,
            |range, origin, width, style, window| {
                let exclusions = if system_font {
                    let (top, bottom) = (f64::from(f32::from(origin.y)), f64::from(f32::from(origin.y + style.thickness)));
                    let left = f64::from(f32::from(origin.x));
                    let mut extents = Vec::new();
                    for &(index, x) in &glyphs {
                        if !range.contains(&index) {
                            continue;
                        }
                        let Some(ch) = text[index..].chars().next() else { continue };
                        if crate::skip_ink::draws_through(ch) {
                            continue;
                        }
                        let Some(outline) = glyph_outline(ch, weight, font_size) else { continue };
                        let (gx, gy) = (f64::from(f32::from(bounds.origin.x + x)), f64::from(f32::from(baseline)));
                        let moved = outline.elements().iter().map(|el| match *el {
                            PathEl::MoveTo(p) => PathEl::MoveTo((p.x + gx, p.y + gy).into()),
                            PathEl::LineTo(p) => PathEl::LineTo((p.x + gx, p.y + gy).into()),
                            PathEl::QuadTo(a, p) => PathEl::QuadTo((a.x + gx, a.y + gy).into(), (p.x + gx, p.y + gy).into()),
                            PathEl::CurveTo(a, b, p) => PathEl::CurveTo(
                                (a.x + gx, a.y + gy).into(),
                                (b.x + gx, b.y + gy).into(),
                                (p.x + gx, p.y + gy).into(),
                            ),
                            PathEl::ClosePath => PathEl::ClosePath,
                        });
                        if let Some((from, to)) = crate::skip_ink::ink_extent(moved, top, bottom) {
                            extents.push((from - left, to - left));
                        }
                    }
                    gaps(&extents, bottom - top, f64::from(f32::from(width)), left, window.scale_factor())
                } else {
                    Vec::new()
                };
                window.paint_underline_with_exclusions(origin, width, style, &exclusions);
            },
        );
    }
}

/// The spans (absolute device pixels) between the pieces [`crate::skip_ink::segments`] keeps.
fn gaps(extents: &[(f64, f64)], dilation: f64, width: f64, left: f64, scale: f32) -> Vec<std::ops::Range<ScaledPixels>> {
    if extents.is_empty() {
        return Vec::new();
    }
    let pieces = crate::skip_ink::segments(extents, dilation, width);
    let device = |x: f64| ScaledPixels(((left + x) * f64::from(scale)) as f32);
    let mut out = Vec::with_capacity(pieces.len() + 1);
    let mut previous = 0.0;
    for (from, to) in pieces {
        if from > previous {
            out.push(device(previous)..device(from));
        }
        previous = to;
    }
    if previous < width {
        out.push(device(previous)..device(width + 1.0));
    }
    out
}

thread_local! {
    static OUTLINES: RefCell<HashMap<(char, u32, u32), Option<Rc<BezPath>>>> = RefCell::new(HashMap::new());
}

/// The outline of `ch` in the system UI font at `weight` and `size` (px), from its origin on the
/// baseline, y down. Cached (a few hundred entries at most: the app's underlined labels).
fn glyph_outline(ch: char, weight: f32, size: f32) -> Option<Rc<BezPath>> {
    let key = (ch, weight.to_bits(), size.to_bits());
    if let Some(found) = OUTLINES.with(|cache| cache.borrow().get(&key).cloned()) {
        return found;
    }
    let outline = platform_outline(ch, weight, size).map(Rc::new);
    OUTLINES.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, outline.clone());
    });
    outline
}

#[cfg(target_os = "macos")]
fn platform_outline(ch: char, weight: f32, size: f32) -> Option<BezPath> {
    use core_foundation::base::TCFType;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use core_graphics::geometry::CGAffineTransform;
    use core_graphics::path::CGPathElementType;
    use core_text::font::{CTFont, CTFontRef};
    use core_text::font_descriptor::CTFontDescriptorRef;

    #[link(name = "CoreText", kind = "framework")]
    unsafe extern "C" {
        fn CTFontCreateCopyWithAttributes(
            font: CTFontRef,
            size: f64,
            matrix: *const CGAffineTransform,
            attributes: CTFontDescriptorRef,
        ) -> CTFontRef;
    }
    const WGHT: i64 = 0x7767_6874;
    const OPSZ: i64 = 0x6F70_737A;

    let mut units = [0u16; 2];
    if ch.encode_utf16(&mut units).len() != 1 {
        return None;
    }
    // The system UI font at this weight and size, as GPUI makes it (`system_ui_font_at`) and
    // WebKit makes `system-ui`: San Francisco with its `wght` and `opsz` axes set.
    let base = core_text::font::new_ui_font_for_language(core_text::font::kCTFontSystemFontType, f64::from(size), None);
    let variation = CFDictionary::from_CFType_pairs(&[
        (CFNumber::from(WGHT), CFNumber::from(weight)),
        (CFNumber::from(OPSZ), CFNumber::from(size)),
    ]);
    let key = unsafe { CFString::wrap_under_get_rule(core_text::font_descriptor::kCTFontVariationAttribute) };
    let attributes = CFDictionary::from_CFType_pairs(&[(key, variation.as_CFType())]);
    let descriptor = core_text::font_descriptor::new_from_attributes(&attributes);
    let font: CTFont = unsafe {
        let made = CTFontCreateCopyWithAttributes(
            base.as_concrete_TypeRef(),
            f64::from(size),
            std::ptr::null(),
            descriptor.as_concrete_TypeRef(),
        );
        if made.is_null() {
            return None;
        }
        CTFont::wrap_under_create_rule(made)
    };
    let mut glyph = [0u16; 1];
    if !unsafe { font.get_glyphs_for_characters(units.as_ptr(), glyph.as_mut_ptr(), 1) } || glyph[0] == 0 {
        return None;
    }
    let path = font.create_path_for_glyph(glyph[0], &CGAffineTransform::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)).ok()?;
    let out = RefCell::new(BezPath::new());
    path.apply(&|element: core_graphics::path::CGPathElementRef| {
        let p: Vec<(f64, f64)> = element.points().iter().map(|p| (p.x, -p.y)).collect();
        let mut out = out.borrow_mut();
        match element.element_type {
            CGPathElementType::MoveToPoint => out.move_to(p[0]),
            CGPathElementType::AddLineToPoint => out.line_to(p[0]),
            CGPathElementType::AddQuadCurveToPoint => out.quad_to(p[0], p[1]),
            CGPathElementType::AddCurveToPoint => out.curve_to(p[0], p[1], p[2]),
            CGPathElementType::CloseSubpath => out.close_path(),
        }
    });
    let out = out.into_inner();
    (!out.elements().is_empty()).then_some(out)
}

#[cfg(not(target_os = "macos"))]
fn platform_outline(_ch: char, _weight: f32, _size: f32) -> Option<BezPath> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gaps_are_where_the_pieces_are_not() {
        // A 100px underline from x 10 with 'g' ink at 40..46: drawn 0..39 and 47..100, so the
        // gap is 39..47 from its start, in device pixels at 2x.
        let gaps = gaps(&[(40.0, 46.0)], 1.0, 100.0, 10.0, 2.0);
        assert_eq!(gaps, vec![ScaledPixels(98.0)..ScaledPixels(114.0)]);
        assert!(super::gaps(&[], 1.0, 100.0, 10.0, 2.0).is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn descenders_reach_below_the_baseline_and_x_height_letters_do_not() {
        let g = glyph_outline('g', 500.0, 12.0).expect("an outline for g");
        let bottom = g.elements().iter().filter_map(|e| e.end_point()).map(|p| p.y).fold(f64::MIN, f64::max);
        assert!(bottom > 2.0, "g reaches {bottom}px below the baseline");
        let o = glyph_outline('o', 500.0, 12.0).expect("an outline for o");
        let bottom = o.elements().iter().filter_map(|e| e.end_point()).map(|p| p.y).fold(f64::MIN, f64::max);
        assert!(bottom < 0.5, "o reaches {bottom}px below the baseline");
        assert!(glyph_outline(' ', 500.0, 12.0).is_none());
    }
}
