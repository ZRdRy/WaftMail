//! The background of an inline box (`<span style="background">`) covers the content area of
//! its own font on each line it is on, as in WebKit, also on a line where it holds no text but
//! an inline-block: there it is a strip at the baseline, not the whole line the inline-block
//! makes tall. The reader painted such a line's full height before, so in corpus-random-with-
//! has-6 a white inline background showed under a whole translucent inline-block (and the
//! table in it) where WebKit shows the purple list behind it.

use std::sync::Arc;

use anyrender::{recording::RenderCommand, Paint};
use kurbo::{Rect, Shape};
use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, ResourcePolicy};

/// The rects (in CSS px) of the fills painted in pure blue, the inline's background colour.
fn blue_fills(body: &str) -> Vec<Rect> {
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
    let scene = doc.scene();
    scene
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
