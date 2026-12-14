use anyrender::{AntiAliasing, PaintScene};
use blitz_dom::CopyStyleGetters;
use blitz_dom::node::SpecialElementData;
use blitz_dom::CollapsedSide;
use kurbo::{BezPath, Cap, Circle, Insets, Join, PathEl, Point, Rect, Shape as _, Stroke, Vec2};
use peniko::{Color, Fill};
use smallvec::SmallVec;
use style::{
    computed_values::border_collapse::T as BorderCollapse,
    values::computed::{BorderStyle, Color as StyloColor, OutlineStyle},
};

use crate::{
    color::ToColorColor as _,
    kurbo_css::{CssBox, Edge},
    render::ElementCx,
};

/// A darker version of a colour (mirrors WebKit/Blink's `Color::Dark`): the
/// brightest channel is reduced by a fixed amount and the others scaled to match,
/// preserving hue.
fn darken(color: Color) -> Color {
    let [r, g, b, a] = color.components;
    let v = r.max(g).max(b);
    if v == 0.0 {
        return color;
    }
    let multiplier = ((v - 0.33) / v).max(0.0);
    Color::new([r * multiplier, g * multiplier, b * multiplier, a])
}

/// A lighter version of a colour (mirrors WebKit/Blink's `Color::Light`): the
/// brightest channel is increased by a fixed amount and the others scaled to
/// match, preserving hue.
fn lighten(color: Color) -> Color {
    let [r, g, b, a] = color.components;
    let v = r.max(g).max(b);
    if v == 0.0 {
        // Pure black: WebKit uses a fixed dark grey (0x545454).
        return Color::new([0.33, 0.33, 0.33, a]);
    }
    let multiplier = (v + 0.33).min(1.0) / v;
    Color::new([r * multiplier, g * multiplier, b * multiplier, a])
}

/// The colour of a single edge of an `inset`/`outset` border.
///
/// WAFTMAIL: WebKit's shading (`BorderPainter`'s `calculateBorderStyleColor`), measured
/// against WebKit on this machine for 40 colours. An `outset` border is raised: its
/// top/left edges are the lighter shade and its bottom/right edges the darker one
/// (`inset` is the reverse).
///
/// * A colour no darker than `#202020` can't be darkened, so both shades move up a step:
///   the darker edge is the colour lightened and the lighter edge that lightened again
///   (black draws `#545454`/`#a8a8a8`).
/// * Otherwise the darker edge is the colour darkened, and the lighter edge the colour
///   lightened if it is no lighter than `#ebebeb`, and the colour itself if it is.
///
/// Blitz followed Chrome, which keeps most colours as they are on the lighter edge and
/// leaves black's darker edge black.
fn beveled_edge_color(color: Color, edge: Edge, inset: bool) -> Color {
    let top_or_left = matches!(edge, Edge::Top | Edge::Left);
    let should_darken = top_or_left == inset;

    let luminance = color.split().0.relative_luminance();
    if luminance <= luminance_of_gray(0x20) {
        let lighter = lighten(color);
        return if should_darken { lighter } else { lighten(lighter) };
    }
    if should_darken {
        darken(color)
    } else if luminance <= luminance_of_gray(0xeb) {
        lighten(color)
    } else {
        color
    }
}

/// The relative luminance of an opaque grey, the thresholds WebKit's shading uses.
fn luminance_of_gray(level: u8) -> f32 {
    Color::from_rgb8(level, level, level).split().0.relative_luminance()
}

/// The (outer half, inner half) colours of a single edge of a `groove`/`ridge`
/// border.
///
/// A `groove` looks carved into the page: its outer half is shaded like `inset`
/// and its inner half like `outset`. `ridge` is the reverse (raised).
fn grooved_edge_colors(color: Color, edge: Edge, ridge: bool) -> (Color, Color) {
    let outer = beveled_edge_color(color, edge, !ridge);
    let inner = beveled_edge_color(color, edge, ridge);
    (outer, inner)
}

/// The `(dash, gap)` lengths of a dashed border, as multiples of the border
/// thickness.
///
/// Matches Chrome: borders that are at least 3px use a 2:1 dash-to-gap ratio,
/// while thinner borders use longer dashes and gaps (3:2) so they still read as
/// dashes rather than dots or a solid line. `thickness` and `scale` are in device
/// pixels; the 3px threshold is applied in CSS pixels.
fn dashed_ratios(thickness: f64, scale: f64) -> (f64, f64) {
    if thickness >= 3.0 * scale {
        (2.0, 1.0)
    } else {
        (3.0, 2.0)
    }
}

/// Return `count` points spaced `spacing` apart (by arc length) along `path`,
/// starting at its beginning. Used to place dots along a rounded border.
fn sample_points_along_path(path: &BezPath, spacing: f64, count: usize) -> Vec<Point> {
    // Flatten to a polyline so we can walk it by arc length.
    let mut poly: Vec<Point> = Vec::new();
    kurbo::flatten(path.iter(), 0.1, |el| match el {
        PathEl::MoveTo(p) | PathEl::LineTo(p) => poly.push(p),
        PathEl::ClosePath => {
            if let Some(&first) = poly.first() {
                poly.push(first);
            }
        }
        _ => {}
    });

    let mut points = Vec::with_capacity(count);
    if poly.len() < 2 {
        return points;
    }

    let mut seg = 0;
    let mut seg_start = 0.0;
    let mut seg_len = (poly[1] - poly[0]).hypot();
    for i in 0..count {
        let target = i as f64 * spacing;
        while seg + 2 < poly.len() && target > seg_start + seg_len {
            seg_start += seg_len;
            seg += 1;
            seg_len = (poly[seg + 1] - poly[seg]).hypot();
        }
        let t = if seg_len > 0.0 {
            ((target - seg_start) / seg_len).clamp(0.0, 1.0)
        } else {
            0.0
        };
        points.push(poly[seg].lerp(poly[seg + 1], t));
    }
    points
}

/// The style and colour of one edge of a border or outline.
#[derive(Clone, Copy)]
pub(crate) struct BorderSide {
    pub(crate) style: BorderStyle,
    pub(crate) color: Color,
}

impl ElementCx<'_, '_> {
    /// Draw all borders for a node
    pub(crate) fn draw_border(&self, scene: &mut impl PaintScene) {
        let border = self.style.get_border();
        let current_color = self.style.clone_color();
        let side = |style: BorderStyle, color: &StyloColor| BorderSide {
            style,
            color: color.resolve_to_absolute(&current_color).as_srgb_color(),
        };
        let sides = [
            side(border.border_top_style, &border.border_top_color),
            side(border.border_right_style, &border.border_right_color),
            side(border.border_bottom_style, &border.border_bottom_color),
            side(border.border_left_style, &border.border_left_color),
        ];
        self.draw_border_frame(scene, &self.frame, sides);
    }

    /// Draw the border region of `frame`, with `sides` giving the style and colour of
    /// its top, right, bottom and left edges. Paints both borders and outlines.
    pub(crate) fn draw_border_frame(
        &self,
        scene: &mut impl PaintScene,
        frame: &CssBox,
        sides: [BorderSide; 4],
    ) {
        // Fast path: a uniform-width, single-color solid border whose corners are
        // all circular arcs (equal x and y radius — sharp rectangles, ordinary
        // rounded rectangles and circles all qualify) can be drawn as a single
        // stroke along its center-line instead of a fill per edge. Besides being
        // faster, this works around Vello seam artifacts at the quarter-arc joins
        // when a thin circular/elliptical border is drawn as the
        // border-box/padding-box annulus.
        //
        // A full ellipse (`border-radius: 50%` on a non-square box) has the same
        // seam problem but no rounded-rect representation, so it is stroked as an
        // ellipse.
        let color = sides[0].color;
        let uniform_solid = sides
            .iter()
            .all(|side| side.style == BorderStyle::Solid && side.color == color);
        if uniform_solid {
            let bw = frame.border_width;
            let uniform_width = bw.x0 == bw.y0 && bw.x0 == bw.x1 && bw.x0 == bw.y1 && bw.x0 > 0.0;
            if uniform_width && color.components[3] > 0.0 {
                let bb = frame.border_box;
                let pb = frame.padding_box();
                let width = (bb.width() - pb.width()) / 2.0;
                // Miter join keeps sharp corners square. It has no effect on rounded
                // corners, whose arcs meet the straight edges tangentially.
                let stroke = Stroke::new(width).with_join(Join::Miter);

                if frame.is_uniform_corner_border() {
                    let radii = frame.border_radii;
                    // The stroke matches the CSS border shape only when each corner is
                    // sharp or its radius is at least the border width (outer radius
                    // `r`, inner radius `r - width`, concentric). For 0 < r < width CSS
                    // draws a rounded outer edge against a sharp inner corner, which a
                    // stroke can't represent — leave those to the per-edge fill.
                    let is_exact = |r: Vec2| r.x == 0.0 || r.x >= width;
                    let stroke_is_exact = is_exact(radii.top_left)
                        && is_exact(radii.top_right)
                        && is_exact(radii.bottom_right)
                        && is_exact(radii.bottom_left);
                    if stroke_is_exact {
                        let half_width = width / 2.0;
                        // Center-line rect, and corner radii shrunk to match.
                        let centerline_box = bb - Insets::uniform(half_width);
                        let centerline_radius = |r: Vec2| (r.x - half_width).max(0.0);
                        let radii = kurbo::RoundedRectRadii::new(
                            centerline_radius(radii.top_left),
                            centerline_radius(radii.top_right),
                            centerline_radius(radii.bottom_right),
                            centerline_radius(radii.bottom_left),
                        );
                        let rr = kurbo::RoundedRect::from_rect(centerline_box, radii);
                        scene.stroke(
                            &stroke,
                            self.transform,
                            color,
                            None,
                            &rr,
                            AntiAliasing::Enabled,
                        );
                        return;
                    }
                } else if frame.is_elliptical_border() {
                    // Center-line radii, straight from the boxes.
                    let rx = (bb.width() + pb.width()) / 4.0;
                    let ry = (bb.height() + pb.height()) / 4.0;
                    let e = kurbo::Ellipse::new(bb.center(), (rx, ry), 0.0);
                    scene.stroke(
                        &stroke,
                        self.transform,
                        color,
                        None,
                        &e,
                        AntiAliasing::Enabled,
                    );
                    return;
                }
            }
        }

        // (colour, path) pairs to be filled. Several entries may share a colour;
        // they are grouped before filling so that adjacent same-coloured regions
        // are drawn together, avoiding anti-aliasing seams between them.
        //
        // At most 8 entries: 4 edges, each of which can contribute 2 (the outer
        // and inner halves of a `groove`/`ridge`).
        let mut borders: SmallVec<[(Color, BezPath); 8]> = SmallVec::new();

        let edges = [Edge::Top, Edge::Right, Edge::Bottom, Edge::Left];
        for (edge, side) in edges.into_iter().zip(sides) {
            let color = side.color;
            if color.components[3] <= 0.0 {
                continue;
            }

            match side.style {
                // `none`/`hidden` produce a zero-width border during layout, but
                // guard against drawing them anyway.
                BorderStyle::None | BorderStyle::Hidden => {}

                // Dashed and dotted edges are drawn immediately as their own
                // (clipped) shapes rather than being batched with the solid edges.
                BorderStyle::Dotted => self.draw_dotted_border_edge(scene, frame, edge, color),
                BorderStyle::Dashed => self.draw_dashed_border_edge(scene, frame, edge, color),

                // A double border is two solid lines separated by a gap, splitting
                // the border width into three equal parts (outer line / gap / inner
                // line). Both lines share a color, so both rings are placed into a
                // single path.
                BorderStyle::Double => {
                    // Needs at least 3px (one device pixel per line and per gap) to
                    // render as two lines; thinner borders fall back to a solid
                    // fill, matching browser behaviour.
                    let path = if frame.edge_width(edge) < 3.0 * self.scale {
                        frame.border_edge_shape(edge)
                    } else {
                        let mut path = frame.border_slice(0.0, 1.0 / 3.0).border_edge_shape(edge);
                        path.extend(&frame.border_slice(2.0 / 3.0, 1.0).border_edge_shape(edge));
                        path
                    };
                    borders.push((color, path));
                }

                // `inset`/`outset` are solid, but each edge is shaded lighter or
                // darker to give a bevelled (3D) appearance.
                BorderStyle::Inset | BorderStyle::Outset => {
                    let inset = side.style == BorderStyle::Inset;
                    let shade = beveled_edge_color(color, edge, inset);
                    borders.push((shade, frame.border_edge_shape(edge)));
                }

                // `groove`/`ridge` split each edge into an outer and an inner half,
                // each shaded as if it were `inset`/`outset`, producing a carved or
                // raised ridge.
                BorderStyle::Groove | BorderStyle::Ridge => {
                    let ridge = side.style == BorderStyle::Ridge;
                    let (outer, inner) = grooved_edge_colors(color, edge, ridge);
                    borders.push((outer, frame.border_slice(0.0, 0.5).border_edge_shape(edge)));
                    borders.push((inner, frame.border_slice(0.5, 1.0).border_edge_shape(edge)));
                }

                // Solid fills the whole edge region with the border colour.
                BorderStyle::Solid => {
                    borders.push((color, frame.border_edge_shape(edge)));
                }
            }
        }

        if borders.is_empty() {
            return;
        }

        // Group together identical colors by sorting, then fill each group as a
        // single path.
        borders.sort_unstable_by(|a, b| {
            a.0.components
                .partial_cmp(&b.0.components)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let mut start = 0;
        while start < borders.len() {
            let color = borders[start].0;
            let mut path = std::mem::take(&mut borders[start].1);
            let mut next = start + 1;
            while next < borders.len() && borders[next].0 == color {
                path.extend(&borders[next].1);
                next += 1;
            }
            scene.fill(
                Fill::NonZero,
                self.transform,
                color,
                None,
                &path,
                AntiAliasing::Enabled,
            );
            start = next;
        }
    }

    /// Draw a single `dashed` border edge.
    ///
    /// The dashes are produced by stroking the centre line of the border with a
    /// dash pattern (butt caps give them flat, square ends). Everything is clipped
    /// to the edge's region (the same trapezoid used by the solid path) so corners
    /// are mitred, adjacent edges of different colors don't overlap, and any
    /// border-radius is respected.
    fn draw_dashed_border_edge(
        &self,
        scene: &mut impl PaintScene,
        frame: &CssBox,
        edge: Edge,
        color: Color,
    ) {
        let thickness = frame.edge_width(edge);
        if thickness <= 0.0 {
            return;
        }

        let (dash_ratio, gap_ratio) = dashed_ratios(thickness, self.scale);

        // Work out the centre line to stroke and the dash/gap lengths along it.
        let (centerline, dash, gap) = if frame.has_border_radius() {
            // Rounded corners: stroke the rounded centre line running through the
            // whole perimeter. Every edge uses the same centre line and pattern, so
            // dashes stay continuous and aligned as they wrap around each corner.
            // Dash and gap keep their ratio, sized so a whole number of periods fit
            // exactly around the perimeter (kurbo merges the dash across the seam).
            let mut centerline = frame.border_slice(0.0, 0.5).padding_box_path();
            centerline.close_path();
            let perimeter = centerline.perimeter(0.1);
            if perimeter <= 0.0 {
                return;
            }
            let period0 = (dash_ratio + gap_ratio) * thickness;
            let count = (perimeter / period0).round().max(1.0);
            let period = perimeter / count;
            let dash = period * dash_ratio / (dash_ratio + gap_ratio);
            (centerline, dash, period - dash)
        } else {
            // Square corners: stroke a straight line through the middle of the edge,
            // corner to corner. Dash and gap keep their ratio but are scaled so the
            // edge both starts and ends with a dash (covering the corners).
            let bb = frame.border_box;
            let half = thickness / 2.0;
            let (start, end, length) = match edge {
                Edge::Top => (
                    Point::new(bb.x0, bb.y0 + half),
                    Point::new(bb.x1, bb.y0 + half),
                    bb.width(),
                ),
                Edge::Bottom => (
                    Point::new(bb.x0, bb.y1 - half),
                    Point::new(bb.x1, bb.y1 - half),
                    bb.width(),
                ),
                Edge::Left => (
                    Point::new(bb.x0 + half, bb.y0),
                    Point::new(bb.x0 + half, bb.y1),
                    bb.height(),
                ),
                Edge::Right => (
                    Point::new(bb.x1 - half, bb.y0),
                    Point::new(bb.x1 - half, bb.y1),
                    bb.height(),
                ),
            };
            if length <= 0.0 {
                return;
            }
            let dash0 = dash_ratio * thickness;
            let gap0 = gap_ratio * thickness;
            // `count` dashes with `count - 1` gaps between them.
            let count = ((length + gap0) / (dash0 + gap0)).round().max(1.0);
            let r = dash_ratio / gap_ratio;
            let gap = length / (count * r + count - 1.0);

            let mut line = BezPath::new();
            line.move_to(start);
            line.line_to(end);
            (line, r * gap, gap)
        };

        let stroke = Stroke::new(thickness)
            .with_caps(Cap::Butt)
            .with_dashes(0.0, [dash, gap]);
        let clip = frame.border_edge_shape(edge);
        scene.push_clip_layer(Fill::NonZero, self.transform, &clip);
        scene.stroke(
            &stroke,
            self.transform,
            color,
            None,
            &centerline,
            AntiAliasing::Enabled,
        );
        scene.pop_layer();
    }

    /// Draw a single `dotted` border edge.
    ///
    /// Dots are filled circles (diameter == border thickness). Unlike dashes they
    /// can't be produced by stroking, because kurbo doesn't emit zero-length dashes
    /// (so a round-capped dash pattern would render nothing); drawing them
    /// explicitly also lets us anchor a dot in each square corner. Everything is
    /// clipped to the edge's region, as for the other styles.
    fn draw_dotted_border_edge(
        &self,
        scene: &mut impl PaintScene,
        frame: &CssBox,
        edge: Edge,
        color: Color,
    ) {
        let thickness = frame.edge_width(edge);
        if thickness <= 0.0 {
            return;
        }
        let radius = thickness / 2.0;

        let mut path = BezPath::new();
        if frame.has_border_radius() {
            // Rounded corners: dots spaced evenly around the rounded centre line so
            // the ring wraps seamlessly around the corners.
            let mut centerline = frame.border_slice(0.0, 0.5).padding_box_path();
            centerline.close_path();
            let perimeter = centerline.perimeter(0.1);
            if perimeter <= 0.0 {
                return;
            }
            let count = (perimeter / (2.0 * thickness)).round().max(1.0);
            let spacing = perimeter / count;
            for center in sample_points_along_path(&centerline, spacing, count as usize) {
                path.extend(Circle::new(center, radius).path_elements(0.1));
            }
        } else {
            // Square corners: a dot is anchored in each corner (both ends of the
            // edge, inset by the radius so it sits snugly in the corner) and the
            // rest are spread evenly between them.
            let bb = frame.border_box;
            let length = match edge {
                Edge::Top | Edge::Bottom => bb.width(),
                Edge::Left | Edge::Right => bb.height(),
            };
            if length <= 0.0 {
                return;
            }
            let dot_center = |along: f64| -> Point {
                match edge {
                    Edge::Top => Point::new(bb.x0 + along, bb.y0 + radius),
                    Edge::Bottom => Point::new(bb.x0 + along, bb.y1 - radius),
                    Edge::Left => Point::new(bb.x0 + radius, bb.y0 + along),
                    Edge::Right => Point::new(bb.x1 - radius, bb.y0 + along),
                }
            };

            let span = length - thickness;
            if span <= 0.0 {
                // Edge too short to fit two dots; place a single centred dot.
                let center = dot_center(length / 2.0);
                path.extend(Circle::new(center, radius).path_elements(0.1));
            } else {
                // Aim for a centre-to-centre spacing of about two dot diameters,
                // then adjust it so the first and last dots land in the corners.
                let gaps = (span / (2.0 * thickness)).round().max(1.0) as usize;
                let spacing = span / gaps as f64;
                for i in 0..=gaps {
                    let center = dot_center(radius + i as f64 * spacing);
                    path.extend(Circle::new(center, radius).path_elements(0.1));
                }
            }
        }

        let clip = frame.border_edge_shape(edge);
        scene.push_clip_layer(Fill::NonZero, self.transform, &clip);
        scene.fill(
            Fill::NonZero,
            self.transform,
            color,
            None,
            &path,
            AntiAliasing::Enabled,
        );
        scene.pop_layer();
    }

    /// WAFTMAIL: paint the borders of a table in the collapsing border model, after its
    /// cells. Each collapsed border is centred on the edge between two cells (or a cell
    /// and the table's outside), split the way WebKit splits it between the cells'
    /// layout borders. Weaker borders are painted first so that stronger ones win at
    /// the joins, as in WebKit.
    pub(crate) fn draw_collapsed_table_borders(&self, scene: &mut impl PaintScene) {
        let SpecialElementData::TableRoot(table) = &self.element.special_data else {
            return;
        };
        if table.border_collapse != BorderCollapse::Collapse || table.collapsed_borders.is_empty() {
            return;
        }

        struct Segment {
            rect: Rect,
            side: CollapsedSide,
            vertical: bool,
            /// How far the cell edge the border is on lay before layout rounded it to
            /// device pixels (unrounded minus rounded, across the border)
            shift: f64,
        }
        let mut segments: Vec<Segment> = Vec::new();
        let (table_dx, table_dy) = self.context.dom.layout_rounding_offset(self.node.id);
        for (cell, borders) in table.cells.iter().zip(&table.collapsed_borders) {
            let Some(node) = self.context.dom.get_node(cell.node_id) else {
                continue;
            };
            let layout = node.final_layout();
            let unrounded = node.unrounded_layout();
            let shift_left = (table_dx + unrounded.location.x - layout.location.x) as f64;
            let shift_top = (table_dy + unrounded.location.y - layout.location.y) as f64;
            let shift_right = shift_left + (unrounded.size.width - layout.size.width) as f64;
            let shift_bottom = shift_top + (unrounded.size.height - layout.size.height) as f64;
            let x0 = layout.location.x as f64;
            let y0 = layout.location.y as f64;
            let x1 = x0 + layout.size.width as f64;
            let y1 = y0 + layout.size.height as f64;
            let width = |side: &CollapsedSide| if side.is_visible() { side.width as f64 } else { 0.0 };
            let halves = borders.halves;
            // The parts of the borders that lie outside the cell
            let out_left = (width(&borders.left) - halves.left as f64).max(0.0);
            let out_right = (width(&borders.right) - halves.right as f64).max(0.0);
            let out_top = (width(&borders.top) - halves.top as f64).max(0.0);
            let out_bottom = (width(&borders.bottom) - halves.bottom as f64).max(0.0);

            if borders.top.is_visible() {
                segments.push(Segment {
                    rect: Rect::new(x0 - out_left, y0 - out_top, x1 + out_right, y0 + halves.top as f64),
                    side: borders.top,
                    vertical: false,
                    shift: shift_top,
                });
            }
            if borders.left.is_visible() {
                segments.push(Segment {
                    rect: Rect::new(x0 - out_left, y0 - out_top, x0 + halves.left as f64, y1 + out_bottom),
                    side: borders.left,
                    vertical: true,
                    shift: shift_left,
                });
            }
            if borders.paint_right && borders.right.is_visible() {
                segments.push(Segment {
                    rect: Rect::new(x1 - halves.right as f64, y0 - out_top, x1 + out_right, y1 + out_bottom),
                    side: borders.right,
                    vertical: true,
                    shift: shift_right,
                });
            }
            if borders.paint_bottom && borders.bottom.is_visible() {
                segments.push(Segment {
                    rect: Rect::new(x0 - out_left, y1 - halves.bottom as f64, x1 + out_right, y1 + out_bottom),
                    side: borders.bottom,
                    vertical: false,
                    shift: shift_bottom,
                });
            }
        }

        let rank = |style: BorderStyle| match style {
            BorderStyle::Double => 8,
            BorderStyle::Solid => 7,
            BorderStyle::Dashed => 6,
            BorderStyle::Dotted => 5,
            BorderStyle::Ridge => 4,
            BorderStyle::Outset => 3,
            BorderStyle::Groove => 2,
            BorderStyle::Inset => 1,
            _ => 0,
        };
        segments.sort_by(|a, b| {
            a.side
                .width
                .total_cmp(&b.side.width)
                .then(rank(a.side.style).cmp(&rank(b.side.style)))
        });

        let mut fill = |rect: Rect, color: Color| {
            if rect.width() <= 0.0 || rect.height() <= 0.0 {
                return;
            }
            scene.fill(
                Fill::NonZero,
                self.transform,
                color,
                None,
                &rect.scale_from_origin(self.scale),
                AntiAliasing::Enabled,
            );
        };
        for segment in segments {
            let color = segment.side.color.as_srgb_color();
            if color.components[3] == 0.0 {
                continue;
            }
            let rect = segment.rect;
            let thickness = if segment.vertical { rect.width() } else { rect.height() };
            match segment.side.style {
                BorderStyle::Dashed | BorderStyle::Dotted => {
                    let (dash, gap) = if segment.side.style == BorderStyle::Dashed {
                        (thickness * 3.0, thickness * 3.0)
                    } else {
                        (thickness, thickness)
                    };
                    let (start, end) = if segment.vertical {
                        (rect.y0, rect.y1)
                    } else {
                        (rect.x0, rect.x1)
                    };
                    let mut pos = start;
                    while pos < end {
                        let next = (pos + dash).min(end);
                        let piece = if segment.vertical {
                            Rect::new(rect.x0, pos, rect.x1, next)
                        } else {
                            Rect::new(pos, rect.y0, next, rect.y1)
                        };
                        fill(piece, color);
                        pos = next + gap;
                    }
                }
                // WAFTMAIL: WebKit draws a collapsed `inset` as `ridge` and `outset` as
                // `groove` (CSS 2.1 §17.6.3), and shades every collapsed border as if it
                // were a cell's left or top edge, the outer half rounded up to whole
                // device pixels: measured for 1-6px borders in all four styles, a 3px
                // `inset` reads light, light, dark across every edge of the table, an
                // `outset` dark, dark, light. The halves meet at the device pixel edge at or
                // after the border's middle where layout put it before rounding (WebKit
                // rounds the border to device pixels but not its middle): a 1px border is
                // all outer half on a 1x display. At 2x it is one device pixel of each when
                // the cell edge it is centred on fell at or past the middle of a device
                // pixel or on its start, and all outer half otherwise, as WebKit draws the
                // 16 edges of `corpus-zebra-table` (1px `inset` cells, `outset` table).
                // The display's scale is `layout_device_scale`; the scene is drawn in CSS
                // px times the zoom.
                BorderStyle::Inset | BorderStyle::Outset | BorderStyle::Groove | BorderStyle::Ridge => {
                    let ridge = matches!(segment.side.style, BorderStyle::Inset | BorderStyle::Ridge);
                    let edge = if segment.vertical { Edge::Left } else { Edge::Top };
                    let (outer, inner) = grooved_edge_colors(color, edge, ridge);
                    let device = self.scale * self.context.dom.layout_device_scale() as f64;
                    let (start, end) = if segment.vertical { (rect.x0, rect.x1) } else { (rect.y0, rect.y1) };
                    let middle = start + segment.shift + thickness / 2.0;
                    let split = ((middle * device - 1e-3).ceil() / device).clamp(start, end);
                    if segment.vertical {
                        fill(Rect::new(rect.x0, rect.y0, split, rect.y1), outer);
                        fill(Rect::new(split, rect.y0, rect.x1, rect.y1), inner);
                    } else {
                        fill(Rect::new(rect.x0, rect.y0, rect.x1, split), outer);
                        fill(Rect::new(rect.x0, split, rect.x1, rect.y1), inner);
                    }
                }
                BorderStyle::Double if thickness >= 3.0 => {
                    let line = (thickness / 3.0).round();
                    if segment.vertical {
                        fill(Rect::new(rect.x0, rect.y0, rect.x0 + line, rect.y1), color);
                        fill(Rect::new(rect.x1 - line, rect.y0, rect.x1, rect.y1), color);
                    } else {
                        fill(Rect::new(rect.x0, rect.y0, rect.x1, rect.y0 + line), color);
                        fill(Rect::new(rect.x0, rect.y1 - line, rect.x1, rect.y1), color);
                    }
                }
                _ => fill(rect, color),
            }
        }
    }

    /// Draw a node's outline as a uniform border around its border box, pushed out by
    /// `outline-offset`. `outline-style: auto` is not painted.
    pub(crate) fn draw_outline(&self, scene: &mut impl PaintScene) {
        let outline = self.style.get_outline();
        let OutlineStyle::BorderStyle(style) = outline.outline_style else {
            return;
        };
        if style.none_or_hidden() {
            return;
        }
        let width = outline.outline_width.0.to_f64_px() * self.scale;
        if width <= 0.0 {
            return;
        }

        let current_color = self.style.clone_color();
        let color = outline
            .outline_color
            .resolve_to_absolute(&current_color)
            .as_srgb_color();
        let offset = outline.outline_offset.to_f64_px() * self.scale;
        let frame = self.frame.outline_as_border(width, offset);
        self.draw_border_frame(scene, &frame, [BorderSide { style, color }; 4]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The (lighter, darker) edges WebKit draws for an `outset` border in `rgb`, read from its
    /// rendering on this machine.
    fn shades(rgb: [u8; 3]) -> ([u8; 3], [u8; 3]) {
        let color = Color::from_rgb8(rgb[0], rgb[1], rgb[2]);
        let to_rgb8 = |color: Color| {
            let rgba = color.to_rgba8();
            [rgba.r, rgba.g, rgba.b]
        };
        (
            to_rgb8(beveled_edge_color(color, Edge::Left, false)),
            to_rgb8(beveled_edge_color(color, Edge::Right, false)),
        )
    }

    #[test]
    fn bevels_match_webkit() {
        // No darker than #202020: both edges move up a step
        assert_eq!(shades([0, 0, 0]), ([168, 168, 168], [84, 84, 84]));
        assert_eq!(shades([0x11, 0x11, 0x11]), ([185, 185, 185], [101, 101, 101]));
        assert_eq!(shades([0x18, 0x18, 0x1c]), ([168, 168, 196], [96, 96, 112]));
        assert_eq!(shades([0x20, 0x20, 0x20]), ([200, 200, 200], [116, 116, 116]));
        // Lightened and darkened
        assert_eq!(shades([0x21, 0x21, 0x21]), ([117, 117, 117], [0, 0, 0]));
        assert_eq!(shades([0x33, 0x33, 0x66]), ([93, 93, 186], [9, 9, 18]));
        assert_eq!(shades([0, 128, 0]), ([0, 212, 0], [0, 44, 0]));
        assert_eq!(shades([0xc0, 0x39, 0x2b]), ([255, 76, 57], [108, 32, 24]));
        assert_eq!(shades([0xeb, 0xeb, 0xeb]), ([255, 255, 255], [151, 151, 151]));
        // Lighter than #ebebeb: the lighter edge is the colour itself
        assert_eq!(shades([0xec, 0xec, 0xec]), ([236, 236, 236], [152, 152, 152]));
        assert_eq!(shades([255, 255, 255]), ([255, 255, 255], [171, 171, 171]));
        assert_eq!(shades([255, 0, 0]), ([255, 0, 0], [171, 0, 0]));
    }

    #[test]
    fn inset_is_outset_reversed() {
        let color = Color::from_rgb8(0x33, 0x33, 0x66);
        for (edge, opposite) in [(Edge::Top, Edge::Bottom), (Edge::Left, Edge::Right)] {
            assert_eq!(
                beveled_edge_color(color, edge, true).to_rgba8(),
                beveled_edge_color(color, opposite, false).to_rgba8()
            );
        }
    }
}
