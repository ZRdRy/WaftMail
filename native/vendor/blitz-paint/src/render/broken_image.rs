//! WAFTMAIL: an `<img>` with no picture to show (blitz-dom `broken_image`), drawn as WebKit
//! draws it (`RenderImage::paintReplaced`), inside the image's rounded clip:
//! - a light grey (`Color::lightGray`) outline one device pixel wide, just inside its content
//!   box, snapped to device pixels, when the box is more than 2px each way;
//! - for a picture whose load failed (not one refused without a request), WebKit's 16×16
//!   broken-image icon, centred in the box less its outline, if it fits there;
//! - the alt text in the element's font and colour, its top-left corner 2px in from the
//!   content box less the outline, if it fits in the box less the outline (above the icon,
//!   if there is one).
//!
//! The icon's pixels (`broken_image_1x.rgba`, `broken_image_2x.rgba`) were captured from a
//! WKWebView drawing a picture that failed to decode, at device scales 1 and 2, over white and
//! over black (they are opaque: both match). WebKit draws its @2x icon from a scale of 2 up.

use std::sync::OnceLock;

use anyrender::{AntiAliasing, PaintScene};
use blitz_dom::broken_image::{BrokenImage, BrokenKind, ICON_SIZE, PADDING};
use anyrender::NonUniformRoundedRectRadii;
use kurbo::{Affine, BezPath, Rect};
use peniko::{BlendMode, Fill, ImageBrush, ImageData, ImageSampler};

use super::ElementCx;
use crate::color::Color;
use crate::text::TextPaintOptions;

/// WebKit's `Color::lightGray`.
const OUTLINE: Color = Color::from_rgb8(192, 192, 192);

/// WebKit's broken-image icon at device scales 1 and 2.
fn icon(scale: f64) -> &'static ImageBrush {
    static ICONS: OnceLock<[ImageBrush; 2]> = OnceLock::new();
    let icons = ICONS.get_or_init(|| {
        let brush = |pixels: &'static [u8], side: u32| ImageBrush {
            image: ImageData {
                data: peniko::Blob::from(pixels.to_vec()),
                format: peniko::ImageFormat::Rgba8,
                width: side,
                height: side,
                alpha_type: peniko::ImageAlphaType::Alpha,
            },
            sampler: ImageSampler {
                x_extend: peniko::Extend::Pad,
                y_extend: peniko::Extend::Pad,
                quality: peniko::ImageQuality::Medium,
                alpha: 1.0,
            },
        };
        [
            brush(include_bytes!("broken_image_1x.rgba"), 16),
            brush(include_bytes!("broken_image_2x.rgba"), 32),
        ]
    });
    if scale >= 2.0 { &icons[1] } else { &icons[0] }
}

/// How many points follow a corner's curve across a strip.
const CURVE_STEPS: usize = 12;

/// The four strips `t` wide (a device pixel) just inside `edges`, each cut to the box's
/// rounded corners (`radii`, in the same units): where a corner's curve crosses a strip, the
/// strip thins out along it, as WebKit's strips clipped to the rounded box do.
fn outline_strips(edges: Rect, radii: NonUniformRoundedRectRadii, rounded: bool, t: f64) -> Vec<BezPath> {
    let (x0, y0, x1, y1) = (edges.x0, edges.y0, edges.x1, edges.y1);
    if !rounded {
        return [
            Rect::new(x0, y0, x1, y0 + t),
            Rect::new(x0, y1 - t, x1, y1),
            Rect::new(x0, y0 + t, x0 + t, y1 - t),
            Rect::new(x1 - t, y0 + t, x1, y1 - t),
        ]
        .into_iter()
        .map(|rect| kurbo::Shape::to_path(&rect, 0.1))
        .collect();
    }
    // How far in from `edge` a corner (radii `r`) pushes the box at `along`, measured from
    // the corner's own edge across.
    let inset = |r: kurbo::Vec2, across: f64, radius_across: f64| {
        if r.x <= 0.0 || r.y <= 0.0 || across >= radius_across {
            return 0.0;
        }
        let d = (radius_across - across) / radius_across;
        1.0 - (1.0 - d * d).max(0.0).sqrt()
    };
    // The box's left and right edges at height `y`.
    let x_range = |y: f64| {
        let (tl, tr, br, bl) = (radii.top_left, radii.top_right, radii.bottom_right, radii.bottom_left);
        let left = x0
            + (tl.x * inset(tl, y - y0, tl.y)).max(bl.x * inset(bl, y1 - y, bl.y));
        let right = x1
            - (tr.x * inset(tr, y - y0, tr.y)).max(br.x * inset(br, y1 - y, br.y));
        (left, right)
    };
    // Its top and bottom edges at `x`.
    let y_range = |x: f64| {
        let (tl, tr, br, bl) = (radii.top_left, radii.top_right, radii.bottom_right, radii.bottom_left);
        let swap = |v: kurbo::Vec2| kurbo::Vec2::new(v.y, v.x);
        let top = y0
            + (tl.y * inset(swap(tl), x - x0, tl.x)).max(tr.y * inset(swap(tr), x1 - x, tr.x));
        let bottom = y1
            - (bl.y * inset(swap(bl), x - x0, bl.x)).max(br.y * inset(swap(br), x1 - x, br.x));
        (top, bottom)
    };
    let steps = |from: f64| (0..=CURVE_STEPS).map(move |i| from + t * i as f64 / CURVE_STEPS as f64);
    let polygon = |near: Vec<kurbo::Point>, far: Vec<kurbo::Point>| {
        let mut path = BezPath::new();
        for (i, p) in near.iter().chain(far.iter().rev()).enumerate() {
            if i == 0 { path.move_to(*p) } else { path.line_to(*p) }
        }
        path.close_path();
        path
    };
    let across_x = |y_from: f64| {
        let ys: Vec<f64> = steps(y_from).collect();
        let left = ys.iter().map(|&y| kurbo::Point::new(x_range(y).0, y)).collect();
        let right = ys.iter().map(|&y| {
            let (l, r) = x_range(y);
            kurbo::Point::new(r.max(l), y)
        });
        polygon(left, right.collect())
    };
    let across_y = |x_from: f64| {
        let xs: Vec<f64> = steps(x_from).collect();
        let top = xs.iter().map(|&x| kurbo::Point::new(x, y_range(x).0.max(y0 + t))).collect();
        let bottom = xs.iter().map(|&x| {
            let top = y_range(x).0.max(y0 + t);
            kurbo::Point::new(x, y_range(x).1.min(y1 - t).max(top))
        });
        polygon(top, bottom.collect())
    };
    vec![across_x(y0), across_x(y1 - t), across_y(x0), across_y(x1 - t)]
}

impl ElementCx<'_, '_> {
    pub(super) fn draw_broken_image(&self, scene: &mut impl PaintScene, broken: &BrokenImage) {
        // The frame is in `scale` units per CSS px, each `device` pixels of the display (the
        // embedder may paint at scale 1 and let the display scale it). WebKit's rules are in
        // CSS px.
        let scale = self.scale;
        let device = f64::from(self.context.dom.layout_device_scale()).max(1.0);
        let pixel = 1.0 / device;
        let content = self.frame.content_box();
        let (width, height) = (content.width() / scale, content.height() / scale);
        if width <= 2.0 || height <= 2.0 {
            return;
        }
        // The outline is a device pixel wide; the icon and the text keep off it.
        let outline = pixel / scale;
        let usable = (width - 2.0 * outline, height - 2.0 * outline);
        // `snapRectToDevicePixels`, where the transform puts the box.
        let origin = self.transform.translation();
        let snap_x = |x: f64| ((x + origin.x) * device).round() / device - origin.x;
        let snap_y = |y: f64| ((y + origin.y) * device).round() / device - origin.y;

        self.context.layer_manager.maybe_with_layer(
            scene,
            self.frame.has_border_radius(),
            BlendMode::default(),
            1.0,
            self.transform,
            &self.frame.content_box_path(),
            None,
            None,
            |scene| {
                let edges = Rect::new(
                    snap_x(content.x0),
                    snap_y(content.y0),
                    snap_x(content.x1),
                    snap_y(content.y1),
                );
                // `GraphicsContext::drawRect`: four filled strips, cut to the rounded corners
                // (as polygons: an embedder may clip to rectangles only).
                let radii = self.frame.content_box_shape().radii;
                for strip in outline_strips(edges, radii, self.frame.has_border_radius(), pixel) {
                    scene.fill(
                        Fill::NonZero,
                        self.transform,
                        OUTLINE,
                        None,
                        &strip,
                        AntiAliasing::Enabled,
                    );
                }

                // How far down the icon is, if it is drawn.
                let mut icon_top = None;
                let icon_size = ICON_SIZE as f64;
                if broken.kind == BrokenKind::Failed
                    && usable.0 >= icon_size
                    && usable.1 >= icon_size
                {
                    let left = ((usable.0 - icon_size) / 2.0).max(0.0) + outline;
                    let top = ((usable.1 - icon_size) / 2.0).max(0.0) + outline;
                    let icon = icon(scale * device);
                    let at = (
                        snap_x(content.x0 + left * scale),
                        snap_y(content.y0 + top * scale),
                    );
                    let transform = self.transform
                        * Affine::translate(at)
                        * Affine::scale(icon_size * scale / icon.image.width as f64);
                    scene.draw_image(icon.as_ref(), transform);
                    icon_top = Some(top);
                }

                let Some(alt) = &broken.alt else {
                    return;
                };
                let (text_width, text_height) = (alt.width as f64, alt.height as f64);
                let fits = usable.0 >= text_width
                    && match icon_top {
                        Some(top) => text_height <= top,
                        None => usable.1 >= text_height,
                    };
                let Some(line) = alt.layout.lines().next() else {
                    return;
                };
                if !fits {
                    return;
                }
                let inset = PADDING as f64 / 2.0 - outline;
                let baseline = line.metrics().baseline as f64;
                // WebKit draws the text from the box's unrounded place (an `<img>` after text
                // in a line often starts at a fraction of a pixel), the outline snapped.
                let (dx, dy) = self.context.dom.layout_rounding_offset(self.node.id);
                let at = (
                    content.x0 + (dx as f64 + inset) * scale,
                    content.y0 + (dy as f64 + alt.ascent as f64 + inset) * scale - baseline,
                );
                let mut draw_text_context = self.context.draw_text_context.borrow_mut();
                crate::text::stroke_text(
                    scene,
                    alt.layout.lines(),
                    self.context.dom,
                    self.transform * Affine::translate(at),
                    TextPaintOptions {
                        scale,
                        brush_override: None,
                    },
                    self.node.id,
                    &mut draw_text_context,
                );
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape as _;

    /// How much of the pixel at `(x, y)` the strips cover, sampled 32×32.
    fn coverage(strips: &[BezPath], x: f64, y: f64) -> f64 {
        let n = 32;
        let mut inside = 0;
        for i in 0..n {
            for j in 0..n {
                let p = kurbo::Point::new(x + (i as f64 + 0.5) / n as f64, y + (j as f64 + 0.5) / n as f64);
                if strips.iter().any(|s| s.contains(p)) {
                    inside += 1;
                }
            }
        }
        inside as f64 / (n * n) as f64
    }

    /// WebKit at device scale 1 with the reader frame's `border-radius: 6px`: the top strip
    /// thins out towards a corner, covering pixels 2 to 6 from it by 0.03, 0.43, 0.79, 0.97
    /// and 1 (measured on its "Missing" alt box in a WKWebView); its corner pixels stay clear.
    #[test]
    fn the_outline_thins_out_into_the_rounded_corners_as_webkits() {
        let r = kurbo::Vec2::new(6.0, 6.0);
        let radii = NonUniformRoundedRectRadii { top_left: r, top_right: r, bottom_right: r, bottom_left: r };
        let strips = outline_strips(Rect::new(0.0, 0.0, 55.0, 21.0), radii, true, 1.0);
        for (x, webkit) in [(2.0, 0.03), (3.0, 0.43), (4.0, 0.79), (5.0, 0.97), (6.0, 1.0), (20.0, 1.0)] {
            let ours = coverage(&strips, x, 0.0);
            assert!((ours - webkit).abs() < 0.06, "top strip at x={x}: {ours:.2}, WebKit {webkit}");
            // The same along the left strip, and at the other corners.
            let left = coverage(&strips, 0.0, x);
            assert!((left - webkit).abs() < 0.06 || x == 20.0, "left strip at y={x}: {left:.2}");
            let bottom_right = coverage(&strips, 54.0 - x, 20.0);
            assert!((bottom_right - webkit).abs() < 0.06, "bottom strip at x={}: {bottom_right:.2}", 54.0 - x);
        }
        assert_eq!(coverage(&strips, 0.0, 0.0), 0.0, "the corner pixel stays clear");
        assert_eq!(coverage(&strips, 1.0, 1.0), 0.0, "inside the outline stays clear");
        // Square corners: plain strips.
        let square = outline_strips(Rect::new(0.0, 0.0, 55.0, 21.0), NonUniformRoundedRectRadii::default(), false, 1.0);
        assert_eq!(coverage(&square, 0.0, 0.0), 1.0);
        assert_eq!(coverage(&square, 1.0, 1.0), 0.0);
    }
}
