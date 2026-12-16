//! The plain-text reader fixtures (fixtures/mail/26–28) are what the mail code makes of a
//! `text/plain` mail, so the reader comparisons show plain-text mail as the app has it:
//!
//! - over IMAP and POP3 (`src-tauri/src/mail/mime.rs` `incoming_message`), mail-parser's
//!   `body_html`: the text in `<html><body>`, each line feed a `<br/>`, only `<` escaped, so
//!   runs of spaces collapse and an entity written in the text is read as one;
//! - from Gmail and Outlook (`gmail.rs`, `graph.rs`), the text with `&`, `<` and `>` escaped in a
//!   bare `<pre>`.
//!
//! Neither links URLs, marks quoted lines or joins `format=flowed` lines; nor does the reader.
//! The texts are fixtures/mail/plain/*.txt.

use std::path::Path;

fn fixture(name: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/mail");
    std::fs::read_to_string(root.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The text as a `text/plain` mail sent with CRLF line ends, as `format=flowed` (which nothing
/// honours), parsed as the IMAP code parses it.
fn imap_body(text: &str) -> String {
    let body = text.replace('\n', "\r\n");
    let raw = format!(
        "From: Mia Chen <mia@example.test>\r\nTo: reader@example.test\r\nSubject: Plain\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8; format=flowed\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{body}"
    );
    let parsed = mail_parser::MessageParser::default().parse(raw.as_bytes()).unwrap();
    (0..parsed.html_body_count()).filter_map(|i| parsed.body_html(i)).collect::<Vec<_>>().join("\n")
}

/// gmail.rs / graph.rs for a mail without an HTML part.
fn pre_body(text: &str) -> String {
    format!("<pre>{}</pre>", text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"))
}

#[test]
fn the_plain_text_fixtures_are_what_the_mail_code_makes() {
    let long = fixture("plain/long-en.txt");
    let short = fixture("plain/short-zh.txt");
    assert_eq!(imap_body(&long), fixture("26-plain-text-imap-en.html"));
    assert_eq!(pre_body(&long), fixture("27-plain-text-pre-en.html"));
    assert_eq!(pre_body(&short), fixture("28-plain-text-pre-short-zh.html"));
}
