//! Document → HTML and text, byte-for-byte as TipTap's `editor.getHTML()` (ProseMirror's
//! `DOMSerializer` followed by the browser's `innerHTML` serialisation) and `editor.getText()`.

use super::css::{serialize_color_style, serialize_text_align_style};
use super::parse::{is_allowed_uri, js_number_string};
use crate::model::{Fragment, Mark, MarkAttrs, Node};
use crate::schema::{MarkType, NodeType};

const ALIGNMENTS: [&str; 4] = ["left", "center", "right", "justify"];

fn is_valid_css_style_value(v: &str) -> bool {
    !v.trim().is_empty() && !v.contains([';', '{', '}'])
}

pub fn escape_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            _ => out.push(c),
        }
    }
}

pub fn escape_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            _ => out.push(c),
        }
    }
}

fn open_tag(tag: &str, attrs: &[(&str, String)], out: &mut String) {
    out.push('<');
    out.push_str(tag);
    for (name, value) in attrs {
        out.push(' ');
        out.push_str(name);
        out.push_str("=\"");
        escape_attr(value, out);
        out.push('"');
    }
    out.push('>');
}

/// The opening tag of a mark and its closing tag name.
fn mark_tag(mark: &Mark, out: &mut String) -> &'static str {
    match mark.kind {
        MarkType::Link => {
            let MarkAttrs::Link(l) = &mark.attrs else { unreachable!() };
            let mut attrs: Vec<(&str, String)> = Vec::new();
            if let Some(t) = &l.target {
                attrs.push(("target", t.clone()));
            }
            if let Some(r) = &l.rel {
                attrs.push(("rel", r.clone()));
            }
            if let Some(c) = &l.class {
                attrs.push(("class", c.clone()));
            }
            if let Some(h) = &l.href {
                let h = if is_allowed_uri(h) { h.clone() } else { String::new() };
                attrs.push(("href", h));
            }
            if let Some(t) = &l.title {
                attrs.push(("title", t.clone()));
            }
            open_tag("a", &attrs, out);
            "a"
        }
        MarkType::TextStyle => {
            match mark.color_attr() {
                Some(c) if is_valid_css_style_value(c) => {
                    open_tag("span", &[("style", serialize_color_style(c))], out);
                }
                _ => out.push_str("<span>"),
            }
            "span"
        }
        MarkType::Bold => {
            out.push_str("<strong>");
            "strong"
        }
        MarkType::Code => {
            out.push_str("<code>");
            "code"
        }
        MarkType::Italic => {
            out.push_str("<em>");
            "em"
        }
        MarkType::Strike => {
            out.push_str("<s>");
            "s"
        }
        MarkType::Underline => {
            out.push_str("<u>");
            "u"
        }
    }
}

fn align_attr(node: &Node) -> Vec<(&'static str, String)> {
    match &node.attrs().text_align {
        Some(a) if is_valid_css_style_value(a) && ALIGNMENTS.contains(&a.as_str()) => {
            vec![("style", serialize_text_align_style(a))]
        }
        _ => Vec::new(),
    }
}

fn serialize_node(node: &Node, out: &mut String) {
    match node.node_type() {
        NodeType::Text => escape_text(node.text_str(), out),
        NodeType::HardBreak => out.push_str("<br>"),
        NodeType::HorizontalRule => out.push_str("<hr>"),
        NodeType::Paragraph => {
            open_tag("p", &align_attr(node), out);
            serialize_fragment_into(node.content(), out);
            out.push_str("</p>");
        }
        NodeType::Heading => {
            let level = node.attrs().level;
            let level = if (1..=6).contains(&level) { level } else { 1 };
            let tag = format!("h{level}");
            open_tag(&tag, &align_attr(node), out);
            serialize_fragment_into(node.content(), out);
            out.push_str("</");
            out.push_str(&tag);
            out.push('>');
        }
        NodeType::Blockquote | NodeType::BulletList | NodeType::ListItem | NodeType::Doc => {
            let tag = match node.node_type() {
                NodeType::Blockquote => "blockquote",
                NodeType::BulletList => "ul",
                NodeType::ListItem => "li",
                _ => {
                    serialize_fragment_into(node.content(), out);
                    return;
                }
            };
            out.push('<');
            out.push_str(tag);
            out.push('>');
            serialize_fragment_into(node.content(), out);
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
        NodeType::OrderedList => {
            let a = node.attrs();
            let mut attrs: Vec<(&str, String)> = Vec::new();
            if a.start != 1.0 {
                attrs.push(("start", js_number_string(a.start)));
            }
            if let Some(t) = &a.list_type {
                if !t.is_empty() && t != "1" {
                    attrs.push(("type", t.clone()));
                }
            }
            open_tag("ol", &attrs, out);
            serialize_fragment_into(node.content(), out);
            out.push_str("</ol>");
        }
        NodeType::CodeBlock => {
            out.push_str("<pre>");
            match &node.attrs().language {
                Some(l) if !l.is_empty() => open_tag("code", &[("class", format!("language-{l}"))], out),
                _ => out.push_str("<code>"),
            }
            serialize_fragment_into(node.content(), out);
            out.push_str("</code></pre>");
        }
    }
}

/// `DOMSerializer.serializeFragment`: marks stay open across adjacent nodes that share them.
pub fn serialize_fragment_into(fragment: &Fragment, out: &mut String) {
    let mut active: Vec<(Mark, &'static str)> = Vec::new();
    for node in fragment.nodes() {
        let marks = node.marks();
        if !active.is_empty() || !marks.is_empty() {
            let mut keep = 0;
            let mut rendered = 0;
            while keep < active.len() && rendered < marks.len() {
                if marks[rendered] != active[keep].0 {
                    break;
                }
                keep += 1;
                rendered += 1;
            }
            while keep < active.len() {
                let (_, tag) = active.pop().unwrap();
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
            while rendered < marks.len() {
                let m = &marks[rendered];
                rendered += 1;
                let tag = mark_tag(m, out);
                active.push((m.clone(), tag));
            }
        }
        serialize_node(node, out);
    }
    while let Some((_, tag)) = active.pop() {
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
    }
}

/// `editor.getHTML()`.
pub fn to_html(doc: &Node) -> String {
    let mut out = String::new();
    serialize_fragment_into(doc.content(), &mut out);
    out
}

pub fn fragment_to_html(fragment: &Fragment) -> String {
    let mut out = String::new();
    serialize_fragment_into(fragment, &mut out);
    out
}

/// TipTap's `getTextBetween` with `blockSeparator` and the hardBreak text serializer.
pub fn text_between(doc: &Node, from: usize, to: usize, block_separator: &str) -> String {
    let mut text = String::new();
    doc.nodes_between(from, to, &mut |node, pos, parent, _| {
        if node.is_block() && pos > from {
            text.push_str(block_separator);
        }
        if node.node_type() == NodeType::HardBreak {
            if parent.is_some() {
                text.push('\n');
            }
            return false;
        }
        if node.is_text() {
            let t = node.text_str();
            let s = from.max(pos) - pos;
            let e = (to - pos).min(t.len());
            text.push_str(&t[s..e]);
        }
        true
    });
    text
}

/// `editor.getText()`.
pub fn to_text(doc: &Node) -> String {
    text_between(doc, 0, doc.content().size(), "\n\n")
}
