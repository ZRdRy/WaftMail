//! Inline (`cid:`) pictures that arrive after the body was made (`load_inline_images`), put in
//! as the reader frame's `fillInlineImages` puts them: only into `<img>` elements naming their
//! Content-ID, and only raster `data:` URLs.

use std::sync::Arc;
use std::time::{Duration, Instant};

use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, ResourcePolicy};

/// A 6×6 PNG.
const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAYAAAAGCAYAAADgzO9IAAAAHElEQVR42mNk+M9Qz0AEYBxVSF+FjKMKBqVCAAOgDQkhFzWQAAAAAElFTkSuQmCC";
const SVG: &str = "data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHdpZHRoPSI0MCIgaGVpZ2h0PSI0MCIvPg==";

fn document(body: &str) -> MailDocument {
    let html = format!("<!doctype html><html><head><style>body{{margin:0}} img{{display:block}}</style></head><body>{body}</body></html>");
    MailDocument::new(
        &html,
        MailDocumentOptions { appearance: Appearance::Light, policy: ResourcePolicy::default(), fetcher: None, on_resource: Arc::new(|| {}) },
    )
}

/// The `<img>` boxes (width, height) once everything that loads has loaded.
fn images(doc: &mut MailDocument) -> Vec<(f64, f64)> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(300) {
        doc.poll_resources();
        doc.layout(600.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    doc.element_boxes().into_iter().filter(|b| b.tag == "img").map(|b| (b.width, b.height)).collect()
}

#[test]
fn a_picture_that_arrives_later_fills_the_img_naming_it() {
    let mut doc = document(r#"<img src="cid:logo@lumen.example" alt=""><img src="CID:&lt;Other@lumen.example&gt;" alt=""><img src="cid:missing@lumen.example" alt="">"#);
    // Before: every `cid:` is refused, as the frame's CSP refuses it (no alt text: no room).
    assert_eq!(images(&mut doc), vec![(0.0, 0.0), (0.0, 0.0), (0.0, 0.0)]);
    // Content-IDs compare without angle brackets and case, as `key()` does.
    let filled = doc.fill_inline_images(&[("<LOGO@lumen.example>".into(), PNG.into()), ("other@lumen.example".into(), PNG.into())]);
    assert_eq!(filled, 2);
    assert_eq!(images(&mut doc), vec![(6.0, 6.0), (6.0, 6.0), (0.0, 0.0)]);
}

#[test]
fn only_raster_data_urls_are_put_in() {
    let mut doc = document(r#"<img src="cid:a@lumen.example" alt=""><img src="cid:b@lumen.example" alt=""><img src="https://lumen.example/c.png" alt="">"#);
    let filled = doc.fill_inline_images(&[
        ("a@lumen.example".into(), SVG.into()),
        ("b@lumen.example".into(), "https://lumen.example/b.png".into()),
        // Only `<img>` whose `src` is `cid:` take a picture.
        ("lumen.example/c.png".into(), PNG.into()),
    ]);
    assert_eq!(filled, 0);
    assert_eq!(images(&mut doc), vec![(0.0, 0.0), (0.0, 0.0), (0.0, 0.0)]);
}
