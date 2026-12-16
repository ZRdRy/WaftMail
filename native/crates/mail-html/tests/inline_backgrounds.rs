//! The background of an inline box (`<span style="background">`) covers the content area of
//! its own font on each line it is on, as in WebKit, also on a line where it holds no text but
//! an inline-block: there it is a strip at the baseline, not the whole line the inline-block
//! makes tall. The reader painted such a line's full height before, so in corpus-random-with-
//! has-6 a white inline background showed under a whole translucent inline-block (and the
//! table in it) where WebKit shows the purple list behind it.

use std::sync::Arc;

use anyrender::{recording::RenderCommand, Paint};
use kurbo::{Rect, Shape};
use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, ResourcePolicy, Scene};

fn paint(body: &str) -> Arc<Scene> {
    let html = format!(
        r#"<!doctype html><html><head><meta charset="utf-8"></head><body style="margin:0;background:#fff;font:14.5px -apple-system;line-height:1.7">{body}</body></html>"#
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
    doc.layout(716.0);
    if doc.poll_resources() {
        doc.layout(716.0);
    }
    doc.scene()
}

/// The rects (in CSS px) of the fills painted in pure blue, the inline's background colour.
fn blue_fills(body: &str) -> Vec<Rect> {
    paint(body)
        .commands
        .iter()
        .filter_map(|command| match command {
            RenderCommand::Fill(fill) => match &fill.brush {
                Paint::Solid(color) if color.to_rgba8().to_u8_array() == [0, 0, 255, 255] => {
                    Some(fill.transform.transform_rect_bbox(fill.shape.bounding_box()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The fill is the font's content area (about 17px for SF at 14.5px) around the baseline, which
/// is the bottom of an inline-block without lines (y = 100).
fn assert_strip_at_baseline(fills: &[Rect]) {
    assert_eq!(fills.len(), 1, "one fragment, found {fills:?}");
    let strip = fills[0];
    assert!((14.0..20.0).contains(&strip.height()), "the font's content area, not the line: {strip:?}");
    assert!(strip.y0 < 100.0 && strip.y1 > 100.0, "around the baseline at y = 100: {strip:?}");
    assert!((strip.width() - 50.0).abs() < 0.5, "as wide as the inline-block: {strip:?}");
}

#[test]
fn an_inline_holding_only_an_inline_block_paints_a_strip_at_the_baseline() {
    let fills = blue_fills(
        r#"<div><span style="background:#00f"><div style="display:inline-block;width:50px;height:100px"></div></span></div>"#,
    );
    assert_strip_at_baseline(&fills);
}

#[test]
fn so_does_a_split_inline_whose_line_holds_only_an_inline_block() {
    // As in corpus-random-with-has-6: the inline also holds a block, so it is split around it,
    // and the line before the block has the inline-block alone.
    let fills = blue_fills(
        r#"<div><font style="background:#00f"><div style="display:inline-block;width:50px;height:100px"></div><blockquote style="margin:0">text</blockquote></font></div>"#,
    );
    assert_strip_at_baseline(&fills);
}

#[test]
fn an_svg_background_clips_to_its_positioned_image_inside_the_existing_group() {
    // The circle extends below the image. The background covers only the
    // upper right corner of a much taller div, at twice its intrinsic size.
    let scene = paint(
        r#"<div style="width:100px;height:80px;background:url(&quot;data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='20' height='10'%3E%3Ccircle cx='10' cy='10' r='6' fill='blue'/%3E%3C/svg%3E&quot;) right top / 40px 20px no-repeat"></div>"#,
    );
    let groups: Vec<_> = scene.commands.iter().filter_map(|cmd| match cmd {
        RenderCommand::PushLayer(layer) => Some(layer.transform.transform_rect_bbox(layer.clip.bounding_box())),
        _ => None,
    }).collect();
    assert_eq!(groups, [Rect::new(60.0, 0.0, 100.0, 20.0)]);
    assert!(scene.commands.iter().any(|cmd| matches!(cmd,
        RenderCommand::Fill(fill)
        if matches!(&fill.brush, Paint::Solid(color) if color.to_rgba8().to_u8_array() == [0, 0, 255, 255])
        && fill.transform.transform_rect_bbox(fill.shape.bounding_box()).y1 > 20.0
    )));
}

#[test]
fn a_transparent_inline_can_have_a_shadow_ring_without_filling_its_centre() {
    let scene = paint(r#"<span style="box-shadow:0 0 0 3px blue">A</span>"#);
    let mut ring = None;
    let mut text = None;
    for (i, command) in scene.commands.iter().enumerate() {
        match command {
            RenderCommand::Fill(fill) if matches!(&fill.brush,
                Paint::Solid(color) if color.to_rgba8().to_u8_array() == [0, 0, 255, 255]
            ) => {
                assert_eq!(fill.fill, waftmail_mail_html::peniko::Fill::EvenOdd);
                let outer = fill.shape.bounding_box();
                let filled = |p| fill.shape.winding(p) % 2 != 0;
                assert!(!filled(outer.center()));
                assert!(filled(kurbo::Point::new(outer.x0 + 1.5, outer.center().y)));
                ring = Some(i);
            }
            RenderCommand::GlyphRun(_) => text = Some(i),
            _ => {}
        }
    }
    assert!(ring.expect("shadow") < text.expect("glyph"));
}

#[test]
fn overlapping_row_backgrounds_stay_below_text_but_stacking_contexts_stay_intact() {
    for (effect, behind) in [("", true), ("position:relative;z-index:1", false), ("opacity:.7", false)] {
        let scene = paint(&format!(
            r#"<table cellspacing="0" cellpadding="0">
              <tr><td style="height:30px">A</td></tr>
              <tr><td><table style="margin-top:-16px;{effect}" cellspacing="0" cellpadding="0">
                <tr><td style="background:blue;width:60px;height:5px"></td></tr>
              </table></td></tr>
            </table>"#
        ));
        let mut sequence = Vec::new();
        for command in &scene.commands {
            match command {
                RenderCommand::Fill(fill) if matches!(&fill.brush,
                    Paint::Solid(color) if color.to_rgba8().to_u8_array() == [0, 0, 255, 255]
                ) => {
                    let rect = fill.transform.transform_rect_bbox(fill.shape.bounding_box());
                    assert!(rect.y0 < 30.0, "the rows must overlap: {rect:?}");
                    sequence.push("background");
                }
                RenderCommand::GlyphRun(run) if !run.glyphs.is_empty() => sequence.push("text"),
                _ => {}
            }
        }
        let expected = if behind { ["background", "text"] } else { ["text", "background"] };
        assert_eq!(sequence, expected, "{effect}");
    }
}
