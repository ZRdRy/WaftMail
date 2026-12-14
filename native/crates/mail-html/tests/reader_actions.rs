//! The reader's text menu reads the selection as `readMailTextSelection` does, and the quoted
//! history toggle lays the body out as the WebKit reader does, checked against values recorded
//! from WebKit.
//!
//! The pages use macOS fonts, so these run on macOS only.
#![cfg(target_os = "macos")]

use std::{fs, path::Path, sync::Arc};

mod reader_reference;

use serde_json::Value;
use waftmail_mail_html::{
    mail_frame_document, sanitize_email_html, Appearance, FrameTheme, Granularity, MailDocument, MailDocumentOptions,
    ResourcePolicy, SanitizeOptions,
};

fn options() -> MailDocumentOptions {
    MailDocumentOptions { appearance: Appearance::Light, policy: ResourcePolicy::default(), fetcher: None, on_resource: Arc::new(|| {}) }
}

fn selection_page(name: &str, recorded: Option<&Path>) -> (MailDocument, Value) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/webkit-selection");
    let html = fs::read_to_string(dir.join(format!("{name}.html"))).unwrap();
    let webkit: Value = serde_json::from_slice(&fs::read(recorded.unwrap_or(&dir).join(format!("{name}.webkit.json"))).unwrap()).unwrap();
    let mut doc = MailDocument::new(&html, options());
    doc.layout(716.0);
    (doc, webkit)
}

fn close(a: f32, b: f64, what: &str) {
    assert!((a as f64 - b).abs() <= 1.5, "{what}: native {a}, WebKit {b}");
}

/// The selection from `paragraphs.html`'s `drag_backwards` case (three lines over two
/// paragraphs), dragged as `MailBody` drags.
fn dragged(doc: &mut MailDocument, webkit: &Value) -> Value {
    let case = &webkit["drag_backwards"];
    let points = case["points"].as_array().unwrap();
    let (x0, y0) = (points[0][0].as_f64().unwrap(), points[0][1].as_f64().unwrap());
    let (x1, y1) = (points[1][0].as_f64().unwrap(), points[1][1].as_f64().unwrap());
    doc.select_at(x0.floor() as f32, y0.floor() as f32, Granularity::Character);
    for i in 1..=12 {
        let t = i as f64 / 12.0;
        doc.extend_selection((x0 + (x1 - x0) * t) as f32, (y0 + (y1 - y0) * t) as f32);
    }
    case.clone()
}

#[test]
fn text_menu_anchors_like_read_mail_text_selection() {
    reader_reference::compare(check_menu);
}

fn check_menu(recorded: Option<&Path>) {
    let (mut doc, webkit) = selection_page("paragraphs", recorded);
    let case = dragged(&mut doc, &webkit);
    let rects = case["rects"].as_array().unwrap();
    let rect = |i: usize, j: usize| rects[i][j].as_f64().unwrap();

    // From the keyboard: the left edge of the last rect, from its top to its bottom.
    let keyboard = doc.text_action_selection(None).expect("a selection to act on");
    assert_eq!(keyboard.text, case["string"].as_str().unwrap());
    let last = rects.len() - 1;
    close(keyboard.x, rect(last, 0), "anchor x");
    close(keyboard.top, rect(last, 1), "anchor top");
    close(keyboard.bottom, rect(last, 1) + rect(last, 3), "anchor bottom");

    // A right click inside a rect anchors at the click.
    let (x, y) = (rect(0, 0) + rect(0, 2) / 2.0, rect(0, 1) + rect(0, 3) / 2.0);
    let pointer = doc.text_action_selection(Some((x as f32, y as f32))).expect("the click is on the selection");
    assert_eq!((pointer.x, pointer.top, pointer.bottom), (x as f32, y as f32, y as f32));
    assert!(doc.selection_contains(x as f32, y as f32));
    assert!(doc.selection_contains_position(x as f32, y as f32));

    // Right of the last line's rect: not on the selection, so no menu, though the position
    // there (the end of the selected line) is.
    let (x, y) = (rect(last, 0) + rect(last, 2) + 40.0, rect(last, 1) + rect(last, 3) / 2.0);
    assert!(doc.text_action_selection(Some((x as f32, y as f32))).is_none());
    assert!(!doc.selection_contains(x as f32, y as f32));

    // The last paragraph is after the selection.
    let height = case["height"].as_f64().unwrap() as f32;
    assert!(!doc.selection_contains_position(100.0, height - 8.0));
}

#[test]
fn text_menu_needs_more_than_white_space() {
    let mut doc = MailDocument::new(
        r#"<html><body style="margin:0;font:16px Helvetica;line-height:20px"><p style="margin:0">Hello&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;world</p></body></html>"#,
        options(),
    );
    doc.layout(716.0);
    // A double click in the run of no-break spaces selects white space only.
    doc.select_at(55.0, 10.0, Granularity::Word);
    let text = doc.selection_string().expect("something selected");
    assert!(!text.is_empty() && text.trim().is_empty(), "selected {text:?}");
    assert!(doc.text_action_selection(None).is_none());
    // A word is enough.
    doc.select_at(10.0, 10.0, Granularity::Word);
    assert_eq!(doc.text_action_selection(None).map(|s| s.text).as_deref(), Some("Hello"));
    // Without a selection there is nothing to act on.
    doc.clear_selection();
    assert!(doc.text_action_selection(None).is_none());
}

/// `14-long-reply-thread` in the WebKit reader at the main window's 618px column: the frame is
/// 704px tall with the quoted history collapsed and 7369px with it shown
/// (`html.waftmail-quotes-open`), measured in the React reader.
#[test]
fn quoted_history_toggle_matches_webkit() {
    reader_reference::compare(check_quotes);
}

fn check_quotes(recorded: Option<&Path>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mail/14-long-reply-thread.html");
    let raw = fs::read_to_string(path).unwrap();
    let sanitized = sanitize_email_html(&raw, &SanitizeOptions { allow_remote_images: false, block_trackers: true, attachments: &[] });
    let html = mail_frame_document(&sanitized, FrameTheme::Light, 1.0, false);
    let (collapsed, expanded) = if let Some(dir) = recorded {
        let shown = html.replacen("<html ", r#"<html class="waftmail-quotes-open" "#, 1);
        let collapsed = reader_reference::snapshot(dir, "collapsed", &html, 618.0).0;
        let expanded = reader_reference::snapshot(dir, "expanded", &shown, 618.0).0;
        assert!(expanded > collapsed);
        println!("WebKit frame heights: collapsed {collapsed}, expanded {expanded}");
        (collapsed, expanded)
    } else {
        (704.0, 7369.0)
    };
    let mut doc = MailDocument::new(&html, options());
    assert!(doc.has_quote_marker());
    assert!(!doc.quotes_open());
    let closed = doc.layout(618.0).frame_height;
    assert!((closed - collapsed).abs() <= 1.0, "collapsed frame {closed}px, WebKit {collapsed}px");

    // A selection in the visible text survives the toggle.
    doc.select_at(40.0, 40.0, Granularity::Word);
    let selected = doc.selection_string();
    assert!(selected.is_some());

    doc.set_quotes_open(true);
    assert!(doc.quotes_open());
    let open = doc.layout(618.0).frame_height;
    assert!((open - expanded).abs() <= 1.0, "expanded frame {open}px, WebKit {expanded}px");
    assert_eq!(doc.selection_string(), selected);

    doc.set_quotes_open(false);
    let again = doc.layout(618.0).frame_height;
    assert_eq!(again, closed);
}
