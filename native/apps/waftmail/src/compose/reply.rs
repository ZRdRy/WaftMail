//! Reply, reply-all and forward: `src/lib/reply.ts` and `src/lib/replyQuote.ts`, line for line.
//!
//! The DOM work (DOMPurify with the quote allowlists, `template.innerHTML`, `querySelectorAll`)
//! runs on the WebKit-equivalent parser and sanitizer in `super::purify`. The tests in
//! `super::tests` compare every function with what the TypeScript returns in WebKit
//! (`native/fixtures/compose/reply-cases.json`, from `native/scripts/export-reply.mjs`).

use serde::{Deserialize, Serialize};
use waftmail_core::models::{MessageDetail, Participant};

use super::purify::{self, js_trim, Config, Data, Dom, NodeId};
use crate::i18n::Lang;

const QUOTE: Config<'static> = Config {
    tags: &[
        "div", "span", "p", "br", "hr", "strong", "em", "u", "b", "i", "s", "del", "code", "pre", "blockquote", "ol", "ul",
        "li", "a", "table", "thead", "tbody", "tfoot", "tr", "td", "th", "h1", "h2", "h3", "h4", "h5", "h6",
    ],
    attrs: &["href", "colspan", "rowspan"],
};

const INLINE_QUOTE: Config<'static> = Config {
    tags: &["p", "br", "strong", "em", "u", "b", "i", "s", "code", "pre", "blockquote", "ol", "ul", "li", "a", "h1", "h2", "h3", "h4"],
    attrs: &["href"],
};

const FORWARD: Config<'static> = Config {
    tags: &["p", "br", "strong", "em", "u", "blockquote", "b", "i", "ol", "ul", "li", "pre", "a", "table", "tr", "td", "th"],
    attrs: &["href"],
};

const SAFE_HREF_PROTOCOLS: &[&str] = &["http", "https", "mailto"];

/// `QuotedReply`: the original message under a reply, kept apart from the editor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuotedReply {
    pub attribution: String,
    pub html: String,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReplyMode {
    Reply,
    ReplyAll,
    Forward,
}

/// What `replyFields` returns: the compose fields of a reply or forward.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyFields {
    pub mode: ReplyMode,
    pub reply_notice: String,
    pub account_id: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub html_body: String,
    pub quoted_reply: Option<QuotedReply>,
    pub thread_id: String,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
}

/// A local date and time: year, month (1-12), day, hour, minute, as `new Date(ms)` reads them.
pub type LocalTime = [i64; 5];

/// The local calendar fields of a timestamp in milliseconds, in this machine's time zone.
pub fn local_time(ms: i64) -> LocalTime {
    use chrono::{Datelike, Local, TimeZone, Timelike};
    match Local.timestamp_millis_opt(ms).earliest() {
        Some(t) => [t.year() as i64, t.month() as i64, t.day() as i64, t.hour() as i64, t.minute() as i64],
        None => [1970, 1, 1, 0, 0],
    }
}

/// `uiText(source, ...values)`: one pass over `{n}` tokens, as `translate` does.
pub(crate) fn ui_text(lang: Lang, source: &str, values: &[&str]) -> String {
    let pattern = lang.t(source);
    let mut out = String::with_capacity(pattern.len());
    let mut rest = pattern.as_str();
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && after.as_bytes().get(digits) == Some(&b'}') {
            let token = &rest[open..open + digits + 2];
            match after[..digits].parse::<usize>().ok().and_then(|i| values.get(i)) {
                Some(v) => out.push_str(v),
                None => out.push_str(token),
            }
            rest = &after[digits + 1..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// `escapeText` (reply.ts): no apostrophes.
pub fn escape_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// `escapeQuoteHtml` (replyQuote.ts): with apostrophes.
pub fn escape_quote_html(value: &str) -> String {
    escape_text(value).replace('\'', "&#39;")
}

/// `formatQuotedSender`.
pub fn format_quoted_sender(name: &str, email: &str) -> String {
    let name = js_trim(name);
    let email = js_trim(email);
    if !name.is_empty() && !email.is_empty() && js_lower(name) != js_lower(email) {
        return format!("{name} <{email}>");
    }
    if email.is_empty() { name.to_owned() } else { email.to_owned() }
}

fn js_lower(s: &str) -> String {
    purify::js_to_lower(s)
}

/// `text.replace(/\r\n?/g, "\n")`.
fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `String.prototype.trimEnd`.
fn trim_end(s: &str) -> &str {
    s.trim_end_matches(purify::is_js_space)
}

/// `plainTextToQuoteHtml`.
pub fn plain_text_to_quote_html(text: &str) -> String {
    let normalized = normalize_newlines(text);
    let normalized = trim_end(&normalized);
    if js_trim(normalized).is_empty() {
        return String::new();
    }
    split_paragraphs(normalized)
        .into_iter()
        .map(|p| format!("<p>{}</p>", escape_quote_html(p).replace('\n', "<br>")))
        .collect()
}

/// `split(/\n{2,}/)`.
fn split_paragraphs(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\n' && bytes.get(i + 1) == Some(&b'\n') {
            let mut j = i;
            while j < bytes.len() && bytes[j] == b'\n' {
                j += 1;
            }
            parts.push(&s[start..i]);
            start = j;
            i = j;
        } else {
            i += 1;
        }
    }
    parts.push(&s[start..]);
    parts
}

/// `formatQuotedPlainText`.
pub fn format_quoted_plain_text(quote: &QuotedReply) -> String {
    let normalized = normalize_newlines(&quote.text);
    let lines: Vec<String> = trim_end(&normalized)
        .split('\n')
        .map(|line| if line.is_empty() { ">".to_owned() } else { format!("> {line}") })
        .collect();
    let lines = lines.join("\n");
    if quote.attribution.is_empty() { lines } else { format!("{}\n{lines}", quote.attribution) }
}

/// `appendQuotedText`.
pub fn append_quoted_text(authored_text: &str, quote: Option<&QuotedReply>) -> String {
    let Some(quote) = quote else { return authored_text.to_owned() };
    let block = format_quoted_plain_text(quote);
    // `replace(/\s+$/, "")`.
    let body = trim_end(authored_text);
    if js_trim(body).is_empty() { block } else { format!("{body}\n\n{block}") }
}

/// `appendQuotedHtml`: the quote as it is saved and sent under the authored HTML.
pub fn append_quoted_html(authored_html: &str, quote: Option<&QuotedReply>) -> String {
    let Some(quote) = quote else { return authored_html.to_owned() };
    format!(
        "{authored_html}<div class=\"gmail_quote\" data-waftmail-reply-quote=\"1\" style=\"margin-top:16px\">\
         <div class=\"gmail_attr\" data-waftmail-quote-attr=\"1\" style=\"margin-bottom:6px;color:#6e6e73;font-size:12.5px\">{}</div>\
         <blockquote type=\"cite\" data-waftmail-quote-body=\"1\" style=\"margin:0 0 0 0.8ex;border-left:2px solid #d1d5db;padding-left:1ex\">{}</blockquote>\
         </div>",
        escape_quote_html(&quote.attribution),
        quote.html
    )
}

// ----- DOM helpers -----------------------------------------------------------------------------

/// The elements under `root` in tree order (`querySelectorAll`; template contents excluded).
fn elements_under(dom: &Dom, root: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut next = dom.first_child(root);
    while let Some(n) = next {
        if dom.is_element(n) {
            out.push(n);
        }
        next = dom.following(n, root);
    }
    out
}

/// A type selector of lower-case `name`: an HTML element of that name, or a foreign one whose
/// local name is exactly it.
fn is_named(dom: &Dom, node: NodeId, name: &str) -> bool {
    dom.element(node).is_some_and(|e| &*e.name.local == name)
}

fn next_element_sibling(dom: &Dom, node: NodeId) -> Option<NodeId> {
    let mut next = dom.next_sibling(node);
    while let Some(n) = next {
        if dom.is_element(n) {
            return Some(n);
        }
        next = dom.next_sibling(n);
    }
    None
}

/// `stripUnsafeLinks`: an `href` that is not http(s) or mailto once resolved goes.
fn strip_unsafe_links(dom: &mut Dom, root: NodeId) {
    let base = url::Url::parse("https://waftmail.invalid").expect("base URL");
    for anchor in elements_under(dom, root) {
        if !is_named(dom, anchor, "a") {
            continue;
        }
        let Some(href) = dom.attr_no_ns(anchor, "href") else { continue };
        let raw = js_trim(href);
        let safe = url::Url::options()
            .base_url(Some(&base))
            .parse(raw)
            .is_ok_and(|u| SAFE_HREF_PROTOCOLS.contains(&u.scheme()));
        if !safe {
            remove_attr_no_ns(dom, anchor, "href");
        }
    }
}

fn remove_attr_no_ns(dom: &mut Dom, node: NodeId, local: &str) {
    if let Some(e) = dom.element_mut(node) {
        if let Some(i) = e.attrs.iter().position(|a| a.name.ns.is_empty() && &*a.name.local == local) {
            e.attrs.remove(i);
        }
    }
}

/// The upper-case `tagName` of an HTML element (foreign elements never match the lists).
fn html_tag(dom: &Dom, node: NodeId) -> Option<&str> {
    dom.element(node).filter(|e| e.name.ns == html5ever::ns!(html)).map(|e| &*e.name.local)
}

/// `fragmentToReadableText`.
fn fragment_to_readable_text(dom: &Dom, root: NodeId) -> String {
    const BLOCKS: &[&str] = &["p", "div", "tr", "li", "blockquote", "pre", "hr", "h1", "h2", "h3", "h4", "h5", "h6"];
    struct Parts {
        text: String,
        /// Whether there is a part, and whether the last one ends with a newline.
        last: Option<bool>,
    }
    impl Parts {
        fn push(&mut self, s: &str) {
            self.text.push_str(s);
            self.last = Some(s.ends_with('\n'));
        }
        fn needs_break(&self) -> bool {
            self.last == Some(false)
        }
    }
    fn walk(dom: &Dom, node: NodeId, parts: &mut Parts) {
        match &dom.nodes[node].data {
            Data::Text(t) => {
                parts.push(t);
                return;
            }
            Data::Element(_) => {}
            _ => return,
        }
        let tag = html_tag(dom, node);
        if tag == Some("br") {
            parts.push("\n");
            return;
        }
        let is_block = tag.is_some_and(|t| BLOCKS.contains(&t));
        if is_block && parts.needs_break() {
            parts.push("\n");
        }
        for child in dom.child_vec(node) {
            walk(dom, child, parts);
        }
        if matches!(tag, Some("td" | "th")) && next_element_sibling(dom, node).is_some() {
            parts.push(" ");
        } else if is_block && parts.needs_break() {
            parts.push("\n");
        }
    }
    let mut parts = Parts { text: String::new(), last: None };
    for child in dom.child_vec(root) {
        walk(dom, child, &mut parts);
    }
    let text = collapse_space_before_newline(&parts.text);
    let text = collapse_blank_lines(&text);
    js_trim(&text).to_owned()
}

/// `replace(/[ \t]+\n/g, "\n")`.
fn collapse_space_before_newline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending = String::new();
    for c in s.chars() {
        match c {
            ' ' | '\t' => pending.push(c),
            '\n' => {
                pending.clear();
                out.push('\n');
            }
            c => {
                out.push_str(&pending);
                pending.clear();
                out.push(c);
            }
        }
    }
    out.push_str(&pending);
    out
}

/// `replace(/\n{3,}/g, "\n\n")`.
fn collapse_blank_lines(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut run = 0;
    for c in s.chars() {
        if c == '\n' {
            run += 1;
            if run <= 2 {
                out.push('\n');
            }
        } else {
            run = 0;
            out.push(c);
        }
    }
    out
}

// ----- reply.ts ----------------------------------------------------------------------------------

/// `sanitizeQuoteHtml`: the quote's HTML and readable text, or `None` when there is nothing.
pub fn sanitize_quote_html(raw_html: &str, fallback_text: &str) -> Option<(String, String)> {
    let trimmed_fallback = js_trim(fallback_text);
    let fallback = || (!trimmed_fallback.is_empty()).then(|| (plain_text_to_quote_html(trimmed_fallback), trimmed_fallback.to_owned()));
    if js_trim(raw_html).is_empty() {
        return fallback();
    }
    let (mut dom, fragment) = purify::sanitize_to_fragment(raw_html, QUOTE);
    strip_unsafe_links(&mut dom, fragment);
    let extracted = fragment_to_readable_text(&dom, fragment);
    if extracted.is_empty() {
        return fallback();
    }
    let text = if trimmed_fallback.is_empty() { extracted } else { trimmed_fallback.to_owned() };
    Some((dom.inner_html(fragment), text))
}

/// The attribution's date: `Intl.DateTimeFormat(lang, { year: "numeric", month: "short",
/// day: "numeric", hour: "2-digit", minute: "2-digit" })`, as WebKit's ICU writes it.
pub fn format_quote_date(lang: Lang, [y, mo, d, h, mi]: LocalTime) -> String {
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let month = |names: [&'static str; 12]| names[(mo.clamp(1, 12) - 1) as usize];
    match lang {
        Lang::ZhCn | Lang::Ja => format!("{y}年{mo}月{d}日 {h:02}:{mi:02}"),
        Lang::ZhHant => {
            let period = match h {
                0..=4 => "凌晨",
                5..=7 => "清晨",
                8..=11 => "上午",
                12 => "中午",
                13..=18 => "下午",
                _ => "晚上",
            };
            format!("{y}年{mo}月{d}日 {period}{h12:02}:{mi:02}")
        }
        Lang::En => {
            let m = month(["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]);
            let period = if h < 12 { "AM" } else { "PM" };
            format!("{m} {d}, {y} at {h12:02}:{mi:02} {period}")
        }
        Lang::Fr => {
            let m = month(["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."]);
            format!("{d} {m} {y} à {h:02}:{mi:02}")
        }
        Lang::Es => {
            let m = month(["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"]);
            format!("{d} {m} {y}, {h:02}:{mi:02}")
        }
    }
}

/// `buildQuotedReply`. `local` turns the message's timestamp into local calendar fields.
pub fn build_quoted_reply(msg: &MessageDetail, lang: Lang, local: &dyn Fn(i64) -> LocalTime) -> Option<QuotedReply> {
    let (html, text) = sanitize_quote_html(&msg.html_body, &msg.text_body)?;
    let sender = format_quoted_sender(&msg.from.name, &msg.from.email);
    let date_text = if msg.date > 0 { format_quote_date(lang, local(msg.date)) } else { String::new() };
    let attribution = if !date_text.is_empty() {
        ui_text(lang, "在 {0}，{1} 写道：", &[&date_text, &sender])
    } else if !sender.is_empty() {
        format!("{sender}:")
    } else {
        String::new()
    };
    Some(QuotedReply { attribution, html, text })
}

/// `extractComposeQuotedReply`: a saved draft's quote split back out of its HTML.
pub fn extract_compose_quoted_reply(html_body: &str, quoted_reply: Option<&QuotedReply>) -> (String, Option<QuotedReply>) {
    if let Some(q) = quoted_reply {
        return (html_body.to_owned(), Some(q.clone()));
    }
    if html_body.is_empty() || !html_body.contains("data-waftmail-reply-quote=\"1\"") {
        return (html_body.to_owned(), None);
    }
    let (mut dom, content) = Dom::parse_template(html_body);
    let last = dom.child_vec(content).into_iter().rev().find(|&c| dom.is_element(c));
    if let Some(last) = last {
        if dom.get_attribute(last, "data-waftmail-reply-quote") == Some("1") {
            let under = elements_under(&dom, last);
            let attr_node = under.iter().copied().find(|&n| dom.attr_no_ns(n, "data-waftmail-quote-attr") == Some("1"));
            let attribution = js_trim(&attr_node.map(|n| dom.text_content(n)).unwrap_or_default()).to_owned();
            let body_node = under
                .iter()
                .copied()
                .find(|&n| is_named(&dom, n, "blockquote") && dom.attr_no_ns(n, "data-waftmail-quote-body") == Some("1"));
            let raw_inner = body_node.map(|n| dom.inner_html(n)).unwrap_or_default();
            let clean = sanitize_quote_html(&raw_inner, "");
            dom.detach(last);
            if let Some((html, text)) = clean {
                return (dom.inner_html(content), Some(QuotedReply { attribution, html, text }));
            }
        }
    }
    (html_body.to_owned(), None)
}

/// `quoteToInlineEditorHtml`: the quote as editable paragraphs ("移入正文编辑").
pub fn quote_to_inline_editor_html(quote: &QuotedReply) -> String {
    let (mut dom, content) = Dom::parse_template(&quote.html);
    let cells: Vec<NodeId> =
        elements_under(&dom, content).into_iter().filter(|&n| is_named(&dom, n, "td") || is_named(&dom, n, "th")).collect();
    for cell in cells {
        let next_is_cell =
            next_element_sibling(&dom, cell).is_some_and(|n| is_named(&dom, n, "td") || is_named(&dom, n, "th"));
        if next_is_cell {
            let text = dom.create(Data::Text(" · ".to_owned()));
            dom.append(cell, text);
        }
    }
    let blocks: Vec<NodeId> =
        elements_under(&dom, content).into_iter().filter(|&n| is_named(&dom, n, "tr") || is_named(&dom, n, "div")).collect();
    for block in blocks {
        let paragraph = dom.create_element(purify::html_name("p"), Vec::new());
        while let Some(child) = dom.first_child(block) {
            dom.detach(child);
            dom.append(paragraph, child);
        }
        // `replaceWith`: in the block's place, when it has a parent.
        if let Some(parent) = dom.parent(block) {
            let next = dom.next_sibling(block);
            dom.detach(block);
            dom.insert_before(parent, paragraph, next);
        }
    }
    let serialized = dom.inner_html(content);
    let (mut clean, fragment) = purify::sanitize_to_fragment(&serialized, INLINE_QUOTE);
    strip_unsafe_links(&mut clean, fragment);
    let inner = clean.inner_html(fragment);
    let inner = match js_trim(&inner) {
        "" => plain_text_to_quote_html(&quote.text),
        trimmed => trimmed.to_owned(),
    };
    let attr_paragraph =
        if quote.attribution.is_empty() { String::new() } else { format!("<p>{}</p>", escape_text(&quote.attribution)) };
    format!("<p></p>{attr_paragraph}<blockquote>{inner}</blockquote><p></p>")
}

/// `latestReplyMessage`: the last message that is not a draft, or the last one.
pub fn latest_reply_message(messages: &[MessageDetail]) -> Option<&MessageDetail> {
    messages.iter().rev().find(|m| !m.is_draft).or_else(|| messages.last())
}

/// What `editAsNewFields` returns: a sent message's fields for a separate new draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditAsNewFields {
    pub account_id: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub html_body: String,
}

/// `editAsNewFields` (再次编辑): the sent message's account, recipients (Bcc included), subject
/// and body, sanitized as a quote is; nothing ties the new draft to the conversation.
pub fn edit_as_new_fields(msg: &MessageDetail) -> EditAsNewFields {
    let emails = |people: &[Participant]| people.iter().map(|p| p.email.clone()).collect();
    EditAsNewFields {
        account_id: msg.account_id.clone(),
        to: emails(&msg.to),
        cc: emails(&msg.cc),
        bcc: emails(&msg.bcc),
        subject: msg.subject.clone(),
        html_body: sanitize_quote_html(&msg.html_body, &msg.text_body).map(|(html, _)| html).unwrap_or_default(),
    }
}

/// `replyFields`.
pub fn reply_fields(
    msg: &MessageDetail,
    mode: ReplyMode,
    own_address: &str,
    include_quote: bool,
    lang: Lang,
    local: &dyn Fn(i64) -> LocalTime,
) -> ReplyFields {
    let key = |s: &str| js_lower(js_trim(s));
    let mut seen = std::collections::HashSet::from([key(own_address)]);
    let mut distinct = |addresses: Vec<&str>| -> Vec<String> {
        addresses
            .into_iter()
            .map(js_trim)
            .filter(|a| {
                let k = js_lower(a);
                !k.is_empty() && seen.insert(k)
            })
            .map(str::to_owned)
            .collect()
    };
    let all = mode == ReplyMode::ReplyAll;
    let own = key(own_address);
    let from_self = !own.is_empty() && key(&msg.from.email) == own;
    let from_list = [msg.from.clone()];
    let preferred: &[Participant] = if from_self {
        &msg.to
    } else {
        match &msg.reply_to {
            Some(list) if !list.is_empty() => list,
            _ => &from_list,
        }
    };
    let to = if mode == ReplyMode::Forward {
        Vec::new()
    } else {
        let mut list: Vec<&str> = preferred.iter().map(|p| p.email.as_str()).collect();
        if all {
            list.extend(msg.to.iter().map(|p| p.email.as_str()));
        }
        distinct(list)
    };
    let redirected = !from_self
        && msg.reply_to.as_ref().is_some_and(|list| list.iter().any(|p| key(&p.email) != key(&msg.from.email)));
    let reply_notice = if mode != ReplyMode::Forward && redirected {
        let targets: Vec<&str> = msg.reply_to.iter().flatten().map(|p| p.email.as_str()).collect();
        ui_text(lang, "原发件人是 {0}。这封邮件指定回复到 {1}。", &[&msg.from.email, &targets.join("、")])
    } else if mode != ReplyMode::Forward && msg.reply_to.is_none() {
        ui_text(lang, "这封旧邮件的回复地址尚未同步，请核对实际收件人。", &[])
    } else {
        String::new()
    };
    let cc = if all { distinct(msg.cc.iter().map(|p| p.email.as_str()).collect()) } else { Vec::new() };
    let prefix = if mode == ReplyMode::Forward { "Fwd:" } else { "Re:" };
    let subject = if js_lower(&msg.subject).starts_with(&prefix.to_ascii_lowercase()) {
        msg.subject.clone()
    } else {
        format!("{prefix} {}", msg.subject)
    };
    let html_body = if mode == ReplyMode::Forward {
        let source = if msg.html_body.is_empty() { escape_text(&msg.text_body) } else { msg.html_body.clone() };
        format!("<p><br></p><blockquote>{}</blockquote>", purify::sanitize_to_string(&source, FORWARD))
    } else {
        String::new()
    };
    let quoted_reply =
        if mode == ReplyMode::Forward || !include_quote { None } else { build_quoted_reply(msg, lang, local) };
    let in_reply_to = (mode != ReplyMode::Forward).then(|| msg.rfc_message_id.clone());
    ReplyFields {
        mode,
        reply_notice,
        account_id: msg.account_id.clone(),
        to,
        cc,
        subject,
        html_body,
        quoted_reply,
        thread_id: msg.thread_id.clone(),
        references: in_reply_to.clone(),
        in_reply_to,
    }
}

/// `signatureHtml`: an account's signature as it is placed under a new message.
pub fn signature_html(signature: &str) -> String {
    if signature.is_empty() {
        return String::new();
    }
    format!("<br/><br/><div style=\"color:#6e6e73;font-size:13px;\">{}</div>", escape_text(signature).replace('\n', "<br/>"))
}

#[cfg(test)]
mod edit_as_new_tests {
    use super::*;

    fn person(name: &str, email: &str) -> Participant {
        Participant { name: name.into(), email: email.into() }
    }

    fn sent(html: &str, text: &str) -> MessageDetail {
        let mut msg: MessageDetail = serde_json::from_value(serde_json::json!({
            "id": "sent", "threadId": "t-2", "accountId": "unread-fixture", "rfcMessageId": "sent@example.test",
            "subject": "Project plan", "snippet": "", "from": { "name": "Fixture", "email": "me@example.test" },
            "to": [], "cc": [], "bcc": [], "date": 1_700_000_000_000_i64, "isUnread": false, "isStarred": false,
            "isDraft": false, "isSent": true, "htmlBody": "", "textBody": "", "trackerCount": 0,
            "trackerVendors": [], "attachments": [],
        }))
        .expect("MessageDetail");
        msg.to = vec![person("Sender", "sender@example.test")];
        msg.cc = vec![person("", "team@example.test")];
        msg.bcc = vec![person("", "private@example.test")];
        msg.reply_to = Some(vec![person("", "elsewhere@example.test")]);
        msg.html_body = html.into();
        msg.text_body = text.into();
        msg
    }

    /// unread-reader.test.mjs: the copy keeps the account, every recipient (Bcc too) and the
    /// subject, its body without the tracking picture, and nothing of the conversation.
    #[test]
    fn a_sent_message_becomes_a_new_draft_with_its_recipients_subject_and_clean_body() {
        let msg = sent(r#"<p><strong>Original</strong> text</p><img src="https://tracker.example.test/pixel">"#, "");
        let fields = edit_as_new_fields(&msg);
        assert_eq!(
            fields,
            EditAsNewFields {
                account_id: "unread-fixture".into(),
                to: vec!["sender@example.test".into()],
                cc: vec!["team@example.test".into()],
                bcc: vec!["private@example.test".into()],
                subject: "Project plan".into(),
                html_body: "<p><strong>Original</strong> text</p>".into(),
            }
        );
    }

    /// mail-interactions `openSentCopy`: a plain-text sent message comes back escaped, line by line.
    #[test]
    fn a_plain_text_sent_message_comes_back_as_escaped_paragraphs() {
        assert_eq!(edit_as_new_fields(&sent("", "Title\nA < B")).html_body, "<p>Title<br>A &lt; B</p>");
        // Nothing to show: an empty body, not a signature or a quote.
        assert_eq!(edit_as_new_fields(&sent("", "  ")).html_body, "");
        // Unsafe links go as they do from a quote.
        let fields = edit_as_new_fields(&sent(r#"<p><a href="javascript:alert(1)">x</a> <a href="https://example.test/">y</a></p>"#, ""));
        assert!(!fields.html_body.contains("javascript:"), "{}", fields.html_body);
        assert!(fields.html_body.contains(r#"href="https://example.test/""#), "{}", fields.html_body);
        // The subject stays as it was sent: no Re: or Fwd:.
        let mut msg = sent("<p>x</p>", "");
        msg.subject = "Re: Budget".into();
        assert_eq!(edit_as_new_fields(&msg).subject, "Re: Budget");
    }
}
