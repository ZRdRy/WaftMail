//! Compares native text selection with WebKit's, case by case, for the pages in
//! `tests/webkit-selection`: each case of `<name>.cases.json` (mouse clicks, drags, Select
//! All) is replayed on `<name>.html` in the reader's 716px column at the points WebKit was
//! clicked at, and what is selected is checked against `<name>.webkit.json`, which
//! `scripts/record-webkit-selection.sh` recorded from a WKWebView: the selected string
//! (`getSelection().toString()`), the copied text, the range's start and end (as offsets in
//! the body's text) and the client rects the reader's text menu uses.
//!
//! The pages use macOS fonts, so the comparison runs on macOS only.
#![cfg(target_os = "macos")]

use std::{fs, path::Path, sync::Arc};

mod reader_reference;

use serde_json::Value;
use waftmail_mail_html::{Appearance, Granularity, MailDocument, MailDocumentOptions, ResourcePolicy, TextFlavor};

const COLUMN_WIDTH: f32 = 716.0;
/// Client rects may differ by this much (CSS px): native text is laid out within a pixel of
/// WebKit's, and WebKit snaps some rects to whole pixels.
const RECT_TOLERANCE: f32 = 1.5;

/// Known differences that aren't fixed yet: page, case, and why. They fail the test once they
/// match, so that the list only names real differences.
const KNOWN: &[(&str, &str, &str)] = &[];

fn document(html: &str) -> MailDocument {
    let mut doc = MailDocument::new(
        html,
        MailDocumentOptions { appearance: Appearance::Light, policy: ResourcePolicy::default(), fetcher: None, on_resource: Arc::new(|| {}) },
    );
    doc.layout(COLUMN_WIDTH);
    doc
}

/// Replays a case's steps at the points WebKit recorded.
///
/// A drag's selection starts where WebKit hit-tests `m_mouseDownPos`, the press point truncated
/// to whole points, while clicks and drag moves use the event's own point; `MailBody` does the
/// same with real events.
fn replay(doc: &mut MailDocument, steps: &[Value], points: &[Value]) {
    let mut points = points.iter().map(|p| (p[0].as_f64().unwrap(), p[1].as_f64().unwrap()));
    let at = |x: f64, y: f64| (x as f32, y as f32);
    for step in steps {
        let count = step["count"].as_u64().unwrap_or(1);
        let shift = step["shift"].as_bool().unwrap_or(false);
        match step["op"].as_str().unwrap() {
            "selectAll" => {
                doc.select_all();
            }
            "click" | "clickText" => {
                let (x, y) = points.next().expect("a recorded click point");
                let (x, y) = at(x, y);
                if shift {
                    doc.shift_select_to(x, y);
                } else {
                    let granularity = match count {
                        1 => Granularity::Character,
                        2 => Granularity::Word,
                        _ => Granularity::Paragraph,
                    };
                    doc.select_at(x, y, granularity);
                }
            }
            "drag" | "dragText" => {
                let (x0, y0) = points.next().expect("a recorded drag start");
                let (x1, y1) = points.next().expect("a recorded drag end");
                doc.select_at(x0.floor() as f32, y0.floor() as f32, Granularity::Character);
                for i in 1..=12 {
                    let t = i as f64 / 12.0;
                    let (x, y) = at(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
                    doc.extend_selection(x, y);
                }
            }
            op => panic!("unknown step {op}"),
        }
    }
}

fn check_case(page: &str, name: &str, doc: &mut MailDocument, steps: &[Value], webkit: &Value) -> Vec<String> {
    replay(doc, steps, webkit["points"].as_array().unwrap());
    let mut problems = Vec::new();
    let string = doc.selection_text(TextFlavor::SelectionString).unwrap_or_default();
    let expected = webkit["string"].as_str().unwrap_or_default();
    if string != expected {
        problems.push(format!("{page}/{name}: string {string:?}, WebKit {expected:?}"));
    }
    // WebKit's recorded copy has no image alt text (see scripts/webkit-selection.swift); the
    // pages have no images with alt text, so the pasteboard string must match it.
    let copy = doc.selection_text(TextFlavor::Pasteboard).unwrap_or_default();
    let expected_copy = webkit["copy"].as_str().unwrap_or_default();
    if copy != expected_copy {
        problems.push(format!("{page}/{name}: copy {copy:?}, WebKit {expected_copy:?}"));
    }
    let offsets = doc.selection_text_offsets();
    let expected_offsets = (webkit["startChar"].as_u64().map(|v| v as usize), webkit["endChar"].as_u64().map(|v| v as usize));
    if !expected.is_empty() && offsets.map(|(s, e)| (Some(s), Some(e))) != Some(expected_offsets) {
        problems.push(format!("{page}/{name}: range {offsets:?}, WebKit {expected_offsets:?}"));
    }
    // The client rects the reader's text menu uses (`readMailTextSelection` keeps those with an
    // area): every WebKit rect has a native one within the tolerance, and the last one (where
    // the keyboard opens the menu) matches.
    let rects: Vec<_> = doc.selection_rects().into_iter().filter(|r| r.width() > 0.0 && r.height() > 0.0).collect();
    let webkit_rects: Vec<[f32; 4]> = webkit["rects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let v: Vec<f32> = r.as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
            [v[0], v[1], v[0] + v[2], v[1] + v[3]]
        })
        .filter(|r| r[2] > r[0] && r[3] > r[1])
        .collect();
    let near = |a: [f32; 4], b: &waftmail_mail_html::SelectionRect| {
        (a[0] - b.x0).abs() <= RECT_TOLERANCE && (a[1] - b.y0).abs() <= RECT_TOLERANCE && (a[2] - b.x1).abs() <= RECT_TOLERANCE && (a[3] - b.y1).abs() <= RECT_TOLERANCE
    };
    for r in &webkit_rects {
        if !rects.iter().any(|n| near(*r, n)) {
            problems.push(format!("{page}/{name}: no native client rect near WebKit's {r:?} (native {:?})", rects.iter().map(|r| [r.x0, r.y0, r.x1, r.y1]).collect::<Vec<_>>()));
        }
    }
    if let (Some(last), Some(native_last)) = (webkit_rects.last(), rects.last()) {
        if !near(*last, native_last) {
            problems.push(format!("{page}/{name}: last client rect {:?}, WebKit {last:?}", [native_last.x0, native_last.y0, native_last.x1, native_last.y1]));
        }
    }
    problems
}

#[test]
fn selections_match_webkit() {
    reader_reference::compare(check_selections);
}

fn check_selections(recorded: Option<&Path>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/webkit-selection");
    let mut pages: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter_map(|f| f.strip_suffix(".cases.json").map(str::to_owned))
        .collect();
    pages.sort();
    assert!(!pages.is_empty());
    let mut failures = Vec::new();
    let mut known_seen = Vec::new();
    let mut count = 0;
    for page in &pages {
        let html = fs::read_to_string(dir.join(format!("{page}.html"))).unwrap();
        let cases: serde_json::Map<String, Value> = serde_json::from_str(&fs::read_to_string(dir.join(format!("{page}.cases.json"))).unwrap()).unwrap();
        let webkit: Value = serde_json::from_slice(&fs::read(recorded.unwrap_or(&dir).join(format!("{page}.webkit.json"))).unwrap()).unwrap();
        assert_eq!(webkit.as_object().unwrap().len(), cases.len());
        for (name, steps) in &cases {
            count += 1;
            let mut doc = document(&html);
            let problems = check_case(page, name, &mut doc, steps.as_array().unwrap(), &webkit[name]);
            let known = KNOWN.iter().any(|(p, c, _)| p == page && c == name);
            if known {
                known_seen.push((page.clone(), name.clone(), problems.is_empty()));
            } else {
                failures.extend(problems);
            }
        }
    }
    for (page, name, fixed) in known_seen {
        if fixed {
            failures.push(format!("{page}/{name} matches WebKit now: remove it from KNOWN"));
        }
    }
    println!("WebKit selection compared {count} cases on {} pages", pages.len());
    assert!(failures.is_empty(), "{} differences across {count} WebKit selection cases:\n{}", failures.len(), failures.join("\n"));
}
