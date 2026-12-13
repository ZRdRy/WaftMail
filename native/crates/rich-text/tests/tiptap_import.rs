//! HTML import/export against the real TipTap 3.35.1 (fixtures recorded in WebKit by
//! `node native/crates/rich-text/tests/tiptap/run.mjs`).

use std::path::PathBuf;

use serde_json::Value;
use waftmail_rich_text::{parse_html, to_html, to_text};

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/tiptap").join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn compare(file: &str) -> (usize, usize, Vec<String>) {
    let data = fixture(file);
    let cases = data["cases"].as_array().unwrap();
    let mut ok = 0;
    let mut failures = Vec::new();
    for case in cases {
        let input = case["input"].as_str().unwrap();
        let doc = parse_html(input);
        let html = to_html(&doc);
        let text = to_text(&doc);
        let want_html = case["html"].as_str().unwrap();
        let want_text = case["text"].as_str().unwrap();
        let again = to_html(&parse_html(&html));
        if html == want_html && text == want_text {
            ok += 1;
        } else {
            failures.push(format!(
                "{}\n  input: {:?}\n  want:  {:?}\n  got:   {:?}\n  text want {:?}\n  text got  {:?}\n  reimport {:?}",
                case["name"].as_str().unwrap(),
                input,
                want_html,
                html,
                want_text,
                text,
                again
            ));
        }
    }
    (ok, cases.len(), failures)
}

#[test]
fn import_export_matches_tiptap_in_webkit() {
    let (ok, total, failures) = compare("import_expected.webkit.json");
    eprintln!("TipTap import/export (WebKit): {ok}/{total} cases identical");
    for f in failures.iter().take(40) {
        eprintln!("{f}");
    }
    assert_eq!(ok, total, "{} cases differ", total - ok);
}

#[test]
fn import_export_matches_tiptap_in_chromium() {
    let (ok, total, _) = compare("import_expected.chromium.json");
    eprintln!("TipTap import/export (Chromium): {ok}/{total} cases identical");
    assert_eq!(ok, total);
}
