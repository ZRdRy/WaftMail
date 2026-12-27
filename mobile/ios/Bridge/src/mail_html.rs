//! A mail body made safe for a web view, by the native client's sanitizer (a port of the
//! desktop's `emailSanitizer.ts`).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::native::sanitize::{sanitize_email_html, InlineAttachment, SanitizeOptions, SanitizedEmail};

/// How links leave the sanitizer: without `href`, for a reader that opens them itself.
const LINK_TARGET: &str = " data-waftmail-link=\"";

/// What the reader's web view shows of `html`. Scripts, forms, styles that reach outside and
/// everything else a mail may not do are gone.
///
/// - Links keep an `href` to an `http`, `https` or `mailto` address only. The web view must hand
///   every tap to the app, which asks `link_warning` first.
/// - A remote image that may not load keeps its place and has no address left to load.
/// - A `cid:` image named in `inline_images` (Content-ID to `data:` URL) shows that picture. Any
///   other keeps its `cid:` address, for the web view's own handler of that scheme.
/// - Quoted history is in elements of the class `waftmail-quote-block`.
/// - `pageStyle` has the colours of the page the mail was written on.
///
/// `remoteImages` and `trackers` count what the mail wants to load, also when it may.
pub fn prepare(
    html: &str,
    show_remote_images: bool,
    block_trackers: bool,
    inline_images: BTreeMap<String, String>,
) -> Value {
    let attachments: Vec<InlineAttachment> = inline_images
        .into_iter()
        .map(|(id, url)| InlineAttachment { content_id: Some(id), preview_data_url: Some(url) })
        .collect();
    let sanitize = |allow_remote_images, block_trackers| -> SanitizedEmail {
        sanitize_email_html(html, &SanitizeOptions { allow_remote_images, block_trackers, attachments: &attachments })
    };
    let mail = sanitize(show_remote_images, block_trackers);
    let (remote_images, trackers) = if show_remote_images || !block_trackers {
        let blocked = sanitize(false, true);
        (blocked.blocked_image_count, blocked.blocked_tracker_count)
    } else {
        (mail.blocked_image_count, mail.blocked_tracker_count)
    };
    json!({
        // An attribute is the only place this can stand with the quote unescaped, but for text,
        // where the change does no harm.
        "html": mail.html.replace(LINK_TARGET, " href=\""),
        "pageStyle": page_style(html),
        "remoteImages": remote_images,
        "trackers": trackers,
        "hasQuotes": mail.has_quotes,
        "declaresDarkScheme": mail.declares_dark_scheme,
    })
}

/// The colours a mail gives its own `<body>`, as a style. The sanitizer hands out only what is
/// inside of that, and light words made for a dark page would be left without it.
fn page_style(html: &str) -> String {
    // The first such tag that is not in a comment or a style sheet.
    static BODY: LazyLock<Regex> = LazyLock::new(|| {
        let skipped = r"<!--.*?-->|<(?:style|script|title)\b.*?</(?:style|script|title)\s*>";
        Regex::new(&format!(r#"(?is){skipped}|<body\b((?:[^>"']|"[^"]*"|'[^']*')*)>"#)).unwrap()
    });
    static ATTRIBUTE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?is)([\w-]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'>]+))"#).unwrap());
    static LEFT_OUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)url\([^)]*\)|!\s*important").unwrap());
    // Words, numbers and colours: nothing that leads anywhere.
    static PLAIN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(?:[#\w.%-]+|rgba?\([\d\s.,%/]+\)|\s+)+$").unwrap());

    let Some(body) = BODY.captures_iter(html).find_map(|tag| tag.get(1)) else { return String::new() };
    let attributes: Vec<(String, String)> = ATTRIBUTE
        .captures_iter(body.as_str())
        .map(|found| {
            let value = found.iter().skip(2).flatten().next().map_or("", |value| value.as_str());
            (found[1].to_ascii_lowercase(), value.replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&"))
        })
        .collect();
    let value = |wanted: &str| attributes.iter().find(|(name, _)| name == wanted).map_or("", |(_, value)| value);
    let written = [("background-color", value("bgcolor")), ("color", value("text"))]
        .into_iter()
        .chain(value("style").split(';').filter_map(|declaration| declaration.split_once(':')));
    let mut style = String::new();
    for (name, value) in written {
        let name = name.trim().to_ascii_lowercase();
        let value = LEFT_OUT.replace_all(value, "");
        let value = value.trim();
        if matches!(name.as_str(), "background" | "background-color" | "color") && PLAIN.is_match(value) {
            style += &format!("{name}:{value};");
        }
    }
    style
}

/// The plain text of a mail body, as the mail code makes it for mail without any.
pub fn text(html: &str) -> String {
    mail_parser::decoders::html::html_to_text(html)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepared(html: &str, show: bool, block: bool) -> Value {
        prepare(html, show, block, BTreeMap::new())
    }

    #[test]
    fn blocked_images_keep_their_place_without_an_address() {
        let mail = r#"<p>Hi</p><img src="https://images.example.test/a.png" width="300" height="200"><img src="https://images.example.test/open.gif" width="1" height="1">"#;
        let blocked = prepared(mail, false, true);
        assert_eq!((blocked["remoteImages"].as_u64(), blocked["trackers"].as_u64()), (Some(1), Some(1)));
        let html = blocked["html"].as_str().unwrap();
        assert!(html.contains("<img") && !html.contains(" src=\"https:"), "{html}");

        let shown = prepared(mail, true, true);
        let html = shown["html"].as_str().unwrap();
        assert!(html.contains("src=\"https://images.example.test/a.png\"") && !html.contains("open.gif"), "{html}");
        assert_eq!((shown["remoteImages"].as_u64(), shown["trackers"].as_u64()), (Some(1), Some(1)));
    }

    #[test]
    fn links_keep_only_addresses_the_app_may_open() {
        let mail = r#"<a href="https://example.com/a?b=1&amp;c=2">one</a><a href="javascript:alert(1)">two</a><a href="mailto:hi@example.com">three</a><script>alert(1)</script>"#;
        let html = prepared(mail, false, true)["html"].as_str().unwrap().to_owned();
        assert!(html.contains(r#"href="https://example.com/a?b=1&amp;c=2""#), "{html}");
        assert!(html.contains(r#"href="mailto:hi@example.com""#), "{html}");
        assert!(!html.contains("javascript") && !html.contains("<script") && !html.contains("data-waftmail-link"), "{html}");
    }

    #[test]
    fn inline_images_are_filled_in_or_left_to_the_web_view() {
        let mail = r#"<img src="cid:one@example.com"><img src="cid:two@example.com">"#;
        let picture = "data:image/png;base64,iVBORw0KGgo=";
        let images = BTreeMap::from([("<one@example.com>".to_owned(), picture.to_owned())]);
        let html = prepare(mail, false, true, images)["html"].as_str().unwrap().to_owned();
        assert!(html.contains(picture) && html.contains("cid:two@example.com") && !html.contains("cid:one"), "{html}");
    }

    fn page(html: &str) -> String {
        prepared(html, true, true)["pageStyle"].as_str().unwrap().to_owned()
    }

    #[test]
    fn the_page_a_mail_was_written_on_keeps_its_colours() {
        assert_eq!(page("<p>Hi</p>"), "");
        assert_eq!(page("<html><body><p>Hi</p></body></html>"), "");
        assert_eq!(page(r##"<BODY bgcolor="#101820" text=white><p>Hi</p>"##), "background-color:#101820;color:white;");
        let styled = r##"<body class="a>b" style='margin:0; Background-Color: rgb(16, 24, 32) !important; color:#FFF; font-family:&quot;Arial&quot;'>"##;
        assert_eq!(page(styled), "background-color:rgb(16, 24, 32);color:#FFF;");
        // What comes later counts, as in any style.
        let twice = r##"<body bgcolor="#ffffff" style="background-color:#000">"##;
        assert_eq!(page(twice), "background-color:#ffffff;background-color:#000;");
    }

    #[test]
    fn nothing_but_colours_comes_from_the_page() {
        let picture = r##"<body style="background:#000 url(&quot;https://images.example.test/a.png?b=1&amp;c=2&quot;) no-repeat top">"##;
        assert_eq!(page(picture), "background:#000  no-repeat top;");
        let others = [
            "url(https://images.example.test/a", "url(//images.example.test/a", "red\"onload=\"alert(1)", "red}*{color:blue",
            "image-set(\"a\" 1x)", "var(--ink)", "\\75rl(a)",
        ];
        for value in others {
            assert_eq!(page(&format!("<body style='background:{value}'>")), "", "{value}");
        }
        // Neither a comment nor a style sheet has a page.
        let head = r#"<!--[if mso]><body bgcolor="black"><![endif]--><style>/* <body bgcolor="navy"> */</style>"#;
        assert_eq!(page(head), "");
        assert_eq!(page(&format!(r#"{head}<body bgcolor="white">"#)), "background-color:white;");
    }

    #[test]
    fn plain_text_keeps_the_paragraphs() {
        assert_eq!(text("<p>Hello</p><p>World &amp; all</p>").trim(), "Hello\nWorld & all");
    }
}
