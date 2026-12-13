//! The reader's translation in the body: what is sent, how a translation is put in, that the
//! original comes back node for node, and that the body's height follows.

use std::sync::Arc;

use super::*;
use crate::{frame_document, Appearance, FrameTheme, MailDocumentOptions, ResourcePolicy};

const PNG: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAYAAAAGCAYAAADgzO9IAAAAHElEQVR42mNk+M9Qz0AEYBxVSF+FjKMKBqVCAAOgDQkhFzWQAAAAAElFTkSuQmCC";

fn document(body: &str, width: f32) -> MailDocument {
    let html = frame_document(body, FrameTheme::Light, 1.0, false);
    let options = MailDocumentOptions {
        appearance: Appearance::Light,
        policy: ResourcePolicy::default(),
        fetcher: None,
        on_resource: Arc::new(|| {}),
    };
    let mut doc = MailDocument::new(&html, options);
    doc.layout(width);
    doc
}

fn body(doc: &MailDocument) -> NodeId {
    doc.doc.find_body_node().unwrap().id
}

fn body_html(doc: &MailDocument) -> String {
    doc.doc.find_body_node().unwrap().outer_html()
}

/// Every node under `<body>` with its id, parent and content: the same list means the same
/// nodes in the same places.
fn tree(doc: &MailDocument) -> Vec<(NodeId, Option<NodeId>, String)> {
    fn walk(doc: &MailDocument, id: NodeId, out: &mut Vec<(NodeId, Option<NodeId>, String)>) {
        let node = doc.doc.get_node(id).unwrap();
        let what = match &node.data {
            NodeData::Text(t) => format!("text {:?}", t.content),
            NodeData::Element(e) => format!("<{} {:?}>", e.name.local, e.attrs().iter().map(|a| (a.name.local.to_string(), a.value.clone())).collect::<Vec<_>>()),
            NodeData::Comment { .. } => "comment".into(),
            _ => "other".into(),
        };
        assert!(node.flags.is_in_document(), "{what} is in the body but not marked as in the document");
        out.push((id, node.parent, what));
        for &child in node.children.iter() {
            walk(doc, child, out);
        }
    }
    let mut out = Vec::new();
    walk(doc, body(doc), &mut out);
    out
}

fn body_text(doc: &MailDocument) -> String {
    doc.doc.find_body_node().unwrap().text_content()
}

#[test]
fn script_ratios_decide_what_is_already_in_the_target() {
    assert!(is_already_in_target("Hello world", "en"));
    assert!(is_already_in_target("Bonjour à tous", "fr-FR"));
    assert!(is_already_in_target("你好，世界", "zh-CN"));
    assert!(is_already_in_target("你好，世界", "zh-TW"));
    assert!(!is_already_in_target("Hello world", "zh-CN"));
    assert!(is_already_in_target("こんにちは世界", "ja"));
    assert!(is_already_in_target("안녕하세요", "ko"));
    assert!(is_already_in_target("Привет, мир", "ru"));
    assert!(is_already_in_target("Привіт, світе", "uk"));
    assert!(is_already_in_target("مرحبا بالعالم", "ar"));
    assert!(!is_already_in_target("Привет, мир", "en"));
    // Text without letters needs nothing.
    assert!(is_already_in_target("12:30 — 2026", "zh-CN"));
    // A language the reader has no rule for is always translated.
    assert!(!is_already_in_target("Hello", "th"));
    // 40%: two Chinese letters of five is not enough, three is.
    assert!(!is_already_in_target("中文abc", "zh-CN"));
    assert!(is_already_in_target("中文字ab", "zh-CN"));
    // 15%: one Chinese letter of six is enough to translate into English, one of seven is not.
    assert!(!is_already_in_target("中abcde", "en"));
    assert!(is_already_in_target("中abcdef", "en"));
}

#[test]
fn a_mail_needs_translating_from_eighteen_characters_in_another_script() {
    assert!(!detect_needs_translation("Short English", "zh-CN"));
    assert!(detect_needs_translation("Your invoice for March is ready", "zh-CN"));
    assert!(!detect_needs_translation("Your invoice for March is ready", "en"));
    assert!(!detect_needs_translation("你好，这是一封很长很长很长很长很长的中文邮件", "zh-CN"));
    // White space collapses first.
    assert!(!detect_needs_translation("ab\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\ncd", "zh-CN"));
    assert!(!detect_needs_translation("   Short English   \n", "zh-CN"));
    // Lengths count UTF-16 code units, as `String.length` does.
    assert!(detect_needs_translation(&"𝐀".repeat(9), "zh-CN"));
    assert!(!detect_needs_translation(&"𝐀".repeat(8), "zh-CN"));
}

#[test]
fn placeholder_indexes_are_read_as_javascript_numbers() {
    assert_eq!(placeholder_index("0", 3), Some(0));
    assert_eq!(placeholder_index(" 2 ", 3), Some(2));
    assert_eq!(placeholder_index("", 3), Some(0));
    assert_eq!(placeholder_index("1.0", 3), Some(1));
    assert_eq!(placeholder_index("1e0", 3), Some(1));
    assert_eq!(placeholder_index("0x2", 3), Some(2));
    assert_eq!(placeholder_index("-0", 3), Some(0));
    assert_eq!(placeholder_index("1.5", 3), None);
    assert_eq!(placeholder_index("3", 3), None);
    assert_eq!(placeholder_index("-1", 3), None);
    assert_eq!(placeholder_index("two", 3), None);
    assert_eq!(placeholder_index("Infinity", 3), None);
    assert_eq!(placeholder_index("inf", 3), None);
}

const MIXED: &str = concat!(
    "<p>Hello <b>world</b>, see <a href=\"https://example.test/\" data-waftmail-link=\"https://example.test/\">the <em>docs</em></a> ",
    "<img src=\"PNG\" alt=\"logo\" width=\"6\" height=\"6\"> now.</p>",
    "<div>First paragraph line<br><br>Second paragraph line</div>",
    "<pre>keep code as is</pre>",
    "<p class=\"notranslate\">Do not translate me</p>",
    "<p translate=\"no\">Nor me please</p>",
    "<p>这是一段中文文字</p>",
    "<p>2026-03-01</p>",
    "<table><tr><td>Cell text here</td></tr></table>",
    "<span style=\"display:block\">Block span text</span>",
    "<div class=\"waftmail-quote-block\"><p>Quoted history</p></div>",
    "<p><code>x = 1</code> and <kbd>Ctrl</kbd> stay</p>",
);

#[test]
fn paragraphs_are_gathered_and_written_as_the_reader_writes_them() {
    let mut doc = document(&MIXED.replace("PNG", PNG), 600.0);
    let segments = doc.begin_translation("zh-CN");
    assert_eq!(
        segments,
        vec![
            "Hello <b i=\"0\">world</b>, see <a i=\"1\">the <i i=\"2\">docs</i></a>  <img i=\"3\"></img>  now.",
            "First paragraph line",
            "Second paragraph line",
            "Cell text here",
            "Block span text",
            "<span i=\"0\"></span>  and  <span i=\"1\"></span>  stay",
        ]
    );
    assert!(doc.is_translated());
    // Each paragraph is wrapped, and nothing else changed.
    let wrapped = body_html(&doc);
    assert_eq!(wrapped.matches("<font class=\"waftmail-tr\">").count(), 6);
    assert!(wrapped.contains("<pre>keep code as is</pre>"));
    // Into English, only the Chinese paragraph is sent.
    let mut doc = document(&MIXED.replace("PNG", PNG), 600.0);
    assert_eq!(doc.begin_translation("en"), vec!["这是一段中文文字"]);
}

#[test]
fn a_hard_wrapped_paragraph_is_sent_as_one_line() {
    let line = "This line was wrapped by the sender's mail program at";
    assert!(line.len() >= 50);
    let html = format!("<div>{line}<br>{line}<br>{line}<br>end</div>");
    let mut doc = document(&html, 600.0);
    assert_eq!(doc.begin_translation("zh-CN"), vec![format!("{line} {line} {line} end")]);
    // Short lines keep their breaks.
    let mut doc = document("<div>Dear team,<br>Thanks for the update.<br>Best,<br>Alex</div>", 600.0);
    assert_eq!(
        doc.begin_translation("zh-CN"),
        vec!["Dear team,<br i=\"0\">Thanks for the update.<br i=\"1\">Best,<br i=\"2\">Alex"]
    );
}

#[test]
fn a_translation_is_built_from_copies_of_the_original_elements() {
    let mut doc = document(&MIXED.replace("PNG", PNG), 600.0);
    let segments = doc.begin_translation("zh-CN");
    assert_eq!(segments.len(), 6);
    assert!(doc.apply_translation(
        0,
        "你好<b i=\"0\">世界</b>，请看<a i=\"1\"><i i=\"2\">文档</i></a><img i=\"3\">。<script i=\"9\">提示</script>"
    ));
    let html = body_html(&doc);
    assert!(html.contains("<font class=\"waftmail-tr\">你好<b>世界</b>，请看<a href=\"https://example.test/\" data-waftmail-link=\"https://example.test/\"><em>文档</em></a><img "), "{html}");
    // An element the translator invented keeps only its text.
    assert!(html.contains("。提示</font>"), "{html}");
    assert!(!html.contains("<script"));
    // The original paragraph is out of the body, and the link still answers.
    assert!(!body_text(&doc).contains("Hello"));
    // A picture the translator dropped comes back at the end; a line break does not.
    assert!(doc.apply_translation(5, "保持不变"));
    let html = body_html(&doc);
    assert!(html.contains("<font class=\"waftmail-tr\">保持不变</font>"), "{html}");
    // Code is not a picture: it has text, so it is not put back.
    assert!(doc.apply_translation(1, "第一段"));
    // An index past the end, and an empty translation, are refused or applied as given.
    assert!(!doc.apply_translation(6, "x"));
}

#[test]
fn white_space_around_a_paragraph_is_kept() {
    let mut doc = document("<p>Intro: <span> spaced words here </span> tail</p>", 600.0);
    // The span is inline: one run with the text around it.
    assert_eq!(doc.begin_translation("zh-CN"), vec!["Intro: <span i=\"0\"> spaced words here </span> tail"]);
    let mut doc = document("<div><span>Lead</span> <b>bold words</b> <i>trail</i> </div>", 600.0);
    let segments = doc.begin_translation("zh-CN");
    assert_eq!(segments, vec!["<span i=\"0\">Lead</span> <b i=\"1\">bold words</b> <i i=\"2\">trail</i>"]);
    assert!(doc.apply_translation(0, "<span i=\"0\">前</span> <b i=\"1\">粗体</b> <i i=\"2\">后</i>"));
    // The run ended with a space: one is put after the translation.
    assert!(body_html(&doc).contains("<i>后</i> </font>"), "{}", body_html(&doc));
}

fn assert_round_trip(body_html_in: &str, translate: impl Fn(&str) -> String) {
    let mut doc = document(body_html_in, 600.0);
    let before_html = body_html(&doc);
    let before_tree = tree(&doc);
    let before_layout = doc.reader_layout();
    let segments = doc.begin_translation("zh-CN");
    assert!(!segments.is_empty());
    for (i, segment) in segments.iter().enumerate() {
        doc.apply_translation(i, &translate(segment));
    }
    doc.layout(600.0);
    assert_ne!(body_html(&doc), before_html);
    assert!(doc.restore_translation());
    assert!(!doc.is_translated());
    assert_eq!(body_html(&doc), before_html);
    assert_eq!(tree(&doc), before_tree);
    assert_eq!(doc.layout(600.0), before_layout);
    // Translating again starts from the same original.
    assert_eq!(doc.begin_translation("zh-CN"), segments);
    assert!(doc.restore_translation());
    assert_eq!(tree(&doc), before_tree);
    assert!(!doc.restore_translation());
}

#[test]
fn showing_the_original_puts_every_node_back_where_it_was() {
    let pseudo = |s: &str| s.replace("Hello", "你好").replace("world", "世界");
    assert_round_trip(&MIXED.replace("PNG", PNG), pseudo);
    // Nodes a run skips over (white space after a line break, an element not to translate)
    // return to their places too.
    assert_round_trip(
        "<p>Hello there<br> <span class=\"notranslate\">KEEP</span> world again here</p><p>Hello<br>\n<br> <br>world twice</p>",
        pseudo,
    );
    // Restoring before any translation arrived (a failed request).
    let mut doc = document("<p>Hello <a href=\"https://example.test/\">world</a> and more</p>", 600.0);
    let before = tree(&doc);
    doc.begin_translation("zh-CN");
    assert!(doc.restore_translation());
    assert_eq!(tree(&doc), before);
    // A translation applied twice leaves no stray copies behind.
    let mut doc = document("<p>Hello <a href=\"https://example.test/\">world</a> and more</p>", 600.0);
    let before = tree(&doc);
    doc.begin_translation("zh-CN");
    doc.apply_translation(0, "你好<a i=\"1\">世界</a>");
    doc.apply_translation(0, "再次<a i=\"1\">世界</a>");
    assert!(doc.restore_translation());
    assert_eq!(tree(&doc), before);
}

#[test]
fn links_selection_and_text_work_again_after_the_original_is_back() {
    let mut doc = document("<p>Please <a href=\"https://example.test/a\" data-waftmail-link=\"https://example.test/a\">open the report</a> today.</p>", 600.0);
    let link = doc.element_boxes().into_iter().find(|b| b.tag == "a").unwrap();
    let (x, y) = (link.x as f32 + 4.0, link.y as f32 + link.height as f32 / 2.0);
    assert_eq!(doc.link_at(x, y).as_deref(), Some("https://example.test/a"));
    assert!(doc.select_all());
    let text = doc.selected_text();
    doc.begin_translation("zh-CN");
    // The selection pointed into nodes that moved: it ends.
    assert!(!doc.has_selection());
    doc.apply_translation(0, "请<a i=\"0\">打开报告</a>今天。");
    doc.layout(600.0);
    // The translated link is a copy of the original one.
    let link = doc.element_boxes().into_iter().find(|b| b.tag == "a").unwrap();
    assert_eq!(doc.link_at(link.x as f32 + 2.0, link.y as f32 + link.height as f32 / 2.0).as_deref(), Some("https://example.test/a"));
    doc.restore_translation();
    doc.layout(600.0);
    assert_eq!(doc.link_at(x, y).as_deref(), Some("https://example.test/a"));
    assert!(doc.select_all());
    assert_eq!(doc.selected_text(), text);
}

#[test]
fn the_body_height_follows_the_translation_and_returns() {
    let english = "<p>Short note.</p><p>Meeting moved to Friday.</p>";
    let mut doc = document(english, 400.0);
    let original = doc.layout(400.0);
    let segments = doc.begin_translation("zh-CN");
    assert_eq!(segments.len(), 2);
    // Wrapping changes nothing on screen.
    assert_eq!(doc.layout(400.0).frame_height, original.frame_height);
    let long = "这是一段很长的译文，用来检查正文的高度会随着译文变长而增加，而不会被裁掉。".repeat(6);
    doc.apply_translation(0, &long);
    let longer = doc.layout(400.0);
    assert!(longer.frame_height > original.frame_height + 80.0, "{original:?} -> {longer:?}");
    // No inner scrolling: the frame is as tall as the body.
    let (rect, scroll) = doc.body_heights();
    assert_eq!(longer.frame_height, 40f32.max(rect.max(scroll).ceil() + 16.0));
    assert_eq!(longer.max_scroll_x, 0.0);
    // A shorter translation makes it shorter again.
    doc.apply_translation(0, "短");
    let shorter = doc.layout(400.0);
    assert!(shorter.frame_height < longer.frame_height);
    doc.apply_translation(0, &long);
    doc.layout(400.0);
    doc.restore_translation();
    assert_eq!(doc.layout(400.0), original);
}

/// A plain-text mail as the mail code shows one (`src-tauri/src/mail/mime.rs`): its text,
/// escaped, in one `<pre>`, with an attribution, quoted lines, a list kept line by line, a
/// hard-wrapped paragraph and a signature.
const PLAIN: &str = "Hi Lumen,\n\
\n\
Thanks for the update on the migration. Here is what we agreed in the call:\n\
- move the EU cluster on Saturday\n\
- keep the old nodes for a week\n\
\n\
The second paragraph is hard wrapped by the sender's mail program at\n\
seventy-two columns, as plain-text mail often is, so its lines end in the\n\
middle of a sentence and should read as one paragraph once translated.\n\
\n\
On Mon, Jan 5, 2026 at 09:00, Alice <alice@example.test> wrote:\n\
> Can we move the cluster this weekend?\n\
> The window is short.\n\
\n\
-- \n\
Bob Example\n\
Platform team, Example Ltd\n";

fn plain_mail(style: &str) -> String {
    let escaped = PLAIN.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!("<pre{style}>{escaped}</pre>")
}

#[test]
fn a_plain_text_mail_is_sent_paragraph_by_paragraph_without_quotes_or_signature() {
    let mut doc = document(&plain_mail(" style=\"white-space:pre-wrap;font-family:-apple-system,sans-serif;\""), 600.0);
    let before_layout = doc.layout(600.0);
    let before_text = body_text(&doc);
    let segments = doc.begin_translation("zh-CN");
    assert_eq!(
        segments,
        vec![
            "Hi Lumen,".to_owned(),
            "Thanks for the update on the migration. Here is what we agreed in the call:<br i=\"0\">- move the EU cluster on Saturday<br i=\"1\">- keep the old nodes for a week".to_owned(),
            "The second paragraph is hard wrapped by the sender's mail program at seventy-two columns, as plain-text mail often is, so its lines end in the middle of a sentence and should read as one paragraph once translated.".to_owned(),
            "On Mon, Jan 5, 2026 at 09:00, Alice &lt;alice@example.test&gt; wrote:".to_owned(),
        ]
    );
    // Cut into paragraphs, it looks as it did.
    assert_eq!(body_text(&doc), before_text);
    assert!(before_text.contains(PLAIN));
    assert_eq!(doc.layout(600.0), before_layout);

    doc.apply_translation(0, "嗨 Lumen，");
    doc.apply_translation(1, "感谢迁移的进展。我们在电话里商定：<br i=\"0\">- 周六迁移欧盟集群<br i=\"1\">- 旧节点保留一周");
    doc.apply_translation(2, "第二段");
    let text = body_text(&doc);
    // Line breaks inside a paragraph kept, a hard-wrapped one as one line; quotes and the
    // signature untouched, and the blank lines between paragraphs too.
    assert!(text.starts_with("嗨 Lumen，\n\n感谢迁移的进展。我们在电话里商定：\n- 周六迁移欧盟集群\n- 旧节点保留一周\n\n第二段\n\nOn Mon"), "{text:?}");
    assert!(text.contains("wrote:\n> Can we move the cluster this weekend?\n> The window is short.\n\n-- \nBob Example\nPlatform team, Example Ltd\n"), "{text:?}");
}

#[test]
fn a_plain_text_mail_comes_back_node_for_node_with_its_height() {
    for style in ["", " style=\"white-space:pre-wrap;font-family:-apple-system,sans-serif;\""] {
        let mut doc = document(&plain_mail(style), 600.0);
        let before_html = body_html(&doc);
        let before_tree = tree(&doc);
        let before_layout = doc.layout(600.0);
        let segments = doc.begin_translation("zh-CN");
        assert_eq!(segments.len(), 4);
        // A long translation of the hard-wrapped paragraph wraps at the column (a bare `<pre>`
        // doesn't wrap its own lines) and makes the body taller, without a horizontal scroll.
        let long = "这是一段很长的译文，用来检查纯文本邮件的译文会在栏宽处换行，而不是一行伸到右边去。".repeat(4);
        doc.apply_translation(2, &long);
        let translated = doc.layout(600.0);
        assert!(translated.frame_height > before_layout.frame_height, "{before_layout:?} -> {translated:?}");
        assert_eq!(translated.max_scroll_x, before_layout.max_scroll_x, "{style}");
        assert!(doc.is_translated());
        assert!(doc.restore_translation());
        assert!(!doc.is_translated());
        assert_eq!(body_html(&doc), before_html);
        assert_eq!(tree(&doc), before_tree);
        assert_eq!(doc.layout(600.0), before_layout);
        // Restoring before any translation arrived, and translating again from the same text.
        assert_eq!(doc.begin_translation("zh-CN"), segments);
        assert!(doc.restore_translation());
        assert_eq!(tree(&doc), before_tree);
        assert!(!doc.restore_translation());
    }
}

#[test]
fn only_a_plain_text_body_is_cut_into_paragraphs() {
    // A code block in an HTML mail stays as the WebView reader leaves it.
    let mut doc = document("<p>Run this command first:</p><pre>cargo build --release\nmake install</pre>", 600.0);
    assert_eq!(doc.begin_translation("zh-CN"), vec!["Run this command first:".to_owned()]);
    // A plain-text mail already in the target language, or marked not to translate, is left.
    let mut doc = document("<pre>你好，这是一封中文的纯文本邮件。\n\n第二段也是中文。</pre>", 600.0);
    assert!(doc.begin_translation("zh-CN").is_empty());
    assert!(!doc.is_translated());
    let mut doc = document("<pre class=\"notranslate\">Hello there, this is plain text.</pre>", 600.0);
    assert!(doc.begin_translation("zh-CN").is_empty());
    // Only quotes and a signature: nothing to send.
    let mut doc = document("<pre>&gt; quoted only\n&gt; more quoted\n\n-- \nSigned Person</pre>", 600.0);
    assert!(doc.begin_translation("zh-CN").is_empty());
}
