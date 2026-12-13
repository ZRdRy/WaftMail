//! Runs the Rust sanitizer on every input the app's TypeScript sanitizer was run on in WebKit
//! and requires the same result.
//!
//! `node scripts/export-sanitized.mjs` (from `native/`) runs `sanitizeEmailHtml` from
//! `src/lib/emailSanitizer.ts` in Playwright's WebKit for every corpus mail
//! (`tests/browser/corpus.ts`), every fixture (`fixtures/mail/*.html`), the adversarial cases
//! (`fixtures/sanitize/adversarial.txt`) and the image style cases
//! (`fixtures/sanitize/img-styles.txt`), with remote images allowed and blocked, trackers
//! blocked and not, and with and without attachments for their `cid:` pictures. It writes
//! each run's input, options and result to `target/sanitize/cases.jsonl`.
//!
//! For each run this test compares, with no normalisation at all:
//! - the serialized HTML (`html`), byte for byte;
//! - the sanitized body's DOM, node by node (namespace, local name, prefix, every attribute
//!   with its namespace in order, text, comments, template content), so a serializer quirk
//!   cannot hide a tree difference and a tree quirk cannot hide behind the serializer;
//! - quirks mode, the counts and flags, and the error when the app's sanitizer throws.
//!
//! Independently of WebKit it checks security invariants on every Rust result (no forbidden
//! elements, no event handler attributes, no script URLs, link targets only http(s)/mailto).
//!
//! A second test checks the reader's path for a raw mail (sanitize, then `frame_document`)
//! against the frame documents `scripts/export-frames.mjs` writes to `target/frames`.
//!
//! The full report goes to `target/sanitize/report.txt`. Without `cases.jsonl` the test says
//! so and passes without comparing anything; set `WAFTMAIL_REQUIRE_SANITIZE_CASES=1` to make
//! that a failure.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use serde_json::{json, Value};
use waftmail_mail_html::sanitize::{clobber_names, sanitize_email_html_with_dom, DumpNode, InlineAttachment, SanitizeOptions};
use waftmail_mail_html::{frame_document, sanitize_email_html, FrameTheme};

fn native_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn dump_to_json(nodes: &[DumpNode]) -> Vec<Value> {
    nodes
        .iter()
        .map(|n| match n {
            DumpNode::Element { depth, ns, local, prefix, attrs } => {
                let attrs: Vec<Value> = attrs.iter().map(|(ns, name, value)| json!([ns, name, value])).collect();
                json!([depth, "e", ns, local, prefix, attrs])
            }
            DumpNode::Text { depth, data } => json!([depth, "t", data]),
            DumpNode::Comment { depth, data } => json!([depth, "c", data]),
            DumpNode::ProcessingInstruction { depth, target, data } => json!([depth, "p", target, data]),
            DumpNode::Content { depth } => json!([depth, "content"]),
        })
        .collect()
}

fn snippet(s: &str, at: usize) -> String {
    let start = s.char_indices().map(|(i, _)| i).rfind(|&i| i <= at.saturating_sub(60)).unwrap_or(0);
    let end = s.char_indices().map(|(i, _)| i).find(|&i| i >= at + 100).unwrap_or(s.len());
    format!("…{}…", &s[start..end])
}

fn first_difference(a: &str, b: &str) -> usize {
    a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()))
}

/// Security properties every sanitized result must have, whatever WebKit does.
fn security_violations(tree: &[Value]) -> Vec<String> {
    const DANGEROUS_ELEMENTS: &[&str] = &[
        "applet", "base", "button", "embed", "fencedframe", "form", "frame", "frameset", "iframe", "input", "link", "meta",
        "object", "portal", "script",
    ];
    const URL_ATTRIBUTES: &[&str] = &[
        "action", "background", "cite", "codebase", "data", "dynsrc", "formaction", "from", "href", "lowsrc", "poster", "src",
        "to", "values", "xlink:href",
    ];
    let mut out = Vec::new();
    for node in tree {
        if node[1] != "e" {
            continue;
        }
        let local = node[3].as_str().unwrap_or("");
        if DANGEROUS_ELEMENTS.contains(&local.to_ascii_lowercase().as_str()) {
            out.push(format!("element <{local}>"));
        }
        for attr in node[5].as_array().into_iter().flatten() {
            let name = attr[1].as_str().unwrap_or("").to_ascii_lowercase();
            let value = attr[2].as_str().unwrap_or("");
            let compact: String =
                value.chars().filter(|c| !c.is_ascii_whitespace() && !c.is_ascii_control()).collect::<String>().to_ascii_lowercase();
            if name.starts_with("on") {
                out.push(format!("<{local} {name}>"));
            }
            if matches!(name.as_str(), "srcdoc" | "formaction" | "action" | "ping") {
                out.push(format!("<{local} {name}>"));
            }
            if URL_ATTRIBUTES.contains(&name.as_str())
                && ["javascript:", "vbscript:", "livescript:", "data:text/html"].iter().any(|p| compact.starts_with(p))
            {
                out.push(format!("<{local} {name}={value:?}>"));
            }
            if (local == "a" || local == "area") && (name == "href" || name == "xlink:href") {
                out.push(format!("<{local} {name}> left on a link"));
            }
            // The reader follows `data-waftmail-link` on links only; the app leaves a mail's own
            // `data-waftmail-link` on other elements alone.
            if (local == "a" || local == "area")
                && name == "data-waftmail-link"
                && !["http://", "https://", "mailto:"].iter().any(|p| compact.starts_with(p))
            {
                out.push(format!("<{local} data-waftmail-link={value:?}>"));
            }
        }
    }
    out
}

#[derive(Default)]
struct Tally {
    runs: usize,
    passed: usize,
    known: usize,
}

/// Inputs on which the port is known to differ from WebKit, with the reason. A listed input
/// that starts matching fails the test too, so the list cannot go stale.
const KNOWN_DIFFERENCES: &[(&str, &str, &str)] = &[(
    "adversarial",
    "deep nesting",
    "WebKit's HTML parser never lets its stack of open elements grow past 512: an element that \
     would go deeper is attached to the current element's parent and the current element is \
     popped. html5ever keeps its stack private (TreeSink cannot pop it), so the port only \
     reproduces where the too-deep elements are attached; content after the closing tags of an \
     over-deep run (here `<p>after deep</p>` behind 558 nested divs) lands up to (depth - 510) \
     levels deeper than in WebKit. Same elements, attributes and text, and sanitized the same way.",
)];

#[test]
fn rust_sanitizer_matches_the_app_in_webkit() {
    let native = native_dir();
    let cases_path = native.join("target/sanitize/cases.jsonl");
    let Ok(cases) = std::fs::read_to_string(&cases_path) else {
        let message = format!("{} is missing: run `node scripts/export-sanitized.mjs` from native/ first", cases_path.display());
        if std::env::var_os("WAFTMAIL_REQUIRE_SANITIZE_CASES").is_some() {
            panic!("{message}");
        }
        eprintln!("NOT RUN: {message}");
        return;
    };
    let engine = std::fs::read_to_string(native.join("target/sanitize/engine.txt")).unwrap_or_default();

    let mut report = String::new();
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut differences: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut security: Vec<String> = Vec::new();
    let mut webkit_security = 0usize;
    let mut known_seen: Vec<String> = Vec::new();
    let mut stale: Vec<String> = Vec::new();

    for line in cases.lines().filter(|l| !l.trim().is_empty()) {
        let case: Value = serde_json::from_str(line).expect("cases.jsonl line");
        let source = case["source"].as_str().unwrap_or("?").to_owned();
        let label = format!(
            "{source} / {} [remote {}, trackers {}, attachments {}]",
            case["name"].as_str().unwrap_or("?"),
            if case["allowRemoteImages"].as_bool() == Some(true) { "allowed" } else { "blocked" },
            if case["blockTrackers"].as_bool() == Some(true) { "blocked" } else { "allowed" },
            if case["withAttachments"].as_bool() == Some(true) { "yes" } else { "no" },
        );
        let attachments: Vec<InlineAttachment> = case["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| InlineAttachment {
                content_id: a["contentId"].as_str().map(str::to_owned),
                preview_data_url: a["previewDataUrl"].as_str().map(str::to_owned),
            })
            .collect();
        let options = SanitizeOptions {
            allow_remote_images: case["allowRemoteImages"].as_bool().unwrap_or(false),
            block_trackers: case["blockTrackers"].as_bool().unwrap_or(false),
            attachments: &attachments,
        };
        let html = case["html"].as_str().unwrap_or("");
        let (result, tree, quirks) = sanitize_email_html_with_dom(html, &options);
        let expected = &case["expected"];

        let mut diffs: Vec<String> = Vec::new();
        if expected["ok"].as_bool() != Some(true) {
            let want = expected["error"].as_str().unwrap_or("");
            match result.error {
                Some(got) if got == want => {}
                Some(got) => diffs.push(format!("error: WebKit {want:?}, Rust {got:?}")),
                None => diffs.push(format!("error: WebKit threw {want:?}, Rust returned a result")),
            }
        } else {
            if let Some(err) = result.error {
                diffs.push(format!("error: Rust failed with {err:?}, WebKit returned a result"));
            }
            let want_html = expected["html"].as_str().unwrap_or("");
            if result.html != want_html {
                let at = first_difference(want_html, &result.html);
                diffs.push(format!(
                    "html differs at byte {at}:\n      WebKit {}\n      Rust   {}",
                    snippet(want_html, at),
                    snippet(&result.html, at)
                ));
            }
            let want_tree: Vec<Value> = expected["tree"].as_array().cloned().unwrap_or_default();
            let got_tree = tree.as_deref().map(dump_to_json).unwrap_or_default();
            if want_tree != got_tree {
                let at = want_tree.iter().zip(&got_tree).position(|(a, b)| a != b).unwrap_or(want_tree.len().min(got_tree.len()));
                diffs.push(format!(
                    "DOM differs at node {at} of {} (Rust {}):\n      WebKit {}\n      Rust   {}",
                    want_tree.len(),
                    got_tree.len(),
                    want_tree.get(at).map_or("(none)".to_owned(), |v| v.to_string()),
                    got_tree.get(at).map_or("(none)".to_owned(), |v| v.to_string()),
                ));
            }
            if expected["quirks"].as_bool() != Some(quirks) {
                diffs.push(format!("quirks mode: WebKit {}, Rust {quirks}", expected["quirks"]));
            }
            for (key, got) in [
                ("blockedImageCount", json!(result.blocked_image_count)),
                ("blockedTrackerCount", json!(result.blocked_tracker_count)),
                ("blockedTrackerVendors", json!(result.blocked_tracker_vendors)),
                ("hasQuotes", json!(result.has_quotes)),
                ("declaresDarkScheme", json!(result.declares_dark_scheme)),
            ] {
                if expected[key] != got {
                    diffs.push(format!("{key}: WebKit {}, Rust {got}", expected[key]));
                }
            }
            if !security_violations(&want_tree).is_empty() {
                webkit_security += 1;
            }
        }
        if let Some(tree) = &tree {
            for violation in security_violations(&dump_to_json(tree)) {
                security.push(format!("{label}: {violation}"));
            }
        }

        let name = case["name"].as_str().unwrap_or("");
        let known = KNOWN_DIFFERENCES.iter().any(|(s, n, _)| *s == source && *n == name);
        let tally = tallies.entry(source.clone()).or_default();
        tally.runs += 1;
        match (diffs.is_empty(), known) {
            (true, false) => tally.passed += 1,
            (false, true) => {
                tally.known += 1;
                known_seen.push(format!("  {label}\n    {}", diffs.join("\n    ")));
            }
            (true, true) => stale.push(label),
            (false, false) => differences.entry(source).or_default().push(format!("  {label}\n    {}", diffs.join("\n    "))),
        }
    }

    // The copies the port carries of data the app or the engine owns.
    let mut copies: Vec<String> = Vec::new();
    let app_rules = native.join("../src/lib/trackerRules.json");
    let ours = native.join("crates/mail-html/src/sanitize/trackerRules.json");
    match (std::fs::read(&app_rules), std::fs::read(&ours)) {
        (Ok(a), Ok(b)) if a == b => {}
        (Ok(_), Ok(_)) => copies.push("src/sanitize/trackerRules.json differs from src/lib/trackerRules.json".to_owned()),
        _ => copies.push("could not read both copies of trackerRules.json".to_owned()),
    }
    if let Ok(text) = std::fs::read_to_string(native.join("target/sanitize/clobber-names.json")) {
        let names: Value = serde_json::from_str(&text).expect("clobber-names.json");
        let mut engine_names: Vec<&str> =
            ["document", "form"].iter().flat_map(|k| names[*k].as_array().into_iter().flatten().filter_map(Value::as_str)).collect();
        engine_names.sort_unstable();
        engine_names.dedup();
        if engine_names != clobber_names() {
            copies.push(format!(
                "clobber names: engine has {}, the port {} (missing {:?}, extra {:?})",
                engine_names.len(),
                clobber_names().len(),
                engine_names.iter().filter(|n| !clobber_names().contains(n)).collect::<Vec<_>>(),
                clobber_names().iter().filter(|n| !engine_names.contains(n)).collect::<Vec<_>>()
            ));
        }
    }

    let total: usize = tallies.values().map(|t| t.runs).sum();
    let passed: usize = tallies.values().map(|t| t.passed).sum();
    let known: usize = tallies.values().map(|t| t.known).sum();
    let unexpected = total - passed - known - stale.len();
    writeln!(report, "Rust sanitizer vs sanitizeEmailHtml in {}", engine.trim()).unwrap();
    writeln!(report, "{passed}/{total} runs identical (HTML byte for byte, DOM node for node, counts and flags)").unwrap();
    writeln!(report, "{known} runs differ for a known reason, {unexpected} differ unexpectedly").unwrap();
    for (source, t) in &tallies {
        writeln!(report, "  {source}: {}/{} identical, {} known differences", t.passed, t.runs, t.known).unwrap();
    }
    writeln!(report, "security invariant violations in Rust output: {}", security.len()).unwrap();
    writeln!(report, "WebKit results that themselves fail the invariants: {webkit_security}").unwrap();
    for s in &security {
        writeln!(report, "  {s}").unwrap();
    }
    for c in &copies {
        writeln!(report, "copy check: {c}").unwrap();
    }
    for s in &stale {
        writeln!(report, "listed as a known difference but now identical (remove it from KNOWN_DIFFERENCES): {s}").unwrap();
    }
    if !known_seen.is_empty() {
        writeln!(report, "\nknown differences:").unwrap();
        for (source, name, why) in KNOWN_DIFFERENCES {
            writeln!(report, "  {source} / {name}: {why}").unwrap();
        }
        for k in &known_seen {
            writeln!(report, "{k}").unwrap();
        }
    }
    for (source, list) in &differences {
        writeln!(report, "\n{source}: {} differing runs", list.len()).unwrap();
        for d in list {
            writeln!(report, "{d}").unwrap();
        }
    }
    let report_path = native.join("target/sanitize/report.txt");
    std::fs::write(&report_path, &report).expect("write report");
    let head: String = report.lines().take(60).collect::<Vec<_>>().join("\n");
    println!("{head}\n(full report: {})", report_path.display());

    assert!(security.is_empty(), "security invariants violated:\n{}", security.join("\n"));
    assert!(copies.is_empty(), "{}", copies.join("\n"));
    assert!(stale.is_empty(), "known differences that no longer differ: {stale:?}");
    assert_eq!(unexpected, 0, "{unexpected} runs differ from WebKit; see {}", report_path.display());
}

/// The reader's path for a raw mail (`sanitize_email_html`, then `frame_document`, as
/// `apps/reader-prototype` does) must give the frame documents `scripts/export-frames.mjs`
/// builds with the app's own sanitizer and `SandboxedEmailFrame` template, byte for byte, for
/// every fixture in the light and paper themes (the dark theme also needs the dark-mode
/// transform, which is not ported). Those frames are what `scripts/compare.sh` renders.
#[test]
fn reader_frames_match_the_exported_frames() {
    // export-frames.mjs gives every `cid:` of a fixture this picture as an inline attachment.
    const INLINE_PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAYAAAAGCAYAAADgzO9IAAAAHElEQVR42mNk+M9Qz0AEYBxVSF+FjKMKBqVCAAOgDQkhFzWQAAAAAElFTkSuQmCC";
    let native = native_dir();
    let frames = native.join("target/frames");
    if !frames.is_dir() {
        let message = format!("{} is missing: run `node scripts/export-frames.mjs` from native/ first", frames.display());
        if std::env::var_os("WAFTMAIL_REQUIRE_SANITIZE_CASES").is_some() {
            panic!("{message}");
        }
        eprintln!("NOT RUN: {message}");
        return;
    }
    let slug = |name: &str| {
        let mut out = String::new();
        for c in name.to_lowercase().chars() {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                out.push(c);
            } else if !out.ends_with('-') {
                out.push('-');
            }
        }
        out.trim_matches('-').to_owned()
    };
    let cid = regex::Regex::new(r#"(?i)cid:([^"'\s)>]+)"#).unwrap();
    let mut fixtures: Vec<PathBuf> = std::fs::read_dir(native.join("fixtures/mail"))
        .expect("fixtures/mail")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "html"))
        .collect();
    fixtures.sort();
    let (mut compared, mut failures) = (0usize, Vec::new());
    for path in &fixtures {
        let raw = std::fs::read_to_string(path).expect("fixture");
        let stem = path.file_stem().unwrap().to_string_lossy();
        let mut cids: Vec<&str> = Vec::new();
        for m in cid.captures_iter(&raw) {
            let id = m.get(1).unwrap().as_str();
            if !cids.contains(&id) {
                cids.push(id);
            }
        }
        let attachments: Vec<InlineAttachment> = cids
            .iter()
            .map(|id| InlineAttachment { content_id: Some(format!("<{id}>")), preview_data_url: Some(INLINE_PNG.to_owned()) })
            .collect();
        let options = SanitizeOptions { allow_remote_images: false, block_trackers: true, attachments: &attachments };
        let sanitized = sanitize_email_html(&raw, &options);
        for (theme, name) in [(FrameTheme::Light, "light"), (FrameTheme::DarkPaper, "paper")] {
            let file = frames.join(format!("{}.{name}.html", slug(&format!("fixture {stem}"))));
            let Ok(expected) = std::fs::read_to_string(&file) else {
                failures.push(format!("{}: missing", file.display()));
                continue;
            };
            compared += 1;
            let actual = frame_document(&sanitized.html, theme, 1.0, false);
            if actual != expected {
                let at = actual.bytes().zip(expected.bytes()).position(|(a, b)| a != b).unwrap_or(actual.len().min(expected.len()));
                failures.push(format!(
                    "{stem} ({name}) differs at byte {at}:\n  app    {}\n  native {}",
                    snippet(&expected, at),
                    snippet(&actual, at)
                ));
            }
        }
    }
    eprintln!("reader frames: {}/{compared} identical to target/frames", compared - failures.len().min(compared));
    assert!(compared > 0, "no fixture frames compared");
    assert!(failures.is_empty(), "{} reader frames differ:\n{}", failures.len(), failures.join("\n"));
}
