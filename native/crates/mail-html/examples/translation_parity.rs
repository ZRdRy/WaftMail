//! Compares the native translation of every exported reader frame with what the WebView reader
//! does with it (recorded by `native/scripts/export-translation.mjs`): the paragraphs sent, the
//! body's text once a stand-in translator's answers are in, and the original coming back.
//!
//! Usage: translation_parity <frames dir> <webkit dir>   (see scripts/compare-translation.sh)

use std::{fs, path::Path, sync::Arc};

use waftmail_mail_html::{pseudo_translate, Appearance, MailDocument, MailDocumentOptions, ResourcePolicy};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let frames = Path::new(&args[1]);
    let webkit = Path::new(&args[2]);
    let mut entries: Vec<_> = fs::read_dir(webkit).unwrap().filter_map(|e| e.ok()).map(|e| e.path()).collect();
    entries.sort();
    let (mut frames_seen, mut same_segments, mut same_text, mut restored, mut webkit_restored, mut segments) = (0, 0, 0, 0, 0, 0);
    let mut failures = Vec::new();
    for path in entries {
        let slug = path.file_stem().unwrap().to_string_lossy().to_string();
        let recorded: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        let html = fs::read_to_string(frames.join(format!("{slug}.light.html"))).unwrap();
        let options = MailDocumentOptions {
            appearance: Appearance::Light,
            policy: ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        };
        let mut doc = MailDocument::new(&html, options);
        let before = doc.layout(716.0);
        let fingerprint = doc.body_fingerprint();
        frames_seen += 1;

        let target = recorded["target"].as_str().unwrap();
        let expected: Vec<String> =
            recorded["segments"].as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect();
        let got = doc.begin_translation(target);
        segments += expected.len();
        if got == expected {
            same_segments += 1;
        } else {
            let first = got.iter().zip(&expected).position(|(a, b)| a != b).unwrap_or(got.len().min(expected.len()));
            failures.push(format!(
                "{slug}: {} segments, WebKit {}; first difference at {first}:\n  native {:?}\n  webkit {:?}",
                got.len(),
                expected.len(),
                got.get(first),
                expected.get(first)
            ));
        }
        for (i, segment) in got.iter().enumerate() {
            doc.apply_translation(i, &pseudo_translate(segment));
        }
        let translated = doc.layout(716.0);
        let text = doc.body_text_content();
        if text == recorded["translatedText"].as_str().unwrap() {
            same_text += 1;
        } else if got == expected {
            failures.push(format!("{slug}: translated text differs"));
        }
        doc.restore_translation();
        let after = doc.layout(716.0);
        if doc.body_fingerprint() == fingerprint && after == before {
            restored += 1;
        } else {
            failures.push(format!("{slug}: the original did not come back exactly"));
        }
        if recorded["restoredSame"].as_bool() == Some(true) {
            webkit_restored += 1;
        }
        println!(
            "{slug:52} segments {:>4} height {:>7.0} -> {:>7.0} -> {:>7.0}",
            got.len(),
            before.frame_height,
            translated.frame_height,
            after.frame_height
        );
    }
    for failure in &failures {
        println!("DIFF {failure}");
    }
    println!(
        "frames {frames_seen}, segments {segments}: same paragraphs {same_segments}/{frames_seen}, same translated text {same_text}/{frames_seen}, original back node for node {restored}/{frames_seen} (WebView: same markup {webkit_restored}/{frames_seen})"
    );
    if !failures.is_empty() {
        std::process::exit(1);
    }
}
