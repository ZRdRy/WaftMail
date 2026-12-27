//! Compares the Rust port of the WebView reader's dark mode (`waftmail_mail_html::dark`) with the
//! TypeScript (`src/lib/darkFormatter.ts`) running in WebKit.
//!
//! `node scripts/export-dark.mjs` (from `native/`) sanitizes every corpus mail
//! (`tests/browser/corpus.ts`), fixture (`fixtures/mail/*.html`) and colour case
//! (`fixtures/dark/colors.txt`) with the app's sanitizer, runs layer 1
//! (`transformHtmlForDarkMode`) on it, loads the dark reader document in a 716 px wide iframe
//! and records every element's computed colours before and after layer 2
//! (`applyDarkLuminanceInversion`). It writes `target/dark/cases.jsonl`.
//!
//! - Layer 1: the Rust output must equal WebKit's byte for byte (or both must throw).
//! - The reader document: `frame_document` around the mail from the Rust sanitizer and layer 1
//!   must equal the document WebKit loaded, byte for byte.
//! - Layer 2: the native document (`MailDocument` with `apply_dark_luminance_inversion`, laid
//!   out 716 px wide) must give `<body>` and every element in it the same computed `color`,
//!   `background-color` and border colours as WebKit after its layer 2. Colours are compared
//!   as WebKit writes them (8-bit channels and alpha; see `webkit_color_string`). The same
//!   comparison before layer 2 tells cascade differences (Stylo against WebKit) apart from
//!   differences of layer 2 itself.
//!
//! Layer 1 and the reader documents must match everywhere; the colours after layer 2 must match
//! for every mail but those listed in `KNOWN_AFTER` (causes in Stylo, outside this crate),
//! which must differ by exactly the listed number of properties.
//!
//! The reports go to `target/dark/report-layer1.txt` and `report-layer2.txt`. Without `cases.jsonl` the tests say so and
//! pass without comparing anything; set `WAFTMAIL_REQUIRE_DARK_CASES=1` to make that a failure.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;
use waftmail_mail_html::dark::{transform_html_for_dark_mode, try_transform_html_for_dark_mode, webkit_color_string};
use waftmail_mail_html::{
    frame_document, sanitize_email_html, Appearance, FrameTheme, InlineAttachment, MailDocument, MailDocumentOptions, ResourcePolicy,
    SanitizeOptions,
};

fn native_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load_cases() -> Option<Vec<Value>> {
    let path = native_dir().join("target/dark/cases.jsonl");
    match std::fs::read_to_string(&path) {
        Ok(text) => Some(text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).expect("cases.jsonl line")).collect()),
        Err(_) => {
            let message = format!("{} is missing: run `node scripts/export-dark.mjs` from native/ first", path.display());
            if std::env::var_os("WAFTMAIL_REQUIRE_DARK_CASES").is_some() {
                panic!("{message}");
            }
            eprintln!("NOT RUN: {message}");
            None
        }
    }
}

fn snippet(s: &str, at: usize) -> String {
    let start = s.char_indices().map(|(i, _)| i).rfind(|&i| i <= at.saturating_sub(80)).unwrap_or(0);
    let end = s.char_indices().map(|(i, _)| i).find(|&i| i >= at + 120).unwrap_or(s.len());
    format!("…{}…", &s[start..end])
}

fn first_difference(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()))
}

fn attachments(case: &Value) -> Vec<InlineAttachment> {
    case["attachments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| InlineAttachment {
            content_id: a["contentId"].as_str().map(str::to_owned),
            preview_data_url: a["previewDataUrl"].as_str().map(str::to_owned),
        })
        .collect()
}

fn reader_options() -> MailDocumentOptions {
    MailDocumentOptions {
        appearance: Appearance::Dark,
        policy: ResourcePolicy::default(),
        fetcher: None,
        on_resource: Arc::new(|| {}),
    }
}

#[derive(Default)]
struct Tally {
    runs: usize,
    same: usize,
}

#[test]
fn layer1_matches_webkit() {
    let Some(cases) = load_cases() else { return };
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut failures = Vec::new();
    for case in &cases {
        let source = case["source"].as_str().unwrap_or("?");
        let name = case["name"].as_str().unwrap_or("?");
        for run in case["layer1"].as_array().into_iter().flatten() {
            let input = run["html"].as_str().unwrap_or("");
            let declares = run["declaresDarkScheme"].as_bool().unwrap_or(false);
            let label = format!("{source} / {name} [{}, declares dark {}]", run["input"].as_str().unwrap_or("?"), declares);
            let expected = &run["expected"];
            let actual = try_transform_html_for_dark_mode(input, declares);
            let tally = tallies.entry(source.to_owned()).or_default();
            tally.runs += 1;
            let problem = match (expected["ok"].as_bool() == Some(true), &actual) {
                (true, Ok(html)) => {
                    let want = expected["html"].as_str().unwrap_or("");
                    (html != want).then(|| {
                        let at = first_difference(want, html);
                        format!("html differs at byte {at}:\n    WebKit {}\n    Rust   {}", snippet(want, at), snippet(html, at))
                    })
                }
                (false, Err(_)) => None,
                (true, Err(e)) => Some(format!("Rust threw ({e}), WebKit did not")),
                (false, Ok(_)) => Some(format!("WebKit threw ({}), Rust did not", expected["error"])),
            };
            match problem {
                None => tally.same += 1,
                Some(p) => failures.push(format!("{label}: {p}")),
            }
        }
    }
    let total: usize = tallies.values().map(|t| t.runs).sum();
    let same: usize = tallies.values().map(|t| t.same).sum();
    let mut report = format!("layer 1: {same}/{total} runs identical (HTML byte for byte, or both threw)\n");
    for (source, t) in &tallies {
        let _ = writeln!(report, "  {source}: {}/{}", t.same, t.runs);
    }
    for f in &failures {
        let _ = writeln!(report, "  {f}");
    }
    let _ = std::fs::write(native_dir().join("target/dark/report-layer1.txt"), &report);
    eprintln!("{report}");
    assert!(total > 0);
    assert!(failures.is_empty(), "{} layer-1 runs differ", failures.len());
}

const PROPS: [&str; 6] = ["color", "background-color", "border-top-color", "border-right-color", "border-bottom-color", "border-left-color"];

/// Element colours compared one by one: (elements, properties compared, differing
/// properties as "index tag property: WebKit vs native").
fn compare_colours(expected: &Value, actual: &[(String, [String; 6])]) -> (usize, usize, Vec<String>) {
    let want: Vec<&Vec<Value>> = expected.as_array().into_iter().flatten().filter_map(|e| e.as_array()).collect();
    let mut diffs = Vec::new();
    let mut compared = 0;
    if want.len() != actual.len() {
        diffs.push(format!("element count: WebKit {}, native {}", want.len(), actual.len()));
    }
    for (i, (w, (tag, values))) in want.iter().zip(actual).enumerate() {
        let wtag = w.first().and_then(|v| v.as_str()).unwrap_or("");
        if wtag != tag {
            diffs.push(format!("#{i}: element <{wtag}> in WebKit, <{tag}> natively; stopping"));
            break;
        }
        for (k, prop) in PROPS.iter().enumerate() {
            compared += 1;
            let wv = webkit_color_string(w.get(k + 1).and_then(|v| v.as_str()).unwrap_or(""));
            if wv != values[k] {
                diffs.push(format!("#{i} <{tag}> {prop}: WebKit {wv}, native {}", values[k]));
            }
        }
    }
    (want.len().min(actual.len()), compared, diffs)
}

#[test]
fn layer2_matches_webkit() {
    let Some(cases) = load_cases() else { return };
    let mut report = String::new();
    let mut frame_failures = Vec::new();
    // Per source: mails, mails identical after, properties compared/differing after and before.
    let mut tallies: BTreeMap<String, [usize; 6]> = BTreeMap::new();
    let mut details = String::new();
    let mut unexpected = Vec::new();
    for case in &cases {
        let Some(layer2) = case.get("layer2").filter(|v| !v.is_null()) else { continue };
        let source = case["source"].as_str().unwrap_or("?").to_owned();
        let name = case["name"].as_str().unwrap_or("?");
        let raw = case["raw"].as_str().unwrap_or("");
        let attachments = attachments(case);
        let sanitized = sanitize_email_html(raw, &SanitizeOptions { allow_remote_images: false, block_trackers: true, attachments: &attachments });
        let dark = transform_html_for_dark_mode(&sanitized.html, sanitized.declares_dark_scheme);
        let frame = frame_document(&dark, FrameTheme::DarkDimmed, 1.0, false);
        let want_frame = layer2["frame"].as_str().unwrap_or("");
        if frame != want_frame {
            let at = first_difference(want_frame, &frame);
            frame_failures.push(format!("{source} / {name}: frame differs at byte {at}:\n    WebKit {}\n    Rust   {}", snippet(want_frame, at), snippet(&frame, at)));
        }

        let mut before = MailDocument::new(&frame, reader_options());
        before.layout(716.0);
        let (_, compared_before, diffs_before) = compare_colours(&layer2["before"], &before.element_colors());

        let mut after = MailDocument::new(&frame, reader_options());
        after.apply_dark_luminance_inversion(sanitized.declares_dark_scheme);
        after.layout(716.0);
        let (_, compared_after, diffs_after) = compare_colours(&layer2["after"], &after.element_colors());

        let t = tallies.entry(source.clone()).or_default();
        t[0] += 1;
        t[1] += diffs_after.is_empty() as usize;
        t[2] += compared_after;
        t[3] += diffs_after.len();
        t[4] += compared_before;
        t[5] += diffs_before.len();
        let known = KNOWN_AFTER.iter().find(|k| k.0 == source && k.1 == name);
        let expected = known.map_or(0, |k| k.2);
        if diffs_after.len() != expected {
            unexpected.push(format!("{source} / {name}: {} properties differ after layer 2, {expected} expected", diffs_after.len()));
        }
        if !diffs_after.is_empty() || !diffs_before.is_empty() {
            let _ = writeln!(details, "{source} / {name}: {} differing after layer 2, {} before", diffs_after.len(), diffs_before.len());
            if let Some(k) = known {
                let _ = writeln!(details, "    known: {}", k.3);
            }
            for d in diffs_after.iter().take(40) {
                let _ = writeln!(details, "    after:  {d}");
            }
            for d in diffs_before.iter().take(20) {
                let _ = writeln!(details, "    before: {d}");
            }
        }
    }
    let _ = writeln!(report, "layer 2 (computed colour, background colour and border colours of <body> and every element in it, 716 px wide):");
    for (source, t) in &tallies {
        let _ = writeln!(
            report,
            "  {source}: {}/{} mails identical after layer 2; properties differing after {}/{}, before layer 2 {}/{}",
            t[1], t[0], t[3], t[2], t[5], t[4]
        );
    }
    let _ = writeln!(report, "reader documents identical to WebKit's: {} differ", frame_failures.len());
    for f in &frame_failures {
        let _ = writeln!(report, "  {f}");
    }
    report.push_str(&details);
    let _ = std::fs::write(native_dir().join("target/dark/report-layer2.txt"), &report);
    eprintln!("{}", report.lines().take(12).collect::<Vec<_>>().join("\n"));
    assert!(!tallies.is_empty());
    assert!(frame_failures.is_empty(), "{} reader documents differ", frame_failures.len());
    assert!(unexpected.is_empty(), "colours after layer 2 (see target/dark/report-layer2.txt):\n{}", unexpected.join("\n"));
}

/// Mails whose colours after layer 2 differ from WebKit's for a known reason outside this crate,
/// with how many properties differ. Every other mail must match exactly.
const KNOWN_AFTER: &[(&str, &str, usize, &str)] = &[
    (
        "corpus",
        "svg and oddities",
        1,
        "`color: initial` is black in Stylo; WebKit's initial colour is CanvasText, white in a dark scheme (layer 2 then lifts Stylo's black)",
    ),
    ("colors", "system colours", 1, "Stylo's dark-scheme `WindowText` is rgb(232, 232, 232); WebKit's on macOS is white"),
];
