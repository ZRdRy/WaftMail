//! Where the pages of a laid-out mail end.
//!
//! The document is laid out once, as one tall column, and cut into pages afterwards. A cut must
//! not go through a line of text, so each glyph run gives the band from its ascent to its
//! descent, and a page ends at the lowest position above the page's bottom edge that no such
//! band crosses. Pictures shorter than a page are kept whole too, as long as that leaves the
//! page at least half full; taller ones, and a line of text taller than a page, are cut where
//! the page ends.

use std::collections::HashMap;

use waftmail_mail_html::kurbo::{self, Shape};
use waftmail_mail_html::skrifa::{
    self,
    instance::{LocationRef, NormalizedCoord, Size},
    MetadataProvider,
};
use waftmail_mail_html::{Paint, RenderCommand, Scene};

/// What a vertical extent holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holds {
    /// A line of text: never cut unless it is taller than a page.
    Text,
    /// A picture: kept whole while that leaves the page at least half full.
    Picture,
    /// Anything else (backgrounds, borders, rules, shadows): cut anywhere.
    Background,
}

/// A vertical band of the document (in its own coordinates, y down) that a page break should
/// not cut.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Band {
    pub top: f64,
    pub bottom: f64,
    pub holds: Holds,
}

/// The vertical extent of each command of `scene` that draws something (`None` for the layer
/// commands and for what draws nothing): a glyph run's from its line's ascent to its descent, as
/// it is drawn, which is also its band (one per line, as runs don't span lines); a picture's
/// from its top to its bottom, its band too; any other shape's its bounding box (a stroke's
/// grown by half its width). A page shows the commands whose extent meets it.
pub(crate) fn extents(scene: &Scene) -> Vec<Option<Band>> {
    // (ascent, descent) at size 1 by font blob, index and variation coordinates.
    let mut metrics: HashMap<FaceKey, Option<(f64, f64)>> = HashMap::new();
    let mut out = Vec::with_capacity(scene.commands.len());
    for command in &scene.commands {
        let extent = match command {
            RenderCommand::GlyphRun(run) if !run.glyphs.is_empty() => {
                let key = (run.font_data.data.id(), run.font_data.index, run.normalized_coords.clone());
                let found = *metrics.entry(key).or_insert_with(|| {
                    let face = skrifa::FontRef::from_index(run.font_data.data.data(), run.font_data.index).ok()?;
                    let coords: Vec<NormalizedCoord> =
                        run.normalized_coords.iter().map(|c| NormalizedCoord::from_bits(*c)).collect();
                    let m = face.metrics(Size::new(1.0), LocationRef::new(&coords));
                    Some((m.ascent as f64, -(m.descent as f64)))
                });
                // A face skrifa can't read: an em above and a fifth below the baseline.
                let (ascent, descent) = found.unwrap_or((1.0, 0.2));
                // The run's vertical scale (the reader's zoom): its glyphs' em is that tall.
                let [_, b, _, d, _, _] = run.transform.as_coeffs();
                let em = run.font_size as f64 * b.hypot(d);
                let (mut top, mut bottom) = (f64::INFINITY, f64::NEG_INFINITY);
                for glyph in &run.glyphs {
                    let p = run.transform * kurbo::Point::new(glyph.x as f64, glyph.y as f64);
                    top = top.min(p.y - ascent * em);
                    bottom = bottom.max(p.y + descent * em);
                }
                Some(Band { top, bottom, holds: Holds::Text })
            }
            RenderCommand::Fill(fill) => {
                let r = fill.transform.transform_rect_bbox(fill.shape.bounding_box());
                let holds = if matches!(fill.brush, Paint::Image(_)) { Holds::Picture } else { Holds::Background };
                (r.height() > 0.0).then_some(Band { top: r.y0, bottom: r.y1, holds })
            }
            RenderCommand::Stroke(stroke) => {
                let r = stroke.transform.transform_rect_bbox(stroke.shape.bounding_box().inflate(stroke.style.width / 2.0, stroke.style.width / 2.0));
                Some(Band { top: r.y0, bottom: r.y1, holds: Holds::Background })
            }
            RenderCommand::BoxShadow(shadow) => {
                // The blur reaches about three standard deviations out.
                let grow = shadow.spread.abs() + 3.0 * shadow.std_dev;
                let r = shadow.box_shape.rect.inflate(grow, grow) + shadow.offset;
                let r = shadow.transform.transform_rect_bbox(r.union(shadow.box_shape.rect));
                Some(Band { top: r.y0, bottom: r.y1, holds: Holds::Background })
            }
            _ => None,
        };
        out.push(extent);
    }
    out
}

/// The bands among `extents` that a page break should not cut: text, and pictures.
pub(crate) fn bands(extents: &[Option<Band>]) -> Vec<Band> {
    extents.iter().flatten().filter(|b| b.holds != Holds::Background).copied().collect()
}

/// A face at variation coordinates: font blob id, collection index, normalized coordinates.
type FaceKey = (u64, u32, Vec<i16>);

/// How far a band may reach past a cut without counting as cut (rounding in layout).
const EPSILON: f64 = 0.01;

/// The highest position in `(floor, limit]`, at most `limit`, that none of `bands` crosses.
fn free_position(bands: &[&Band], floor: f64, limit: f64) -> Option<f64> {
    let mut y = limit;
    loop {
        if y <= floor {
            return None;
        }
        // The top of the highest band through `y`; every band through `y` starts there or below.
        let crossing = bands
            .iter()
            .filter(|b| b.top < y - EPSILON && b.bottom > y + EPSILON)
            .map(|b| b.top)
            .fold(f64::INFINITY, f64::min);
        if !crossing.is_finite() {
            return Some(y);
        }
        y = crossing;
    }
}

/// Where each page ends, in document coordinates: page `i` shows `[ends[i - 1] (0 for the
/// first), ends[i])`. `total` is the document's height, `page` the height a page holds. A last
/// stretch with nothing in it (no band starts there) makes no page of its own.
pub(crate) fn page_ends(bands: &[Band], total: f64, page: f64) -> Vec<f64> {
    let page = page.max(1.0);
    // Lines and pictures taller than a page are cut anyway: they don't move a page's end.
    let fits = |b: &&Band| b.bottom - b.top <= page;
    let text: Vec<&Band> = bands.iter().filter(|b| b.holds == Holds::Text).filter(fits).collect();
    let whole: Vec<&Band> = bands.iter().filter(|b| b.holds != Holds::Background).filter(fits).collect();
    let mut ends = Vec::new();
    let mut top = 0.0f64;
    loop {
        if total - top <= page + EPSILON {
            ends.push(total.max(top));
            break;
        }
        let limit = top + page;
        // Lines and pictures whole, the page at least half full; else lines whole, the page
        // holding at least a pixel; else the page's full height.
        let end = free_position(&whole, top + page / 2.0, limit)
            .or_else(|| free_position(&text, top + 1.0, limit))
            .unwrap_or(limit);
        ends.push(end);
        top = end;
        // Nothing more to show: no line or picture reaches below this cut.
        if !bands.iter().any(|b| b.holds != Holds::Background && b.bottom > top + EPSILON) {
            break;
        }
    }
    ends
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(top: f64, bottom: f64) -> Band {
        Band { top, bottom, holds: Holds::Text }
    }

    fn picture(top: f64, bottom: f64) -> Band {
        Band { top, bottom, holds: Holds::Picture }
    }

    /// No band is cut by any page end but the last.
    fn assert_no_cut(bands: &[Band], ends: &[f64]) {
        for end in &ends[..ends.len() - 1] {
            for b in bands.iter().filter(|b| b.holds == Holds::Text) {
                assert!(!(b.top < end - EPSILON && b.bottom > end + EPSILON), "{b:?} cut at {end}");
            }
        }
    }

    #[test]
    fn short_documents_fit_on_one_page() {
        assert_eq!(page_ends(&[line(0., 20.)], 100., 600.), vec![100.]);
        assert_eq!(page_ends(&[], 0., 600.), vec![0.]);
    }

    #[test]
    fn pages_end_between_lines() {
        // Lines 21.6 high, 2 apart: 23.6 per line.
        let bands: Vec<Band> = (0..100).map(|i| line(i as f64 * 23.6, i as f64 * 23.6 + 21.6)).collect();
        let ends = page_ends(&bands, 2360., 662.);
        assert!(ends.len() >= 4, "{ends:?}");
        assert_no_cut(&bands, &ends);
        for pair in ends.windows(2) {
            assert!(pair[1] - pair[0] <= 662. + EPSILON && pair[1] > pair[0], "{ends:?}");
        }
        // Each page holds as many whole lines as fit: the end is the top of the first line
        // that would not fit (28 lines of 23.6 end at 660.8, the 29th would reach 682.4).
        assert!((ends[0] - 28. * 23.6).abs() < 1e-9, "{}", ends[0]);
        assert_eq!(*ends.last().unwrap(), 2360.);
    }

    #[test]
    fn overlapping_lines_move_the_end_up_to_the_highest_one() {
        // Two lines whose bands overlap (a tall run on one line, a normal one beside it).
        let bands = [line(0., 500.), line(580., 640.), line(600., 620.), line(630., 700.)];
        let ends = page_ends(&bands, 1000., 650.);
        assert_eq!(ends[0], 580.);
        assert_no_cut(&bands, &ends);
    }

    #[test]
    fn pictures_stay_whole_while_the_page_stays_half_full() {
        let bands = [line(0., 20.), line(30., 50.), picture(400., 700.), line(710., 730.)];
        // The picture would be cut at 650: the page ends above it, more than half full.
        assert_eq!(page_ends(&bands, 900., 650.)[0], 400.);
        // Above the half: the picture is cut where the page ends.
        let bands = [line(0., 20.), picture(100., 700.), line(710., 730.)];
        assert_eq!(page_ends(&bands, 900., 650.)[0], 650.);
    }

    #[test]
    fn a_line_taller_than_a_page_is_cut_at_the_page_end() {
        let bands = [line(10., 2000.)];
        let ends = page_ends(&bands, 2000., 650.);
        assert_eq!(&ends[..2], &[650., 1300.]);
    }

    #[test]
    fn empty_space_after_the_last_line_makes_no_page() {
        // The last line ends on the first page; the cut leaves only padding below.
        let bands = [line(0., 20.), line(630., 650.)];
        let ends = page_ends(&bands, 666., 640.);
        assert_eq!(ends, vec![630., 666.]);
        let bands = [line(0., 20.), line(600., 620.)];
        // 640 holds everything but the 16px under the body: the cut at 640 leaves nothing.
        assert_eq!(page_ends(&bands, 660., 640.), vec![640.]);
    }
}
