//! HTML → document, a port of prosemirror-model's `DOMParser` (from_dom.ts) with the parse rules
//! TipTap generates for the compose schema (rule order and attribute parsing included).

use super::css::StyleDecl;
use super::dom::{Dom, NodeId};
use crate::model::{Attrs, Fragment, LinkAttrs, Mark, Node, ResolvedPos, Slice};
use crate::schema::{MarkType, NodeType, ALL_NODE_TYPES};

const OPT_PRESERVE_WS: u8 = 1;
const OPT_PRESERVE_WS_FULL: u8 = 2;
const OPT_OPEN_LEFT: u8 = 4;

const BLOCK_TAGS: [&str; 33] = [
    "address", "article", "aside", "blockquote", "body", "canvas", "dd", "div", "dl", "fieldset", "figcaption", "figure",
    "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6", "header", "hgroup", "hr", "li", "noscript", "ol", "output", "p",
    "pre", "section", "table", "tfoot", "ul",
];
const IGNORE_TAGS: [&str; 6] = ["head", "noscript", "object", "script", "style", "title"];

fn is_block_tag(name: &str) -> bool {
    BLOCK_TAGS.contains(&name)
}

/// TipTap's tag rules, in the order `DOMParser.fromSchema` sorts them (marks first, in mark
/// order, then nodes in node order; no rule sets a priority).
#[derive(Clone, Copy, PartialEq, Debug)]
enum TagRule {
    A,
    Span,
    Strong,
    B,
    Code,
    Em,
    I,
    S,
    Del,
    Strike,
    U,
    P,
    Blockquote,
    Ul,
    Pre,
    Br,
    H(u8),
    Hr,
    Li,
    Ol,
}

const TAG_RULES: [TagRule; 25] = [
    TagRule::A,
    TagRule::Span,
    TagRule::Strong,
    TagRule::B,
    TagRule::Code,
    TagRule::Em,
    TagRule::I,
    TagRule::S,
    TagRule::Del,
    TagRule::Strike,
    TagRule::U,
    TagRule::P,
    TagRule::Blockquote,
    TagRule::Ul,
    TagRule::Pre,
    TagRule::Br,
    TagRule::H(1),
    TagRule::H(2),
    TagRule::H(3),
    TagRule::H(4),
    TagRule::H(5),
    TagRule::H(6),
    TagRule::Hr,
    TagRule::Li,
    TagRule::Ol,
];

impl TagRule {
    fn tag(self) -> &'static str {
        match self {
            TagRule::A => "a",
            TagRule::Span => "span",
            TagRule::Strong => "strong",
            TagRule::B => "b",
            TagRule::Code => "code",
            TagRule::Em => "em",
            TagRule::I => "i",
            TagRule::S => "s",
            TagRule::Del => "del",
            TagRule::Strike => "strike",
            TagRule::U => "u",
            TagRule::P => "p",
            TagRule::Blockquote => "blockquote",
            TagRule::Ul => "ul",
            TagRule::Pre => "pre",
            TagRule::Br => "br",
            TagRule::H(1) => "h1",
            TagRule::H(2) => "h2",
            TagRule::H(3) => "h3",
            TagRule::H(4) => "h4",
            TagRule::H(5) => "h5",
            TagRule::H(_) => "h6",
            TagRule::Hr => "hr",
            TagRule::Li => "li",
            TagRule::Ol => "ol",
        }
    }
}

enum RuleTarget {
    Mark(Mark),
    Node(NodeType, Attrs),
}

struct MatchedRule {
    index: usize,
    target: RuleTarget,
    consuming: bool,
    preserve_ws_full: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum StyleRule {
    FontWeight400,
    FontWeight,
    FontStyleNormal,
    FontStyleItalic,
    TextDecorationStrike,
    TextDecorationUnderline,
}

const STYLE_RULES: [(StyleRule, &str, Option<&str>); 6] = [
    (StyleRule::FontWeight400, "font-weight", Some("400")),
    (StyleRule::FontWeight, "font-weight", None),
    (StyleRule::FontStyleNormal, "font-style", Some("normal")),
    (StyleRule::FontStyleItalic, "font-style", Some("italic")),
    (StyleRule::TextDecorationStrike, "text-decoration", None),
    (StyleRule::TextDecorationUnderline, "text-decoration", None),
];
const MATCHED_STYLES: [&str; 3] = ["font-weight", "font-style", "text-decoration"];

pub const UNICODE_WS: fn(char) -> bool = |c| {
    matches!(c, '\u{0}'..='\u{20}' | '\u{a0}' | '\u{1680}' | '\u{180e}' | '\u{2000}'..='\u{2029}' | '\u{205f}' | '\u{3000}')
};

/// The Link extension's `isAllowedUri` with the default protocol list.
pub fn is_allowed_uri(uri: &str) -> bool {
    if uri.is_empty() {
        return true;
    }
    let s: String = uri.chars().filter(|c| !UNICODE_WS(*c)).collect();
    let lower = s.to_ascii_lowercase();
    const PROTOCOLS: [&str; 10] = ["http", "https", "ftp", "ftps", "mailto", "tel", "callto", "sms", "cid", "xmpp"];
    for p in PROTOCOLS {
        if lower.starts_with(p) && lower[p.len()..].starts_with(':') {
            return true;
        }
    }
    let chars: Vec<char> = lower.chars().collect();
    let Some(&first) = chars.first() else { return false };
    if !first.is_ascii_alphabetic() {
        return true;
    }
    let in_run = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '+' || c == '.' || c == '-';
    let run = chars.iter().take_while(|c| in_run(**c)).count();
    if run == chars.len() || chars[run] != ':' {
        return true;
    }
    (1..run).any(|k| chars[k].is_ascii_digit())
}

/// TipTap's `fromString` for attribute values: numeric strings become numbers and booleans
/// become booleans; written back with `String(value)`.
fn from_string(v: &str) -> String {
    let b = v.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let rest = &v[i..];
    let numeric = !rest.is_empty() && {
        let (int, frac) = match rest.find('.') {
            Some(p) => (&rest[..p], Some(&rest[p + 1..])),
            None => (rest, None),
        };
        int.chars().all(|c| c.is_ascii_digit())
            && match frac {
                Some(f) => !f.is_empty() && f.chars().all(|c| c.is_ascii_digit()),
                None => !int.is_empty(),
            }
    };
    if numeric {
        if let Ok(n) = v.parse::<f64>() {
            return js_number_string(n);
        }
    }
    v.to_string()
}

pub fn js_number_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n == 0.0 {
        return "0".into();
    }
    if n.fract() == 0.0 && n.abs() < 1e21 {
        return format!("{}", n as i128);
    }
    let s = format!("{}", n);
    s
}

/// `parseInt(value, 10)`.
fn parse_int(v: &str) -> f64 {
    let t = v.trim_start_matches(|c: char| crate::html::dom::is_js_space(c));
    let (sign, digits) = match t.as_bytes().first() {
        Some(b'-') => (-1.0, &t[1..]),
        Some(b'+') => (1.0, &t[1..]),
        _ => (1.0, t),
    };
    let n: String = digits.chars().take_while(|c| c.is_ascii_digit()).collect();
    if n.is_empty() {
        return f64::NAN;
    }
    sign * n.parse::<f64>().unwrap_or(f64::NAN)
}

fn css_list_style_type_to_html_type(style: &str) -> Option<String> {
    let lower = style.to_ascii_lowercase();
    let idx = lower.find("list-style-type")?;
    let after = lower[idx + "list-style-type".len()..].trim_start();
    let after = after.strip_prefix(':')?;
    let value: String = after.chars().take_while(|&c| c != ';').collect();
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    Some(
        match value {
            "upper-roman" => "I",
            "lower-roman" => "i",
            "upper-alpha" | "upper-latin" => "A",
            "lower-alpha" | "lower-latin" => "a",
            _ => return None,
        }
        .to_string(),
    )
}

fn text_align_attr(dom: &Dom, id: NodeId) -> Option<String> {
    let style = StyleDecl::parse(dom.attr(id, "style").unwrap_or(""));
    let a = style.get("text-align");
    ["left", "center", "right", "justify"].contains(&a).then(|| a.to_string())
}

/// TipTap's `getStyleProperty`: the raw value of the last `prop:` declaration.
fn get_style_property(style: Option<&str>, prop: &str) -> Option<String> {
    let style = style?;
    if style.is_empty() {
        return None;
    }
    let decls: Vec<&str> = style.split(';').map(|d| d.trim()).filter(|d| !d.is_empty()).collect();
    for decl in decls.iter().rev() {
        let Some(colon) = decl.find(':') else { continue };
        if decl[..colon].trim().to_ascii_lowercase() == prop {
            return Some(decl[colon + 1..].trim().to_string());
        }
    }
    None
}

fn find_child_spans(dom: &Dom, el: NodeId, depth: usize, out: &mut Vec<NodeId>) {
    if depth > 20 {
        return;
    }
    for c in dom.element_children(el) {
        if dom.is_html_element(c) && dom.tag(c) == Some("span") {
            out.push(c);
        } else if !dom.element_children(c).is_empty() {
            find_child_spans(dom, c, depth + 1, out);
        }
    }
}

/// TipTap TextStyle's `mergeNestedSpanStyles`.
fn merge_nested_span_styles(dom: &mut Dom, el: NodeId) {
    let mut spans = Vec::new();
    find_child_spans(dom, el, 0, &mut spans);
    for span in spans {
        let child_style = dom.attr(span, "style").map(|s| s.to_string()).unwrap_or_else(|| "null".into());
        let parent_style = dom
            .parent(span)
            .filter(|&p| dom.is_element(p))
            .and_then(|p| dom.closest(p, "span"))
            .map(|s| dom.attr(s, "style").map(|v| v.to_string()).unwrap_or_else(|| "null".into()))
            .unwrap_or_else(|| "undefined".into());
        dom.set_attr(span, "style", format!("{parent_style};{child_style}"));
    }
}

fn tag_rule_matches(dom: &mut Dom, id: NodeId, index: usize) -> Option<MatchedRule> {
    let rule = TAG_RULES[index];
    if !dom.is_html_element(id) || dom.tag(id).map(|t| t.to_ascii_lowercase()) != Some(rule.tag().to_string()) {
        return None;
    }
    let style = || StyleDecl::parse(dom.attr(id, "style").unwrap_or(""));
    let target = match rule {
        TagRule::A => {
            let href = dom.attr(id, "href")?;
            if href.is_empty() || !is_allowed_uri(href) {
                return None;
            }
            let get = |n: &str| dom.attr(id, n).map(from_string);
            let attrs = LinkAttrs {
                href: Some(href.to_string()),
                target: get("target").or(Some("_blank".into())),
                rel: get("rel").or(Some("noopener noreferrer nofollow".into())),
                class: get("class"),
                title: get("title"),
            };
            RuleTarget::Mark(Mark::link(attrs))
        }
        TagRule::Span => {
            dom.attr(id, "style")?;
            merge_nested_span_styles(dom, id);
            let raw = get_style_property(dom.attr(id, "style"), "color");
            let value = match raw {
                Some(v) => v,
                None => StyleDecl::parse(dom.attr(id, "style").unwrap_or("")).get("color").to_string(),
            };
            let color: String = value.chars().filter(|&c| c != '"' && c != '\'').collect();
            RuleTarget::Mark(Mark::color(Some(color)))
        }
        TagRule::Strong => RuleTarget::Mark(Mark::new(MarkType::Bold)),
        TagRule::B => {
            if style().get("font-weight") == "normal" {
                return None;
            }
            RuleTarget::Mark(Mark::new(MarkType::Bold))
        }
        TagRule::Code => RuleTarget::Mark(Mark::new(MarkType::Code)),
        TagRule::Em => RuleTarget::Mark(Mark::new(MarkType::Italic)),
        TagRule::I => {
            if style().get("font-style") == "normal" {
                return None;
            }
            RuleTarget::Mark(Mark::new(MarkType::Italic))
        }
        TagRule::S | TagRule::Del | TagRule::Strike => RuleTarget::Mark(Mark::new(MarkType::Strike)),
        TagRule::U => RuleTarget::Mark(Mark::new(MarkType::Underline)),
        TagRule::P => RuleTarget::Node(NodeType::Paragraph, Attrs { text_align: text_align_attr(dom, id), ..Attrs::default() }),
        TagRule::Blockquote => RuleTarget::Node(NodeType::Blockquote, Attrs::default()),
        TagRule::Ul => RuleTarget::Node(NodeType::BulletList, Attrs::default()),
        TagRule::Pre => {
            let language = dom.first_element_child(id).and_then(|c| {
                dom.class_list(c).into_iter().find_map(|cls| cls.strip_prefix("language-").map(|s| s.to_string()))
            });
            RuleTarget::Node(NodeType::CodeBlock, Attrs { language: language.filter(|l| !l.is_empty()), ..Attrs::default() })
        }
        TagRule::Br => RuleTarget::Node(NodeType::HardBreak, Attrs::default()),
        TagRule::H(level) => RuleTarget::Node(
            NodeType::Heading,
            Attrs { level, text_align: text_align_attr(dom, id), ..Attrs::default() },
        ),
        TagRule::Hr => RuleTarget::Node(NodeType::HorizontalRule, Attrs::default()),
        TagRule::Li => RuleTarget::Node(NodeType::ListItem, Attrs::default()),
        TagRule::Ol => {
            let start = match dom.attr(id, "start") {
                Some(s) => parse_int(s),
                None => 1.0,
            };
            let list_type = match dom.attr(id, "type").filter(|t| !t.is_empty()) {
                Some(t) => Some(t.to_string()),
                None => dom
                    .attr(id, "style")
                    .filter(|s| !s.is_empty())
                    .and_then(css_list_style_type_to_html_type)
                    .or_else(|| {
                        let li = dom.query_selector(id, "li")?;
                        dom.attr(li, "style").filter(|s| !s.is_empty()).and_then(css_list_style_type_to_html_type)
                    }),
            };
            RuleTarget::Node(NodeType::OrderedList, Attrs { start, list_type, ..Attrs::default() })
        }
    };
    Some(MatchedRule {
        index,
        target,
        consuming: rule != TagRule::Span,
        preserve_ws_full: rule == TagRule::Pre,
    })
}

fn match_tag(dom: &mut Dom, id: NodeId, after: Option<usize>) -> Option<MatchedRule> {
    let start = after.map(|a| a + 1).unwrap_or(0);
    (start..TAG_RULES.len()).find_map(|i| tag_rule_matches(dom, id, i))
}

enum StyleEffect {
    Add(Mark),
    Clear(MarkType),
}

fn match_style(prop: &str, value: &str, after: Option<usize>) -> Option<(usize, StyleEffect, bool)> {
    let start = after.map(|a| a + 1).unwrap_or(0);
    for (i, (rule, rprop, rvalue)) in STYLE_RULES.iter().enumerate().skip(start) {
        if *rprop != prop {
            continue;
        }
        if let Some(rv) = rvalue {
            if *rv != value {
                continue;
            }
        }
        let effect = match rule {
            StyleRule::FontWeight400 => StyleEffect::Clear(MarkType::Bold),
            StyleRule::FontWeight => {
                let ok = value == "bold"
                    || value == "bolder"
                    || (value.len() >= 3 && value.as_bytes()[0].is_ascii_digit() && (b'5'..=b'9').contains(&value.as_bytes()[0]) && value.bytes().all(|b| b.is_ascii_digit()));
                if !ok {
                    continue;
                }
                StyleEffect::Add(Mark::new(MarkType::Bold))
            }
            StyleRule::FontStyleNormal => StyleEffect::Clear(MarkType::Italic),
            StyleRule::FontStyleItalic => StyleEffect::Add(Mark::new(MarkType::Italic)),
            StyleRule::TextDecorationStrike => {
                if !value.contains("line-through") {
                    continue;
                }
                StyleEffect::Add(Mark::new(MarkType::Strike))
            }
            StyleRule::TextDecorationUnderline => {
                if !value.contains("underline") {
                    continue;
                }
                StyleEffect::Add(Mark::new(MarkType::Underline))
            }
        };
        let consuming = !matches!(rule, StyleRule::TextDecorationStrike | StyleRule::TextDecorationUnderline);
        return Some((i, effect, consuming));
    }
    None
}

static NEXT_CONTEXT_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

struct NodeContext {
    id: usize,
    ty: Option<NodeType>,
    attrs: Attrs,
    marks: Vec<Mark>,
    solid: bool,
    matcher: Option<crate::schema::ContentMatch>,
    content: Vec<Node>,
    options: u8,
}

enum Finished {
    Node(Node),
    Fragment(Fragment),
}

impl NodeContext {
    fn new(ty: Option<NodeType>, attrs: Attrs, marks: Vec<Mark>, solid: bool, matcher: Option<crate::schema::ContentMatch>, options: u8) -> Self {
        let matcher = matcher.or_else(|| if options & OPT_OPEN_LEFT != 0 { None } else { Some(ty.unwrap().content_match()) });
        NodeContext {
            id: NEXT_CONTEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            ty,
            attrs,
            marks,
            solid,
            matcher,
            content: Vec::new(),
            options,
        }
    }

    fn find_wrapping(&mut self, node_type: NodeType, node: &Node) -> Option<Vec<NodeType>> {
        if self.matcher.is_none() {
            let Some(ty) = self.ty else { return Some(Vec::new()) };
            let start = ty.content_match();
            if let Some(fill) = start.fill_before(&Fragment::from_node(node.clone()), false, 0) {
                self.matcher = start.match_fragment_all(&fill);
            } else {
                let wrap = start.find_wrapping(node_type)?;
                self.matcher = Some(start);
                return Some(wrap);
            }
        }
        self.matcher.unwrap().find_wrapping(node_type)
    }

    fn finish(mut self, open_end: bool) -> Finished {
        if self.options & OPT_PRESERVE_WS == 0 {
            if let Some(last) = self.content.last() {
                if last.is_text() {
                    let t = last.text_str();
                    let trimmed = t.trim_end_matches([' ', '\t', '\r', '\n', '\u{c}']);
                    if trimmed.len() != t.len() {
                        if trimmed.is_empty() {
                            self.content.pop();
                        } else {
                            let n = last.with_text(trimmed);
                            let len = self.content.len();
                            self.content[len - 1] = n;
                        }
                    }
                }
            }
        }
        let mut content = Fragment::from_vec(self.content);
        if !open_end {
            if let Some(m) = self.matcher {
                if let Some(fill) = m.fill_before(&Fragment::empty(), true, 0) {
                    content = content.append(&fill);
                }
            }
        }
        match self.ty {
            Some(t) => Finished::Node(Node::new(t, self.attrs, content, self.marks)),
            None => Finished::Fragment(content),
        }
    }

    fn inline_context(&self, dom: &Dom, text_node: Option<NodeId>) -> bool {
        if let Some(t) = self.ty {
            return t.inline_content();
        }
        if let Some(first) = self.content.first() {
            return first.is_inline();
        }
        match text_node.and_then(|n| dom.parent(n)) {
            Some(p) => !is_block_tag(&dom.node_name_lower(p)),
            None => false,
        }
    }
}

/// Parse options (the subset of ProseMirror's `ParseOptions` the editor uses).
#[derive(Default, Clone)]
pub struct ParseOptions {
    pub preserve_whitespace: Option<PreserveWs>,
    pub context: Option<ResolvedPos>,
    /// ProseMirror view's clipboard `ruleFromNode`: a `<br>` that is the last child of a
    /// block in a paste is skipped.
    pub clipboard_br_rule: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PreserveWs {
    No,
    Yes,
    Full,
}

fn ws_options_for(ty: Option<NodeType>, preserve: Option<PreserveWs>, base: u8) -> u8 {
    if let Some(p) = preserve {
        return match p {
            PreserveWs::No => 0,
            PreserveWs::Yes => OPT_PRESERVE_WS,
            PreserveWs::Full => OPT_PRESERVE_WS | OPT_PRESERVE_WS_FULL,
        };
    }
    if ty.is_some_and(|t| t.whitespace_pre()) {
        OPT_PRESERVE_WS | OPT_PRESERVE_WS_FULL
    } else {
        base & !OPT_OPEN_LEFT
    }
}

fn mark_may_apply(_m: MarkType, node_type: NodeType) -> bool {
    // Paragraph and heading (the only types that take marks) hold inline content.
    node_type.is_inline()
}

struct ParseContext<'d> {
    dom: &'d mut Dom,
    options: ParseOptions,
    is_open: bool,
    open: usize,
    nodes: Vec<NodeContext>,
    needs_block: bool,
    local_preserve_ws: bool,
}

impl<'d> ParseContext<'d> {
    fn new(dom: &'d mut Dom, options: ParseOptions, is_open: bool) -> Self {
        let top_options = ws_options_for(None, options.preserve_whitespace, 0) | if is_open { OPT_OPEN_LEFT } else { 0 };
        let top = if is_open {
            NodeContext::new(None, Attrs::default(), Vec::new(), true, None, top_options)
        } else {
            NodeContext::new(Some(NodeType::Doc), Attrs::default(), Vec::new(), true, None, top_options)
        };
        ParseContext { dom, options, is_open, open: 0, nodes: vec![top], needs_block: false, local_preserve_ws: false }
    }

    fn add_dom(&mut self, id: NodeId, marks: &[Mark]) {
        if self.dom.text(id).is_some() {
            let value = self.dom.text(id).unwrap().to_string();
            let prev_br = self.dom.previous_sibling(id).is_some_and(|p| self.dom.node_name_lower(p) == "br");
            self.add_text(&value, marks, Some(id), prev_br);
        } else if self.dom.is_element(id) {
            self.add_element(id, marks, None);
        }
    }

    fn add_text(&mut self, value: &str, marks: &[Mark], dom_node: Option<NodeId>, prev_is_br: bool) {
        let mut value = value.to_string();
        let top_options = self.nodes[self.open].options;
        let full = top_options & OPT_PRESERVE_WS_FULL != 0;
        let preserve = self.local_preserve_ws || top_options & OPT_PRESERVE_WS != 0;
        let is_ws = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{c}');
        let inline_ctx = self.nodes[self.open].inline_context(self.dom, dom_node);
        if full || inline_ctx || value.chars().any(|c| !is_ws(c)) {
            if !full && !preserve {
                value = collapse_ws(&value);
                if value.starts_with(' ') && self.open == self.nodes.len() - 1 {
                    let top = &self.nodes[self.open];
                    let node_before = top.content.last();
                    if node_before.is_none() || prev_is_br || node_before.is_some_and(|n| n.is_text() && n.text_str().ends_with(is_ws)) {
                        value = value[1..].to_string();
                    }
                }
            } else if full {
                value = value.replace("\r\n", "\n").replace('\r', "\n");
            } else if value.contains(['\r', '\n']) && self.find_wrapping_top(NodeType::HardBreak).is_some() {
                let normalized = value.replace("\r\n", "\n").replace('\r', "\n");
                for (i, line) in normalized.split('\n').enumerate() {
                    if i > 0 {
                        self.insert_node(Node::leaf(NodeType::HardBreak), marks, true);
                    }
                    if !line.is_empty() {
                        let only_ws = !line.chars().any(|c| !c.is_whitespace());
                        self.insert_node(Node::text(line, Vec::new()), marks, only_ws);
                    }
                }
                value = String::new();
            } else {
                value = value.replace("\r\n", " ").replace(['\r', '\n'], " ");
            }
            if !value.is_empty() {
                let only_ws = !value.chars().any(|c| !c.is_whitespace());
                self.insert_node(Node::text(value.as_str(), Vec::new()), marks, only_ws);
            }
        }
    }

    fn find_wrapping_top(&mut self, t: NodeType) -> Option<Vec<NodeType>> {
        let node = Node::leaf(t);
        let open = self.open;
        self.nodes[open].find_wrapping(t, &node)
    }

    fn read_styles(&self, id: NodeId, marks: &[Mark]) -> Option<Vec<Mark>> {
        let Some(style_attr) = self.dom.attr(id, "style") else { return Some(marks.to_vec()) };
        let styles = StyleDecl::parse(style_attr);
        if styles.is_empty() {
            return Some(marks.to_vec());
        }
        let mut marks = marks.to_vec();
        for name in MATCHED_STYLES {
            let value = styles.get(name);
            if value.is_empty() {
                continue;
            }
            let mut after = None;
            while let Some((i, effect, consuming)) = match_style(name, value, after) {
                match effect {
                    StyleEffect::Clear(t) => marks.retain(|m| m.kind != t),
                    StyleEffect::Add(m) => marks.push(m),
                }
                if consuming {
                    break;
                }
                after = Some(i);
            }
        }
        Some(marks)
    }

    fn add_element(&mut self, id: NodeId, marks: &[Mark], match_after: Option<usize>) {
        let outer_ws = self.local_preserve_ws;
        let mut top = self.nodes[self.open].id;
        let tag_upper_pre = self.dom.is_html_element(id) && self.dom.tag(id) == Some("pre");
        let ws_pre = self.dom.attr(id, "style").is_some_and(|s| StyleDecl::parse(s).get("white-space").contains("pre"));
        if tag_upper_pre || ws_pre {
            self.local_preserve_ws = true;
        }
        let name = self.dom.node_name_lower(id);
        if (name == "ul" || name == "ol") && match_after.is_none() {
            normalize_list(self.dom, id);
        }
        let skip_br = self.options.clipboard_br_rule && name == "br" && self.clipboard_skip_br(id);
        if skip_br {
            // `ruleFromNode` returned `{ignore: true}` for a trailing <br> in a pasted block;
            // `ignoreFallback` still opens a textblock when outside inline content.
            let top_inline = self.nodes[self.open].ty.is_some_and(|t| t.inline_content());
            if !top_inline {
                let probe = Node::text("-", Vec::new());
                self.find_place(&probe, marks, true);
            }
            self.local_preserve_ws = outer_ws;
            return;
        }
        let rule = match_tag(self.dom, id, match_after);
        match rule {
            None if IGNORE_TAGS.contains(&name.as_str()) => {
                // ignoreFallback only affects <br>, which is never ignored here.
            }
            None => {
                let old_needs_block = self.needs_block;
                let mut sync = false;
                let mut leaf = false;
                if is_block_tag(&name) {
                    if !self.nodes[self.open].content.is_empty()
                        && self.nodes[self.open].content[0].is_inline()
                        && self.open > 0
                    {
                        self.open -= 1;
                        top = self.nodes[self.open].id;
                    }
                    sync = true;
                    if self.nodes.iter().find(|n| n.id == top).is_some_and(|n| n.ty.is_none()) {
                        self.needs_block = true;
                    }
                } else if self.dom.first_child(id).is_none() {
                    self.leaf_fallback(id, marks);
                    leaf = true;
                }
                if !leaf {
                    if let Some(inner) = self.read_styles(id, marks) {
                        self.add_all(id, &inner);
                    }
                    if sync {
                        self.sync(top);
                    }
                    self.needs_block = old_needs_block;
                }
            }
            Some(rule) => {
                if let Some(inner) = self.read_styles(id, marks) {
                    let cont = if rule.consuming { None } else { Some(rule.index) };
                    self.add_element_by_rule(id, rule, inner, cont);
                }
            }
        }
        self.local_preserve_ws = outer_ws;
    }

    /// ProseMirror view's clipboard rule: `<br>` that is the last child of a block-level
    /// element (or of the root) is ignored when parsing pasted HTML.
    fn clipboard_skip_br(&self, id: NodeId) -> bool {
        if self.dom.next_sibling(id).is_some() {
            return false;
        }
        match self.dom.parent(id) {
            None => false,
            Some(p) => {
                let pname = self.dom.node_name_lower(p);
                // `parent.nodeName == "LI"`-like checks are not made; the rule is
                // `!dom.nextSibling && dom.parentNode && !inlineParents.test(parent.nodeName)`
                !INLINE_PARENTS.contains(&pname.as_str())
            }
        }
    }

    fn leaf_fallback(&mut self, id: NodeId, marks: &[Mark]) {
        if self.dom.node_name_lower(id) == "br" {
            let top = &self.nodes[self.open];
            if top.ty.is_some_and(|t| t.inline_content()) {
                self.add_text("\n", marks, None, false);
            }
        }
    }

    fn add_element_by_rule(&mut self, id: NodeId, rule: MatchedRule, marks: Vec<Mark>, continue_after: Option<usize>) {
        let mut marks = marks;
        let mut sync = false;
        let mut node_type = None;
        match rule.target {
            RuleTarget::Node(t, attrs) => {
                node_type = Some(t);
                if !t.is_leaf() {
                    let pw = if rule.preserve_ws_full { Some(PreserveWs::Full) } else { None };
                    if let Some(inner) = self.enter(t, attrs, &marks, pw) {
                        sync = true;
                        marks = inner;
                    }
                } else if !self.insert_node(Node::new(t, attrs, Fragment::empty(), Vec::new()), &marks, self.dom.node_name_lower(id) == "br") {
                    self.leaf_fallback(id, &marks);
                }
            }
            RuleTarget::Mark(m) => marks.push(m),
        }
        let start_in = self.nodes[self.open].id;
        if node_type.is_some_and(|t| t.is_leaf()) {
            // findInside
        } else if let Some(after) = continue_after {
            self.add_element(id, &marks, Some(after));
        } else {
            self.add_all(id, &marks);
        }
        if sync && self.sync(start_in) {
            self.open -= 1;
        }
    }

    fn add_all(&mut self, parent: NodeId, marks: &[Mark]) {
        let children = self.dom.children(parent).to_vec();
        for c in children {
            self.add_dom(c, marks);
        }
    }

    fn find_place(&mut self, node: &Node, marks: &[Mark], cautious: bool) -> Option<Vec<Mark>> {
        let mut route: Option<Vec<NodeType>> = None;
        let mut sync_id = None;
        let mut penalty = 0;
        let mut depth = self.open as isize;
        while depth >= 0 {
            let cx = &mut self.nodes[depth as usize];
            let found = cx.find_wrapping(node.node_type(), node);
            if let Some(f) = found {
                if route.as_ref().is_none_or(|r| r.len() > f.len() + penalty) {
                    let empty = f.is_empty();
                    route = Some(f);
                    sync_id = Some(cx.id);
                    if empty {
                        break;
                    }
                }
            }
            if cx.solid {
                if cautious {
                    break;
                }
                penalty += 2;
            }
            depth -= 1;
        }
        let route = route?;
        self.sync(sync_id.unwrap());
        let mut marks = marks.to_vec();
        for t in route {
            marks = self.enter_inner(t, Attrs::defaults(t), &marks, false, None);
        }
        Some(marks)
    }

    fn insert_node(&mut self, node: Node, marks: &[Mark], cautious: bool) -> bool {
        let mut marks = marks.to_vec();
        if node.is_inline() && self.needs_block && self.nodes[self.open].ty.is_none() {
            if let Some(block) = self.textblock_from_context() {
                marks = self.enter_inner(block, Attrs::defaults(block), &marks, false, None);
            }
        }
        let Some(inner) = self.find_place(&node, &marks, cautious) else { return false };
        self.close_extra(false);
        let top = &mut self.nodes[self.open];
        if let Some(m) = top.matcher {
            top.matcher = m.match_type(node.node_type());
        }
        let mut node_marks: Vec<Mark> = Vec::new();
        let all: Vec<Mark> = inner.iter().chain(node.marks().iter()).cloned().collect();
        for m in all {
            let ok = match top.ty {
                Some(t) => t.allows_mark_type(m.kind),
                None => mark_may_apply(m.kind, node.node_type()),
            };
            if ok {
                node_marks = m.add_to_set(&node_marks);
            }
        }
        top.content.push(node.mark(node_marks));
        true
    }

    fn enter(&mut self, t: NodeType, attrs: Attrs, marks: &[Mark], pw: Option<PreserveWs>) -> Option<Vec<Mark>> {
        let probe = Node::new(t, attrs.clone(), Fragment::empty(), Vec::new());
        let inner = self.find_place(&probe, marks, false);
        inner.map(|_| self.enter_inner(t, attrs, marks, true, pw))
    }

    fn enter_inner(&mut self, t: NodeType, attrs: Attrs, marks: &[Mark], solid: bool, pw: Option<PreserveWs>) -> Vec<Mark> {
        self.close_extra(false);
        let top = &mut self.nodes[self.open];
        top.matcher = top.matcher.and_then(|m| m.match_type(t));
        let mut options = ws_options_for(Some(t), pw, top.options);
        if top.options & OPT_OPEN_LEFT != 0 && top.content.is_empty() {
            options |= OPT_OPEN_LEFT;
        }
        let mut apply_marks: Vec<Mark> = Vec::new();
        let mut rest = Vec::new();
        for m in marks {
            let ok = match top.ty {
                Some(pt) => pt.allows_mark_type(m.kind),
                None => mark_may_apply(m.kind, t),
            };
            if ok {
                apply_marks = m.add_to_set(&apply_marks);
            } else {
                rest.push(m.clone());
            }
        }
        // Marks never apply to block nodes in this schema; they stay with the content.
        let _ = apply_marks;
        self.nodes.push(NodeContext::new(Some(t), attrs, Vec::new(), solid, None, options));
        self.open += 1;
        rest
    }

    fn close_extra(&mut self, open_end: bool) {
        let mut i = self.nodes.len() - 1;
        if i > self.open {
            while i > self.open {
                let cx = self.nodes.pop().unwrap();
                match cx.finish(open_end) {
                    Finished::Node(n) => self.nodes[i - 1].content.push(n),
                    Finished::Fragment(f) => self.nodes[i - 1].content.extend(f.nodes().iter().cloned()),
                }
                i -= 1;
            }
        }
    }

    fn finish(mut self) -> Finished {
        self.open = 0;
        let is_open = self.is_open;
        self.close_extra(is_open);
        let top = self.nodes.pop().unwrap();
        top.finish(is_open)
    }

    fn sync(&mut self, to: usize) -> bool {
        let mut i = self.open as isize;
        while i >= 0 {
            if self.nodes[i as usize].id == to {
                self.open = i as usize;
                return true;
            } else if self.local_preserve_ws {
                self.nodes[i as usize].options |= OPT_PRESERVE_WS;
            }
            i -= 1;
        }
        false
    }

    fn textblock_from_context(&self) -> Option<NodeType> {
        if let Some(ctx) = &self.options.context {
            let mut d = ctx.depth as isize;
            while d >= 0 {
                let du = d as usize;
                let deflt = ctx.node(du).content_match_at(ctx.index_after(du)).default_type();
                if let Some(t) = deflt {
                    if t.is_textblock() {
                        return Some(t);
                    }
                }
                d -= 1;
            }
        }
        ALL_NODE_TYPES.iter().copied().find(|t| t.is_textblock())
    }
}

const INLINE_PARENTS: [&str; 38] = [
    "a", "abbr", "acronym", "b", "bdi", "bdo", "big", "br", "button", "cite", "code", "data", "datalist", "del", "dfn",
    "em", "i", "img", "ins", "kbd", "label", "map", "mark", "meter", "output", "q", "ruby", "s", "samp", "small",
    "span", "strong", "sub", "sup", "time", "u", "tt", "var",
];

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_ws = false;
    for c in s.chars() {
        if matches!(c, ' ' | '\t' | '\r' | '\n' | '\u{c}') {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

/// `normalizeList`: a list directly inside a list moves into the preceding item.
fn normalize_list(dom: &mut Dom, list: NodeId) {
    let mut prev_item: Option<NodeId> = None;
    let mut child = dom.first_child(list);
    while let Some(c) = child {
        let name = if dom.is_element(c) { Some(dom.node_name_lower(c)) } else { None };
        let mut next = dom.next_sibling(c);
        match name.as_deref() {
            Some("ul") | Some("ol") if prev_item.is_some() => {
                let p = prev_item.unwrap();
                dom.append_child(p, c);
                // `child = prevItem`: continue after the item
                next = dom.next_sibling(p);
            }
            Some("li") => prev_item = Some(c),
            Some(_) => prev_item = None,
            None => {}
        }
        child = next;
    }
}

/// Parses an HTML string into a document, as TipTap's `setContent`/initial content does.
pub fn parse_html(html: &str) -> Node {
    let (mut dom, body) = super::dom::parse_body(html);
    parse_dom(&mut dom, body)
}

pub fn parse_dom(dom: &mut Dom, root: NodeId) -> Node {
    let mut cx = ParseContext::new(dom, ParseOptions::default(), false);
    cx.add_all(root, &[]);
    match cx.finish() {
        Finished::Node(n) => n,
        Finished::Fragment(_) => unreachable!(),
    }
}

/// `DOMParser.parseSlice`.
pub fn parse_slice(dom: &mut Dom, root: NodeId, options: ParseOptions) -> Slice {
    let mut cx = ParseContext::new(dom, options, true);
    cx.add_all(root, &[]);
    match cx.finish() {
        Finished::Fragment(f) => Slice::max_open(f, true),
        Finished::Node(n) => Slice::max_open(n.content().clone(), true),
    }
}
