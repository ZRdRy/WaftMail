//! What the loopback server must receive for a complete revision of a new draft.

use mail_parser::{MessageParser, MimeHeaders};

// Equal sizes make replacing only the filename insufficient.
pub fn bytes(revision: u8) -> [u8; 128] {
    std::array::from_fn(|i| (i as u8).wrapping_mul(17).wrapping_add(revision))
}

pub fn check(raw: &[u8], sender: &str, revision: u8, sent: bool) -> Result<(), String> {
    let message = MessageParser::default().parse(raw).ok_or("invalid MIME message")?;
    let subject = format!("Draft lifecycle {revision}");
    if message.subject() != Some(subject.as_str()) {
        return Err(format!("expected {subject}, got {:?}", message.subject()));
    }
    let to = format!("to-{revision}@example.test");
    let cc = format!("cc-{revision}@example.test");
    let bcc = format!("bcc-{revision}@example.test");
    for (field, addresses, expected) in [
        ("From", message.from(), sender), ("To", message.to(), &to), ("Cc", message.cc(), &cc),
    ] {
        let actual: Vec<_> = addresses.into_iter().flat_map(|list| list.iter()).map(|a| a.address()).collect();
        if actual != [Some(expected)] {
            return Err(format!("{field} expected {expected}, got {actual:?}"));
        }
    }
    if sent {
        if message.header_raw("Bcc").is_some() || String::from_utf8_lossy(raw).contains(&bcc) {
            return Err("the delivered message exposes the blind recipient".into());
        }
    } else if message.header_raw("Bcc").map(str::trim) != Some(bcc.as_str()) {
        return Err(format!("wrong Bcc in draft: {:?}", message.bcc()));
    }
    if message.header_raw("In-Reply-To").is_some() || message.header_raw("References").is_some() {
        return Err("a new draft acquired reply headers".into());
    }
    let (expected, expected_html) = if sent {
        ("Final version.".to_owned(), "<p>Final version.</p>".to_owned())
    } else {
        (format!("Revision {revision}. 草稿 ✉ & <ok>"), format!("<p>Revision {revision}. 草稿 ✉ &amp; &lt;ok&gt;</p>"))
    };
    let text = message.body_text(0).unwrap_or_default();
    let html = message.body_html(0).unwrap_or_default();
    if text.trim_end_matches(['\r', '\n']) != expected || html.trim_end_matches(['\r', '\n']) != expected_html {
        return Err(format!("{subject} has text {text:?}, HTML {html:?}"));
    }
    let name = format!("revision-{revision}.bin");
    let file = message.attachment(0).ok_or("missing attachment")?;
    if message.attachment_count() != 1 || file.attachment_name() != Some(name.as_str())
        || !file.is_content_type("application", "octet-stream") || file.contents() != bytes(revision)
    {
        return Err(format!("expected exactly one intact {name}, got {} attachments", message.attachment_count()));
    }
    Ok(())
}
