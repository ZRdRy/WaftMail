//! Bodies wider than the reading column, as SandboxedEmailFrame's `recomputeScale` handles
//! them: `keepWideTablesReachable` first, then `data-mail-wide` (the column widens), then the
//! fit (zoom when it stays at least 0.55, else a sideways scroll).

use std::sync::Arc;

use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, ResourcePolicy};

fn document(body: &str) -> MailDocument {
    let html = format!("<!doctype html><html><head><style>html,body{{margin:0}}</style></head><body>{body}</body></html>");
    MailDocument::new(
        &html,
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
