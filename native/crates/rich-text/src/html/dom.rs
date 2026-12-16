//! A small arena DOM built by html5ever, standing in for the browser document that TipTap's
//! `elementFromString` creates (`new DOMParser().parseFromString('<body>' + html + '</body>',
//! 'text/html').body`, scripting disabled).

use std::borrow::Cow;
use std::cell::{Ref, RefCell};

use html5ever::interface::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{local_name, ns, Attribute, ParseOpts, QualName};

pub type NodeId = usize;

#[derive(Debug, Clone)]
pub enum DomData {
    Document,
    Element { name: QualName, attrs: Vec<(String, String)>, template: Option<NodeId> },
    Text(String),
    Comment,
    Other,
}

#[derive(Debug, Clone)]
pub struct DomNode {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub data: DomData,
}

#[derive(Debug, Default)]
pub struct Dom {
    pub nodes: Vec<DomNode>,
}

pub const DOCUMENT: NodeId = 0;

impl Dom {
    pub fn tag(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].data {
            DomData::Element { name, .. } if name.ns == ns!(html) => Some(&name.local),
            DomData::Element { name, .. } => Some(&name.local),
            _ => None,
        }
    }
    pub fn is_element(&self, id: NodeId) -> bool {
        matches!(self.nodes[id].data, DomData::Element { .. })
    }
    pub fn is_html_element(&self, id: NodeId) -> bool {
        matches!(&self.nodes[id].data, DomData::Element { name, .. } if name.ns == ns!(html))
    }
    pub fn text(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].data {
            DomData::Text(t) => Some(t),
            _ => None,
        }
    }
    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        match &self.nodes[id].data {
            DomData::Element { attrs, .. } => attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str()),
            _ => None,
        }
    }
    pub fn set_attr(&mut self, id: NodeId, name: &str, value: String) {
        if let DomData::Element { attrs, .. } = &mut self.nodes[id].data {
            if let Some(a) = attrs.iter_mut().find(|(n, _)| n == name) {
                a.1 = value;
            } else {
                attrs.push((name.to_string(), value));
            }
        }
    }
    pub fn children(&self, id: NodeId) -> &[NodeId] {
        &self.nodes[id].children
    }
    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }
    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].children.first().copied()
    }
    pub fn previous_sibling(&self, id: NodeId) -> Option<NodeId> {
        let p = self.nodes[id].parent?;
        let siblings = &self.nodes[p].children;
        let i = siblings.iter().position(|&c| c == id)?;
        if i == 0 {
            None
        } else {
            Some(siblings[i - 1])
        }
    }
    pub fn element_children(&self, id: NodeId) -> Vec<NodeId> {
        self.nodes[id].children.iter().copied().filter(|&c| self.is_element(c)).collect()
    }
    pub fn first_element_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].children.iter().copied().find(|&c| self.is_element(c))
    }
    /// The node name as `nodeName` reports it, lower-cased (`#text` for text).
    pub fn node_name_lower(&self, id: NodeId) -> String {
        match &self.nodes[id].data {
            DomData::Element { name, .. } => name.local.to_ascii_lowercase().to_string(),
            DomData::Text(_) => "#text".into(),
            DomData::Comment => "#comment".into(),
            DomData::Document => "#document".into(),
            DomData::Other => "#other".into(),
        }
    }

    /// Moves `child` to the end of `new_parent`'s children (`appendChild`).
    pub fn append_child(&mut self, new_parent: NodeId, child: NodeId) {
        if let Some(old) = self.nodes[child].parent {
            self.nodes[old].children.retain(|&c| c != child);
        }
        self.nodes[child].parent = Some(new_parent);
        self.nodes[new_parent].children.push(child);
    }

    pub fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        self.nodes[parent].children.retain(|&c| c != child);
        self.nodes[child].parent = None;
    }

    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        let p = self.nodes[id].parent?;
        let siblings = &self.nodes[p].children;
        let i = siblings.iter().position(|&c| c == id)?;
        siblings.get(i + 1).copied()
    }

    /// `element.closest(tag)` starting at `id` itself.
    pub fn closest(&self, mut id: NodeId, tag: &str) -> Option<NodeId> {
        loop {
            if self.is_html_element(id) && self.tag(id) == Some(tag) {
                return Some(id);
            }
            id = self.nodes[id].parent?;
        }
    }

    /// The first descendant element named `tag` (`querySelector(tag)`).
    pub fn query_selector(&self, id: NodeId, tag: &str) -> Option<NodeId> {
        for &c in &self.nodes[id].children {
            if self.is_html_element(c) && self.tag(c) == Some(tag) {
                return Some(c);
            }
            if let Some(found) = self.query_selector(c, tag) {
                return Some(found);
            }
        }
        None
    }

    pub fn find_body(&self) -> Option<NodeId> {
        let html = self.nodes[DOCUMENT].children.iter().copied().find(|&c| self.tag(c) == Some("html"))?;
        self.nodes[html].children.iter().copied().find(|&c| self.tag(c) == Some("body"))
    }

    pub fn class_list(&self, id: NodeId) -> Vec<String> {
        self.attr(id, "class")
            .map(|c| c.split_ascii_whitespace().map(|s| s.to_string()).collect::<Vec<_>>())
            .map(|mut v| {
                let mut seen = Vec::new();
                v.retain(|s| {
                    if seen.contains(s) {
                        false
                    } else {
                        seen.push(s.clone());
                        true
                    }
                });
                v
            })
            .unwrap_or_default()
    }
}

struct Sink {
    dom: RefCell<Dom>,
}

impl Sink {
    fn new_node(&self, data: DomData) -> NodeId {
        let mut dom = self.dom.borrow_mut();
        dom.nodes.push(DomNode { parent: None, children: Vec::new(), data });
        dom.nodes.len() - 1
    }

    fn append_text_or_node(&self, parent: NodeId, child: NodeOrText<NodeId>, before: Option<NodeId>) {
        let mut dom = self.dom.borrow_mut();
        match child {
            NodeOrText::AppendText(text) => {
                // Merge with an adjacent text node, as the HTML tree builder does.
                let siblings = &dom.nodes[parent].children;
                let adjacent = match before {
                    Some(b) => {
                        let i = siblings.iter().position(|&c| c == b).unwrap();
                        if i > 0 {
                            Some(siblings[i - 1])
                        } else {
                            None
                        }
                    }
                    None => siblings.last().copied(),
                };
                if let Some(a) = adjacent {
                    if let DomData::Text(t) = &mut dom.nodes[a].data {
                        t.push_str(&text);
                        return;
                    }
                }
                dom.nodes.push(DomNode { parent: Some(parent), children: Vec::new(), data: DomData::Text(text.to_string()) });
                let id = dom.nodes.len() - 1;
                insert_child(&mut dom, parent, id, before);
            }
            NodeOrText::AppendNode(id) => {
                if let Some(old) = dom.nodes[id].parent {
                    dom.nodes[old].children.retain(|&c| c != id);
                }
                dom.nodes[id].parent = Some(parent);
                insert_child(&mut dom, parent, id, before);
            }
        }
    }
}

fn insert_child(dom: &mut Dom, parent: NodeId, id: NodeId, before: Option<NodeId>) {
    match before {
        Some(b) => {
            let i = dom.nodes[parent].children.iter().position(|&c| c == b).unwrap();
            dom.nodes[parent].children.insert(i, id);
        }
        None => dom.nodes[parent].children.push(id),
    }
}

impl TreeSink for Sink {
    type Handle = NodeId;
    type Output = Dom;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> Dom {
        self.dom.into_inner()
    }
    fn parse_error(&self, _msg: Cow<'static, str>) {}
    fn get_document(&self) -> NodeId {
        DOCUMENT
    }
    fn elem_name<'a>(&'a self, target: &'a NodeId) -> Ref<'a, QualName> {
        Ref::map(self.dom.borrow(), |d| match &d.nodes[*target].data {
            DomData::Element { name, .. } => name,
            _ => panic!("not an element"),
        })
    }
    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, _flags: ElementFlags) -> NodeId {
        let is_template = name.ns == ns!(html) && name.local == local_name!("template");
        let attrs = attrs.into_iter().map(|a| (attr_name(&a.name), a.value.to_string())).collect();
        let id = self.new_node(DomData::Element { name, attrs, template: None });
        if is_template {
            let contents = self.new_node(DomData::Document);
            if let DomData::Element { template, .. } = &mut self.dom.borrow_mut().nodes[id].data {
                *template = Some(contents);
            }
        }
        id
    }
    fn create_comment(&self, _text: StrTendril) -> NodeId {
        self.new_node(DomData::Comment)
    }
    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> NodeId {
        self.new_node(DomData::Other)
    }
    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        self.append_text_or_node(*parent, child, None);
    }
    fn append_based_on_parent_node(&self, element: &NodeId, prev_element: &NodeId, child: NodeOrText<NodeId>) {
        let has_parent = self.dom.borrow().nodes[*element].parent.is_some();
        if has_parent {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }
    fn append_doctype_to_document(&self, _name: StrTendril, _public_id: StrTendril, _system_id: StrTendril) {}
    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        match &self.dom.borrow().nodes[*target].data {
            DomData::Element { template: Some(t), .. } => *t,
            _ => *target,
        }
    }
    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }
    fn set_quirks_mode(&self, _mode: QuirksMode) {}
    fn append_before_sibling(&self, sibling: &NodeId, new_node: NodeOrText<NodeId>) {
        let parent = self.dom.borrow().nodes[*sibling].parent.expect("sibling without parent");
        self.append_text_or_node(parent, new_node, Some(*sibling));
    }
    fn add_attrs_if_missing(&self, target: &NodeId, attrs: Vec<Attribute>) {
        let mut dom = self.dom.borrow_mut();
        if let DomData::Element { attrs: existing, .. } = &mut dom.nodes[*target].data {
            for a in attrs {
                let n = attr_name(&a.name);
                if !existing.iter().any(|(e, _)| *e == n) {
                    existing.push((n, a.value.to_string()));
                }
            }
        }
    }
    fn remove_from_parent(&self, target: &NodeId) {
        let mut dom = self.dom.borrow_mut();
        if let Some(p) = dom.nodes[*target].parent.take() {
            dom.nodes[p].children.retain(|c| c != target);
        }
    }
    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        let mut dom = self.dom.borrow_mut();
        let children = std::mem::take(&mut dom.nodes[*node].children);
        for &c in &children {
            dom.nodes[c].parent = Some(*new_parent);
        }
        dom.nodes[*new_parent].children.extend(children);
    }
}

fn attr_name(name: &QualName) -> String {
    match &name.prefix {
        Some(p) => format!("{}:{}", p, name.local),
        None => name.local.to_string(),
    }
}

/// Parses `html` the way TipTap's `elementFromString` does and returns the DOM and its body.
pub fn parse_body(html: &str) -> (Dom, NodeId) {
    let wrapped = format!("<body>{html}</body>");
    let mut opts = ParseOpts::default();
    opts.tree_builder.scripting_enabled = false;
    let sink = Sink { dom: RefCell::new(Dom { nodes: vec![DomNode { parent: None, children: Vec::new(), data: DomData::Document }] }) };
    let mut dom = html5ever::parse_document(sink, opts).one(StrTendril::from(wrapped.as_str()));
    let body = dom.find_body().expect("the HTML parser always creates a body");
    remove_whitespaces(&mut dom, body);
    (dom, body)
}

/// Parses `html` as `element.innerHTML = html` would for ProseMirror's clipboard reader (no
/// TipTap whitespace removal). Returns the DOM and the element holding the content.
pub fn parse_body_raw(html: &str) -> (Dom, NodeId) {
    let wrapped = format!("<body>{html}</body>");
    let mut opts = ParseOpts::default();
    opts.tree_builder.scripting_enabled = false;
    let sink = Sink { dom: RefCell::new(Dom { nodes: vec![DomNode { parent: None, children: Vec::new(), data: DomData::Document }] }) };
    let dom = html5ever::parse_document(sink, opts).one(StrTendril::from(wrapped.as_str()));
    let body = dom.find_body().expect("the HTML parser always creates a body");
    (dom, body)
}

/// TipTap's `removeWhitespaces`: drops text nodes that are exactly "\n" or "\n" followed by two
/// whitespace characters.
fn remove_whitespaces(dom: &mut Dom, node: NodeId) {
    let children = dom.nodes[node].children.clone();
    for &child in children.iter().rev() {
        let remove = match &dom.nodes[child].data {
            DomData::Text(t) => is_tiptap_ws(t),
            DomData::Element { .. } => {
                remove_whitespaces(dom, child);
                false
            }
            _ => false,
        };
        if remove {
            dom.remove_child(node, child);
        }
    }
}

fn is_tiptap_ws(t: &str) -> bool {
    // /^(\n\s\s|\n)$/ where \s is JavaScript's whitespace class
    if t == "\n" {
        return true;
    }
    let mut chars = t.chars();
    chars.next() == Some('\n')
        && chars.next().is_some_and(is_js_space)
        && chars.next().is_some_and(is_js_space)
        && chars.next().is_none()
}

pub fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\u{9}' | '\u{a}' | '\u{b}' | '\u{c}' | '\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}'
            | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}'
    )
}
