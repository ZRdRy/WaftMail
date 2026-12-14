//! Box edges snap to the display's device pixels, as WebKit's do (`MailDocument::
//! set_device_scale`): WebKit lays out in 1/64px and snaps each box to device pixels when it
//! paints it, so at 2x an edge can fall on a half CSS px.
//!
//! Measured in WebKit (scripts/webkit-snapshot.swift, at 1 and at 2 with --hidpi): a black block
//! from y = 4 to 28.640625 covers rows 4 to 28 at 1x (it ends at 29) and device rows 8 to 56 at
//! 2x (it ends at 28.5 CSS px, where whole CSS px made it 29).

use std::sync::Arc;

use anyrender::recording::RenderCommand;
use kurbo::Shape;
use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, ResourcePolicy};

const PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"></head>
<body style="margin:0;background:#fff"><div style="margin-top:4px;height:24.640625px;background:#000"></div></body></html>"#;

/// The top and bottom of the block's background fill, in display px, laid out for a display of
/// scale factor `scale`.
fn block_edges(scale: f32) -> (f64, f64) {
    let mut doc = MailDocument::new(
        PAGE,
        MailDocumentOptions {
            appearance: Appearance::Light,
            policy: ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        },
    );
    doc.set_device_scale(scale);
    doc.layout(716.0);
    let scene = doc.scene();
    let fills: Vec<kurbo::Rect> = scene
        .commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::Fill(fill) => Some(fill.transform.transform_rect_bbox(fill.shape.bounding_box())),
            _ => None,
        })
        .filter(|rect| rect.height() > 20.0 && rect.height() < 30.0 && rect.width() > 700.0)
        .collect();
    assert_eq!(fills.len(), 1, "one block background, found {fills:?}");
    (fills[0].y0, fills[0].y1)
}

#[test]
fn box_edges_snap_to_device_pixels() {
    assert_eq!(block_edges(1.0), (4.0, 29.0));
    assert_eq!(block_edges(2.0), (4.0, 28.5));
}

#[test]
fn a_new_scale_lays_the_body_out_again() {
    let mut doc = MailDocument::new(
        PAGE,
        MailDocumentOptions {
            appearance: Appearance::Light,
            policy: ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        },
    );
    doc.layout(716.0);
    assert!(!doc.needs_layout());
    doc.set_device_scale(2.0);
    assert!(doc.needs_layout());
    doc.layout(716.0);
    doc.set_device_scale(2.0);
    assert!(!doc.needs_layout(), "the same scale again changes nothing");
}

/// The left edge of the second cell of a `border="1"` table (1px `inset` cells, collapsed)
/// whose first cell is `first_width` px wide, in CSS px before rounding, and the widths of the
/// fills that draw the collapsed border on that edge, laid out and painted for a display of
/// scale factor `scale`.
fn inner_edge_fills(first_width: f32, scale: f32) -> (f64, Vec<f64>) {
    let html = format!(
        r#"<!doctype html><html><head><meta charset="utf-8"></head><body style="margin:0;background:#fff"><table border="1" style="border-collapse:collapse;border-color:#808080"><tr><td style="padding:0;width:{first_width}px;height:20px"></td><td style="padding:0;width:40px;height:20px"></td></tr></table></body></html>"#
    );
    let mut doc = MailDocument::new(
        &html,
        MailDocumentOptions {
            appearance: Appearance::Light,
            policy: ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        },
    );
    doc.set_device_scale(scale);
    doc.layout(716.0);
    let cells: Vec<f64> = doc.element_boxes().into_iter().filter(|b| b.tag == "td").map(|b| b.x).collect();
    assert_eq!(cells.len(), 2, "two cells");
    let edge = cells[1];
    let scene = doc.scene();
    let mut widths: Vec<f64> = scene
        .commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::Fill(fill) => Some(fill.transform.transform_rect_bbox(fill.shape.bounding_box())),
            _ => None,
        })
        .filter(|rect| rect.height() >= 20.0 && rect.width() <= 1.01 && (rect.center().x - edge).abs() < 1.5)
        .map(|rect| rect.width())
        .collect();
    widths.sort_by(f64::total_cmp);
    (edge, widths)
}

/// WebKit draws a 1px collapsed `inset` border as `ridge`, in two shades, one per half. On a
/// 1x display it is all outer half. At 2x the halves meet at the first device pixel edge at or
/// after the border's middle before rounding, within the rounded border: one device pixel of
/// each when the cell edge falls on a device pixel's start or past its middle, all outer half
/// otherwise (measured on the 16 edges of the corpus-zebra-table sample in WebKit at 2x).
#[test]
fn collapsed_ridge_halves_meet_where_webkit_draws_them() {
    let (mut single, mut split) = (0, 0);
    for first_width in [30.0, 30.15625, 30.25, 30.40625, 30.5, 30.625, 30.875] {
        let (_, widths) = inner_edge_fills(first_width, 1.0);
        assert_eq!(widths, [1.0], "1x, first cell {first_width}px: one shade");
        let (edge, widths) = inner_edge_fills(first_width, 2.0);
        let fraction = (edge * 2.0).fract();
        if fraction > 0.0 && fraction < 0.5 {
            assert_eq!(widths, [1.0], "2x, edge at {edge}: one shade, the outer half's");
            single += 1;
        } else {
            assert_eq!(widths, [0.5, 0.5], "2x, edge at {edge}: a device pixel of each half");
            split += 1;
        }
    }
    assert!(single > 0 && split > 0, "both cases are checked ({single} single, {split} split)");
}
