//! Editing behaviour against the real TipTap 3.35.1 in the compose window's configuration.
//!
//! `tests/tiptap/editing_expected.webkit.json` was recorded by `tests/tiptap/run.mjs` in
//! WebKit: each scenario starts from HTML with the selection written in as marker characters
//! (‸ caret, ⟦ anchor, ⟧ head), runs operations (typing, keys, paste, commands, copy, clock
//! ticks, selection changes) and records the resulting document (with markers), `getHTML()`,
//! `getText()`, the toolbar's active states, clipboard contents and how each key was handled.
//! This test replays every scenario on the headless [`Editor`] and compares all of it.

use std::path::PathBuf;

use serde_json::Value;
use waftmail_rich_text::state::Selection;
use waftmail_rich_text::{to_html, Editor, Format, Node};

const CARET: char = '‸';
const ANCHOR: char = '⟦';
const HEAD: char = '⟧';

fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/tiptap").join(name);
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The harness's `placeSelection`: removes the markers and selects where they were, outside
/// the undo history.
fn place_selection(ed: &mut Editor) {
    let doc = ed.doc().clone();
    let mut found: Vec<(char, usize)> = Vec::new();
    doc.descendants(&mut |node, pos, _, _| {
        if !node.is_text() {
            return true;
        }
        for (i, ch) in node.text_str().char_indices() {
            if ch == CARET || ch == ANCHOR || ch == HEAD {
                found.push((ch, pos + i));
            }
        }
        false
    });
    if found.is_empty() {
        return;
    }
    let mut tr = ed.tr();
    let mut sorted = found.clone();
    sorted.sort_by_key(|f| std::cmp::Reverse(f.1));
    for (ch, p) in &sorted {
        tr.delete(*p, *p + ch.len_utf8());
    }
    let final_pos = |p: usize| p - found.iter().filter(|m| m.1 < p).map(|m| m.0.len_utf8()).sum::<usize>();
    let find = |c: char| found.iter().find(|m| m.0 == c).map(|m| final_pos(m.1));
    if let Some(c) = find(CARET) {
        tr.set_selection(Selection::cursor(c));
    } else if let (Some(a), Some(h)) = (find(ANCHOR), find(HEAD)) {
        tr.set_selection(Selection::text(a, h));
    }
    tr.meta.add_to_history = false;
    ed.dispatch(tr);
}

/// The harness's `htmlWithMarkers`.
fn html_with_markers(ed: &Editor) -> Option<String> {
    let doc = ed.doc();
    let Selection::Text { anchor, head } = ed.selection().clone() else { return None };
    if !doc.resolve(anchor).parent().inline_content() || !doc.resolve(head).parent().inline_content() {
        return None;
    }
    let mut tr = ed.tr();
    let mut insert = |pos: usize, ch: char| tr.insert(pos, waftmail_rich_text::Fragment::from_node(Node::text(ch.to_string(), Vec::new())));
    if anchor == head {
        insert(head, CARET);
    } else if head > anchor {
        insert(head, HEAD);
        insert(anchor, ANCHOR);
    } else {
        insert(anchor, ANCHOR);
        insert(head, HEAD);
    }
    Some(to_html(&tr.doc))
}

struct Outcome {
    name: String,
    diffs: Vec<String>,
}

fn run_case(case: &Value) -> Outcome {
    let name = case["name"].as_str().unwrap().to_string();
    let mut diffs = Vec::new();
    let mut ed = Editor::new(case["html"].as_str().unwrap());
    ed.set_fixed_clock(1_800_000_000_000);
    place_selection(&mut ed);
    ed.tick(10_000);
    let initial = html_with_markers(&ed);
    if initial.as_deref() != case["initial"].as_str() {
        diffs.push(format!("initial: want {:?} got {:?}", case["initial"].as_str(), initial));
    }
    let mut key_i = 0;
    let mut clip_i = 0;
    let mut cmd_i = 0;
    for op in case["ops"].as_array().unwrap() {
        let op = op.as_array().unwrap();
        let kind = op[0].as_str().unwrap();
        match kind {
            "type" => ed.type_text(op[1].as_str().unwrap()),
            "key" => {
                let spec = op[1].as_str().unwrap();
                let out = ed.key(spec);
                let want = &case["keys"][key_i];
                key_i += 1;
                let want_handled = want["handled"].as_bool().unwrap_or(false);
                let want_emulated = want["emulated"].as_str();
                if out.handled != want_handled || out.emulated != want_emulated {
                    diffs.push(format!("key {spec}: want handled={want_handled} emulated={want_emulated:?}, got handled={} emulated={:?}", out.handled, out.emulated));
                }
            }
            "paste_html" | "paste_text" => {
                let arg = op[1].as_str().unwrap();
                let ok = if kind == "paste_html" { ed.paste_html(arg) } else { ed.paste_text(arg) };
                let want = case["commands"][cmd_i]["result"].as_bool();
                cmd_i += 1;
                if want != Some(ok) {
                    diffs.push(format!("{kind} result: want {want:?} got {ok}"));
                }
            }
            "command" => {
                let name = op[1].as_str().unwrap();
                let args: Vec<String> = op[2..].iter().map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string())).collect();
                let ok = ed.run_command(name, &args);
                let want = case["commands"][cmd_i]["result"].as_bool();
                cmd_i += 1;
                if want != Some(ok) {
                    diffs.push(format!("command {name} result: want {want:?} got {ok}"));
                }
            }
            "copy" => {
                let data = ed.copy();
                let want = &case["clipboard"][clip_i];
                clip_i += 1;
                let (html, text) = data.map(|d| (d.html, d.text)).unwrap_or_default();
                if Some(html.as_str()) != want["html"].as_str() {
                    diffs.push(format!("copy html: want {:?} got {:?}", want["html"].as_str(), html));
                }
                if Some(text.as_str()) != want["text"].as_str() {
                    diffs.push(format!("copy text: want {:?} got {:?}", want["text"].as_str(), text));
                }
            }
            "tick" => ed.tick(op[1].as_u64().unwrap()),
            "select" => {
                let sel = if op[1].as_str() == Some("all") {
                    Selection::All
                } else {
                    let a = op[1].as_u64().unwrap() as usize;
                    let h = op.get(2).and_then(|v| v.as_u64()).map(|v| v as usize).unwrap_or(a);
                    Selection::text(a, h)
                };
                ed.set_selection(sel);
            }
            other => panic!("unknown op {other}"),
        }
    }
    let result = html_with_markers(&ed);
    if result.as_deref() != case["result"].as_str() {
        diffs.push(format!("result: want {:?}\n            got  {:?}", case["result"].as_str(), result));
    }
    if Some(ed.html().as_str()) != case["html_plain"].as_str() {
        diffs.push(format!("getHTML: want {:?} got {:?}", case["html_plain"].as_str(), ed.html()));
    }
    if Some(ed.text().as_str()) != case["text"].as_str() {
        diffs.push(format!("getText: want {:?} got {:?}", case["text"].as_str(), ed.text()));
    }
    let active = &case["active"];
    for (key, format) in [
        ("bold", Format::Bold),
        ("italic", Format::Italic),
        ("underline", Format::Underline),
        ("bulletList", Format::BulletList),
        ("orderedList", Format::OrderedList),
    ] {
        let want = active[key].as_bool().unwrap_or(false);
        if ed.is_active(format) != want {
            diffs.push(format!("isActive({key}): want {want}"));
        }
    }
    Outcome { name, diffs }
}

fn compare(file: &str, engine: &str) {
    let data = fixture(file);
    let cases = data["cases"].as_array().unwrap();
    let mut ok = 0;
    let mut failures = Vec::new();
    for case in cases {
        let outcome = std::panic::catch_unwind(|| run_case(case)).unwrap_or_else(|e| {
            let msg = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
            Outcome { name: case["name"].as_str().unwrap().to_string(), diffs: vec![format!("panicked: {msg}")] }
        });
        if outcome.diffs.is_empty() {
            ok += 1;
        } else {
            failures.push(outcome);
        }
    }
    eprintln!("TipTap editing scenarios ({engine}): {ok}/{} identical", cases.len());
    for f in &failures {
        eprintln!("FAIL {}", f.name);
        for d in &f.diffs {
            eprintln!("    {d}");
        }
    }
    let min: usize = std::env::var("RICH_TEXT_MIN_EDITING").ok().and_then(|v| v.parse().ok()).unwrap_or(cases.len());
    assert!(ok >= min, "{} of {} editing scenarios differ from TipTap", cases.len() - ok, cases.len());
}

#[test]
fn editing_matches_tiptap_in_webkit() {
    compare("editing_expected.webkit.json", "WebKit");
}

#[test]
fn editing_matches_tiptap_in_chromium() {
    compare("editing_expected.chromium.json", "Chromium");
}
