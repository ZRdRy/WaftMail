//! Bodies wider than the reading column, as SandboxedEmailFrame's `recomputeScale` handles
//! them: `keepWideTablesReachable` first, then `data-mail-wide` (the column widens), then the
//! fit (zoom when it stays at least 0.55, else a sideways scroll).

use std::sync::Arc;

use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, ResourcePolicy};

#[cfg(target_os = "macos")]
mod reader_reference;

fn page(body: &str) -> String {
    format!("<!doctype html><html><head><style>html,body{{margin:0}}</style></head><body>{body}</body></html>")
}

fn document(body: &str) -> MailDocument {
    MailDocument::new(
        &page(body),
        MailDocumentOptions { appearance: Appearance::Light, policy: ResourcePolicy::default(), fetcher: None, on_resource: Arc::new(|| {}) },
    )
}

const TABLE: &str = r#"<table style="width:900px;border-spacing:0"><tr><td style="height:20px;padding:0">wide</td></tr></table>"#;

#[test]
fn a_body_that_fits_leaves_the_column_alone() {
    let mut doc = document("<p>Short note.</p>");
    let layout = doc.layout(600.0);
    assert_eq!(layout.scale, 1.0);
    assert!(!doc.mail_wide());
}

#[test]
fn a_wide_body_widens_the_column_and_stays_wide() {
    let mut doc = document(TABLE);
    let layout = doc.layout(600.0);
    assert!(doc.mail_wide());
    assert!((layout.scale - 600.0 / 900.0).abs() < 1e-3, "{layout:?}");
    // At the wider column it fits, and the column stays wide (`data-mail-wide` is kept until
    // the document is replaced).
    let layout = doc.layout(1000.0);
    assert_eq!(layout.scale, 1.0);
    assert!(doc.mail_wide());
}

#[test]
fn a_wrapper_that_clips_a_wide_table_lets_it_show() {
    // Without keepWideTablesReachable the wrapper cuts the table off at 300px and the body
    // looks as if it fits.
    let mut doc = document(&format!(r#"<div style="width:300px;overflow:hidden">{TABLE}</div>"#));
    let layout = doc.layout(600.0);
    assert!(doc.mail_wide(), "{layout:?}");
    assert!((layout.scale - 600.0 / 900.0).abs() < 1e-3, "{layout:?}");
}

#[test]
fn a_wrapper_that_scrolls_vertically_is_left_clipping() {
    let mut doc = document(&format!(r#"<div style="width:300px;overflow-x:hidden;overflow-y:auto">{TABLE}</div>"#));
    let layout = doc.layout(600.0);
    assert!(!doc.mail_wide(), "{layout:?}");
    assert_eq!(layout.scale, 1.0);
}

#[test]
fn a_responsive_picture_fits_the_cell_without_shrinking_the_whole_mail() {
    // The reader gives pictures max-width:100%. A legacy width attribute is a
    // preferred size and should only take effect when the column is wide enough.
    let mut doc = document(
        r#"<table style="border-spacing:0"><tr><td style="padding:0">
             <img width="450" height="60" style="display:block;max-width:100%"
                  src="data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%22450%22 height=%2260%22/%3E">
           </td></tr></table>"#,
    );
    for (column, expected) in [(375.0, 375.0), (716.0, 450.0), (230.0, 230.0)] {
        let layout = doc.layout(column);
        assert_eq!(layout.scale, 1.0, "{layout:?}");
        assert!(!doc.mail_wide(), "{layout:?}");
        let image = doc.element_boxes().into_iter().find(|item| item.tag == "img").unwrap();
        assert_eq!((image.width, image.height), (expected, 60.0));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn fitted_inline_images_keep_their_size_while_their_line_ascent_follows_webkit() {
    // WebKit 21624 (run 49382411807) rounds the space above the baseline
    // once per image line. Subtract the first line to remove the font descent.
    let mut body = String::from(r#"<main style="width:600px;font:16px/1.5 Arial">"#);
    for height in [96, 98, 100, 102] {
        body.push_str(&format!(
            r#"<div><img width="64" height="{height}" src="data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%2264%22 height=%2296%22/%3E"></div>"#,
        ));
    }
    body.push_str("</main>");
    let check = |scale, expected: [f64; 4]| {
        let mut doc = document(&body);
        doc.set_device_scale(scale);
        let zoom = f64::from(doc.layout(375.).scale);
        assert_eq!(zoom, 0.625);
        let boxes = doc.element_boxes();
        let lines: Vec<_> = boxes.iter().filter(|b| b.tag == "div").collect();
        let pictures: Vec<_> = boxes.iter().filter(|b| b.tag == "img").collect();
        assert_eq!((lines.len(), pictures.len()), (4, 4));
        for (i, growth) in expected.into_iter().enumerate() {
            assert_eq!(pictures[i].height * zoom, 60. + 1.25 * i as f64);
            assert_eq!((lines[i].height * zoom) - (lines[0].height * zoom), growth);
            assert_eq!(pictures[i].y, lines[i].y);
        }
    };
    for scale in [1., 2.] {
        blitz_dom::with_webkit_26_metrics(|| check(scale, [0., 1., 3., 4.]));
        blitz_dom::with_webkit_27_metrics(|| check(scale, [0., 1.25, 2.5, 3.75]));
    }
}

#[test]
fn a_picture_with_auto_height_keeps_its_ratio_and_respects_a_minimum_width() {
    let mut doc = document(
        r#"<table style="border-spacing:0"><tr><td style="padding:0">
             <img width="450" style="display:block;max-width:100%;min-width:300px"
                  src="data:image/svg+xml,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 width=%22450%22 height=%2260%22/%3E">
           </td></tr></table>"#,
    );
    let fit = doc.layout(375.0);
    assert_eq!(fit.scale, 1.0);
    let image = doc.element_boxes().into_iter().find(|item| item.tag == "img").unwrap();
    assert_eq!((image.width, image.height), (375.0, 50.0));
    let narrow = doc.layout(240.0);
    assert_eq!(narrow.natural_width, 300.0);
    assert!((narrow.scale - 0.8).abs() < 1e-3, "{narrow:?}");
}

#[cfg(target_os = "macos")]
#[test]
fn fitting_a_wide_mail_preserves_webkits_minimum_logical_font_size() {
    reader_reference::compare(check_font_sizes);
}

#[cfg(target_os = "macos")]
fn check_font_sizes(recorded: Option<&std::path::Path>) {
    let body =
        r#"<main style="width:668px;font-family:-apple-system;line-height:1.7">
             <div style="font-size:0">hidden</div>
             <div style="font-size:8px">small</div>
             <div style="font-size:9px">threshold</div>
             <div style="font-size:14.5px">reader</div>
             <div style="font-size:18px">large</div>
           </main>"#;
    let mut doc = document(body);
    // WKWebView measurements with the desktop reader's documentElement.style.zoom.
    // Authored sizes below 9px still shrink, including a zero-sized preheader.
    for (column, expected) in [
        (375.0, [0.0, 7.59, 15.30, 15.30, 17.16]),
        (521.0, [0.0, 10.59, 15.30, 19.20, 23.84]),
        (716.0, [0.0, 13.59, 15.30, 24.64, 30.59]),
    ] {
        let expected: [f64; 5] = if let Some(dir) = recorded {
            let (_, boxes) = reader_reference::snapshot(dir, &format!("fonts-{column}"), &page(body), column);
            boxes.iter().filter(|b| b[0] == "div").map(|b| b[4].as_f64().unwrap())
                .collect::<Vec<_>>().try_into().expect("five WebKit font sizes")
        } else {
            expected
        };
        let scale = f64::from(doc.layout(column).scale);
        let heights: Vec<_> = doc.element_boxes().into_iter()
            .filter(|item| item.tag == "div")
            .map(|item| item.height * scale)
            .collect();
        assert_eq!(heights.len(), expected.len());
        for (actual, expected) in heights.iter().zip(expected) {
            assert!((actual - expected).abs() < 0.04, "column {column}, expected {expected}, got {actual}");
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_fitted_body_reflows_before_drawing_and_keeps_its_interactive_coordinates() {
    reader_reference::compare(check_pitch);
}

#[cfg(target_os = "macos")]
fn check_pitch(recorded: Option<&std::path::Path>) {
    let body =
        r#"<main style="width:624px;font:14.5px/1.7 -apple-system;padding:1px 0">
             <p>Order</p>
             <p><a data-waftmail-link="https://example.test/order">Tracking</a></p>
           </main>"#;
    let mut doc = document(body);
    // CSS zoom applies before line layout. With the 9px minimum, a single
    // line and a collapsed 1em paragraph margin occupy 15.296875 + 9px.
    for (index, column) in [375.0, 716.0, 375.0].into_iter().enumerate() {
        let scale = doc.layout(column).scale;
        let paragraphs: Vec<_> = doc.element_boxes().into_iter().filter(|item| item.tag == "p").collect();
        let pitch = (paragraphs[1].y - paragraphs[0].y) * f64::from(scale);
        let expected = if let Some(dir) = recorded {
            let (_, boxes) = reader_reference::snapshot(dir, &format!("pitch-{index}"), &page(body), column);
            let tops: Vec<_> = boxes.iter().filter(|b| b[0] == "p").map(|b| b[2].as_f64().unwrap()).collect();
            assert_eq!(tops.len(), 2);
            tops[1] - tops[0]
        } else if column == 375.0 {
            24.296875
        } else {
            39.140625
        };
        assert!((pitch - expected).abs() < 0.04, "{column}: {pitch}");

        let rect = doc.focusable_links()[0].rect;
        let (x, y) = ((rect.x0 + rect.x1) / 2.0, (rect.y0 + rect.y1) / 2.0);
        assert_eq!(doc.link_at(x, y).as_deref(), Some("https://example.test/order"));
        doc.set_find_query("Tracking");
        let found = doc.find_matches()[0].rects[0];
        assert!(found.x0 <= x && x < found.x1 && found.y0 <= y && y < found.y1);
        doc.select_at(x, y, waftmail_mail_html::Granularity::Word);
        assert_eq!(doc.selection_string().as_deref(), Some("Tracking"));
        assert!(doc.selection_contains(x, y));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn fitting_rounds_scroll_width_and_zooms_legacy_table_frames_at_device_density() {
    let mut doc = document(
        r#"<main style="width:446.5px">
             <table frame="box" style="border-collapse:collapse"><tr><td>One</td></tr></table>
             <table style="border-collapse:collapse;border:1px solid"><tr><td>One</td></tr></table>
           </main>"#,
    );
    for density in [2.0, 1.0, 2.0] {
        doc.set_device_scale(density);
        let layout = doc.layout(375.0);
        assert_eq!(layout.natural_width, 447.0);
        assert_eq!(layout.scale, 375.0 / 447.0);
        let tables: Vec<_> = doc.element_boxes().into_iter()
            .filter(|item| item.tag == "table")
            .map(|item| (item.width, item.height))
            .collect();
        assert_eq!(tables.len(), 2);
        assert_eq!(tables[0], tables[1]);
    }
}
