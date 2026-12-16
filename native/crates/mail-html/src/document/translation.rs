//! Whole-mail translation in the body: `src/lib/emailTranslator.ts` on the native document.
//!
//! The reader translates a mail paragraph by paragraph, in place, as the WebView reader does:
//! [`MailDocument::begin_translation`] walks `<body>` and gathers runs of inline content
//! (`collectAndWrapParagraphs`), wraps each run that needs translating in
//! `<font class="waftmail-tr">` and returns the run as HTML with numbered placeholders for its
//! elements; [`MailDocument::apply_translation`] puts a translated run in its wrapper, built
//! from clones of the original elements (`rebuildFragment`, `applyTranslatedRecord`); and
//! [`MailDocument::restore_translation`] puts the original nodes back
//! (`restoreDocumentTranslation`). Each change lays the body out again at the next
//! [`MailDocument::layout`], so its height follows the text.
//!
//! A plain-text mail (its text in one `<pre>`, as the mail code shows a mail without an HTML
//! part) is translated too, which the WebView reader doesn't do (it skips every `<pre>`; an
//! improvement the user approved on 2026-12-13): paragraph by paragraph, a paragraph being lines
//! between blank lines. Quoted lines (`>`) and a signature (from a `-- ` line on) stay as they
//! are, and so do line breaks inside a paragraph unless it is hard wrapped, when it is sent as
//! one line and its translation wraps at the column. Showing the original puts the `<pre>`'s own
//! text nodes back.
//!
//! What is translated and how a run is written match the TypeScript line for line, with
//! `getComputedStyle(el).display` read from the document's own style. One difference: the
//! WebView puts back only the nodes of each run, so a node the run skipped over (white space
//! between two line breaks, an element marked `notranslate`) ends up after the run once the
//! original is shown again; here every node returns to the place it had, so the restored body is
//! the body the mail was shown with, node for node.

use std::sync::OnceLock;

use blitz_dom::{local_name, ns, Attribute, DocumentMutator, NodeData, NodeId, QualName};
use regex::Regex;

use super::MailDocument;
use crate::sanitize::dom::{document_body, Dom};

/// The translation applied to a document (`translatedStateByDoc`).
#[derive(Default)]
pub(super) struct State {
    records: Vec<Record>,
    /// A plain-text mail's `<pre>`, when its paragraphs are wrapped.
    plain: Option<PlainPre>,
}

/// A plain-text mail's `<pre>` cut into paragraphs: its own children, put back whole when the
/// original is shown, and the nodes put in their place.
struct PlainPre {
    pre: NodeId,
    original: Vec<NodeId>,
    pieces: Vec<NodeId>,
}

/// One paragraph (`TranslationParagraphRecord`).
struct Record {
    /// The `<font class="waftmail-tr">` around the run.
    wrapper: NodeId,
    /// The run's nodes (`original`).
    original: Vec<NodeId>,
    /// The parent's children from the run's first node to its last, as they were before the run
    /// was wrapped: the run, with the nodes it skipped over, put back as they were.
    span: Vec<NodeId>,
    /// The elements the placeholders number (`parts`).
    parts: Vec<NodeId>,
    html: String,
    lead: bool,
    trail: bool,
    /// Whether the wrapper holds a translation (made of clones) rather than the run.
    applied: bool,
    /// A paragraph of a plain-text mail: its translation is text, line breaks as `\n`.
    plain: bool,
}

const UNTRANSLATED_TAGS: &[&str] = &[
    "script", "style", "noscript", "template", "pre", "textarea", "svg", "math", "select", "object", "video", "audio",
    "canvas", "head", "title",
];

const ATOMIC_TAGS: &[&str] =
    &["img", "code", "kbd", "samp", "tt", "var", "wbr", "input", "button", "svg", "math", "video", "audio", "canvas", "object"];

const BLOCK_TAGS: &[&str] = &[
    "address", "article", "aside", "blockquote", "caption", "dd", "details", "div", "dl", "dt", "fieldset", "figcaption",
    "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "li", "main", "nav", "ol", "p",
    "pre", "section", "summary", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "ul",
];

// ----- text (pure) ------------------------------------------------------------------------------

/// JavaScript's white space (`\s`, `String.prototype.trim`): WhiteSpace and LineTerminator.
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{B}' | '\u{C}' | '\r' | ' ' | '\u{A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}'
            | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// `String.length`: UTF-16 code units.
fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("translation pattern"))
}

fn letters() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"\p{L}")
}

/// `SCRIPT_PATTERNS[base]`.
fn script_pattern(base: &str) -> Option<&'static Regex> {
    static HAN: OnceLock<Regex> = OnceLock::new();
    static JA: OnceLock<Regex> = OnceLock::new();
    static HANGUL: OnceLock<Regex> = OnceLock::new();
    static CYRILLIC: OnceLock<Regex> = OnceLock::new();
    static ARABIC: OnceLock<Regex> = OnceLock::new();
    Some(match base {
        "zh" => regex(&HAN, r"\p{Script=Han}"),
        "ja" => regex(&JA, r"[\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Han}]"),
        "ko" => regex(&HANGUL, r"\p{Script=Hangul}"),
        "ru" | "uk" => regex(&CYRILLIC, r"\p{Script=Cyrillic}"),
        "ar" => regex(&ARABIC, r"\p{Script=Arabic}"),
        _ => return None,
    })
}

fn non_latin() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(
        &R,
        r"[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Cyrillic}\p{Script=Arabic}]",
    )
}

/// Whether text is already written in the target language's script (`isAlreadyInTarget`):
/// more than 40% of its letters in the script of a target written in Chinese, Japanese,
/// Korean, Cyrillic or Arabic script; fewer than 15% outside the Latin script for a target
/// written in it. Text without letters counts as already there.
pub fn is_already_in_target(text: &str, target_lang: &str) -> bool {
    let letters = letters().find_iter(text).count();
    if letters == 0 {
        return true;
    }
    let lower = target_lang.to_lowercase();
    let base = lower.split('-').next().unwrap_or_default();
    if let Some(pattern) = script_pattern(base) {
        let matches = pattern.find_iter(text).count();
        return matches as f64 / letters as f64 > 0.4;
    }
    if matches!(base, "en" | "fr" | "de" | "es" | "pt" | "it" | "nl" | "pl" | "id" | "ca") {
        let other = non_latin().find_iter(text).count();
        return (other as f64 / letters as f64) < 0.15;
    }
    false
}

/// Whether a mail needs translating into the target (`detectNeedsTranslation`): at least 18
/// characters once white space is collapsed, not already in the target's script.
pub fn detect_needs_translation(text: &str, target_lang: &str) -> bool {
    let mut clean = String::with_capacity(text.len());
    let mut in_space = false;
    for c in text.chars() {
        if is_js_space(c) {
            if !in_space {
                clean.push(' ');
            }
            in_space = true;
        } else {
            clean.push(c);
            in_space = false;
        }
    }
    let clean = clean.trim_matches(' ');
    if js_len(clean) < 18 {
        return false;
    }
    !is_already_in_target(clean, target_lang)
}

fn has_translatable_letters(text: &str) -> bool {
    letters().find_iter(text).take(2).count() >= 2
}

fn escape_html(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// `Number(value)` as a placeholder index (`Number.isInteger(idx) && idx >= 0 && idx < len`).
fn placeholder_index(value: &str, len: usize) -> Option<usize> {
    let value = js_trim(value);
    let number: f64 = if value.is_empty() {
        0.0
    } else if let Some((radix, digits)) = [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)]
        .iter()
        .find_map(|(prefix, radix)| value.strip_prefix(prefix).map(|d| (*radix, d)))
    {
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return None;
        }
        u64::from_str_radix(digits, radix).map_or(f64::INFINITY, |n| n as f64)
    } else {
        // StrDecimalLiteral: digits, a point, an exponent; no "inf" or "nan" words.
        let body = value.strip_prefix(['+', '-']).unwrap_or(value);
        let valid = !body.is_empty()
            && body.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
            && body.starts_with(|c: char| c.is_ascii_digit() || c == '.');
        if !valid {
            return None;
        }
        value.parse::<f64>().ok()?
    };
    (number.fract() == 0.0 && number >= 0.0 && number < len as f64).then_some(number as usize)
}

/// A stand-in translator for demos and comparisons, never shown to a user: every ASCII letter
/// outside tags and character references becomes a Chinese character, so the text changes
/// script and width while placeholders and references stay as they are. The UI reference
/// (`native/ui-reference/main-window.tsx`) and `native/scripts/translate-export-entry.ts` use
/// the same table.
#[doc(hidden)]
pub fn pseudo_translate(html: &str) -> String {
    const TABLE: [char; 26] = [
        '安', '北', '测', '大', '饿', '风', '高', '和', '见', '技', '看', '了', '满', '你', '哦', '片', '去', '人', '是', '天',
        '优', '为', '我', '西', '言', '字',
    ];
    let mut out = String::with_capacity(html.len() * 2);
    let (mut in_tag, mut in_reference) = (false, false);
    for c in html.chars() {
        if in_tag {
            in_tag = c != '>';
            out.push(c);
        } else if c == '<' {
            in_tag = true;
            out.push(c);
        } else if in_reference {
            // A reference runs to its `;` (or to anything that can't be in one).
            in_reference = c.is_ascii_alphanumeric() || c == '#';
            out.push(c);
        } else if c == '&' {
            in_reference = true;
            out.push(c);
        } else if c.is_ascii_alphabetic() {
            out.push(TABLE[(c.to_ascii_lowercase() as u8 - b'a') as usize]);
        } else {
            out.push(c);
        }
    }
    out
}

// ----- the document ----------------------------------------------------------------------------

/// What a placeholder stands for in a translated run.
#[derive(Clone)]
struct PartInfo {
    id: NodeId,
    /// `<br>` or one of [`ATOMIC_TAGS`]: put back whole, once.
    whole: bool,
    br: bool,
    /// Its text is only white space (`textContent.trim() === ""`).
    blank: bool,
    name: QualName,
    attrs: Vec<Attribute>,
}

impl MailDocument {
    /// The local name of an HTML element (`Element.tagName` compared with upper-case names:
    /// an SVG or MathML element keeps its case there, so it matches none of the sets).
    fn html_tag(&self, id: NodeId) -> Option<&str> {
        let element = self.doc.get_node(id)?.element_data()?;
        (element.name.ns == ns!(html)).then_some(&*element.name.local)
    }

    fn is_element(&self, id: NodeId) -> bool {
        self.doc.get_node(id).is_some_and(|n| n.element_data().is_some())
    }

    fn text_of(&self, id: NodeId) -> Option<&str> {
        match &self.doc.get_node(id)?.data {
            NodeData::Text(text) => Some(&text.content),
            _ => None,
        }
    }

    /// `isSkippedElement`.
    fn is_skipped(&self, id: NodeId) -> bool {
        self.html_tag(id).is_some_and(|tag| UNTRANSLATED_TAGS.contains(&tag)) || self.is_opted_out(id)
    }

    /// Marked as not to be translated (`translate="no"`, `notranslate`), or the reader's own.
    fn is_opted_out(&self, id: NodeId) -> bool {
        let Some(element) = self.doc.get_node(id).and_then(|n| n.element_data()) else { return false };
        let attr = |name: &str| {
            element.attrs().iter().find(|a| a.name.prefix.is_none() && &*a.name.local == name).map(|a| a.value.as_str())
        };
        if attr("translate").is_some_and(|v| v.to_lowercase() == "no") {
            return true;
        }
        attr("class").is_some_and(|class| {
            class.split_ascii_whitespace().any(|c| matches!(c, "notranslate" | "waftmail-quote-block" | "waftmail-tr"))
        })
    }

    fn is_br(&self, id: NodeId) -> bool {
        self.html_tag(id) == Some("br")
    }

    fn is_atomic(&self, id: NodeId) -> bool {
        self.html_tag(id).is_some_and(|tag| ATOMIC_TAGS.contains(&tag))
    }

    /// `isInlineNode`, with the element's computed `display`.
    fn is_inline(&self, id: NodeId) -> bool {
        if self.text_of(id).is_some() {
            return true;
        }
        if !self.is_element(id) || self.is_skipped(id) {
            return false;
        }
        if self.is_atomic(id) || self.is_br(id) {
            return true;
        }
        let display = self.doc.resolved_style_value(id, "display");
        if display == "none" || display == "contents" || display.starts_with("inline") {
            return true;
        }
        if display == "block" || display == "flex" || display == "grid" || display.starts_with("table") {
            return false;
        }
        !self.html_tag(id).is_some_and(|tag| BLOCK_TAGS.contains(&tag))
    }

    fn text_content(&self, id: NodeId) -> String {
        self.doc.get_node(id).map(|n| n.text_content()).unwrap_or_default()
    }

    fn children(&self, id: NodeId) -> Vec<NodeId> {
        self.doc.get_node(id).map(|n| n.children.to_vec()).unwrap_or_default()
    }

    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.doc.get_node(id)?.parent
    }

    fn is_connected(&self, id: NodeId) -> bool {
        self.doc.get_node(id).is_some_and(|n| n.flags.is_in_document())
    }

    /// The `walk` of `collectAndWrapParagraphs`.
    fn walk_runs(&self, container: NodeId, runs: &mut Vec<Vec<NodeId>>) {
        if self.is_skipped(container) {
            return;
        }
        let mut run = Vec::new();
        for child in self.children(container) {
            if self.is_element(child) && self.is_skipped(child) {
                continue;
            }
            if self.is_inline(child) {
                run.push(child);
            } else {
                self.split_run_on_double_br(std::mem::take(&mut run), runs);
                if self.is_element(child) {
                    self.walk_runs(child, runs);
                }
            }
        }
        self.split_run_on_double_br(run, runs);
    }

    /// `splitRunOnDoubleBr`: a blank line (two or more `<br>`) ends a paragraph.
    fn split_run_on_double_br(&self, nodes: Vec<NodeId>, segments: &mut Vec<Vec<NodeId>>) {
        if nodes.is_empty() {
            return;
        }
        let mut current: Vec<NodeId> = Vec::new();
        let mut br_streak = 0;
        for node in nodes {
            if self.is_br(node) {
                br_streak += 1;
                if br_streak >= 2 {
                    if !current.is_empty() {
                        if current.last().is_some_and(|&last| self.is_br(last)) {
                            current.pop();
                        }
                        if !current.is_empty() {
                            segments.push(std::mem::take(&mut current));
                        }
                    }
                    continue;
                }
                current.push(node);
            } else if self.text_of(node).is_some_and(|t| js_trim(t).is_empty()) {
                if br_streak == 0 {
                    current.push(node);
                }
            } else {
                br_streak = 0;
                current.push(node);
            }
        }
        if !current.is_empty() {
            segments.push(current);
        }
    }

    /// `isHardWrappedRun`: lines broken by `<br>` at a fixed width read as one paragraph.
    fn is_hard_wrapped_run(&self, nodes: &[NodeId]) -> bool {
        let mut lines: Vec<String> = Vec::new();
        let mut current = String::new();
        for &n in nodes {
            if self.is_br(n) {
                lines.push(js_trim(&current).to_owned());
                current.clear();
            } else {
                current.push_str(&self.text_content(n));
            }
        }
        if !js_trim(&current).is_empty() {
            lines.push(js_trim(&current).to_owned());
        }
        if lines.len() < 3 {
            return false;
        }
        let body: Vec<&String> = lines[..lines.len() - 1].iter().filter(|l| !l.is_empty()).collect();
        if body.len() < 2 {
            return false;
        }
        let long = body.iter().filter(|l| js_len(l) >= 50).count();
        long as f64 / body.len() as f64 >= 0.6
    }

    /// `serializeNodes`.
    fn serialize_nodes(&self, nodes: &[NodeId], parts: &mut Vec<NodeId>, soft_br: bool, out: &mut String) {
        for &node in nodes {
            if let Some(text) = self.text_of(node) {
                escape_html(text, out);
                continue;
            }
            if !self.is_element(node) || self.is_skipped(node) {
                continue;
            }
            if self.is_br(node) {
                if soft_br {
                    out.push(' ');
                } else {
                    out.push_str(&format!("<br i=\"{}\">", parts.len()));
                    parts.push(node);
                }
                continue;
            }
            let tag = self.html_tag(node);
            if self.is_atomic(node) {
                let placeholder = if tag == Some("img") { "img" } else { "span" };
                out.push_str(&format!(" <{placeholder} i=\"{}\"></{placeholder}> ", parts.len()));
                parts.push(node);
                continue;
            }
            let index = parts.len();
            parts.push(node);
            let placeholder = match tag {
                Some("a") => "a",
                Some("b" | "strong") => "b",
                Some("i" | "em") => "i",
                _ => "span",
            };
            out.push_str(&format!("<{placeholder} i=\"{index}\">"));
            self.serialize_nodes(&self.children(node), parts, soft_br, out);
            out.push_str(&format!("</{placeholder}>"));
        }
    }

    /// Marks the body for layout again after a change to its nodes: the height follows at the
    /// next [`layout`](Self::layout), and the selection, which pointed into the old nodes, ends.
    fn translation_changed(&mut self) {
        self.layout_dirty = true;
        self.scene = None;
        self.model.replace(None);
        self.selection = None;
    }

    /// Starts translating the body into `target_lang` (`collectAndWrapParagraphs`): puts back any
    /// translation shown, wraps every paragraph that needs translating, and returns them as
    /// HTML in document order, to be translated and handed back to
    /// [`apply_translation`](Self::apply_translation) by index. An empty list means there is
    /// nothing to translate.
    ///
    /// Lay the body out first, at the width it is shown at, as the reader translates a frame
    /// once it has loaded: which elements are blocks (and so where paragraphs end) comes from
    /// the computed styles, which a body never laid out doesn't have yet and media queries
    /// make depend on the width.
    pub fn begin_translation(&mut self, target_lang: &str) -> Vec<String> {
        self.restore_translation();
        let Some(body) = self.doc.find_body_node().map(|b| b.id) else { return Vec::new() };
        if let Some(pre) = self.plain_text_pre(body) {
            return self.begin_plain_translation(pre, target_lang);
        }
        let mut runs = Vec::new();
        self.walk_runs(body, &mut runs);

        let mut records = Vec::new();
        for run in runs {
            let raw: String = run.iter().map(|&n| self.text_content(n)).collect();
            let trimmed = js_trim(&raw);
            if trimmed.is_empty() || !has_translatable_letters(trimmed) || is_already_in_target(trimmed, target_lang) {
                continue;
            }
            let Some(parent) = self.parent(run[0]) else { continue };
            let mut parts = Vec::new();
            let soft_br = self.is_hard_wrapped_run(&run);
            let mut html = String::new();
            self.serialize_nodes(&run, &mut parts, soft_br, &mut html);
            let html = js_trim(&html).to_owned();
            if html.is_empty() {
                continue;
            }
            let lead = raw.chars().next().is_some_and(is_js_space);
            let trail = raw.chars().next_back().is_some_and(is_js_space);
            let siblings = self.children(parent);
            let first = siblings.iter().position(|&n| n == run[0]);
            let last = run.last().and_then(|l| siblings.iter().position(|n| n == l));
            let span = match (first, last) {
                (Some(a), Some(b)) if a <= b => siblings[a..=b].to_vec(),
                _ => run.clone(),
            };

            let mut m = self.doc.mutate();
            let class = Attribute { name: QualName::new(None, ns!(), local_name!("class")), value: "waftmail-tr".into() };
            let wrapper = m.create_element(QualName::new(None, ns!(html), local_name!("font")), vec![class]);
            m.insert_nodes_before(run[0], &[wrapper]);
            m.append_children(wrapper, &run);
            drop(m);
            records.push(Record { wrapper, original: run, span, parts, html, lead, trail, applied: false, plain: false });
        }
        let segments = records.iter().map(|r| r.html.clone()).collect();
        if !records.is_empty() {
            self.translation.records = records;
            self.translation_changed();
        }
        segments
    }

    /// Whether a translation (finished or not) is in the body.
    pub fn is_translated(&self) -> bool {
        !self.translation.records.is_empty()
    }

    /// Puts the translation of paragraph `index` in its place (`applyTranslatedRecord`):
    /// the translated HTML, with each placeholder replaced by a copy of the element it stands
    /// for and anything else reduced to its text. Returns whether the body changed.
    pub fn apply_translation(&mut self, index: usize, translated_html: &str) -> bool {
        let Some(record) = self.translation.records.get(index) else { return false };
        if !self.is_connected(record.wrapper) {
            return false;
        }
        let parts: Vec<PartInfo> = record
            .parts
            .iter()
            .filter_map(|&id| {
                let node = self.doc.get_node(id)?;
                let element = node.element_data()?;
                Some(PartInfo {
                    id,
                    whole: self.is_br(id) || self.is_atomic(id),
                    br: self.is_br(id),
                    blank: js_trim(&node.text_content()).is_empty(),
                    name: element.name.clone(),
                    attrs: element.attrs().to_vec(),
                })
            })
            .collect();
        if parts.len() != record.parts.len() {
            return false;
        }
        let (wrapper, lead, trail, applied) = (record.wrapper, record.lead, record.trail, record.applied);
        let previous = self.children(wrapper);
        if record.plain {
            return self.apply_plain_translation(index, translated_html, previous);
        }

        let parsed = Dom::parse_document(&format!("<!doctype html><body>{translated_html}"));
        let mut used = vec![false; parts.len()];
        let mut m = self.doc.mutate();
        let mut fragment = Vec::new();
        if lead {
            fragment.push(m.create_text_node(" "));
        }
        if let Some(body) = document_body(&parsed) {
            build(&mut m, &parsed, body, &parts, &mut used, &mut fragment);
        }
        // Atomic elements (a picture) the translator dropped come back at the end.
        for (part, used) in parts.iter().zip(&used) {
            if !used && !part.br && part.whole && part.blank {
                fragment.push(m.deep_clone_node(part.id));
            }
        }
        if trail {
            fragment.push(m.create_text_node(" "));
        }
        m.replace_children(wrapper, &fragment);
        if applied {
            // An earlier translation: copies nothing else refers to.
            for node in previous {
                m.remove_and_drop_node(node);
            }
        }
        drop(m);
        self.translation.records[index].applied = true;
        self.translation_changed();
        true
    }

    /// Shows the original again (`restoreDocumentTranslation`): every node of every paragraph
    /// goes back where it was, and the wrappers and the translation's copies are dropped.
    /// Returns whether there was a translation to take away.
    pub fn restore_translation(&mut self) -> bool {
        let records = std::mem::take(&mut self.translation.records);
        if records.is_empty() {
            return false;
        }
        if let Some(plain) = self.translation.plain.take() {
            // The `<pre>`'s own text back, and the paragraphs and the text between them gone.
            let mut m = self.doc.mutate();
            m.replace_children(plain.pre, &plain.original);
            for piece in plain.pieces {
                m.remove_and_drop_node(piece);
            }
            drop(m);
            self.translation_changed();
            return true;
        }
        for record in records.iter().rev() {
            if !self.is_connected(record.wrapper) {
                continue;
            }
            // The run's nodes, and those it skipped over, which are still in the parent; a node
            // that left the parent some other way stays where it is.
            let parent = self.parent(record.wrapper);
            let span: Vec<NodeId> = record
                .span
                .iter()
                .copied()
                .filter(|&n| {
                    record.original.contains(&n) || (self.parent(n) == parent && self.is_connected(n))
                })
                .collect();
            let mut m = self.doc.mutate();
            m.replace_with_nodes(record.wrapper, &span);
            m.remove_and_drop_node(record.wrapper);
        }
        self.translation_changed();
        true
    }
}

impl MailDocument {
    /// The `<pre>` of a plain-text mail: the body's only content (white space aside), holding
    /// only text and not marked as not to be translated.
    fn plain_text_pre(&self, body: NodeId) -> Option<NodeId> {
        let mut found = None;
        for child in self.children(body) {
            match &self.doc.get_node(child)?.data {
                NodeData::Text(text) if js_trim(&text.content).is_empty() => {}
                NodeData::Comment { .. } => {}
                NodeData::Element(_) if found.is_none() && self.html_tag(child) == Some("pre") => found = Some(child),
                _ => return None,
            }
        }
        let pre = found?;
        let children = self.children(pre);
        let only_text = !children.is_empty() && children.iter().all(|&c| self.text_of(c).is_some());
        (only_text && !self.is_opted_out(pre)).then_some(pre)
    }

    /// [`begin_translation`](Self::begin_translation) for a plain-text mail: each paragraph
    /// that needs translating in a `<font class="waftmail-tr">` holding its text, the text
    /// around them in text nodes, so the mail looks as it did until a translation arrives.
    fn begin_plain_translation(&mut self, pre: NodeId, target_lang: &str) -> Vec<String> {
        let original = self.children(pre);
        let text: String = original.iter().filter_map(|&c| self.text_of(c)).collect();
        let mut chosen = Vec::new();
        for paragraph in plain_paragraphs(&text) {
            let raw = &text[paragraph.clone()];
            if !has_translatable_letters(raw) || is_already_in_target(raw, target_lang) {
                continue;
            }
            chosen.push((paragraph.clone(), plain_segment(raw)));
        }
        if chosen.is_empty() {
            return Vec::new();
        }
        let mut m = self.doc.mutate();
        let class = Attribute { name: QualName::new(None, ns!(), local_name!("class")), value: "waftmail-tr".into() };
        let mut children = Vec::new();
        let mut wrappers = Vec::new();
        let mut at = 0;
        for (range, _) in &chosen {
            if range.start > at {
                children.push(m.create_text_node(&text[at..range.start]));
            }
            let wrapper = m.create_element(QualName::new(None, ns!(html), local_name!("font")), vec![class.clone()]);
            let inner = m.create_text_node(&text[range.clone()]);
            m.append_children(wrapper, &[inner]);
            children.push(wrapper);
            wrappers.push((wrapper, inner));
            at = range.end;
        }
        if at < text.len() {
            children.push(m.create_text_node(&text[at..]));
        }
        m.replace_children(pre, &children);
        drop(m);
        let mut records = Vec::new();
        let mut segments = Vec::new();
        for ((wrapper, inner), (_, html)) in wrappers.into_iter().zip(chosen) {
            segments.push(html.clone());
            records.push(Record {
                wrapper,
                original: vec![inner],
                span: vec![inner],
                parts: Vec::new(),
                html,
                lead: false,
                trail: false,
                applied: false,
                plain: true,
            });
        }
        self.translation.records = records;
        self.translation.plain = Some(PlainPre { pre, original, pieces: children });
        self.translation_changed();
        segments
    }

    /// [`apply_translation`](Self::apply_translation) for a plain-text paragraph: the
    /// translation's text, its line breaks as new lines, wrapping at the column (the `<pre>`
    /// may not wrap its own lines).
    fn apply_plain_translation(&mut self, index: usize, translated_html: &str, previous: Vec<NodeId>) -> bool {
        let wrapper = self.translation.records[index].wrapper;
        let parsed = Dom::parse_document(&format!("<!doctype html><body>{translated_html}"));
        let mut text = String::new();
        if let Some(body) = document_body(&parsed) {
            plain_text_of(&parsed, body, &mut text);
        }
        let text = js_trim(&text).to_owned();
        let mut m = self.doc.mutate();
        let node = m.create_text_node(&text);
        m.replace_children(wrapper, &[node]);
        m.set_attribute(wrapper, QualName::new(None, ns!(), local_name!("style")), "white-space: pre-wrap");
        // The paragraph's text, or an earlier translation: nothing else refers to them.
        for node in previous {
            m.remove_and_drop_node(node);
        }
        drop(m);
        self.translation.records[index].applied = true;
        self.translation_changed();
        true
    }
}

/// A plain-text mail's paragraphs, as byte ranges without the white space around them: runs of
/// lines between blank lines, quoted lines (`>`) and the signature (from a `-- ` line on) left
/// out.
fn plain_paragraphs(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut paragraphs = Vec::new();
    let mut current: Option<std::ops::Range<usize>> = None;
    let mut at = 0;
    for line in text.split('\n') {
        let start = at;
        at += line.len() + 1;
        let content = line.strip_suffix('\r').unwrap_or(line);
        let signature = content == "-- " || content == "--";
        let separator = signature || js_trim(content).is_empty() || content.trim_start().starts_with('>');
        if separator {
            paragraphs.extend(current.take());
            if signature {
                break;
            }
            continue;
        }
        let end = start + line.len();
        current = Some(match current {
            Some(range) => range.start..end,
            None => start..end,
        });
    }
    paragraphs.extend(current);
    paragraphs
        .into_iter()
        .filter_map(|range| {
            let raw = &text[range.clone()];
            let lead = raw.len() - raw.trim_start_matches(is_js_space).len();
            let trimmed = js_trim(raw);
            (!trimmed.is_empty()).then(|| range.start + lead..range.start + lead + trimmed.len())
        })
        .collect()
}

/// The HTML sent for a plain-text paragraph: its lines joined by numbered `<br>`s, or by spaces
/// when it is hard wrapped (`isHardWrappedRun`'s rule), so the translation reflows.
fn plain_segment(paragraph: &str) -> String {
    let lines: Vec<&str> = paragraph.split('\n').map(|l| js_trim(l.strip_suffix('\r').unwrap_or(l))).collect();
    let hard_wrapped = lines.len() >= 3 && {
        let body: Vec<&&str> = lines[..lines.len() - 1].iter().filter(|l| !l.is_empty()).collect();
        body.len() >= 2 && body.iter().filter(|l| js_len(l) >= 50).count() as f64 / body.len() as f64 >= 0.6
    };
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            if hard_wrapped {
                out.push(' ');
            } else {
                out.push_str(&format!("<br i=\"{}\">", i - 1));
            }
        }
        escape_html(line, &mut out);
    }
    out
}

/// The text of a translated plain-text paragraph: `<br>` as a new line, other tags as their
/// text.
fn plain_text_of(parsed: &Dom, node: usize, out: &mut String) {
    for child in parsed.children(node) {
        if let Some(text) = parsed.text(child) {
            out.push_str(text);
        } else if parsed.is_html(child, "br") {
            out.push('\n');
        } else if parsed.is_element(child) {
            plain_text_of(parsed, child, out);
        }
    }
}

impl MailDocument {
    /// `document.body.textContent`, for comparisons with the WebView reader.
    #[doc(hidden)]
    pub fn body_text_content(&self) -> String {
        self.doc.find_body_node().map(|b| b.text_content()).unwrap_or_default()
    }

    /// The body's markup with the id and parent of every node under it: equal only when the
    /// same nodes are in the same places. For checks that the original came back.
    #[doc(hidden)]
    pub fn body_fingerprint(&self) -> String {
        fn walk(doc: &blitz_dom::BaseDocument, id: NodeId, out: &mut String) {
            let Some(node) = doc.get_node(id) else { return };
            out.push_str(&format!("{:?}<{:?}:{};", id, node.parent, node.flags.is_in_document()));
            for &child in node.children.iter() {
                walk(doc, child, out);
            }
        }
        let Some(body) = self.doc.find_body_node() else { return String::new() };
        let mut out = body.outer_html();
        out.push('\n');
        walk(&self.doc, body.id, &mut out);
        out
    }
}

/// The `build` of `rebuildFragment`: the parsed translation's children as new nodes.
fn build(
    m: &mut DocumentMutator<'_>,
    parsed: &Dom,
    source: usize,
    parts: &[PartInfo],
    used: &mut [bool],
    into: &mut Vec<NodeId>,
) {
    for child in parsed.children(source) {
        if let Some(text) = parsed.text(child) {
            into.push(m.create_text_node(text));
            continue;
        }
        if !parsed.is_element(child) {
            continue;
        }
        let part = parsed.get_attribute(child, "i").and_then(|v| placeholder_index(v, parts.len()));
        let Some(index) = part else {
            // A tag the translator added, or one without a valid index: its text only.
            build(m, parsed, child, parts, used, into);
            continue;
        };
        let part = &parts[index];
        if part.whole {
            if used[index] {
                continue;
            }
            used[index] = true;
            into.push(m.deep_clone_node(part.id));
            continue;
        }
        used[index] = true;
        let copy = m.create_element(part.name.clone(), part.attrs.clone());
        let mut children = Vec::new();
        build(m, parsed, child, parts, used, &mut children);
        m.append_children(copy, &children);
        into.push(copy);
    }
}

#[cfg(test)]
#[path = "translation_tests.rs"]
mod tests;
