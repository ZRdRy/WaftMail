//! What the compose body's text menu (the app's src/text_menu.rs, WebKit's menu for a
//! contenteditable) does through the headless editor: Make Upper Case, Make Lower Case and
//! Capitalize change the selection's text as one string, keep each run's marks and leave the
//! changed text selected, in one undo step. Synthetic text only.

use waftmail_rich_text::{Editor, Selection};

fn editor(html: &str) -> Editor {
    let mut e = Editor::new(html);
    e.set_fixed_clock(10_000);
    e
}

fn select(e: &mut Editor, from: usize, to: usize) {
    let sel = Selection::between(e.doc(), from, to, None);
    e.set_selection(sel);
}

fn selected(e: &Editor) -> (usize, usize) {
    (e.selection().from(e.doc()), e.selection().to(e.doc()))
}

/// Foundation's `capitalizedString` for these ASCII words: each word's first letter up, the
/// rest down.
fn capitalize(text: &str) -> String {
    let mut out = String::new();
    let mut start = true;
    for c in text.chars() {
        if c.is_alphanumeric() {
            out.extend(if start { c.to_uppercase().collect::<Vec<_>>() } else { c.to_lowercase().collect() });
            start = false;
        } else {
            out.push(c);
            start = true;
        }
    }
    out
}

#[test]
fn a_case_change_keeps_each_runs_marks_and_the_selection() {
    // "hello world", "llo" bold: positions 1..6 are "hello".
    let mut e = editor("<p>he<strong>llo</strong> world</p>");
    select(&mut e, 1, 6);
    e.change_selected_text(str::to_uppercase);
    assert_eq!(e.html(), "<p>HE<strong>LLO</strong> world</p>");
    assert_eq!(selected(&e), (1, 6));
    e.change_selected_text(str::to_lowercase);
    assert_eq!(e.html(), "<p>he<strong>llo</strong> world</p>");
    assert_eq!(selected(&e), (1, 6));
}

#[test]
fn capitalize_sees_a_word_split_by_marks_as_one_word() {
    let mut e = editor("<p>he<strong>llo</strong> wORLD</p>");
    select(&mut e, 1, 12);
    e.change_selected_text(capitalize);
    assert_eq!(e.html(), "<p>He<strong>llo</strong> World</p>");
    assert_eq!(selected(&e), (1, 12));
}

#[test]
fn each_paragraph_starts_a_word() {
    // "one" at 1..4, "two" at 6..9.
    let mut e = editor("<p>one</p><p>two</p>");
    select(&mut e, 1, 9);
    e.change_selected_text(capitalize);
    assert_eq!(e.html(), "<p>One</p><p>Two</p>");
    assert_eq!(selected(&e), (1, 9));
}

#[test]
fn a_change_of_length_changes_each_run_and_selects_the_result() {
    // "straße": ß upper-cases to SS.
    let mut e = editor("<p>straße</p>");
    let end = 1 + "straße".len();
    select(&mut e, 1, end);
    e.change_selected_text(str::to_uppercase);
    assert_eq!(e.html(), "<p>STRASSE</p>");
    assert_eq!(selected(&e), (1, 1 + "STRASSE".len()));
}

#[test]
fn a_case_change_is_one_undo_step_and_a_caret_changes_nothing() {
    let mut e = editor("<p>hello <em>world</em></p>");
    e.set_selection(Selection::cursor(3));
    e.change_selected_text(str::to_uppercase);
    assert_eq!(e.html(), "<p>hello <em>world</em></p>");
    select(&mut e, 1, 12);
    e.change_selected_text(str::to_uppercase);
    assert_eq!(e.html(), "<p>HELLO <em>WORLD</em></p>");
    e.tick(1000);
    assert!(e.undo());
    assert_eq!(e.html(), "<p>hello <em>world</em></p>");
}
