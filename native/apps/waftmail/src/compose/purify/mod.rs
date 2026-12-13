//! `DOMPurify.sanitize` with an allowlist, as `src/lib/reply.ts` calls it, and the small DOM the
//! reply helpers edit (`template.innerHTML`, `querySelectorAll`, `innerHTML`).
//!
//! The DOM, parser settings and DOMPurify walk are the reader's sanitizer
//! (`crates/mail-html/src/sanitize`), which is checked against WebKit node by node; that crate
//! keeps them private, so they are copied here. Its fast-path detection, WebKit's text-node
//! split and depth limit come along unchanged.

#![allow(dead_code)]

mod dom;
mod fastpath;
mod js;
mod lists;
mod purify;

pub(crate) use dom::{document_body, html_name, Data, Dom, NodeId};
pub(crate) use js::{is_space as is_js_space, to_lower as js_to_lower, trim as js_trim};
pub(crate) use purify::Config;

/// `LEADING_WHITESPACE`: `/^[\r\n\t ]+/`.
fn leading_whitespace(s: &str) -> &str {
    let end = s.find(|c: char| !matches!(c, '\r' | '\n' | '\t' | ' ')).unwrap_or(s.len());
    &s[..end]
}

/// `_initDocument` and the walk: the sanitized `<body>` of the parsed document.
fn sanitized_body(dirty: &str, config: Config<'_>) -> (Dom, NodeId) {
    // IS_EMPTY_INPUT: an empty string is parsed as an empty comment.
    let dirty = if dirty.is_empty() { "<!-->" } else { dirty };
    let leading = leading_whitespace(dirty);
    let mut dom = Dom::parse_document(dirty);
    // `getElementsByTagName("body")[0]`. A frameset document has none, and DOMPurify returns
    // null there (which reply.ts would then trip over); an empty fragment stands in.
    let body = match document_body(&dom) {
        Some(b) if dom.is_html(b, "body") => b,
        _ => {
            let empty = Dom::parse_document("");
            let body = document_body(&empty).expect("an empty document has a body");
            return (empty, body);
        }
    };
    if !leading.is_empty() {
        let text = dom.create(Data::Text(leading.to_owned()));
        let first = dom.first_child(body);
        dom.insert_before(body, text, first);
    }
    purify::sanitize_body(&mut dom, body, config);
    (dom, body)
}

/// `DOMPurify.sanitize(dirty, { ALLOWED_TAGS, ALLOWED_ATTR })`: the serialized result.
pub(crate) fn sanitize_to_string(dirty: &str, config: Config<'_>) -> String {
    // Without a tag there is nothing to parse; DOMPurify hands the string back as it is.
    if !dirty.contains('<') {
        return dirty.to_owned();
    }
    let (dom, body) = sanitized_body(dirty, config);
    dom.inner_html(body)
}

/// `DOMPurify.sanitize(dirty, { ..., RETURN_DOM_FRAGMENT: true })`: the DOM and the node whose
/// children are the fragment.
pub(crate) fn sanitize_to_fragment(dirty: &str, config: Config<'_>) -> (Dom, NodeId) {
    sanitized_body(dirty, config)
}
