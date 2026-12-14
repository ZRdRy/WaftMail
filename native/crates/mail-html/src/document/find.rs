//! Find in the body (⌘F in the reader). The desktop app has no find in a mail; this is a
//! user-approved new feature (docs/native-rewrite/01-ui-and-feature-inventory.md, 2026-12-13).
//!
//! What is searched is the body's text as laid out, in document order, so it is what the reader
//! shows: content that isn't laid out (`display: none`, so quoted history while it is folded)
//! is not searched, and a translated body is searched in its translation, which replaced the
//! text in the document. A match counts only where it can be seen: not `visibility: hidden`,
//! not under `opacity: 0`, with a size, and not cut away whole by an ancestor's overflow clip
//! (the preheader text mails hide with `max-height: 0; overflow: hidden`).
//!
//! How text compares ([`fold`]): the way a collator compares at primary strength, which is
//! how WebKit's search buffer compares for a case-insensitive find:
//!
//! - case-insensitive (Unicode lower case);
//! - accents on Latin, Greek and Cyrillic letters are ignored (the combining marks a
//!   compatibility decomposition leaves, U+0300–U+036F and their supplements), as the mail
//!   search's index ignores them (`unicode61 remove_diacritics 2`);
//! - full-width and half-width forms are the same (compatibility decomposition: `ＡＢＣ１２３`
//!   finds `abc123`, half-width `ｶﾞ` finds `ガ`); the kana voicing marks are kept, so `カ` does
//!   not find `ガ`;
//! - curly quotes are straight quotes (WebKit's `foldQuoteMarks`);
//! - a run of white space (no-break spaces, line breaks, the gap between two blocks) is one
//!   space; soft hyphens and zero-width characters are ignored;
//! - Chinese, Japanese and Korean text matches character by character, with no word
//!   boundaries.
//!
//! Matches don't overlap and are listed in document order, at most [`MAX_MATCHES`], so a
//! one-letter search in a long mail stays quick.

use std::cell::RefCell;
use std::sync::Arc;

use blitz_dom::node::Node;
use blitz_dom::{BaseDocument, NodeId};

use super::MailDocument;
use crate::selection::{AxisRun, Model, Pos, Rect};

/// The most matches listed in one body.
pub const MAX_MATCHES: usize = 1000;

/// A match in the body: its client rects (each line it is on), in display px from the body's
/// top-left, as [`MailDocument::selection_rects`] gives them.
#[derive(Clone, Debug, PartialEq)]
pub struct FindMatch {
    pub rects: Vec<Rect>,
}

/// What the body is searched for, and the matches of the layout they were found in.
#[derive(Default)]
pub(crate) struct State {
    query: Vec<char>,
    found: RefCell<Option<(Arc<Model>, Arc<[FindMatch]>)>>,
}

/// Calls `out` with what `c` is when text is compared for find (none, one or more characters).
pub fn fold(c: char, out: &mut impl FnMut(char)) {
    match c {
        // Soft hyphen, zero-width space and joiners, word joiner, byte order mark, CGJ.
        '\u{AD}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{34F}' => return,
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' => return out('\''),
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' => return out('"'),
        c if c.is_whitespace() => return out(' '),
        _ => {}
    }
    unicode_normalization::char::decompose_compatible(c, |d| {
        if is_accent(d) {
            return;
        }
        if d.is_whitespace() {
            return out(' ');
        }
        for l in d.to_lowercase() {
            if !is_accent(l) {
                out(if l == 'ς' { 'σ' } else { l });
            }
        }
    });
}

/// Combining marks that are accents on Latin, Greek and Cyrillic letters.
fn is_accent(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}' | '\u{1AB0}'..='\u{1AFF}' | '\u{1DC0}'..='\u{1DFF}' | '\u{20D0}'..='\u{20FF}' | '\u{FE20}'..='\u{FE2F}')
}

/// Text folded for find, with where each folded character came from.
struct Folded<S> {
    chars: Vec<char>,
    from: Vec<S>,
}

impl<S: Copy> Folded<S> {
    fn new() -> Self {
        Folded { chars: Vec::new(), from: Vec::new() }
    }

    fn push(&mut self, c: char, source: S) {
        let (chars, from) = (&mut self.chars, &mut self.from);
        fold(c, &mut |f| {
            if f == ' ' && chars.last() == Some(&' ') {
                return;
            }
            chars.push(f);
            from.push(source);
        });
    }
}

/// `query` as it is compared; empty when it is only white space (which finds nothing).
pub fn fold_query(query: &str) -> Vec<char> {
    let mut folded = Folded::new();
    for c in query.chars() {
        folded.push(c, ());
    }
    if folded.chars.iter().all(|&c| c == ' ') {
        return Vec::new();
    }
    folded.chars
}

/// Where `needle` is in `hay`: the ranges of characters, not overlapping, at most `limit`.
fn find_all(hay: &[char], needle: &[char], limit: usize) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    if needle.is_empty() || needle.len() > hay.len() {
        return found;
    }
    let mut i = 0;
    while i + needle.len() <= hay.len() && found.len() < limit {
        if hay[i] == needle[0] && hay[i..i + needle.len()] == *needle {
            found.push(i..i + needle.len());
            i += needle.len();
        } else {
            i += 1;
        }
    }
    found
}

/// How many times `query` is in a plain `text` (a folded card's text, before it is laid out).
pub fn count_in_text(text: &str, query: &str) -> usize {
    let needle = fold_query(query);
    let mut hay = Folded::new();
    for c in text.chars() {
        hay.push(c, ());
    }
    find_all(&hay.chars, &needle, MAX_MATCHES).len()
}

/// The text find searches in a body that isn't laid out (a folded card in a conversation),
/// from its HTML as read: the sanitized body's text in document order, without what the
/// reader doesn't show (`<style>`, `<script>`, `<head>`, `hidden` and inline `display: none`
/// elements, and quoted history, which the reader folds). Blocks are separated by a space.
/// It can differ from the laid-out text where the mail hides text with style sheets; the
/// card's count is exact once it is opened.
pub fn text_for_find(raw_html: &str) -> String {
    use crate::sanitize::dom::{Data, Dom};
    fn hidden(dom: &Dom, id: usize, tag: &str) -> bool {
        if matches!(tag, "head" | "style" | "script" | "template" | "title" | "noscript") {
            return true;
        }
        if dom.get_attribute(id, "hidden").is_some() {
            return true;
        }
        if dom.get_attribute(id, "class").is_some_and(|c| c.split_ascii_whitespace().any(|c| c == "waftmail-quote-block")) {
            return true;
        }
        dom.get_attribute(id, "style").is_some_and(|s| {
            let s: String = s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
            s.contains("display:none")
        })
    }
    fn walk(dom: &Dom, id: usize, out: &mut String) {
        for child in dom.children(id) {
            match &dom.nodes[child].data {
                Data::Text(text) => out.push_str(text),
                Data::Element(element) => {
                    let tag = &*element.name.local;
                    if hidden(dom, child, tag) {
                        continue;
                    }
                    let block = matches!(
                        tag,
                        "p" | "div" | "br" | "li" | "ul" | "ol" | "tr" | "td" | "th" | "table" | "blockquote" | "pre" | "hr"
                            | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "section" | "article" | "header" | "footer"
                            | "center" | "dt" | "dd" | "dl" | "img"
                    );
                    if block {
                        out.push(' ');
                    }
                    walk(dom, child, out);
                    if block {
                        out.push(' ');
                    }
                }
                _ => {}
            }
        }
    }
    let sanitized = crate::sanitize::sanitize_email_html(raw_html, &crate::sanitize::SanitizeOptions::default());
    let dom = Dom::parse_document(&format!("<!doctype html><html><body>{}</body></html>", sanitized.html));
    let mut out = String::new();
    if let Some(body) = crate::sanitize::dom::document_body(&dom) {
        walk(&dom, body, &mut out);
    }
    out
}

/// Where a folded character came from: a byte range of an inline root's layout text, or a
/// replaced element (0..1).
#[derive(Clone, Copy)]
struct Source {
    node: NodeId,
    start: usize,
    end: usize,
}

impl MailDocument {
    /// Looks for `query` in the body (see the module's documentation). An empty query, or one
    /// of white space only, finds nothing.
    pub fn set_find_query(&mut self, query: &str) {
        let folded = fold_query(query);
        if folded != self.find.query {
            self.find.query = folded;
            self.find.found.replace(None);
        }
    }

    /// The matches in the body as it is laid out now, found again after a relayout (pictures
    /// arriving, a translation, another width, quoted history shown).
    pub fn find_matches(&self) -> Arc<[FindMatch]> {
        if self.find.query.is_empty() {
            return Arc::from(Vec::new());
        }
        let model = self.model();
        if let Some((seen, found)) = &*self.find.found.borrow() {
            if Arc::ptr_eq(seen, &model) {
                return found.clone();
            }
        }
        let found: Arc<[FindMatch]> = Arc::from(self.search(&model));
        self.find.found.replace(Some((model, found.clone())));
        found
    }

    fn search(&self, model: &Model) -> Vec<FindMatch> {
        let doc: &BaseDocument = &self.doc;
        let mut text = Folded::new();
        let mut after_last: Option<Source> = None;
        for run in model.text_runs() {
            // The runs are blocks, or text around an inline box: a space between them.
            if let Some(end) = after_last {
                text.push(' ', end);
            }
            match run {
                AxisRun::Text { root, range } => {
                    let Some(layout) = doc.get_node(root).and_then(|n| n.element_data()).and_then(|e| e.inline_layout_data.as_ref()) else {
                        continue;
                    };
                    let Some(run_text) = layout.text.get(range.clone()) else { continue };
                    for (i, c) in run_text.char_indices() {
                        let at = range.start + i;
                        text.push(c, Source { node: root, start: at, end: at + c.len_utf8() });
                    }
                    after_last = Some(Source { node: root, start: range.end, end: range.end });
                }
                // A picture or other replaced block: nothing typed can match it, or across it.
                AxisRun::Atom(node) => {
                    text.push('\u{FFFC}', Source { node, start: 0, end: 1 });
                    after_last = Some(Source { node, start: 1, end: 1 });
                }
            }
        }
        let scale = self.layout.scale.max(1e-3);
        let mut matches = Vec::new();
        for range in find_all(&text.chars, &self.find.query, MAX_MATCHES) {
            let (first, last) = (text.from[range.start], text.from[range.end - 1]);
            let start = Pos { node: first.node, offset: first.start };
            let end = Pos { node: last.node, offset: last.end };
            // Generated text (a list's marker) has no text node to point at.
            let leaf = model.dom_point_pub(doc, start, true).node;
            let Some(leaf) = doc.get_node(leaf).filter(|n| n.is_text_node()) else { continue };
            let rects: Vec<Rect> = model
                .client_rects(doc, start, end, false)
                .into_iter()
                .filter_map(|r| shown_part(doc, leaf, r))
                .map(|r| Rect::new(r.x0 * scale, r.y0 * scale, r.x1 * scale, r.y1 * scale))
                .collect();
            if !rects.is_empty() {
                matches.push(FindMatch { rects });
            }
        }
        matches
    }
}

/// The part of a match's rect (absolute CSS px) that can be seen, for text at `leaf`: none when
/// the text is hidden or transparent, or the rect is empty or clipped away by an ancestor.
fn shown_part(doc: &BaseDocument, leaf: &Node, rect: Rect) -> Option<Rect> {
    use style::computed_values::overflow_x::T as Overflow;
    use style::computed_values::visibility::T as Visibility;
    let mut rect = rect;
    let mut first_element = true;
    let mut current = leaf.parent.and_then(|p| doc.get_node(p));
    while let Some(node) = current {
        if let Some(styles) = node.primary_styles() {
            // Visibility is inherited: the text's own element says it.
            if first_element && !matches!(styles.get_inherited_box().visibility, Visibility::Visible) {
                return None;
            }
            first_element = false;
            if styles.get_effects().opacity <= 0.0 {
                return None;
            }
            let b = styles.get_box();
            // `<html>` is the frame's own sideways scroller (frame.rs), which the reader
            // replaces with its scroll of the whole body: it clips nothing here.
            let scroller = node.id == doc.root_element().id;
            if !scroller && (!matches!(b.overflow_x, Overflow::Visible) || !matches!(b.overflow_y, Overflow::Visible)) {
                let p = node.absolute_position(0.0, 0.0);
                let size = node.final_layout().size;
                rect = Rect::new(rect.x0.max(p.x), rect.y0.max(p.y), rect.x1.min(p.x + size.width), rect.y1.min(p.y + size.height));
            }
        }
        current = node.parent.and_then(|p| doc.get_node(p));
    }
    (rect.x1 > rect.x0 && rect.y1 > rect.y0).then_some(rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(s: &str) -> String {
        fold_query(s).into_iter().collect()
    }

    #[test]
    fn text_compares_without_case_accents_or_width() {
        assert_eq!(folded("Café RÉSUMÉ"), "cafe resume");
        assert_eq!(folded("ＡＢＣ１２３"), "abc123");
        assert_eq!(folded("ｶﾞ"), folded("ガ"));
        assert_ne!(folded("カ"), folded("ガ"));
        assert_eq!(folded("“quoted” it’s"), "\"quoted\" it's");
        assert_eq!(folded("a\u{A0}\u{3000}\n b"), "a b");
        assert_eq!(folded("soft\u{AD}ware zero\u{200B}width"), "software zerowidth");
        assert_eq!(folded("ΟΔΟΣ"), folded("οδος"));
        assert_eq!(folded("包裹已发货"), "包裹已发货");
        assert!(fold_query("  \u{A0} ").is_empty());
    }

    fn document(body: &str, width: f32) -> MailDocument {
        let html = crate::frame_document(body, crate::FrameTheme::Light, 1.0, false);
        let options = crate::MailDocumentOptions {
            appearance: crate::Appearance::Light,
            policy: crate::ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        };
        let mut doc = MailDocument::new(&html, options);
        doc.layout(width);
        doc
    }

    fn found(doc: &mut MailDocument, query: &str) -> Arc<[FindMatch]> {
        doc.set_find_query(query);
        doc.find_matches()
    }

    #[test]
    fn the_shown_text_is_searched_in_order() {
        let mut doc = document("<p>Your order 123</p><p>Second ＯＲＤＥＲ line</p><table><tr><td>order</td></tr></table>", 600.);
        let matches = found(&mut doc, "Order");
        assert_eq!(matches.len(), 3);
        let tops: Vec<f32> = matches.iter().map(|m| m.rects[0].y0).collect();
        assert!(tops.windows(2).all(|w| w[0] < w[1]), "{tops:?}");
        assert!(matches.iter().all(|m| m.rects.iter().all(|r| r.width() > 10. && r.height() > 8.)), "{matches:?}");
        // A match across two blocks: the gap between them is a space.
        assert_eq!(found(&mut doc, "123 second").len(), 1);
        assert_eq!(found(&mut doc, "").len(), 0);
        assert_eq!(found(&mut doc, "nothing like it").len(), 0);
    }

    #[test]
    fn hidden_text_is_not_found() {
        let mut doc = document(
            r#"<div style="display:none">order</div>
               <div style="max-height:0;overflow:hidden">order</div>
               <span style="visibility:hidden">order</span>
               <span style="opacity:0">order</span>
               <span style="font-size:0">order</span>
               <p>the order shown</p>"#,
            600.,
        );
        assert_eq!(found(&mut doc, "order").len(), 1);
    }

    #[test]
    fn folded_quotes_count_once_they_are_shown() {
        let mut doc = document(r#"<p>Thanks for the order</p><div class="waftmail-quote-block"><p>Your order was sent</p></div>"#, 600.);
        assert_eq!(found(&mut doc, "order").len(), 1);
        doc.set_quotes_open(true);
        doc.layout(600.);
        assert_eq!(doc.find_matches().len(), 2);
    }

    #[test]
    fn matches_follow_the_layout() {
        let mut doc = document("<p>alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu order</p>", 600.);
        let wide = found(&mut doc, "order")[0].rects[0];
        doc.layout(160.);
        let narrow = doc.find_matches()[0].rects[0];
        assert!(narrow.y0 > wide.y0 + 10., "{wide:?} {narrow:?}");
    }

    #[test]
    fn a_match_in_a_wide_table_is_past_the_column() {
        let mut doc = document(r#"<table width="2000"><tr><td width="1900">left</td><td>order</td></tr></table>"#, 600.);
        assert!(doc.reader_layout().overflows());
        let m = found(&mut doc, "order");
        assert_eq!(m.len(), 1);
        assert!(m[0].rects[0].x0 > 600., "{m:?}");
    }

    #[test]
    fn a_folded_cards_text_is_what_the_reader_would_show() {
        let html = r#"<html><head><title>order</title><style>.order{color:red}</style></head><body>
            <p>Your <b>ord</b>er one</p><div style="DISPLAY: none">order hidden</div><p hidden>order</p>
            <script>order()</script><div>order two</div>
            <div class="gmail_quote"><div>On Monday someone wrote:</div><blockquote class="gmail_quote">the order quoted</blockquote></div>
            </body></html>"#;
        let text = text_for_find(html);
        assert_eq!(count_in_text(&text, "order"), 2, "{text:?}");
        assert_eq!(count_in_text(&text, "one order"), 1, "blocks are apart: {text:?}");
    }

    #[test]
    fn matches_are_counted_without_overlap() {
        assert_eq!(count_in_text("aaaa", "aa"), 2);
        assert_eq!(count_in_text("您的包裹已发货，包裹单号 123", "包裹"), 2);
        assert_eq!(count_in_text("Your ＯＲＤＥＲ and your order", "order"), 2);
        assert_eq!(count_in_text("line one\n\n   line two", "one line"), 1);
        assert_eq!(count_in_text("abc", ""), 0);
        assert_eq!(count_in_text("abc", "   "), 0);
        assert_eq!(count_in_text("ab", "abc"), 0);
        assert_eq!(count_in_text(&"x".repeat(5000), "x"), MAX_MATCHES);
    }
}
