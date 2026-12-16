//! A small arena DOM for the sanitizer: html5ever builds it the way `DOMParser` builds a
//! document in WebKit, the sanitizer edits it in place with the DOM operations DOMPurify and
//! `emailSanitizer.ts` use, and it serializes with the HTML fragment serialization algorithm
//! as WebKit implements it (`innerHTML`).

use std::borrow::Cow;
use std::cell::RefCell;

use html5ever::interface::{ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::TreeBuilderOpts;
use html5ever::{ns, Attribute, LocalName, Namespace, ParseOpts, QualName};

pub(crate) type NodeId = usize;

/// The document node is always the first node of the arena.
pub(crate) const DOCUMENT: NodeId = 0;

/// WebKit's HTML parser stops nesting elements this deep (`maximumHTMLParserDOMTreeDepth`):
/// deeper elements are attached to their parent's parent instead.
const MAX_PARSER_DEPTH: usize = 512;

#[derive(Clone, Debug)]
pub(crate) struct Attr {
    pub name: QualName,
    pub value: String,
}

impl Attr {
    /// `Attr.name`: the qualified name.
    pub fn qualified_name(&self) -> String {
        match &self.name.prefix {
            Some(prefix) => format!("{}:{}", prefix, self.name.local),
            None => self.name.local.to_string(),
        }
    }

    fn has_qualified_name(&self, name: &str) -> bool {
        match &self.name.prefix {
            None => &*self.name.local == name,
            Some(prefix) => {
                let prefix: &str = prefix;
                name.len() == prefix.len() + 1 + self.name.local.len()
                    && name.starts_with(prefix)
                    && name.as_bytes()[prefix.len()] == b':'
                    && name.ends_with(&*self.name.local)
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Element {
    pub name: QualName,
    pub attrs: Vec<Attr>,
    /// A template's content fragment.
    pub template_contents: Option<NodeId>,
    pub annotation_xml_integration_point: bool,
    /// The form the parser associated this element with (the form element pointer).
    pub parser_form: Option<NodeId>,
}

#[derive(Debug)]
pub(crate) enum Data {
    Document,
    Doctype,
    Fragment,
    Element(Box<Element>),
    Text(String),
    Comment(String),
    ProcessingInstruction { target: String, data: String },
}

#[derive(Debug)]
pub(crate) struct Node {
    pub parent: Option<NodeId>,
    pub prev: Option<NodeId>,
    pub next: Option<NodeId>,
    pub first: Option<NodeId>,
    pub last: Option<NodeId>,
    pub data: Data,
    /// Inserted somewhere by a DOM operation after parsing (resets a parser form association).
    pub moved: bool,
}

pub(crate) struct Dom {
    pub nodes: Vec<Node>,
    pub quirks: QuirksMode,
    /// The parser met a run of text of 65536 UTF-16 units or more.
    pub long_text: bool,
}

impl Dom {
    fn new() -> Self {
        let mut dom = Dom { nodes: Vec::new(), quirks: QuirksMode::NoQuirks, long_text: false };
        dom.create(Data::Document);
        dom
    }

    /// Parses a complete document like `new DOMParser().parseFromString(html, "text/html")`:
    /// scripting disabled (`<noscript>` content is markup), no declarative shadow roots.
    pub fn parse_document(html: &str) -> Dom {
        // WebKit's fast-path parser builds simple markup without the tree builder: such a
        // document stays in no-quirks mode with or without a doctype, and its elements are not
        // held to the tree builder's depth limit. It gives up on a text node of 65536 UTF-16
        // units or more, and the full parser runs after all.
        if super::fastpath::accepts_markup(html) {
            let mut dom = Self::parse_with(html, false);
            if !dom.long_text {
                dom.quirks = QuirksMode::NoQuirks;
                return dom;
            }
        }
        Self::parse_with(html, true)
    }

    fn parse_with(html: &str, depth_limit: bool) -> Dom {
        let opts = ParseOpts {
            tree_builder: TreeBuilderOpts { scripting_enabled: false, ..Default::default() },
            ..Default::default()
        };
        let sink = Sink { dom: RefCell::new(Dom::new()), text_units: RefCell::default(), depth_limit };
        html5ever::parse_document(sink, opts).one(StrTendril::from(html))
    }

    pub fn create(&mut self, data: Data) -> NodeId {
        self.nodes.push(Node { parent: None, prev: None, next: None, first: None, last: None, data, moved: false });
        self.nodes.len() - 1
    }

    pub fn create_element(&mut self, name: QualName, attrs: Vec<Attr>) -> NodeId {
        self.create(Data::Element(Box::new(Element {
            name,
            attrs,
            template_contents: None,
            annotation_xml_integration_point: false,
            parser_form: None,
        })))
    }

    // ----- structure ---------------------------------------------------------------------

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].parent
    }
    pub fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].first
    }
    pub fn last_child(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].last
    }
    pub fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].next
    }
    pub fn prev_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.nodes[id].prev
    }

    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children { dom: self, next: self.nodes[id].first }
    }

    pub fn child_vec(&self, id: NodeId) -> Vec<NodeId> {
        self.children(id).collect()
    }

    /// Removes `id` from its parent (a no-op for a detached node).
    pub fn detach(&mut self, id: NodeId) {
        let Some(parent) = self.nodes[id].parent else { return };
        let (prev, next) = (self.nodes[id].prev, self.nodes[id].next);
        match prev {
            Some(p) => self.nodes[p].next = next,
            None => self.nodes[parent].first = next,
        }
        match next {
            Some(n) => self.nodes[n].prev = prev,
            None => self.nodes[parent].last = prev,
        }
        let node = &mut self.nodes[id];
        node.parent = None;
        node.prev = None;
        node.next = None;
    }

    /// `parent.insertBefore(child, reference)`; `None` appends.
    pub fn insert_before(&mut self, parent: NodeId, child: NodeId, reference: Option<NodeId>) {
        self.detach(child);
        self.nodes[child].parent = Some(parent);
        match reference {
            Some(r) => {
                let prev = self.nodes[r].prev;
                self.nodes[child].prev = prev;
                self.nodes[child].next = Some(r);
                self.nodes[r].prev = Some(child);
                match prev {
                    Some(p) => self.nodes[p].next = Some(child),
                    None => self.nodes[parent].first = Some(child),
                }
            }
            None => {
                let last = self.nodes[parent].last;
                self.nodes[child].prev = last;
                self.nodes[child].next = None;
                match last {
                    Some(l) => self.nodes[l].next = Some(child),
                    None => self.nodes[parent].first = Some(child),
                }
                self.nodes[parent].last = Some(child);
            }
        }
    }

    pub fn append(&mut self, parent: NodeId, child: NodeId) {
        self.insert_before(parent, child, None);
    }

    /// A DOM operation (not the parser) moved `child`.
    pub fn move_before(&mut self, parent: NodeId, child: NodeId, reference: Option<NodeId>) {
        self.insert_before(parent, child, reference);
        self.nodes[child].moved = true;
    }

    /// Whether `ancestor` is `node` or one of its ancestors.
    pub fn is_inclusive_ancestor(&self, ancestor: NodeId, node: NodeId) -> bool {
        let mut current = Some(node);
        while let Some(n) = current {
            if n == ancestor {
                return true;
            }
            current = self.nodes[n].parent;
        }
        false
    }

    /// The node after `node` in tree order, within `root`'s subtree.
    pub fn following(&self, node: NodeId, root: NodeId) -> Option<NodeId> {
        if let Some(first) = self.nodes[node].first {
            return Some(first);
        }
        self.following_skipping_children(node, root)
    }

    /// The node after `node`'s subtree in tree order, within `root`'s subtree.
    pub fn following_skipping_children(&self, node: NodeId, root: NodeId) -> Option<NodeId> {
        let mut current = node;
        loop {
            if current == root {
                return None;
            }
            if let Some(next) = self.nodes[current].next {
                return Some(next);
            }
            current = self.nodes[current].parent?;
        }
    }

    /// The last node of `node`'s subtree in tree order.
    pub fn last_inclusive_descendant(&self, node: NodeId) -> NodeId {
        let mut current = node;
        while let Some(last) = self.nodes[current].last {
            current = last;
        }
        current
    }

    /// Descendants of `root` in tree order, not entering template contents
    /// (`querySelectorAll` order).
    pub fn descendants(&self, root: NodeId) -> Vec<NodeId> {
        let mut out = Vec::new();
        let mut next = self.nodes[root].first;
        while let Some(n) = next {
            out.push(n);
            next = self.following(n, root);
        }
        out
    }

    pub fn descendant_elements(&self, root: NodeId) -> Vec<NodeId> {
        self.descendants(root).into_iter().filter(|&n| self.is_element(n)).collect()
    }

    /// The root of `node`'s tree.
    pub fn root_of(&self, node: NodeId) -> NodeId {
        let mut current = node;
        while let Some(p) = self.nodes[current].parent {
            current = p;
        }
        current
    }

    pub fn element_depth(&self, node: NodeId) -> usize {
        let mut depth = 0;
        let mut current = Some(node);
        while let Some(n) = current {
            if self.is_element(n) {
                depth += 1;
            }
            current = self.nodes[n].parent;
        }
        depth
    }

    // ----- node data ---------------------------------------------------------------------

    pub fn is_element(&self, id: NodeId) -> bool {
        matches!(self.nodes[id].data, Data::Element(_))
    }

    pub fn element(&self, id: NodeId) -> Option<&Element> {
        match &self.nodes[id].data {
            Data::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn element_mut(&mut self, id: NodeId) -> Option<&mut Element> {
        match &mut self.nodes[id].data {
            Data::Element(e) => Some(e),
            _ => None,
        }
    }

    pub fn text(&self, id: NodeId) -> Option<&str> {
        match &self.nodes[id].data {
            Data::Text(t) => Some(t),
            _ => None,
        }
    }

    /// Whether `id` is an element with this namespace and local name.
    pub fn is(&self, id: NodeId, ns: &Namespace, local: &str) -> bool {
        self.element(id).is_some_and(|e| e.name.ns == *ns && &*e.name.local == local)
    }

    pub fn is_html(&self, id: NodeId, local: &str) -> bool {
        self.is(id, &ns!(html), local)
    }

    pub fn local_name(&self, id: NodeId) -> Option<&str> {
        self.element(id).map(|e| &*e.name.local)
    }

    /// `Node.nodeName`: an HTML element's qualified name in ASCII upper case, another
    /// element's qualified name, or `#text` / `#comment` / the target of a processing
    /// instruction.
    pub fn node_name(&self, id: NodeId) -> String {
        match &self.nodes[id].data {
            Data::Element(e) => {
                let qualified = match &e.name.prefix {
                    Some(p) => format!("{}:{}", p, e.name.local),
                    None => e.name.local.to_string(),
                };
                if e.name.ns == ns!(html) {
                    qualified.to_ascii_uppercase()
                } else {
                    qualified
                }
            }
            Data::Text(_) => "#text".into(),
            Data::Comment(_) => "#comment".into(),
            Data::ProcessingInstruction { target, .. } => target.clone(),
            Data::Document => "#document".into(),
            Data::Doctype => "html".into(),
            Data::Fragment => "#document-fragment".into(),
        }
    }

    // ----- attributes (DOM semantics) ----------------------------------------------------

    /// The name `getAttribute` and friends look for: ASCII-lowercased on HTML elements.
    fn attr_lookup_name<'a>(&self, id: NodeId, name: &'a str) -> Cow<'a, str> {
        match self.element(id) {
            Some(e) if e.name.ns == ns!(html) && name.bytes().any(|b| b.is_ascii_uppercase()) => {
                Cow::Owned(name.to_ascii_lowercase())
            }
            _ => Cow::Borrowed(name),
        }
    }

    /// `getAttribute(name)`: the first attribute with this qualified name.
    pub fn get_attribute(&self, id: NodeId, name: &str) -> Option<&str> {
        let name = self.attr_lookup_name(id, name);
        let e = self.element(id)?;
        e.attrs.iter().find(|a| a.has_qualified_name(&name)).map(|a| a.value.as_str())
    }

    pub fn has_attribute(&self, id: NodeId, name: &str) -> bool {
        self.get_attribute(id, name).is_some()
    }

    /// `removeAttribute(name)`.
    pub fn remove_attribute(&mut self, id: NodeId, name: &str) {
        let name = self.attr_lookup_name(id, name).into_owned();
        if let Some(e) = self.element_mut(id) {
            if let Some(i) = e.attrs.iter().position(|a| a.has_qualified_name(&name)) {
                e.attrs.remove(i);
            }
        }
    }

    /// `setAttribute(name, value)`: changes the first attribute with that qualified name, or
    /// appends a new one without a namespace.
    pub fn set_attribute(&mut self, id: NodeId, name: &str, value: &str) {
        let name = self.attr_lookup_name(id, name).into_owned();
        if let Some(e) = self.element_mut(id) {
            match e.attrs.iter_mut().find(|a| a.has_qualified_name(&name)) {
                Some(a) => a.value = value.to_owned(),
                None => e.attrs.push(Attr { name: QualName::new(None, ns!(), LocalName::from(name)), value: value.to_owned() }),
            }
        }
    }

    /// The value of an attribute without a namespace, by local name (selector matching and
    /// the attributes an element reflects, such as `id` and `class`).
    pub fn attr_no_ns(&self, id: NodeId, local: &str) -> Option<&str> {
        self.element(id)?
            .attrs
            .iter()
            .find(|a| a.name.ns == ns!() && &*a.name.local == local)
            .map(|a| a.value.as_str())
    }

    /// Sets an attribute without a namespace by local name ("set an attribute value").
    pub fn set_attr_no_ns(&mut self, id: NodeId, local: &str, value: String) {
        if let Some(e) = self.element_mut(id) {
            match e.attrs.iter_mut().find(|a| a.name.ns == ns!() && &*a.name.local == local) {
                Some(a) => a.value = value,
                None => e.attrs.push(Attr { name: QualName::new(None, ns!(), LocalName::from(local)), value }),
            }
        }
    }

    // ----- text ----------------------------------------------------------------------------

    /// `textContent` of an element: its descendant text, template contents excluded.
    pub fn text_content(&self, id: NodeId) -> String {
        match &self.nodes[id].data {
            Data::Text(t) | Data::Comment(t) => return t.clone(),
            Data::ProcessingInstruction { data, .. } => return data.clone(),
            _ => {}
        }
        let mut out = String::new();
        let mut next = self.nodes[id].first;
        while let Some(n) = next {
            if let Data::Text(t) = &self.nodes[n].data {
                out.push_str(t);
            }
            next = self.following(n, id);
        }
        out
    }

    pub fn first_element_child(&self, id: NodeId) -> Option<NodeId> {
        self.children(id).find(|&c| self.is_element(c))
    }

    // ----- serialization ---------------------------------------------------------------------

    /// `innerHTML`: the HTML fragment serialization of `id`'s children (a template's content).
    pub fn inner_html(&self, id: NodeId) -> String {
        let mut out = String::new();
        self.serialize_children(id, &mut out);
        out
    }

    fn serialize_children(&self, id: NodeId, out: &mut String) {
        let parent = match self.element(id).and_then(|e| e.template_contents) {
            Some(content) => content,
            None => id,
        };
        // Children are written iteratively: mail nests deeper than the stack allows recursion.
        enum Step {
            Open(NodeId),
            Close(NodeId),
        }
        let mut stack: Vec<Step> = self.child_vec(parent).into_iter().rev().map(Step::Open).collect();
        while let Some(step) = stack.pop() {
            match step {
                Step::Close(e) => {
                    out.push_str("</");
                    out.push_str(&self.serialized_tag_name(e));
                    out.push('>');
                }
                Step::Open(n) => match &self.nodes[n].data {
                    Data::Element(e) => {
                        out.push('<');
                        out.push_str(&self.serialized_tag_name(n));
                        for a in &e.attrs {
                            out.push(' ');
                            out.push_str(&serialized_attr_name(a));
                            out.push_str("=\"");
                            escape(&a.value, true, out);
                            out.push('"');
                        }
                        out.push('>');
                        if e.name.ns == ns!(html) && is_void(&e.name.local) {
                            continue;
                        }
                        stack.push(Step::Close(n));
                        let children = match e.template_contents {
                            Some(content) => content,
                            None => n,
                        };
                        for c in self.child_vec(children).into_iter().rev() {
                            stack.push(Step::Open(c));
                        }
                    }
                    Data::Text(t) => {
                        let raw = self.nodes[n].parent.and_then(|p| self.element(p)).is_some_and(|p| {
                            p.name.ns == ns!(html)
                                && matches!(
                                    &*p.name.local,
                                    "style" | "script" | "xmp" | "iframe" | "noembed" | "noframes" | "plaintext"
                                )
                        });
                        if raw {
                            out.push_str(t);
                        } else {
                            escape(t, false, out);
                        }
                    }
                    Data::Comment(t) => {
                        out.push_str("<!--");
                        out.push_str(t);
                        out.push_str("-->");
                    }
                    Data::ProcessingInstruction { target, data } => {
                        out.push_str("<?");
                        out.push_str(target);
                        out.push(' ');
                        out.push_str(data);
                        out.push('>');
                    }
                    Data::Doctype => out.push_str("<!DOCTYPE html>"),
                    Data::Document | Data::Fragment => {}
                },
            }
        }
    }

    fn serialized_tag_name(&self, id: NodeId) -> String {
        let e = self.element(id).expect("element");
        match &e.name.prefix {
            Some(p) if e.name.ns != ns!(html) => format!("{}:{}", p, e.name.local),
            _ => e.name.local.to_string(),
        }
    }

    // ----- debugging dump (equivalence tests) ---------------------------------------------

    /// The subtree under `root` in the flat format of `native/scripts/sanitize-export-entry.ts`.
    pub fn dump(&self, root: NodeId) -> Vec<super::DumpNode> {
        let mut out = Vec::new();
        self.dump_into(root, 0, &mut out);
        out
    }

    fn dump_into(&self, parent: NodeId, depth: usize, out: &mut Vec<super::DumpNode>) {
        // Iterative, as serialization: (node, depth) pairs, and template content markers.
        enum Step {
            Node(NodeId, usize),
            Content(NodeId, usize),
        }
        let mut stack: Vec<Step> = self.child_vec(parent).into_iter().rev().map(|c| Step::Node(c, depth)).collect();
        while let Some(step) = stack.pop() {
            match step {
                Step::Content(content, d) => {
                    out.push(super::DumpNode::Content { depth: d });
                    for c in self.child_vec(content).into_iter().rev() {
                        stack.push(Step::Node(c, d + 1));
                    }
                }
                Step::Node(n, d) => match &self.nodes[n].data {
                    Data::Element(e) => {
                        out.push(super::DumpNode::Element {
                            depth: d,
                            ns: ns_label(&e.name.ns),
                            local: e.name.local.to_string(),
                            prefix: e.name.prefix.as_ref().map(|p| p.to_string()).unwrap_or_default(),
                            attrs: e.attrs.iter().map(|a| (ns_label(&a.name.ns), a.qualified_name(), a.value.clone())).collect(),
                        });
                        if let Some(content) = e.template_contents {
                            stack.push(Step::Content(content, d + 1));
                        }
                        for c in self.child_vec(n).into_iter().rev() {
                            stack.push(Step::Node(c, d + 1));
                        }
                    }
                    Data::Text(t) => out.push(super::DumpNode::Text { depth: d, data: t.clone() }),
                    Data::Comment(t) => out.push(super::DumpNode::Comment { depth: d, data: t.clone() }),
                    Data::ProcessingInstruction { target, data } => out.push(super::DumpNode::ProcessingInstruction {
                        depth: d,
                        target: target.clone(),
                        data: data.clone(),
                    }),
                    _ => {}
                },
            }
        }
    }
}

pub(crate) struct Children<'a> {
    dom: &'a Dom,
    next: Option<NodeId>,
}

impl Iterator for Children<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let n = self.next?;
        self.next = self.dom.nodes[n].next;
        Some(n)
    }
}

pub(crate) fn ns_label(ns: &Namespace) -> String {
    match &**ns {
        "http://www.w3.org/1999/xhtml" => "html".into(),
        "http://www.w3.org/2000/svg" => "svg".into(),
        "http://www.w3.org/1998/Math/MathML" => "math".into(),
        "http://www.w3.org/1999/xlink" => "xlink".into(),
        "http://www.w3.org/XML/1998/namespace" => "xml".into(),
        "http://www.w3.org/2000/xmlns/" => "xmlns".into(),
        other => other.to_owned(),
    }
}

/// Elements serialized without children or end tag (HTML namespace only).
pub(crate) fn is_void(local: &str) -> bool {
    matches!(
        local,
        "area" | "base" | "basefont" | "bgsound" | "br" | "col" | "embed" | "frame" | "hr" | "img" | "input"
            | "keygen" | "link" | "meta" | "param" | "source" | "track" | "wbr"
    )
}

fn serialized_attr_name(a: &Attr) -> String {
    let ns: &str = &a.name.ns;
    match ns {
        "" => a.name.local.to_string(),
        "http://www.w3.org/XML/1998/namespace" => format!("xml:{}", a.name.local),
        "http://www.w3.org/2000/xmlns/" if &*a.name.local == "xmlns" => "xmlns".into(),
        "http://www.w3.org/2000/xmlns/" => format!("xmlns:{}", a.name.local),
        "http://www.w3.org/1999/xlink" => format!("xlink:{}", a.name.local),
        _ => a.qualified_name(),
    }
}

/// Escapes text or an attribute value as WebKit's serializer does: `&`, no-break space, `<`
/// and `>` everywhere, `"` in attribute values.
fn escape(s: &str, attribute: bool, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '\u{a0}' => out.push_str("&nbsp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

// ----- html5ever tree sink --------------------------------------------------------------------

struct Sink {
    dom: RefCell<Dom>,
    /// UTF-16 lengths of the parser's text nodes (kept to split long text cheaply).
    text_units: RefCell<std::collections::HashMap<NodeId, usize>>,
    /// Whether WebKit's tree builder depth limit applies (not on the fast path).
    depth_limit: bool,
}

/// WebKit's parser starts a new text node every 65536 UTF-16 units (`Text::defaultLengthLimit`),
/// except in `<script>` and `<style>`, at a grapheme cluster boundary.
const TEXT_NODE_LIMIT: usize = 65536;

/// How much of `s` fits in `capacity` UTF-16 units, in bytes, ending at a grapheme boundary of
/// `s` (WebKit's `CharacterData::parserAppendData`); all of it when it fits.
fn text_that_fits(s: &str, capacity: usize) -> usize {
    let mut units = 0;
    let mut end = s.len();
    for (i, c) in s.char_indices() {
        if units + c.len_utf16() > capacity {
            end = i;
            break;
        }
        units += c.len_utf16();
    }
    if end == s.len() || end == 0 {
        return end;
    }
    let mut cursor = unicode_segmentation::GraphemeCursor::new(end, s.len(), true);
    match cursor.is_boundary(s, 0) {
        Ok(true) => end,
        _ => cursor.prev_boundary(s, 0).ok().flatten().unwrap_or(0),
    }
}

#[derive(Debug)]
pub(crate) struct OwnedName {
    ns: Namespace,
    local: LocalName,
}

impl ElemName for OwnedName {
    fn ns(&self) -> &Namespace {
        &self.ns
    }
    fn local_name(&self) -> &LocalName {
        &self.local
    }
}

impl Sink {
    /// Where WebKit's parser attaches a node meant for `parent`: past the depth limit, the
    /// parent's parent.
    fn depth_limited(&self, parent: NodeId, child: &NodeOrText<NodeId>) -> NodeId {
        let dom = self.dom.borrow();
        if self.depth_limit && matches!(child, NodeOrText::AppendNode(_)) && dom.element_depth(parent) >= MAX_PARSER_DEPTH {
            if let Some(grandparent) = dom.parent(parent) {
                return grandparent;
            }
        }
        parent
    }

    fn append_text(&self, parent: NodeId, before: Option<NodeId>, text: &str) {
        let mut dom = self.dom.borrow_mut();
        let mut units = self.text_units.borrow_mut();
        let limited = !match &dom.nodes[parent].data {
            Data::Element(e) => {
                (e.name.ns == ns!(html) && matches!(&*e.name.local, "script" | "style"))
                    || (e.name.ns == ns!(svg) && &*e.name.local == "script")
            }
            _ => false,
        };
        let previous = match before {
            Some(b) => dom.prev_sibling(b),
            None => dom.last_child(parent),
        };
        let mut rest = text;
        if let Some(p) = previous {
            if let Data::Text(t) = &mut dom.nodes[p].data {
                let have = *units.entry(p).or_insert_with(|| t.encode_utf16().count());
                let take = if limited { text_that_fits(rest, TEXT_NODE_LIMIT.saturating_sub(have)) } else { rest.len() };
                t.push_str(&rest[..take]);
                units.insert(p, have + rest[..take].encode_utf16().count());
                if have + rest.encode_utf16().count() >= TEXT_NODE_LIMIT {
                    dom.long_text = true;
                }
                rest = &rest[take..];
            }
        }
        while !rest.is_empty() {
            let mut take = if limited { text_that_fits(rest, TEXT_NODE_LIMIT) } else { rest.len() };
            if take == 0 {
                // A grapheme longer than the limit: one node exceeds it rather than looping.
                take = rest.len();
            }
            let piece = &rest[..take];
            if piece.encode_utf16().count() >= TEXT_NODE_LIMIT || take < rest.len() {
                dom.long_text = true;
            }
            let node = dom.create(Data::Text(piece.to_owned()));
            units.insert(node, piece.encode_utf16().count());
            dom.insert_before(parent, node, before);
            rest = &rest[take..];
        }
    }
}

impl TreeSink for Sink {
    type Handle = NodeId;
    type Output = Dom;
    type ElemName<'a> = OwnedName;

    fn finish(self) -> Dom {
        self.dom.into_inner()
    }

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> NodeId {
        DOCUMENT
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> OwnedName {
        let dom = self.dom.borrow();
        let e = dom.element(*target).expect("not an element");
        OwnedName { ns: e.name.ns.clone(), local: e.name.local.clone() }
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> NodeId {
        let mut dom = self.dom.borrow_mut();
        let attrs = attrs.into_iter().map(|a| Attr { name: a.name, value: a.value.to_string() }).collect();
        let id = dom.create_element(name, attrs);
        if flags.template {
            let content = dom.create(Data::Fragment);
            dom.element_mut(id).unwrap().template_contents = Some(content);
        }
        dom.element_mut(id).unwrap().annotation_xml_integration_point = flags.mathml_annotation_xml_integration_point;
        id
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.dom.borrow_mut().create(Data::Comment(text.to_string()))
    }

    fn create_pi(&self, target: StrTendril, data: StrTendril) -> NodeId {
        self.dom.borrow_mut().create(Data::ProcessingInstruction { target: target.to_string(), data: data.to_string() })
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        let parent = self.depth_limited(*parent, &child);
        match child {
            NodeOrText::AppendText(text) => self.append_text(parent, None, &text),
            NodeOrText::AppendNode(node) => self.dom.borrow_mut().append(parent, node),
        }
    }

    fn append_based_on_parent_node(&self, element: &NodeId, prev_element: &NodeId, child: NodeOrText<NodeId>) {
        if self.dom.borrow().parent(*element).is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _name: StrTendril, _public_id: StrTendril, _system_id: StrTendril) {
        let mut dom = self.dom.borrow_mut();
        let doctype = dom.create(Data::Doctype);
        dom.append(DOCUMENT, doctype);
    }

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        self.dom.borrow().element(*target).and_then(|e| e.template_contents).expect("not a template")
    }

    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, mode: QuirksMode) {
        self.dom.borrow_mut().quirks = mode;
    }

    fn append_before_sibling(&self, sibling: &NodeId, new_node: NodeOrText<NodeId>) {
        let Some(parent) = self.dom.borrow().parent(*sibling) else { return };
        match new_node {
            NodeOrText::AppendText(text) => self.append_text(parent, Some(*sibling), &text),
            NodeOrText::AppendNode(node) => self.dom.borrow_mut().insert_before(parent, node, Some(*sibling)),
        }
    }

    fn add_attrs_if_missing(&self, target: &NodeId, attrs: Vec<Attribute>) {
        let mut dom = self.dom.borrow_mut();
        let Some(e) = dom.element_mut(*target) else { return };
        for a in attrs {
            if !e.attrs.iter().any(|existing| existing.name == a.name) {
                e.attrs.push(Attr { name: a.name, value: a.value.to_string() });
            }
        }
    }

    fn associate_with_form(&self, target: &NodeId, form: &NodeId, nodes: (&NodeId, Option<&NodeId>)) {
        let mut dom = self.dom.borrow_mut();
        // Only when the intended parent is in the form's tree.
        let (element, prev_element) = nodes;
        let intended_parent = match prev_element {
            Some(prev) if dom.parent(*element).is_none() => *prev,
            _ => *element,
        };
        if dom.root_of(intended_parent) == dom.root_of(*form) {
            if let Some(e) = dom.element_mut(*target) {
                e.parser_form = Some(*form);
            }
        }
    }

    fn remove_from_parent(&self, target: &NodeId) {
        self.dom.borrow_mut().detach(*target);
    }

    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        let mut dom = self.dom.borrow_mut();
        for child in dom.child_vec(*node) {
            dom.append(*new_parent, child);
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &NodeId) -> bool {
        self.dom.borrow().element(*handle).is_some_and(|e| e.annotation_xml_integration_point)
    }

    // DOMParser documents do not attach declarative shadow roots.
    fn allow_declarative_shadow_roots(&self, _intended_parent: &NodeId) -> bool {
        false
    }
}

/// The `<body>` of a parsed document (`document.body`): the `body` or `frameset` child of the
/// root `html` element.
pub(crate) fn document_body(dom: &Dom) -> Option<NodeId> {
    let html = dom.children(DOCUMENT).find(|&c| dom.is_html(c, "html"))?;
    dom.children(html).find(|&c| dom.is_html(c, "body") || dom.is_html(c, "frameset"))
}

pub(crate) fn html_name(local: &str) -> QualName {
    QualName::new(None, ns!(html), LocalName::from(local))
}
