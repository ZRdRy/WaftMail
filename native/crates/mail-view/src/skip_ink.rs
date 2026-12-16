//! Underlines that skip the ink of the glyphs they cross, as WebKit draws them for its default
//! `text-decoration-skip-ink: auto` (the app's mail bodies and its own UI are drawn by WebKit).
//!
//! WebKit (`TextDecorationPainter`, `FontCascade::dashesForIntersectionsWithRect`):
//! - for each glyph of the underlined text, where its outline crosses the underline's band
//!   ([`ink_extent`]): each contour is followed from on-curve point to on-curve point, as
//!   straight lines, and the leftmost and rightmost crossing of the band's top and bottom
//!   edges, and the points inside the band, are kept;
//! - glyphs of CJK characters are drawn through, not skipped ([`draws_through`]);
//! - the extents are widened by the band's height on both sides, merged, and the underline is
//!   drawn in the spaces between them that are longer than the band's height
//!   ([`segments`]).

use waftmail_mail_html::kurbo::{PathEl, Point};

/// The horizontal extent of the parts of a glyph outline (`elements`, in the same coordinates
/// as the band) that lie within the band from `top` to `bottom`, as WebKit's
/// `findPathIntersections` finds it: `None` when it doesn't reach the band.
pub fn ink_extent(elements: impl IntoIterator<Item = PathEl>, top: f64, bottom: f64) -> Option<(f64, f64)> {
    let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut update = |x: f64| {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
    };
    let crossing = |y: f64, a: Point, b: Point| {
        ((a.y < y && b.y > y) || (a.y > y && b.y < y)).then(|| a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y))
    };
    let (mut start, mut current) = (Point::ZERO, Point::ZERO);
    for element in elements {
        let to = match element {
            PathEl::MoveTo(p) => {
                start = p;
                current = p;
                continue;
            }
            PathEl::LineTo(p) => p,
            PathEl::QuadTo(_, p) => p,
            PathEl::CurveTo(_, _, p) => p,
            PathEl::ClosePath => start,
        };
        if let Some(x) = crossing(top, current, to) {
            update(x);
        }
        if let Some(x) = crossing(bottom, current, to) {
            update(x);
        }
        if current.y >= top && current.y <= bottom {
            update(current.x);
        }
        current = to;
    }
    (min_x < max_x).then_some((min_x, max_x))
}

/// The pieces of an underline `width` long to draw, from its start, around the glyph ink
/// `extents` (from the underline's start, in any order): WebKit's
/// `translateIntersectionPointsToSkipInkBoundaries` with `dilation` the band's height.
pub fn segments(extents: &[(f64, f64)], dilation: f64, width: f64) -> Vec<(f64, f64)> {
    let mut ranges: Vec<(f64, f64)> = extents.iter().map(|&(a, b)| (a - dilation, b + dilation)).collect();
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<(f64, f64)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    let mut out = Vec::with_capacity(merged.len() + 1);
    let mut previous = 0.0;
    for (start, end) in merged {
        if start - previous > dilation {
            out.push((previous, start));
        }
        previous = end;
    }
    if width - previous > dilation {
        out.push((previous, width));
    }
    out
}

/// Whether an underline is drawn through the glyph of `ch` rather than around its ink: WebKit
/// does so for the characters of these Unicode blocks (`computeUnderlineType`), "skipping
/// descenders on CJK characters leads to undesirable renderings".
pub fn draws_through(ch: char) -> bool {
    matches!(
        ch as u32,
        0x1100..=0x11FF // Hangul Jamo
            | 0x2E80..=0x2EFF // CJK Radicals Supplement
            | 0x2FF0..=0x2FFF // Ideographic Description Characters
            | 0x3000..=0x303F // CJK Symbols and Punctuation
            | 0x3040..=0x309F // Hiragana
            | 0x30A0..=0x30FF // Katakana
            | 0x3100..=0x312F // Bopomofo
            | 0x3130..=0x318F // Hangul Compatibility Jamo
            | 0x31A0..=0x31BF // Bopomofo Extended
            | 0x31C0..=0x31EF // CJK Strokes
            | 0x3200..=0x32FF // Enclosed CJK Letters and Months
            | 0x3300..=0x33FF // CJK Compatibility
            | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
            | 0x4E00..=0x9FFF // CJK Unified Ideographs
            | 0xA960..=0xA97F // Hangul Jamo Extended-A
            | 0xAC00..=0xD7AF // Hangul Syllables
            | 0xD7B0..=0xD7FF // Hangul Jamo Extended-B
            | 0xF900..=0xFAFF // CJK Compatibility Ideographs
            | 0xFE30..=0xFE4F // CJK Compatibility Forms
            | 0x10080..=0x100FF // Linear B Ideograms
            | 0x1F200..=0x1F2FF // Enclosed Ideographic Supplement
            | 0x20000..=0x2A6DF // CJK Unified Ideographs Extension B
            | 0x2A700..=0x2B73F // CJK Unified Ideographs Extension C
            | 0x2B740..=0x2B81F // CJK Unified Ideographs Extension D
            | 0x2F800..=0x2FA1F // CJK Compatibility Ideographs Supplement
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use waftmail_mail_html::kurbo::BezPath;

    fn path(points: &[(f64, f64)]) -> BezPath {
        let mut p = BezPath::new();
        p.move_to(points[0]);
        for &q in &points[1..] {
            p.line_to(q);
        }
        p.close_path();
        p
    }

    #[test]
    fn the_ink_in_the_band_is_found_as_webkit_finds_it() {
        // A descender stem from x 2 to 4 reaching y 12, under a band from 10 to 11.
        let stem = path(&[(2.0, 0.0), (4.0, 0.0), (4.0, 12.0), (2.0, 12.0)]);
        assert_eq!(ink_extent(stem.elements().iter().copied(), 10.0, 11.0), Some((2.0, 4.0)));
        // Above the band: nothing.
        let short = path(&[(2.0, 0.0), (4.0, 0.0), (4.0, 9.0), (2.0, 9.0)]);
        assert_eq!(ink_extent(short.elements().iter().copied(), 10.0, 11.0), None);
        // A slanted edge crossing the band: where it crosses the band's edges.
        let slant = path(&[(0.0, 0.0), (10.0, 20.0), (0.0, 20.0)]);
        assert_eq!(ink_extent(slant.elements().iter().copied(), 10.0, 11.0), Some((0.0, 5.5)));
        // A curve is followed as a straight line to its end point, its control points ignored.
        let mut bowl = BezPath::new();
        bowl.move_to((0.0, 0.0));
        bowl.curve_to((0.0, 30.0), (10.0, 30.0), (10.0, 0.0));
        bowl.close_path();
        assert_eq!(ink_extent(bowl.elements().iter().copied(), 10.0, 11.0), None);
    }

    #[test]
    fn the_underline_goes_around_the_ink_as_webkit_draws_it() {
        // 'g' and 'p' descenders in a 100px underline with a 1px band: each gap is the ink
        // widened by 1px either side.
        assert_eq!(segments(&[(40.0, 46.0), (10.0, 12.0)], 1.0, 100.0), vec![(0.0, 9.0), (13.0, 39.0), (47.0, 100.0)]);
        // Overlapping extents merge; pieces no longer than the band's height are left out.
        assert_eq!(segments(&[(10.0, 20.0), (15.0, 30.0), (32.5, 40.0)], 1.0, 41.5), vec![(0.0, 9.0)]);
        // No ink: the whole underline.
        assert_eq!(segments(&[], 1.0, 50.0), vec![(0.0, 50.0)]);
    }

    #[test]
    fn cjk_is_drawn_through_and_latin_skipped() {
        for ch in ['显', '图', 'か', 'カ', '한', '。', 'ㄅ'] {
            assert!(draws_through(ch), "{ch}");
        }
        for ch in ['g', 'p', 'y', 'ç', 'ж', '，', '1'] {
            assert!(!draws_through(ch), "{ch}");
        }
    }
}
