//! The mail HTML sanitizer, ported from `src/lib/emailSanitizer.ts` so the native reader shows
//! what the WebView reader shows.
//!
//! [`sanitize_email_html`] does what `sanitizeEmailHtml` does, step by step:
//!
//! 1. parse the mail as a whole document (`DOMParser`, so a `<style>` in `<head>` is dropped
//!    with the head) and keep `<body>`, with the mail's leading whitespace put back;
//! 2. run DOMPurify on it in place with WaftMail's configuration ([`purify`]);
//! 3. classify tracking pixels, strip `srcset`/`background`, block remote pictures (with the
//!    placeholder images and inline style edits, [`style`]), map `cid:` pictures to their
//!    attachments, move link targets to `data-waftmail-link`, mark quoted history and drop
//!    `<font size face>`;
//! 4. serialize the body's children like `innerHTML`.
//!
//! `native/crates/mail-html/tests/sanitize_equivalence.rs` compares the result, DOM node by DOM
//! node and as serialized HTML, with the TypeScript sanitizer run in WebKit.

pub(crate) mod dom;
mod fastpath;
pub(crate) mod js;
mod lists;
mod purify;
pub(crate) mod style;
mod style_props;

use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use html5ever::interface::QuirksMode;
use html5ever::ns;
use regex::Regex;

use dom::{Attr, Data, Dom, NodeId};

/// An attachment a `cid:` picture can refer to (`AttachmentInfo` in the app).
#[derive(Clone, Debug, Default)]
pub struct InlineAttachment {
    /// The part's Content-ID, with or without angle brackets.
    pub content_id: Option<String>,
    /// A `data:` URL of the part's image.
    pub preview_data_url: Option<String>,
}

/// The options of `sanitizeEmailHtml`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SanitizeOptions<'a> {
    pub allow_remote_images: bool,
    pub block_trackers: bool,
    pub attachments: &'a [InlineAttachment],
}

/// The result of `sanitizeEmailHtml` (`SanitizedEmailResult`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SanitizedEmail {
    /// The sanitized body's inner HTML.
    pub html: String,
    /// Remote pictures replaced by a placeholder (or whose remote `srcset` was dropped).
    pub blocked_image_count: usize,
    /// Tracking pixels removed or neutralized.
    pub blocked_tracker_count: usize,
    /// The trackers' vendors, sorted.
    pub blocked_tracker_vendors: Vec<String>,
    /// Whether quoted history was found (and marked with `waftmail-quote-block`).
    pub has_quotes: bool,
    /// Whether the mail declares `<meta name="color-scheme" content="... dark">`.
    pub declares_dark_scheme: bool,
    /// Set when the TypeScript sanitizer throws on this mail (DOMPurify refuses to return
    /// the body, or the mail is a frameset document), so the WebView reader shows no body.
    /// `html` is then empty.
    pub error: Option<&'static str>,
}

/// Sanitizes a mail body for the reader, like `sanitizeEmailHtml` in `emailSanitizer.ts`.
pub fn sanitize_email_html(raw_html: &str, options: &SanitizeOptions<'_>) -> SanitizedEmail {
    crate::perf::time("waft:sanitize", || sanitize(raw_html, options).0)
}

/// A node of the sanitized DOM, for the equivalence tests (the flat format of
/// `native/scripts/sanitize-export-entry.ts`).
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DumpNode {
    Element { depth: usize, ns: String, local: String, prefix: String, attrs: Vec<(String, String, String)> },
    Text { depth: usize, data: String },
    Comment { depth: usize, data: String },
    ProcessingInstruction { depth: usize, target: String, data: String },
    /// A template's content follows.
    Content { depth: usize },
}

/// [`sanitize_email_html`], plus the sanitized body's DOM (`None` when sanitizing failed)
/// and whether the document was parsed in quirks mode.
#[doc(hidden)]
pub fn sanitize_email_html_with_dom(raw_html: &str, options: &SanitizeOptions<'_>) -> (SanitizedEmail, Option<Vec<DumpNode>>, bool) {
    sanitize(raw_html, options)
}

/// The property names DOMPurify's clobbering check treats as taken (a copy of WebKit's;
/// the equivalence test compares it with the engine).
#[doc(hidden)]
pub fn clobber_names() -> &'static [&'static str] {
    lists::CLOBBER_NAMES
}

fn sanitize(raw_html: &str, options: &SanitizeOptions<'_>) -> (SanitizedEmail, Option<Vec<DumpNode>>, bool) {
    let declares_dark_scheme = dark_scheme_meta().is_match(raw_html.as_bytes());
    let mut dom = Dom::parse_document(raw_html);
    let quirks = dom.quirks == QuirksMode::Quirks;
    let failed = |error| (SanitizedEmail { declares_dark_scheme, error: Some(error), ..Default::default() }, None, quirks);

    // `document.body` is a <frameset> in a frameset document: the sanitizer then takes
    // DOMPurify's string path, which finds no <body> and returns null, and throws.
    let Some(body) = dom::document_body(&dom).filter(|&b| dom.is_html(b, "body")) else {
        return failed("null is not an object (evaluating 'doc.querySelectorAll')");
    };
    // DOMPurify's own string parser keeps whitespace in front of a full document.
    let prefix_len = raw_html.bytes().take_while(|b| matches!(b, b'\r' | b'\n' | b'\t' | b' ')).count();
    if prefix_len > 0 {
        let text = dom.create(Data::Text(raw_html[..prefix_len].to_owned()));
        let first = dom.first_child(body);
        dom.insert_before(body, text, first);
    }
    if let Err(error) = purify::sanitize_in_place(&mut dom, body) {
        return failed(error);
    }

    let mut result = SanitizedEmail { declares_dark_scheme, ..Default::default() };
    let cid_map = cid_map(options.attachments);
    classify_pictures(&mut dom, body, options, &mut result);
    if !options.allow_remote_images {
        for node in dom.descendant_elements(body) {
            if dom.attr_no_ns(node, "background").is_some() {
                dom.remove_attribute(node, "background");
            }
        }
    }
    block_pictures(&mut dom, body, options, &cid_map, &mut result);
    rewrite_links(&mut dom, body);
    result.has_quotes = mark_quotes(&mut dom, body);
    for node in dom.descendant_elements(body) {
        if dom.local_name(node) == Some("font") {
            dom.remove_attribute(node, "size");
            dom.remove_attribute(node, "face");
        }
    }
    result.html = dom.inner_html(body);
    let tree = dom.dump(body);
    (result, Some(tree), quirks)
}

/// `/<meta[^>]+name=["']color-scheme["'][^>]+content=["'][^"']*dark/i`, on bytes with ASCII
/// case folding as a non-Unicode JS RegExp does.
fn dark_scheme_meta() -> &'static regex::bytes::Regex {
    static RE: OnceLock<regex::bytes::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::bytes::Regex::new(r#"(?i-u)<meta[^>]+name=["']color-scheme["'][^>]+content=["'][^"']*dark"#).unwrap()
    })
}

// ----- trackers and remote pictures -------------------------------------------------------------

struct Vendor {
    name: String,
    host: Regex,
    path: Regex,
}

struct TrackerRules {
    vendors: Vec<Vendor>,
    tiny_dimension: Regex,
}

/// `src/lib/trackerRules.json`; the crate keeps a copy, which the tests compare with it.
pub(crate) const TRACKER_RULES_JSON: &str = include_str!("sanitize/trackerRules.json");

fn tracker_rules() -> &'static TrackerRules {
    static RULES: OnceLock<TrackerRules> = OnceLock::new();
    RULES.get_or_init(|| {
        let json: serde_json::Value = serde_json::from_str(TRACKER_RULES_JSON).expect("tracker rules");
        let vendors = json["vendors"]
            .as_array()
            .expect("vendors")
            .iter()
            .map(|v| Vendor {
                name: v["name"].as_str().unwrap().to_owned(),
                host: js_regex(v["host"].as_str().unwrap(), false),
                path: js_regex(v["path"].as_str().unwrap(), false),
            })
            .collect();
        TrackerRules { vendors, tiny_dimension: js_regex(json["tinyDimension"].as_str().unwrap(), true) }
    })
}

/// A JavaScript RegExp source as a `regex` pattern. The rules only use syntax both share;
/// `\d` is ASCII in JavaScript.
fn js_regex(source: &str, ignore_case: bool) -> Regex {
    let pattern = source.replace(r"\d", "[0-9]");
    regex::RegexBuilder::new(&pattern).case_insensitive(ignore_case).build().expect("tracker rule pattern")
}

/// `remoteUrl`: the URL when it is http(s), with `//` taken as `https:`.
fn remote_url(value: &str) -> Option<url::Url> {
    let url = if value.starts_with("//") { url::Url::parse(&format!("https:{value}")) } else { url::Url::parse(value) };
    url.ok().filter(|u| u.scheme() == "http" || u.scheme() == "https")
}

/// The vendor whose rules match a remote URL.
fn vendor_of(url: &url::Url) -> Option<&'static Vendor> {
    let host = url.host_str().unwrap_or("");
    let host = host.strip_suffix('.').unwrap_or(host);
    tracker_rules().vendors.iter().find(|v| v.host.is_match(host) && v.path.is_match(url.path()))
}

/// The first loop of `sanitizeEmailHtml`: tracking pixels among `img, picture source[srcset]`,
/// classified before `srcset` is removed so alternates obey the same rules.
fn classify_pictures(dom: &mut Dom, body: NodeId, options: &SanitizeOptions<'_>, result: &mut SanitizedEmail) {
    let mut vendors = BTreeSet::new();
    let nodes: Vec<NodeId> = dom
        .descendant_elements(body)
        .into_iter()
        .filter(|&n| match dom.local_name(n) {
            Some("img") => true,
            Some("source") => dom.attr_no_ns(n, "srcset").is_some() && has_ancestor(dom, n, body, "picture"),
            _ => false,
        })
        .collect();
    let rules = tracker_rules();
    for node in nodes {
        let src = js::trim(dom.get_attribute(node, "src").unwrap_or("")).to_owned();
        let candidates: Vec<String> = dom
            .get_attribute(node, "srcset")
            .unwrap_or("")
            .split(',')
            .map(|candidate| js::trim(candidate).split(js::is_space).next().unwrap_or("").to_owned())
            .filter(|c| !c.is_empty())
            .collect();
        let urls: Vec<Option<url::Url>> =
            std::iter::once(src.as_str()).chain(candidates.iter().map(String::as_str)).map(remote_url).collect();
        let tiny = ["width", "height"]
            .iter()
            .all(|attr| rules.tiny_dimension.is_match(js::trim(dom.get_attribute(node, attr).unwrap_or(""))));
        let found: Vec<Option<&Vendor>> = urls.iter().map(|u| u.as_ref().and_then(vendor_of)).collect();
        let known: Vec<&Vendor> = found.iter().flatten().copied().collect();
        if options.block_trackers && (!known.is_empty() || (tiny && urls.iter().any(Option::is_some))) {
            result.blocked_tracker_count += 1;
            for vendor in &known {
                vendors.insert(vendor.name.clone());
            }
            if known.is_empty() {
                vendors.insert("微型远程图片".to_owned());
            }
            if tiny || found[0].is_some() || dom.is_html(node, "source") {
                dom.detach(node);
                continue;
            }
            dom.remove_attribute(node, "srcset");
        }
        if !options.allow_remote_images && dom.has_attribute(node, "srcset") {
            if src.is_empty() && candidates.iter().any(|c| remote_url(c).is_some()) {
                result.blocked_image_count += 1;
            }
            dom.remove_attribute(node, "srcset");
        }
    }
    result.blocked_tracker_vendors = vendors.into_iter().collect();
}

fn has_ancestor(dom: &Dom, node: NodeId, root: NodeId, local: &str) -> bool {
    let mut current = dom.parent(node);
    while let Some(n) = current {
        if dom.local_name(n) == Some(local) {
            return true;
        }
        if n == root {
            // `querySelectorAll` on the body still matches ancestors above it.
            current = dom.parent(n);
            continue;
        }
        current = dom.parent(n);
    }
    false
}

/// `cid:` keys (lower case, no angle brackets) to preview URLs; a later part wins.
fn cid_map(attachments: &[InlineAttachment]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for attachment in attachments {
        let (Some(id), Some(url)) = (&attachment.content_id, &attachment.preview_data_url) else { continue };
        if id.is_empty() || url.is_empty() {
            continue;
        }
        let key = cid_key(id);
        if !key.is_empty() {
            map.insert(key, url.clone());
        }
    }
    map
}

/// `.trim().replace(/^<|>$/g, "").toLowerCase()`.
fn cid_key(value: &str) -> String {
    let value = js::trim(value);
    let value = value.strip_prefix('<').unwrap_or(value);
    let value = value.strip_suffix('>').unwrap_or(value);
    js::to_lower(value)
}

const TINY_TRANSPARENT_SVG: &str = "data:image/svg+xml;utf8,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%20width%3D%221%22%20height%3D%221%22%20viewBox%3D%220%200%201%201%22%3E%3C%2Fsvg%3E";

/// `BLOCKED_IMAGE_SVG` (`encodeURIComponent` of the placeholder picture).
fn blocked_image_svg() -> &'static str {
    static SVG: OnceLock<String> = OnceLock::new();
    SVG.get_or_init(|| {
        let svg = concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="160" height="72" viewBox="0 0 160 72">"#,
            r#"<rect x="0.5" y="0.5" width="159" height="71" rx="8" fill="rgba(128,128,128,0.08)" stroke="rgba(128,128,128,0.22)"/>"#,
            r#"<rect x="68" y="24" width="24" height="18" rx="3" fill="none" stroke="rgba(128,128,128,0.5)" stroke-width="1.5"/>"#,
            r#"<circle cx="75" cy="30" r="2" fill="rgba(128,128,128,0.5)"/>"#,
            r#"<path d="M70 40l6-6 4 4 4-3 6 5" fill="none" stroke="rgba(128,128,128,0.5)" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
            "</svg>"
        );
        format!("data:image/svg+xml;utf8,{}", encode_uri_component(svg))
    })
}

/// `encodeURIComponent`.
fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The `<img>` loop: `cid:` pictures from attachments, remote pictures blocked behind a
/// placeholder, or allowed without a referrer.
fn block_pictures(
    dom: &mut Dom,
    body: NodeId,
    options: &SanitizeOptions<'_>,
    cid_map: &HashMap<String, String>,
    result: &mut SanitizedEmail,
) {
    let quirks = dom.quirks == QuirksMode::Quirks;
    let images: Vec<NodeId> = dom.descendant_elements(body).into_iter().filter(|&n| dom.local_name(n) == Some("img")).collect();
    for img in images {
        let src = js::trim(dom.get_attribute(img, "src").unwrap_or("")).to_owned();
        let external = !src.is_empty()
            && !(js::starts_with_ignore_ascii_case(&src, "data:")
                || js::starts_with_ignore_ascii_case(&src, "cid:")
                || src.starts_with('#'));
        if js::starts_with_ignore_ascii_case(&src, "cid:") {
            if let Some(url) = cid_map.get(&cid_key(&src[4..])) {
                dom.set_attribute(img, "src", url);
            }
            continue;
        }
        let small = |attr: &str, dom: &Dom| js::parse_int_at_most(dom.get_attribute(img, attr).unwrap_or(""), 48) == Some(true);
        if !options.allow_remote_images && external {
            result.blocked_image_count += 1;
            dom.set_attribute(img, "data-waftmail-blocked-src", &src);
            let small_icon = small("width", dom) || small("height", dom);
            dom.set_attribute(img, "src", if small_icon { TINY_TRANSPARENT_SVG } else { blocked_image_svg() });
            if !small_icon {
                let current = dom.get_attribute(img, "style").map(str::to_owned);
                let edits = [("max-width", "100%"), ("height", "auto"), ("border-radius", "6px")];
                if let Some(style) = style::set_inline_properties(current.as_deref(), &edits, quirks) {
                    dom.set_attribute(img, "style", &style);
                }
            }
        } else if external {
            dom.set_attribute(img, "referrerpolicy", "no-referrer");
            dom.set_attribute(img, "loading", "eager");
        }
    }
}

/// Link targets move to `data-waftmail-link` (the reader opens them itself); nothing else
/// a link could do survives.
fn rewrite_links(dom: &mut Dom, body: NodeId) {
    let links: Vec<NodeId> =
        dom.descendant_elements(body).into_iter().filter(|&n| matches!(dom.local_name(n), Some("a" | "area"))).collect();
    for link in links {
        let href = [dom.get_attribute(link, "href"), dom.get_attribute(link, "xlink:href")]
            .into_iter()
            .flatten()
            .find(|v| !v.is_empty())
            .unwrap_or("");
        let href = js::trim(href).to_owned();
        for attr in ["href", "xlink:href", "ping", "download", "target", "data-waftmail-link"] {
            dom.remove_attribute(link, attr);
        }
        let lower = href.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
            dom.set_attribute(link, "data-waftmail-link", &href);
            dom.remove_attribute(link, "role");
            dom.remove_attribute(link, "tabindex");
        }
    }
}

// ----- quoted history --------------------------------------------------------------------------

/// A compound selector of the quote markers: `#id`, `.class`, `tag[attr op value]`.
enum Selector {
    Id(&'static str),
    Class(&'static str),
    AttrEquals { tag: &'static str, attr: &'static str, value: &'static str, legacy_case_insensitive: bool },
}

/// `quoteSelectors`, in order.
const QUOTE_SELECTORS: &[Selector] = &[
    Selector::Class("gmail_quote"),
    Selector::AttrEquals { tag: "blockquote", attr: "type", value: "cite", legacy_case_insensitive: true },
    Selector::Id("appendonsend"),
    Selector::Class("yahoo_quoted"),
    Selector::AttrEquals { tag: "div", attr: "data-marker", value: "__QUOTED_TEXT__", legacy_case_insensitive: false },
    Selector::Class("moz-cite-prefix"),
];

fn matches(dom: &Dom, node: NodeId, selector: &Selector) -> bool {
    let quirks = dom.quirks == QuirksMode::Quirks;
    let eq = |a: &str, b: &str| if quirks { a.eq_ignore_ascii_case(b) } else { a == b };
    match selector {
        Selector::Id(id) => dom.attr_no_ns(node, "id").is_some_and(|v| eq(v, id)),
        Selector::Class(class) => {
            dom.attr_no_ns(node, "class").is_some_and(|v| v.split(is_ascii_whitespace).any(|c| eq(c, class)))
        }
        Selector::AttrEquals { tag, attr, value, legacy_case_insensitive } => {
            dom.local_name(node) == Some(tag)
                && dom.attr_no_ns(node, attr).is_some_and(|v| {
                    // HTML's attribute values matched case-insensitively (`type` is one).
                    let html = dom.element(node).is_some_and(|e| e.name.ns == ns!(html));
                    if *legacy_case_insensitive && html {
                        v.eq_ignore_ascii_case(value)
                    } else {
                        v == *value
                    }
                })
        }
    }
}

fn is_ascii_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{c}' | '\r' | ' ')
}

/// Marks quoted history: `wrapReplyHistory`, then the first match of each quote selector gets
/// the `waftmail-quote-block` class.
fn mark_quotes(dom: &mut Dom, body: NodeId) -> bool {
    let mut has_quotes = wrap_reply_history(dom, body);
    for selector in QUOTE_SELECTORS {
        let found = dom.descendant_elements(body).into_iter().find(|&n| matches(dom, n, selector));
        if let Some(found) = found {
            add_class(dom, found, "waftmail-quote-block");
            has_quotes = true;
        }
    }
    has_quotes
}

/// `classList.add(token)`: the class list is rewritten as its de-duplicated tokens.
fn add_class(dom: &mut Dom, node: NodeId, token: &str) {
    let mut tokens: Vec<String> = Vec::new();
    for t in dom.attr_no_ns(node, "class").unwrap_or("").split(is_ascii_whitespace).filter(|t| !t.is_empty()) {
        if !tokens.iter().any(|existing| existing == t) {
            tokens.push(t.to_owned());
        }
    }
    if !tokens.iter().any(|t| t == token) {
        tokens.push(token.to_owned());
    }
    dom.set_attr_no_ns(node, "class", tokens.join(" "));
}

const HEADING_LABELS: [&[&str]; 4] = [
    &["from", "von", "de", "da", "发件人", "寄件者", "差出人"],
    &["sent", "date", "gesendet", "enviado", "envoyé", "inviato", "发送时间", "寄件日期", "送信日時"],
    &["to", "an", "para", "à", "a", "收件人", "收件者", "宛先"],
    &["subject", "betreff", "asunto", "objet", "oggetto", "主题", "主旨", "件名"],
];

/// `wrapReplyHistory`: from Outlook's forwarded/reply header on, everything is moved into a
/// `div.waftmail-quote-block`.
fn wrap_reply_history(dom: &mut Dom, body: NodeId) -> bool {
    let quirks = dom.quirks == QuirksMode::Quirks;
    let elements = dom.descendant_elements(body);
    let mut start = elements.iter().copied().find(|&n| {
        dom.attr_no_ns(n, "id").is_some_and(|id| if quirks { id.eq_ignore_ascii_case("divRplyFwdMsg") } else { id == "divRplyFwdMsg" })
    });
    if start.is_none() {
        start = elements.iter().copied().find(|&n| {
            if dom.local_name(n) != Some("div") {
                return false;
            }
            let Some(style) = dom.attr_no_ns(n, "style") else { return false };
            if !style.to_ascii_lowercase().contains("border-top") {
                return false;
            }
            let inside = dom.descendant_elements(n);
            if !inside.iter().any(|&d| dom.local_name(d) == Some("br")) {
                return false;
            }
            let labels: Vec<String> = inside
                .iter()
                .filter(|&&d| matches!(dom.local_name(d), Some("b" | "strong")))
                .map(|&d| {
                    let text = dom.text_content(d);
                    let text = js::trim(&text);
                    let text = text.strip_suffix([':', '：']).unwrap_or(text);
                    js::trim(text).to_owned()
                })
                .collect();
            HEADING_LABELS.iter().all(|alternatives| labels.iter().any(|l| js::equals_any_ignore_case(l, alternatives)))
        });
    }
    let Some(mut start) = start else { return false };
    while let Some(parent) = dom.parent(start) {
        let only_child = dom.children(parent).filter(|&c| dom.is_element(c)).count() == 1;
        let text_beside = dom.children(parent).any(|c| dom.text(c).is_some_and(|t| !js::trim(t).is_empty()));
        if dom.is_html(parent, "div") && only_child && !text_beside {
            start = parent;
        } else {
            break;
        }
    }
    let quote = dom.create_element(
        dom::html_name("div"),
        vec![Attr { name: html5ever::QualName::new(None, ns!(), html5ever::LocalName::from("class")), value: "waftmail-quote-block".into() }],
    );
    let parent = dom.parent(start).expect("start is inside the body");
    dom.insert_before(parent, quote, Some(start));
    while let Some(next) = dom.next_sibling(quote) {
        dom.append(quote, next);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracker_rules_parse() {
        assert!(tracker_rules().vendors.len() > 10);
        assert!(tracker_rules().tiny_dimension.is_match("1PX"));
    }

    #[test]
    fn placeholder_pictures_match_the_app() {
        assert_eq!(
            TINY_TRANSPARENT_SVG,
            format!(
                "data:image/svg+xml;utf8,{}",
                encode_uri_component(r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1" viewBox="0 0 1 1"></svg>"#)
            )
        );
    }

    #[test]
    fn head_style_is_dropped_and_body_kept() {
        let out = sanitize_email_html(
            "<html><head><style>p{color:red}</style></head><body><p onclick=x>Hi<script>x</script></p></body></html>",
            &SanitizeOptions::default(),
        );
        assert_eq!(out.html, "<p>Hi</p>");
    }
}
