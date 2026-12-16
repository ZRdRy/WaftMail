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
    measured_boxes(html, false)
}

fn measured_boxes(html: &str, measure_breaks: bool) -> Boxes {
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
    if measure_breaks {
        let starts = doc.inline_line_starts(&[44, 51, 52]);
        eprintln!("Native break-all UTF-16 line starts: {starts:?}");
        if let Some(path) = std::env::var_os("WAFT_BOX_SUMMARY") {
            let report = std::path::PathBuf::from(path).with_extension("native-lines.json");
            fs::write(report, serde_json::to_vec(&starts).unwrap()).expect("write synthetic line offsets");
        }
    }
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
    compare_with_indices(page, tolerance, webkit, native, |_| {})
}

fn compare_with_indices(
    page: &str,
    tolerance: f64,
    webkit: &Boxes,
    native: &Boxes,
    mut record: impl FnMut(usize),
) -> Vec<String> {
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
            record(index);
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
    let mut counts = std::collections::BTreeMap::new();
    for path in &pages {
        let page = path.file_stem().unwrap().to_str().unwrap();
        let html = fs::read_to_string(path).unwrap();
        let json = fs::read_to_string(recorded.as_ref().unwrap_or(&dir).join(format!("{page}.webkit.json")))
            .unwrap_or_else(|_| panic!("{page}.webkit.json: run scripts/record-webkit-boxes.sh {page}"));
        let native = if recorded.is_some() {
            measured_boxes(&html, page == "break-all")
        } else {
            blitz_dom::with_webkit_27_metrics(|| native_boxes(&html))
        };
        let differences = compare(page, page_tolerance(&html), &webkit_boxes(&json), &native);
        counts.insert(page, differences.len());
        failures.extend(differences);
    }
    // Save counts even when the assertion fails. No message text, paths or raw logs.
    if let Some(path) = std::env::var_os("WAFT_BOX_SUMMARY") {
        fs::write(path, serde_json::to_vec(&counts).unwrap()).expect("write WebKit comparison counts");
    }
    assert!(failures.is_empty(), "layout differs from WebKit:\n{}", failures.join("\n"));
}

/// Separate a change in WebKit itself from a same-host layout error. Do not
/// replace the checked-in reference or waive any failures of the fixed test.
/// Restrict the recording to the three font pages that differ across systems.
#[cfg(feature = "webkit-font-diagnostics")]
#[test]
fn reader_font_geometry_on_this_host() {
    use std::collections::BTreeSet;
    use std::process::Command;

    const PAGES: [&str; 3] = ["font-matching", "system-font-cjk-symbols", "system-font-fallbacks"];
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixed_dir = root.join("tests/webkit-boxes");
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let scratch;
    let live_dir = match std::env::var_os("WAFT_WEBKIT_BOX_DIR") {
        Some(dir) => std::path::PathBuf::from(dir),
        None => {
            // The regular live suite has already captured these pages. A
            // targeted invocation instead records only the font subset.
            let dir = std::env::temp_dir().join(format!("waft-font-boxes-{}", std::process::id()));
            fs::create_dir(&dir).expect("new font measurement directory");
            scratch = Scratch(dir.clone());
            let status = Command::new("bash")
                .arg(root.join("../../scripts/record-webkit-boxes.sh"))
                .args(PAGES)
                .env("WAFT_WEBKIT_BOX_DIR", &dir)
                .status()
                .expect("record WebKit font pages");
            assert!(status.success(), "WebKit font recording failed: {status}");
            scratch.0.clone()
        }
    };
    assert_ne!(fixed_dir.canonicalize().unwrap(), live_dir.canonicalize().unwrap(), "expected a fresh WKWebView recording");

    let mut summary = std::collections::BTreeMap::new();
    let mut failures = Vec::new();
    for page in PAGES {
        let html = fs::read_to_string(fixed_dir.join(format!("{page}.html"))).unwrap();
        let tolerance = page_tolerance(&html);
        let read = |dir: &Path| webkit_boxes(&fs::read_to_string(dir.join(format!("{page}.webkit.json"))).unwrap());
        let fixed = read(&fixed_dir);
        let webkit = read(&live_dir);
        let native = native_boxes(&html);
        // An index only identifies the same element after checking the
        // count and tag order. A missing element cannot be attributed to a font.
        let differences = |reference: &Boxes, actual: &Boxes| {
            assert_eq!(reference.len(), actual.len(), "{page}: different element counts");
            assert!(reference.iter().zip(actual).all(|(a, b)| a.0 == b.0), "{page}: different element order");
            let mut indices = BTreeSet::new();
            let errors = compare_with_indices(page, tolerance, reference, actual, |i| {
                indices.insert(i);
            });
            (indices, errors)
        };
        let (live, live_diff) = differences(&webkit, &native);
        // Compare both engines as they actually ran on this machine to
        // the fixed reference. No font or line metric override is active.
        let (changes, _) = differences(&fixed, &webkit);
        let (fixed_diff, _) = differences(&fixed, &native);
        let overlap = changes.intersection(&fixed_diff).count();
        let width_changes = fixed.iter().zip(&webkit)
            .filter(|((tag, a), (other, b))| tag == other && !SKIP.contains(&tag.as_str()) && (a[2] - b[2]).abs() > tolerance)
            .count();
        summary.insert(page, serde_json::json!({
            "boxes": webkit.len(),
            "native_live_vs_fixed": fixed_diff.len(),
            "webkit_live_vs_fixed": changes.len(),
            "webkit_width_changes": width_changes,
            "native_live_vs_webkit_live": live.len(),
            "same_element_overlap": overlap,
            "native_only": fixed_diff.len() - overlap,
            "webkit_only": changes.len() - overlap,
            "overlap_with_live_error": changes.intersection(&fixed_diff).filter(|i| live.contains(*i)).count(),
        }));
        failures.extend(live_diff);
    }
    let report = serde_json::to_string(&summary).unwrap();
    eprintln!("Reader font geometry: {report}");
    if let Some(path) = std::env::var_os("WAFT_FONT_SUMMARY") {
        fs::write(path, report).expect("write font geometry counts");
    }
    assert!(failures.is_empty(), "font layout differs from this host's WebKit:\n{}", failures.join("\n"));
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

/// Selected positions from the macOS 26.7.3 WKWebView on run 49382411807.
/// Test this policy even on the newer host. The full live comparison above
/// stays independent and checks every visible element on the actual runner.
#[test]
fn macos_26_wraps_quotes_and_positions_list_markers_and_ruby() {
    blitz_dom::with_webkit_26_metrics(|| {
        let mut failures = Vec::new();
        for (name, html, measurements) in [
            ("quotes", include_str!("webkit-boxes/line-breaks.html"),
                &[(1618, 22.0), (1626, 22.0), (1636, 22.0), (1692, 19.0)][..]),
            ("markers", include_str!("webkit-boxes/list-marker-hosts.html"),
                &[(109, 74.0), (116, 54.0), (230, 98.5), (242, 78.5), (350, 30.0), (372, 24.0), (429, 24.0)][..]),
            ("ruby", include_str!("webkit-boxes/ruby.html"),
                &[(1, 76.0), (6, 10.0), (15, 10.0), (28, 72.5), (40, 10.0), (61, 16.0)][..]),
        ] {
            let boxes = native_boxes(html);
            for &(index, height) in measurements {
                let actual = boxes[index].1[3];
                if (actual - height).abs() > 0.05 {
                    failures.push(format!("{name} #{index} {actual} instead of {height}"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join(", "));
    });
}

// macOS 26.7.3, list-marker-hosts #434, #436 and #437. The empty
// paragraph stays at the top of the item, the next one starts 1em below.
#[test]
fn macos_26_empty_split_block_keeps_margin_before_the_next_paragraph() {
    blitz_dom::with_webkit_26_metrics(|| {
        let boxes = native_boxes(include_str!("webkit-boxes/list-marker-hosts.html"));
        let item = boxes[434].1;
        let empty = boxes[436].1;
        let text = boxes[437].1;
        assert_eq!(empty[1], item[1]);
        assert_eq!(empty[3], 0.0);
        assert_eq!(text[1] - empty[1], 14.5);
        assert_eq!(item[3], 38.5);
    });
}

#[test]
fn fixed_percentage_columns_include_padding_and_borders() {
    // Both readers lay the tracks out inside the 400px table. With 2px
    // spacing there are four gaps, including the outer two.
    for (widths, gap, expected) in [
        (["30%", "40%", "30%"], 0, [120., 160., 120.]),
        (["30%", "40%", ""], 0, [120., 160., 120.]),
        (["20%", "30%", "20%"], 2, [112., 168., 112.]),
        (["60%", "60%", "30%"], 0, [160., 160., 80.]),
    ] {
        let [left, middle, right] = widths;
        let html = format!(r#"<!doctype html><body style="margin:0">
            <table style="border-spacing:{gap}px;table-layout:fixed;width:400px"><tr>
            <td width="{left}" style="padding:0">x</td>
            <td width="{middle}" style="border:2px solid;padding:0 5px">x</td>
            <td width="{right}" style="padding:0">x</td></tr></table>"#);
        let cells: Vec<_> = native_boxes(&html).into_iter().filter(|b| b.0 == "td").collect();
        assert_eq!(cells.len(), 3);
        let mut x = f64::from(gap);
        for ((_, rect), width) in cells.iter().zip(expected) {
            assert!((rect[0] - x).abs() <= 0.02 && (rect[2] - width).abs() <= 0.02,
                "{widths:?}: expected x={x}, width={width}, got {rect:?}");
            x += width + f64::from(gap);
        }
    }
}

// WebKit 21624 gives the same total advance in either order for the
// closing quote and the letter. The opening quote still kerns with the
// following letter. Compare relative widths so the font can differ by OS.
#[test]
fn macos_26_separates_a_closing_double_quote_from_a_latin_word() {
    blitz_dom::with_webkit_26_metrics(|| {
        let boxes = native_boxes(include_str!("webkit-boxes/system-font-cjk-symbols.html"));
        for closing in [32, 160] {
            let preceding = boxes[closing + 1].1[2];
            let following = boxes[closing + 2].1[2];
            assert!((preceding - following).abs() < 0.05, "closing quote #{closing}");
        }
        // English uses the system font even on hosts with a CJK symbol fallback.
        assert!(boxes[156].1[2] < boxes[162].1[2]);
    });
}

// WebKit 21624, macOS 26.7.3, run 49463926938. A Latin letter can
// occupy a line by itself if the following punctuation cannot fit.
// Check both min-content and the less constrained 23px column.
#[test]
fn macos_26_break_all_splits_overflowing_punctuation_in_wide_text() {
    blitz_dom::with_webkit_26_metrics(|| {
        let boxes = native_boxes(include_str!("webkit-boxes/break-all.html"));
        for (index, width, height) in [(44, 16., 378.), (51, 16., 312.), (52, 23., 222.)] {
            let rect = boxes[index].1;
            assert_eq!((rect[2], rect[3]), (width, height), "break-all #{index}");
        }
    });
}
