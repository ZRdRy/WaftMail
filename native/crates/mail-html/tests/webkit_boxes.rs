//! Compares native layout with WebKit's, element by element, for the pages in
//! `tests/webkit-boxes`: each `<name>.html` is laid out in the reader's 716px column and its
//! element boxes and frame height are checked against `<name>.webkit.json`, which
//! `scripts/record-webkit-boxes.sh` recorded from a WKWebView.
//!
//! The pages use macOS fonts (Helvetica, PingFang) and the boxes were measured with them, so
//! the comparison runs on macOS only.
#![cfg(target_os = "macos")]

use std::{fs, path::Path, sync::Arc};

use waftmail_mail_html::{Appearance, MailDocument, MailDocumentOptions, ResourcePolicy};

const COLUMN_WIDTH: f32 = 716.0;
/// The pseudo-element for the frame the reader sizes to the mail, after the element boxes.
const FRAME: &str = "#frame";
const TOLERANCE: f64 = 1.0;

/// The tolerance a page asks for with `<meta name="box-tolerance" content="0.05">`, else
/// [`TOLERANCE`]. Pages about line metrics ask for less than a pixel: a baseline half a pixel
/// off moves text a whole pixel where its glyphs are drawn (rounded), and differences that
/// small add up over a mail's lines.
fn page_tolerance(html: &str) -> f64 {
    let Some(start) = html.find(r#"<meta name="box-tolerance" content=""#) else {
        return TOLERANCE;
    };
    let value = &html[start + r#"<meta name="box-tolerance" content=""#.len()..];
    let end = value.find('"').expect("a closed content attribute");
    value[..end].parse().expect("a tolerance in pixels")
}

/// The display scale factor a page asks to be laid out for with
/// `<meta name="device-scale" content="2">` (recorded with WebKit at that device scale
/// factor), else 1: box edges and collapsed border halves snap to its device pixels.
fn page_device_scale(html: &str) -> f32 {
    let Some(start) = html.find(r#"<meta name="device-scale" content=""#) else {
        return 1.0;
    };
    let value = &html[start + r#"<meta name="device-scale" content=""#.len()..];
    let end = value.find('"').expect("a closed content attribute");
    value[..end].parse().expect("a scale factor")
}

/// Inline elements: WebKit reports the font's content area as their top and height, Blitz
/// the line box, so only their left edge and width are compared (as `scripts/box-diff.py`).
const INLINE: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "br", "cite", "code", "data", "dfn", "em", "font", "i", "kbd",
    "mark", "q", "s", "samp", "small", "span", "strike", "strong", "sub", "sup", "time", "tt",
    "u", "var", "wbr", "del", "ins", "label", "nobr",
    // A ruby and its bases: WebKit reports their content area, Blitz the ruby's line box
    "ruby", "rb",
];

/// Elements that have no box of their own in Blitz (table rows and row groups) or none at all.
const SKIP: &[&str] = &[
    "tbody", "thead", "tfoot", "tr", "colgroup", "col", "head", "style", "meta", "title", "link",
    "script", "template", "br", "wbr",
];

/// Known differences that aren't fixed yet: page, element index, the largest difference
/// allowed for it, and why. They fail the test if they grow, and once they are fixed (within
/// the page's tolerance), so that the list only names real differences.
const KNOWN: &[(&str, usize, f64, &str)] = &[];

type Boxes = Vec<(String, [f64; 4])>;

fn native_boxes(html: &str) -> Boxes {
    let mut doc = MailDocument::new(
        html,
        MailDocumentOptions {
            appearance: Appearance::Light,
            policy: ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        },
    );
    doc.set_device_scale(page_device_scale(html));
    let layout = doc.layout(COLUMN_WIDTH);
    let mut boxes: Boxes = doc
        .element_boxes()
        .into_iter()
        .map(|b| (b.tag, [b.x, b.y, b.width, b.height]))
        .collect();
    // The height the reader sizes the mail's frame to (`body.scrollHeight` and the body's
    // height, plus the frame's margin), recorded last by `scripts/record-webkit-boxes.sh`.
    boxes.push((FRAME.to_string(), [0.0, 0.0, f64::from(COLUMN_WIDTH), f64::from(layout.frame_height)]));
    boxes
}

fn webkit_boxes(json: &str) -> Boxes {
    let value: serde_json::Value = serde_json::from_str(json).expect("valid boxes JSON");
    value
        .as_array()
        .expect("an array of boxes")
        .iter()
        .map(|b| {
            let b = b.as_array().expect("[tag, x, y, width, height]");
            let n = |i: usize| b[i].as_f64().expect("a number");
            (b[0].as_str().expect("a tag").to_string(), [n(1), n(2), n(3), n(4)])
        })
        .collect()
}

/// The differences beyond the tolerance, as messages.
fn compare(page: &str, tolerance: f64, webkit: &Boxes, native: &Boxes) -> Vec<String> {
    let mut failures = Vec::new();
    if webkit.len() != native.len() {
        failures.push(format!("{page}: {} elements in WebKit, {} native", webkit.len(), native.len()));
    }
    for (index, ((tag, w), (native_tag, n))) in webkit.iter().zip(native).enumerate() {
        if tag != native_tag {
            failures.push(format!("{page} #{index}: <{tag}> in WebKit but <{native_tag}> native"));
            break;
        }
        let empty = |b: &[f64; 4]| b[2] == 0.0 && b[3] == 0.0;
        if SKIP.contains(&tag.as_str()) || empty(w) || empty(n) {
            continue;
        }
        let mut delta = [n[0] - w[0], n[1] - w[1], n[2] - w[2], n[3] - w[3]];
        if INLINE.contains(&tag.as_str()) {
            delta[1] = 0.0;
            delta[3] = 0.0;
        }
        let largest = delta.iter().fold(0.0f64, |m, d| m.max(d.abs()));
        let known = KNOWN.iter().find(|(p, i, _, _)| *p == page && *i == index);
        let allowed = known.map_or(tolerance, |known| known.2);
        if known.is_some() && largest <= tolerance {
            failures.push(format!(
                "{page} #{index} <{tag}> now matches WebKit (off by {largest:.1}px): remove it from KNOWN"
            ));
        }
        if largest > allowed {
            failures.push(format!(
                "{page} #{index} <{tag}>: WebKit {w:.1?} native {n:.1?} (off by {largest:.1}px, {allowed}px allowed)"
            ));
        }
    }
    failures
}

#[test]
fn native_layout_matches_webkit() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/webkit-boxes");
    let recorded = std::env::var_os("WAFT_WEBKIT_BOX_DIR").map(std::path::PathBuf::from);
    let mut pages: Vec<_> = fs::read_dir(&dir)
        .expect("tests/webkit-boxes")
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "html"))
        .collect();
    pages.sort();
    assert!(pages.len() >= 7, "expected the layout pages in {}", dir.display());

    let mut failures = Vec::new();
    for path in &pages {
        let page = path.file_stem().unwrap().to_str().unwrap();
        let html = fs::read_to_string(path).unwrap();
        let json = fs::read_to_string(recorded.as_ref().unwrap_or(&dir).join(format!("{page}.webkit.json")))
            .unwrap_or_else(|_| panic!("{page}.webkit.json: run scripts/record-webkit-boxes.sh {page}"));
        let native = if recorded.is_some() {
            native_boxes(&html)
        } else {
            blitz_dom::with_webkit_27_metrics(|| native_boxes(&html))
        };
        failures.extend(compare(page, page_tolerance(&html), &webkit_boxes(&json), &native));
    }
    assert!(failures.is_empty(), "layout differs from WebKit:\n{}", failures.join("\n"));
}

#[test]
fn macos_26_keeps_normal_baselines_and_zoomed_borders_at_the_measured_positions() {
    // WebKit 21624.5.1.11.3 on macOS 26.7.3, run 49358931028.
    // The inline block's bottom is the baseline. At 16px Arial this is 14px
    // from the line top. The fractional policy places it over half a pixel lower.
    let normal = r#"<html><body style="margin:0"><div style="font-family:Arial;font-size:16px"><span>x<div style="display:inline-block;width:3px;height:3px"></div></span></div></body></html>"#;
    let table = include_str!("webkit-boxes/anonymous-tables.html");
    let border = r#"<meta name="device-scale" content="2"><body style="margin:0"><article style="zoom:0.8;border-top:2px solid"></article></body>"#;
    blitz_dom::with_webkit_26_metrics(|| {
        let line = native_boxes(&format!("<!doctype html>{normal}"));
        assert_eq!(line[3].0, "div");
        assert_eq!(line[3].1[1] + line[3].1[3] - line[1].1[1], 14.);
        assert_eq!(native_boxes(table)[0].1[3], 299.5);
        blitz_dom::with_webkit_27_metrics(|| {
            assert_eq!(native_boxes(table)[0].1[3], 306.296875);
        });
        assert_eq!(native_boxes(table)[0].1[3], 299.5);
        let article = native_boxes(&format!("<!doctype html>{border}"));
        assert_eq!(article[1].0, "article");
        assert_eq!(article[1].1[3], 1.5);
    });
}

#[test]
fn known_differences_name_real_elements() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/webkit-boxes");
    for (page, index, _, _) in KNOWN {
        let json = fs::read_to_string(dir.join(format!("{page}.webkit.json"))).unwrap();
        let boxes = webkit_boxes(&json);
        assert!(*index < boxes.len(), "{page} has no element #{index}");
    }
}
