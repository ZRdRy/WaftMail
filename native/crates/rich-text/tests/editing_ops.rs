//! Editing operations on the headless editor that the TipTap scenarios (`tiptap_editing.rs`)
//! don't reach: IME composition, history grouping over time, content replacement, the
//! clipboard round trip, word-wise deletion in Chinese, and the UTF-16 text the platform's
//! text input sees. Synthetic text only.

use waftmail_rich_text::flat::FlatText;
use waftmail_rich_text::{Editor, Format, Selection};

fn editor(html: &str) -> Editor {
    let mut e = Editor::new(html);
    e.set_fixed_clock(10_000);
    e
}

fn cursor(e: &Editor) -> usize {
    e.selection().cursor_pos().expect("a caret")
}

#[test]
fn ime_composition_commits_and_undoes_as_one_step() {
    let mut e = editor("<p>ab</p>");
    e.set_selection(Selection::cursor(3));
    // Pinyin: the marked text grows, then the candidate replaces it.
    e.compose(3, 3, "n");
    e.tick(100);
    e.compose(3, 4, "ni");
    e.tick(100);
    e.compose(3, 5, "ni'h");
    assert!(e.is_composing());
    assert_eq!(e.html(), "<p>abni'h</p>");
    e.tick(100);
    e.compose(3, 7, "你好");
    e.end_composition();
    assert!(!e.is_composing());
    assert_eq!(e.html(), "<p>ab你好</p>");
    assert_eq!(cursor(&e), 9);
    // The whole composition is one history event.
    e.tick(1000);
    assert!(e.undo());
    assert_eq!(e.html(), "<p>ab</p>");
    assert!(e.redo());
    assert_eq!(e.html(), "<p>ab你好</p>");
}

#[test]
fn cancelled_composition_leaves_nothing() {
    let mut e = editor("<p>x</p>");
    e.set_selection(Selection::cursor(2));
    e.compose(2, 2, "ka");
    e.compose(2, 4, "");
    e.end_composition();
    assert_eq!(e.html(), "<p>x</p>");
    assert_eq!(cursor(&e), 2);
}

#[test]
fn input_rules_wait_for_the_end_of_a_composition() {
    let mut e = editor("<p></p>");
    e.type_text("-");
    // A space committed by an input method: no rule while composing ...
    e.compose(2, 2, " ");
    assert_eq!(e.html(), "<p>- </p>");
    // ... and the bullet list rule runs at compositionend.
    e.end_composition();
    // TipTap's TrailingNode keeps a paragraph after the list.
    assert_eq!(e.html(), "<ul><li><p></p></li></ul><p></p>");
    assert!(e.is_active(Format::BulletList));
}

#[test]
fn typing_groups_history_by_500ms() {
    let mut e = editor("<p></p>");
    e.type_text("ab");
    e.tick(600);
    e.type_text("cd");
    assert_eq!(e.html(), "<p>abcd</p>");
    assert!(e.undo());
    assert_eq!(e.html(), "<p>ab</p>");
    assert!(e.undo());
    assert_eq!(e.html(), "<p></p>");
    assert!(!e.undo());

    let mut e = editor("<p></p>");
    e.type_text("ab");
    e.tick(400);
    e.type_text("cd");
    assert!(e.undo());
    assert_eq!(e.html(), "<p></p>");
}

#[test]
fn shortcuts_and_toolbar_toggles() {
    let mut e = editor("<p>hello</p>");
    e.set_selection(Selection::text(1, 6));
    assert!(e.key("Mod-b").handled);
    assert!(e.is_active(Format::Bold));
    assert_eq!(e.html(), "<p><strong>hello</strong></p>");
    assert!(e.toggle(Format::Italic));
    assert_eq!(e.html(), "<p><strong><em>hello</em></strong></p>");
    assert!(e.key("Mod-Shift-8").handled);
    assert_eq!(e.html(), "<ul><li><p><strong><em>hello</em></strong></p></li></ul><p></p>");
    assert!(e.key("Mod-Shift-7").handled);
    assert_eq!(e.html(), "<ol><li><p><strong><em>hello</em></strong></p></li></ol><p></p>");
    assert!(e.key("Mod-Shift-e").handled);
    assert_eq!(e.html(), "<ol><li><p style=\"text-align: center;\"><strong><em>hello</em></strong></p></li></ol><p></p>");
}

#[test]
fn enter_in_an_empty_item_leaves_the_list_and_tab_nests() {
    let mut e = editor("<ul><li><p>a</p></li></ul>");
    e.set_selection(Selection::cursor(4));
    e.key("Enter");
    e.type_text("b");
    assert!(e.key("Tab").handled);
    assert_eq!(e.html(), "<ul><li><p>a</p><ul><li><p>b</p></li></ul></li></ul><p></p>");
    assert!(e.key("Shift-Tab").handled);
    assert_eq!(e.html(), "<ul><li><p>a</p></li><li><p>b</p></li></ul><p></p>");
    e.key("Enter");
    e.key("Enter");
    e.type_text("c");
    assert_eq!(e.html(), "<ul><li><p>a</p></li><li><p>b</p></li></ul><p>c</p><p></p>");
}

#[test]
fn set_html_replaces_the_document() {
    let mut e = editor("<p>old</p>");
    e.set_html("<h2>Title</h2><p>body</p>");
    assert_eq!(e.html(), "<h2>Title</h2><p>body</p>");
    e.set_html("");
    assert!(e.is_empty());
    assert_eq!(e.html(), "<p></p>");
    assert_eq!(e.text(), "");
}

#[test]
fn copy_and_paste_keep_formatting() {
    let mut e = editor("<p>one <strong>two</strong> <a href=\"https://example.com\">three</a></p><p>end</p>");
    e.set_selection(Selection::text(5, 14));
    let data = e.copy().expect("something to copy");
    assert!(data.html.contains("data-pm-slice"), "{}", data.html);
    assert_eq!(data.text, "two three");
    // Paste at the end of the second paragraph, as from the system clipboard.
    let end = e.doc().content().size() - 1;
    e.set_selection(Selection::cursor(end));
    assert!(e.paste(Some(&data.text), Some(&data.html), false));
    assert_eq!(
        e.html(),
        "<p>one <strong>two</strong> <a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"https://example.com\">three</a></p>\
         <p>end<strong>two</strong> <a target=\"_blank\" rel=\"noopener noreferrer nofollow\" href=\"https://example.com\">three</a></p>"
    );
    // Shift (paste and match style) takes the plain text.
    e.set_html("<p></p>");
    assert!(e.paste(Some(&data.text), Some(&data.html), true));
    assert_eq!(e.html(), "<p>two three</p>");
}

#[test]
fn pasting_with_a_leading_newline_keeps_the_empty_paragraph_and_signature() {
    let pasted = "来自sample管理员";
    for (text, html, cursor_pos) in [
        ("\n来自sample管理员", "<p></p><p>来自sample管理员</p>", 3 + pasted.len()),
        ("\r\n来自sample管理员", "<p></p><p>来自sample管理员</p>", 3 + pasted.len()),
        ("\n", "<p></p><p></p>", 3),
    ] {
        let mut e = editor("<p></p>");
        e.set_selection(Selection::cursor(1));
        assert!(e.paste_text(text));
        assert_eq!(e.html(), html, "{text:?}");
        assert_eq!(cursor(&e), cursor_pos, "{text:?}");
        e.tick(1000);
        assert!(e.undo(), "{text:?}");
        assert_eq!(e.html(), "<p></p>", "{text:?}");
        assert!(e.redo(), "{text:?}");
        assert_eq!(e.html(), html, "{text:?}");
    }

    let mut e = editor("<p></p><p></p><p>签名</p>");
    e.set_selection(Selection::cursor(1));
    assert!(e.paste_text("\n来自sample管理员"));
    assert_eq!(e.html(), "<p></p><p>来自sample管理员</p><p></p><p>签名</p>");
    assert_eq!(cursor(&e), 3 + pasted.len());
    e.tick(1000);
    assert!(e.undo());
    assert_eq!(e.html(), "<p></p><p></p><p>签名</p>");
    assert!(e.redo());
    assert_eq!(e.html(), "<p></p><p>来自sample管理员</p><p></p><p>签名</p>");
    e.type_text("继续");
    assert_eq!(e.html(), "<p></p><p>来自sample管理员继续</p><p></p><p>签名</p>");

    let mut e = editor("<p></p>");
    e.set_selection(Selection::cursor(1));
    assert!(e.paste_html("<p></p><p>来自sample管理员</p>"));
    assert_eq!(e.html(), "<p></p><p>来自sample管理员</p>");
    assert_eq!(cursor(&e), 3 + pasted.len());
}

#[test]
fn pasted_html_from_other_apps_is_sanitised() {
    let mut e = editor("<p></p>");
    let word = "<html><head><meta charset=\"utf-8\"><style>p{}</style></head><body>\
        <p class=MsoNormal><b>Bold</b> <font color=red>font</font> <img src=x.png></p>\
        <table><tr><td>cell</td></tr></table></body></html>";
    assert!(e.paste(None, Some(word), false));
    let html = e.html();
    assert!(html.contains("<strong>Bold</strong>"), "{html}");
    assert!(html.contains("cell"), "{html}");
    assert!(!html.contains("<img"), "{html}");
    assert!(!html.contains("<table"), "{html}");
}

#[test]
fn cut_deletes_and_undo_restores() {
    let mut e = editor("<p>abc</p>");
    e.set_selection(Selection::text(2, 3));
    let data = e.cut().expect("cut");
    assert_eq!(data.text, "b");
    assert_eq!(e.html(), "<p>ac</p>");
    e.tick(1000);
    e.undo();
    assert_eq!(e.html(), "<p>abc</p>");
}

#[test]
fn option_backspace_deletes_chinese_words() {
    let mut e = editor("<p>我们明天见面</p>");
    let end = e.doc().content().size() - 1;
    e.set_selection(Selection::cursor(end));
    let outcome = e.key("Alt-Backspace");
    assert_eq!(outcome.emulated, Some("deleteWordBackward"));
    // ICU's dictionary splits 我们|明天|见面: one word goes, not one character or the line.
    assert_eq!(e.html(), "<p>我们明天</p>");
}

#[test]
fn platform_text_input_sees_utf16_text() {
    let e = editor("<p>a😀</p><ul><li><p>中<br>x</p></li></ul>");
    let flat = FlatText::new(e.doc());
    assert_eq!(flat.text, "a😀\n中\nx");
    assert_eq!(flat.len_utf16(), 7);
    // The caret after the emoji (document position 6) is UTF-16 offset 3.
    assert_eq!(flat.utf16_for_pos(6), 3);
    assert_eq!(flat.pos_for_utf16(3), 6);
    // <p>a😀</p> takes 7 positions; the list paragraph's content starts at 10.
    assert_eq!(flat.pos_for_utf16(4), 10);
}
