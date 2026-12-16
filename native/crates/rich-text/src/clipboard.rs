//! Clipboard serialisation and parsing, ported from prosemirror-view's `clipboard.ts`
//! (`serializeForClipboard`, `parseFromClipboard`) with TipTap's clipboard text serializer.

use crate::html::dom::{parse_body_raw, Dom, DomData, NodeId};
use crate::html::parse::{parse_slice, ParseOptions, PreserveWs};
use crate::html::serialize::{fragment_to_html, text_between};
use crate::model::{Attrs, Fragment, Mark, Node, ResolvedPos, Slice};
use crate::schema::NodeType;

/// What a copy puts on the clipboard.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipboardData {
    pub html: String,
    pub text: String,
}

const WRAP_MAP: &[(&str, &[&str])] = &[
    ("thead", &["table"]),
    ("tbody", &["table"]),
    ("tfoot", &["table"]),
    ("caption", &["table"]),
    ("colgroup", &["table"]),
    ("col", &["table", "colgroup"]),
    ("tr", &["table", "tbody"]),
    ("td", &["table", "tbody", "tr"]),
    ("th", &["table", "tbody", "tr"]),
];

fn wrap_for(tag: &str) -> Option<&'static [&'static str]> {
    WRAP_MAP.iter().find(|(t, _)| *t == tag).map(|(_, w)| *w)
}

fn attrs_json(node: &Node) -> serde_json::Value {
    use serde_json::{json, Value};
    let a = node.attrs();
    let s = |v: &Option<String>| v.clone().map(Value::String).unwrap_or(Value::Null);
    match node.node_type() {
        NodeType::Paragraph => json!({ "textAlign": s(&a.text_align) }),
        NodeType::Heading => json!({ "textAlign": s(&a.text_align), "level": a.level }),
        NodeType::CodeBlock => json!({ "language": s(&a.language) }),
        NodeType::OrderedList => {
            let start = if a.start.is_finite() { json!(a.start as i64) } else { Value::Null };
            json!({ "start": start, "type": s(&a.list_type) })
        }
        _ => Value::Null,
    }
}

/// `serializeForClipboard(view, selection.content())`, with the text from TipTap's
/// `clipboardTextSerializer` (`getTextBetween(doc, from, to)`).
pub fn serialize_for_clipboard(doc: &Node, from: usize, to: usize) -> ClipboardData {
    let slice = doc.slice(from, to, true);
    let mut context: Vec<serde_json::Value> = Vec::new();
    let mut content = slice.content.clone();
    let (mut open_start, mut open_end) = (slice.open_start, slice.open_end);
    while open_start > 1 && open_end > 1 && content.child_count() == 1 && content.first_child().unwrap().child_count() == 1 {
        open_start -= 1;
        open_end -= 1;
        let node = content.first_child().unwrap().clone();
        context.push(serde_json::Value::String(node.node_type().name().to_string()));
        context.push(attrs_json(&node));
        content = node.content().clone();
    }
    let mut html = fragment_to_html(&content);
    let mut wrappers = 0;
    // Wrap table parts like ProseMirror does (never produced by this schema, kept for parity).
    if let Some(tag) = first_tag(&html) {
        if let Some(w) = wrap_for(&tag) {
            for t in w.iter().rev() {
                html = format!("<{t}>{html}</{t}>");
                wrappers += 1;
            }
        }
    }
    if html.starts_with('<') {
        if let Some(end) = html.find('>') {
            let self_closing = html[..end].ends_with('/');
            // ProseMirror renders `style` through `dom.style.cssText`; browsers write such a
            // style attribute out lazily, after attributes set later (`data-pm-slice`).
            let at = match html[..end].find(" style=\"") {
                Some(i) => i,
                None if self_closing => end - 1,
                None => end,
            };
            let ctx = serde_json::to_string(&context).unwrap_or_else(|_| "[]".into());
            let w = if wrappers > 0 { format!(" -{wrappers}") } else { String::new() };
            let mut value = String::new();
            crate::html::serialize::escape_attr(&format!("{open_start} {open_end}{w} {ctx}"), &mut value);
            html.insert_str(at, &format!(" data-pm-slice=\"{value}\""));
        }
    }
    let text = text_between(doc, from, to, "\n\n");
    ClipboardData { html, text }
}

fn first_tag(html: &str) -> Option<String> {
    let rest = html.strip_prefix('<')?;
    let name: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    if name.is_empty() {
        None
    } else {
        Some(name.to_ascii_lowercase())
    }
}

/// Finds the first element (depth first) with the attribute.
fn find_with_attr(dom: &Dom, id: NodeId, name: &str) -> Option<NodeId> {
    for &c in dom.children(id) {
        if dom.is_element(c) {
            if dom.attr(c, name).is_some() {
                return Some(c);
            }
            if let Some(f) = find_with_attr(dom, c, name) {
                return Some(f);
            }
        }
    }
    None
}

fn find_tag(dom: &Dom, id: NodeId, tag: &str) -> Option<NodeId> {
    for &c in dom.children(id) {
        if dom.tag(c) == Some(tag) {
            return Some(c);
        }
        if let Some(f) = find_tag(dom, c, tag) {
            return Some(f);
        }
    }
    None
}

/// WebKit's `restoreReplacedSpaces`: `<span class="Apple-converted-space">&nbsp;</span>` → " ".
fn restore_replaced_spaces(dom: &mut Dom, id: NodeId) {
    let children = dom.children(id).to_vec();
    for c in children {
        if dom.is_element(c) {
            let is_converted = dom.tag(c) == Some("span") && dom.class_list(c).iter().any(|k| k == "Apple-converted-space");
            let kids = dom.children(c).to_vec();
            if is_converted && kids.len() == 1 && dom.text(kids[0]) == Some("\u{a0}") {
                dom.nodes[kids[0]].data = DomData::Text(" ".to_string());
            } else {
                restore_replaced_spaces(dom, c);
            }
        }
    }
}

/// `readHTML`: strips leading `<meta>` tags and wraps table parts.
fn read_html(html: &str) -> (Dom, NodeId) {
    let mut s = html;
    loop {
        let t = s.trim_start();
        if t.len() >= 6 && t[..6].eq_ignore_ascii_case("<meta ") {
            match t.find('>') {
                Some(e) => s = &t[e + 1..],
                None => break,
            }
        } else {
            break;
        }
    }
    let first = {
        let lower = s.to_ascii_lowercase();
        lower.find('<').and_then(|i| {
            let name: String = lower[i + 1..].chars().take_while(|c| !c.is_whitespace() && *c != '>').collect();
            if name.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                Some(name)
            } else {
                None
            }
        })
    };
    let wrap = first.as_deref().and_then(wrap_for);
    let wrapped = match wrap {
        Some(w) => {
            let open: String = w.iter().map(|n| format!("<{n}>")).collect();
            let close: String = w.iter().rev().map(|n| format!("</{n}>")).collect();
            format!("{open}{s}{close}")
        }
        None => s.to_string(),
    };
    let (dom, body) = parse_body_raw(&wrapped);
    let mut elt = body;
    if let Some(w) = wrap {
        for n in w {
            if let Some(f) = find_tag(&dom, elt, n) {
                elt = f;
            }
        }
    }
    (dom, elt)
}

/// `parseFromClipboard(view, text, html, plainText, $context)`. Returns the slice and whether
/// the HTML came from a ProseMirror editor (`data-pm-slice`).
pub fn parse_from_clipboard(text: Option<&str>, html: Option<&str>, plain_text: bool, context: &ResolvedPos) -> (Option<Slice>, bool) {
    let in_code = context.parent().node_type().is_code();
    let text = text.filter(|t| !t.is_empty());
    let html = html.filter(|h| !h.is_empty());
    if html.is_none() && text.is_none() {
        return (None, false);
    }
    let as_text = text.is_some() && (plain_text || in_code || html.is_none());
    let (mut dom, mut root) = if as_text {
        let text = text.unwrap();
        if in_code {
            let t = text.replace("\r\n", "\n").replace('\r', "\n");
            return (Some(Slice::new(Fragment::from_node(Node::text(t, Vec::new())), 0, 0)), false);
        }
        let marks: Vec<Mark> = context.marks();
        let mut markup = String::new();
        for block in split_lines(text) {
            markup.push_str("<p>");
            if !block.is_empty() {
                markup.push_str(&fragment_to_html(&Fragment::from_node(Node::text(block, marks.clone()))));
            }
            markup.push_str("</p>");
        }
        parse_body_raw(&markup)
    } else {
        let (mut dom, root) = read_html(html.unwrap());
        restore_replaced_spaces(&mut dom, root);
        (dom, root)
    };
    let context_node = find_with_attr(&dom, root, "data-pm-slice");
    let slice_data = context_node.and_then(|n| parse_slice_data(dom.attr(n, "data-pm-slice").unwrap_or("")));
    if let Some(sd) = &slice_data {
        for _ in 0..sd.2 {
            let next = dom.children(root).iter().copied().find(|&c| dom.is_element(c));
            match next {
                Some(c) => root = c,
                None => break,
            }
        }
    }
    let preserve = as_text || slice_data.is_some();
    let mut slice = parse_slice(
        &mut dom,
        root,
        ParseOptions {
            preserve_whitespace: if preserve { Some(PreserveWs::Yes) } else { None },
            context: Some(context.clone()),
            clipboard_br_rule: true,
        },
    );
    if let Some((open_start, open_end, _, ctx)) = slice_data.clone() {
        slice = add_context(close_slice(slice, open_start, open_end), &ctx);
    } else {
        slice = Slice::max_open(normalize_siblings(&slice.content, context), true);
        if slice.open_start > 0 || slice.open_end > 0 {
            let (os, oe) = (slice.open_start, slice.open_end);
            slice = close_slice(slice, os, oe);
            // Isolating nodes would stop the opening here; this schema has none, so the slice
            // keeps its maximal openness.
            slice = Slice::max_open(slice.content.clone(), true);
            let _ = (os, oe);
        }
    }
    (Some(slice), slice_data.is_some())
}

fn split_lines(text: &str) -> Vec<String> {
    // text.split(/(?:\r\n?|\n)+/)
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' || c == '\n' {
            while matches!(chars.peek(), Some('\r') | Some('\n')) {
                chars.next();
            }
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

fn parse_slice_data(s: &str) -> Option<(usize, usize, usize, String)> {
    // /^(\d+) (\d+)(?: -(\d+))? (.*)/
    let mut rest = s;
    let a: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if a.is_empty() {
        return None;
    }
    rest = rest[a.len()..].strip_prefix(' ')?;
    let b: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if b.is_empty() {
        return None;
    }
    rest = &rest[b.len()..];
    let mut wrappers = 0;
    if let Some(r) = rest.strip_prefix(" -") {
        let w: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !w.is_empty() {
            wrappers = w.parse().unwrap_or(0);
            rest = &r[w.len()..];
        }
    }
    let ctx = rest.strip_prefix(' ')?;
    Some((a.parse().ok()?, b.parse().ok()?, wrappers, ctx.to_string()))
}

fn add_context(slice: Slice, context: &str) -> Slice {
    if slice.size() == 0 {
        return slice;
    }
    let Ok(serde_json::Value::Array(array)) = serde_json::from_str::<serde_json::Value>(context) else { return slice };
    let mut content = slice.content.clone();
    let (mut open_start, mut open_end) = (slice.open_start, slice.open_end);
    let mut i = array.len() as isize - 2;
    while i >= 0 {
        let name = array[i as usize].as_str().unwrap_or("");
        let Some(t) = NodeType::from_name(name) else { break };
        let attrs = attrs_from_json(t, &array[i as usize + 1]);
        content = Fragment::from_node(Node::new(t, attrs, content, Vec::new()));
        open_start += 1;
        open_end += 1;
        i -= 2;
    }
    Slice::new(content, open_start, open_end)
}

fn attrs_from_json(t: NodeType, v: &serde_json::Value) -> Attrs {
    let mut a = Attrs::defaults(t);
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
    match t {
        NodeType::Paragraph => a.text_align = s("textAlign"),
        NodeType::Heading => {
            a.text_align = s("textAlign");
            if let Some(l) = v.get("level").and_then(|x| x.as_u64()) {
                a.level = l as u8;
            }
        }
        NodeType::CodeBlock => a.language = s("language"),
        NodeType::OrderedList => {
            if let Some(n) = v.get("start").and_then(|x| x.as_f64()) {
                a.start = n;
            }
            a.list_type = s("type");
        }
        _ => {}
    }
    a
}

fn close_range(fragment: &Fragment, side: i32, from: usize, to: usize, depth: usize, mut open_end: usize) -> Fragment {
    let node = if side < 0 { fragment.first_child().unwrap().clone() } else { fragment.last_child().unwrap().clone() };
    let mut inner = node.content().clone();
    if fragment.child_count() > 1 {
        open_end = 0;
    }
    if depth + 1 < to {
        inner = close_range(&inner, side, from, to, depth + 1, open_end);
    }
    if depth >= from {
        inner = if side < 0 {
            node.content_match_at(0).fill_before(&inner, open_end <= depth, 0).unwrap_or_default().append(&inner)
        } else {
            inner.append(&node.content_match_at(node.child_count()).fill_before(&Fragment::empty(), true, 0).unwrap_or_default())
        };
    }
    let idx = if side < 0 { 0 } else { fragment.child_count() - 1 };
    fragment.replace_child(idx, node.copy(inner))
}

fn close_slice(mut slice: Slice, open_start: usize, open_end: usize) -> Slice {
    if open_start < slice.open_start {
        slice = Slice::new(close_range(&slice.content, -1, open_start, slice.open_start, 0, slice.open_end), open_start, slice.open_end);
    }
    if open_end < slice.open_end {
        slice = Slice::new(close_range(&slice.content, 1, open_end, slice.open_end, 0, 0), slice.open_start, open_end);
    }
    slice
}

fn with_wrappers(node: Node, wrap: &[NodeType], from: usize) -> Node {
    let mut node = node;
    let mut i = wrap.len();
    while i > from {
        i -= 1;
        node = Node::new(wrap[i], Attrs::defaults(wrap[i]), Fragment::from_node(node), Vec::new());
    }
    node
}

fn add_to_sibling(wrap: &[NodeType], last_wrap: &[NodeType], node: &Node, sibling: &Node, depth: usize) -> Option<Node> {
    if depth < wrap.len() && depth < last_wrap.len() && wrap[depth] == last_wrap[depth] {
        if let Some(last) = sibling.last_child() {
            if let Some(inner) = add_to_sibling(wrap, last_wrap, node, last, depth + 1) {
                return Some(sibling.copy(sibling.content().replace_child(sibling.child_count() - 1, inner)));
            }
        }
        let m = sibling.content_match_at(sibling.child_count());
        let want = if depth == wrap.len() - 1 { node.node_type() } else { wrap[depth + 1] };
        if m.match_type(want).is_some() {
            return Some(sibling.copy(sibling.content().append(&Fragment::from_node(with_wrappers(node.clone(), wrap, depth + 1)))));
        }
    }
    None
}

fn close_right(node: &Node, depth: usize) -> Node {
    if depth == 0 {
        return node.clone();
    }
    let fragment = node.content().replace_child(node.child_count() - 1, close_right(node.last_child().unwrap(), depth - 1));
    let fill = node.content_match_at(node.child_count()).fill_before(&Fragment::empty(), true, 0).unwrap_or_default();
    node.copy(fragment.append(&fill))
}

fn normalize_siblings(fragment: &Fragment, context: &ResolvedPos) -> Fragment {
    if fragment.child_count() < 2 {
        return fragment.clone();
    }
    let mut d = context.depth as isize;
    while d >= 0 {
        let du = d as usize;
        let parent = context.node(du);
        let mut m = parent.content_match_at(context.index(du));
        let mut last_wrap: Vec<NodeType> = Vec::new();
        let mut result: Option<Vec<Node>> = Some(Vec::new());
        for node in fragment.nodes() {
            let Some(res) = result.as_mut() else { break };
            let Some(wrap) = m.find_wrapping(node.node_type()) else {
                result = None;
                break;
            };
            let in_last = if !res.is_empty() && !last_wrap.is_empty() {
                add_to_sibling(&wrap, &last_wrap, node, res.last().unwrap(), 0)
            } else {
                None
            };
            if let Some(il) = in_last {
                *res.last_mut().unwrap() = il;
            } else {
                if let Some(last) = res.last_mut() {
                    *last = close_right(last, last_wrap.len());
                }
                let wrapped = with_wrappers(node.clone(), &wrap, 0);
                let next = m.match_type(wrapped.node_type());
                res.push(wrapped);
                match next {
                    Some(n) => m = n,
                    None => {
                        result = None;
                        break;
                    }
                }
                last_wrap = wrap;
            }
        }
        if let Some(r) = result {
            return Fragment::from_vec(r);
        }
        d -= 1;
    }
    fragment.clone()
}
