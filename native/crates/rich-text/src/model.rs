//! The persistent document model: a port of prosemirror-model's `Node`, `Fragment`, `Mark`,
//! `Slice`, `ResolvedPos` and `replace`, specialised to the compose schema.
//!
//! Positions count like ProseMirror's (a non-leaf node adds one token at each side, a leaf node
//! is one token), except that text is measured in UTF-8 bytes instead of UTF-16 code units, so
//! every position inside text is a byte offset that can slice the string directly.

use std::fmt;
use std::rc::Rc;

use crate::schema::{MarkType, NodeType};

/// The callback of `nodes_between` / `descendants`: `(node, pos, parent, index) -> descend?`.
pub type NodeVisitor<'a> = dyn FnMut(&Node, usize, Option<&Node>, usize) -> bool + 'a;

// ---------------------------------------------------------------------------------------------
// Marks

#[derive(Clone, PartialEq, Debug, Default)]
pub struct LinkAttrs {
    pub href: Option<String>,
    pub target: Option<String>,
    pub rel: Option<String>,
    pub class: Option<String>,
    pub title: Option<String>,
}

impl LinkAttrs {
    /// A link with the Link extension's default `target` and `rel`.
    pub fn new(href: impl Into<String>) -> Self {
        LinkAttrs {
            href: Some(href.into()),
            target: Some("_blank".into()),
            rel: Some("noopener noreferrer nofollow".into()),
            class: None,
            title: None,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum MarkAttrs {
    None,
    Link(Box<LinkAttrs>),
    TextStyle { color: Option<String> },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Mark {
    pub kind: MarkType,
    pub attrs: MarkAttrs,
}

impl Mark {
    pub fn new(kind: MarkType) -> Mark {
        let attrs = match kind {
            MarkType::Link => MarkAttrs::Link(Box::new(LinkAttrs::new(""))),
            MarkType::TextStyle => MarkAttrs::TextStyle { color: None },
            _ => MarkAttrs::None,
        };
        let mut m = Mark { kind, attrs };
        if let MarkAttrs::Link(l) = &mut m.attrs {
            l.href = None;
        }
        m
    }
    pub fn link(attrs: LinkAttrs) -> Mark {
        Mark { kind: MarkType::Link, attrs: MarkAttrs::Link(Box::new(attrs)) }
    }
    pub fn color(color: Option<String>) -> Mark {
        Mark { kind: MarkType::TextStyle, attrs: MarkAttrs::TextStyle { color } }
    }
    pub fn link_attrs(&self) -> Option<&LinkAttrs> {
        match &self.attrs {
            MarkAttrs::Link(l) => Some(l),
            _ => None,
        }
    }
    pub fn color_attr(&self) -> Option<&str> {
        match &self.attrs {
            MarkAttrs::TextStyle { color } => color.as_deref(),
            _ => None,
        }
    }

    /// `Mark.addToSet`.
    pub fn add_to_set(&self, set: &[Mark]) -> Vec<Mark> {
        let mut copy: Option<Vec<Mark>> = None;
        let mut placed = false;
        for (i, other) in set.iter().enumerate() {
            if self == other {
                return set.to_vec();
            }
            if self.kind.excludes(other.kind) {
                if copy.is_none() {
                    copy = Some(set[..i].to_vec());
                }
            } else if other.kind.excludes(self.kind) {
                return set.to_vec();
            } else {
                if !placed && other.kind.rank() > self.kind.rank() {
                    if copy.is_none() {
                        copy = Some(set[..i].to_vec());
                    }
                    copy.as_mut().unwrap().push(self.clone());
                    placed = true;
                }
                if let Some(c) = copy.as_mut() {
                    c.push(other.clone());
                }
            }
        }
        let mut copy = copy.unwrap_or_else(|| set.to_vec());
        if !placed {
            copy.push(self.clone());
        }
        copy
    }

    pub fn remove_from_set(&self, set: &[Mark]) -> Vec<Mark> {
        set.iter().filter(|m| *m != self).cloned().collect()
    }

    pub fn is_in_set(&self, set: &[Mark]) -> bool {
        set.iter().any(|m| m == self)
    }
}

pub fn same_mark_set(a: &[Mark], b: &[Mark]) -> bool {
    a == b
}

/// `MarkType.isInSet`.
pub fn mark_type_in_set(kind: MarkType, set: &[Mark]) -> Option<&Mark> {
    set.iter().find(|m| m.kind == kind)
}

pub fn remove_mark_type(kind: MarkType, set: &[Mark]) -> Vec<Mark> {
    set.iter().filter(|m| m.kind != kind).cloned().collect()
}

// ---------------------------------------------------------------------------------------------
// Node attributes

/// The attributes of all node types; each node only uses the fields of its own type
/// (see [`Attrs::for_type`]).
#[derive(Clone, PartialEq, Debug)]
pub struct Attrs {
    /// paragraph, heading: `textAlign`
    pub text_align: Option<String>,
    /// heading: `level`
    pub level: u8,
    /// codeBlock: `language`
    pub language: Option<String>,
    /// orderedList: `start` (a JS number; NaN when the HTML had an unparsable value)
    pub start: f64,
    /// orderedList: `type`
    pub list_type: Option<String>,
}

impl Default for Attrs {
    fn default() -> Self {
        Attrs { text_align: None, level: 0, language: None, start: 1.0, list_type: None }
    }
}

impl Attrs {
    /// The default attributes of a node type.
    pub fn defaults(t: NodeType) -> Attrs {
        let mut a = Attrs::default();
        if t == NodeType::Heading {
            a.level = 1;
        }
        a
    }

    /// Keeps only the attributes `t` has (ProseMirror's `computeAttrs` with these values given).
    pub fn for_type(&self, t: NodeType) -> Attrs {
        let mut a = Attrs::defaults(t);
        match t {
            NodeType::Paragraph => a.text_align = self.text_align.clone(),
            NodeType::Heading => {
                a.text_align = self.text_align.clone();
                if self.level != 0 {
                    a.level = self.level;
                }
            }
            NodeType::CodeBlock => a.language = self.language.clone(),
            NodeType::OrderedList => {
                a.start = self.start;
                a.list_type = self.list_type.clone();
            }
            _ => {}
        }
        a
    }

    pub fn heading(level: u8) -> Attrs {
        Attrs { level, ..Attrs::default() }
    }
}

// ---------------------------------------------------------------------------------------------
// Nodes and fragments

struct NodeData {
    kind: NodeType,
    attrs: Attrs,
    content: Fragment,
    marks: Vec<Mark>,
    text: Option<Rc<str>>,
}

/// An immutable, cheaply cloned document node.
#[derive(Clone)]
pub struct Node(Rc<NodeData>);

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.to_debug_string())
    }
}

impl PartialEq for Node {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
            || (self.same_markup(other) && self.0.text == other.0.text && self.0.content == other.0.content)
    }
}

/// An immutable sequence of nodes.
#[derive(Clone, Default)]
pub struct Fragment {
    nodes: Rc<Vec<Node>>,
    size: usize,
}

impl PartialEq for Fragment {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.nodes, &other.nodes) || (self.size == other.size && *self.nodes == *other.nodes)
    }
}

impl fmt::Debug for Fragment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<")?;
        for (i, n) in self.nodes.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{}", n.to_debug_string())?;
        }
        write!(f, ">")
    }
}

impl Node {
    pub fn new(kind: NodeType, attrs: Attrs, content: Fragment, marks: Vec<Mark>) -> Node {
        Node(Rc::new(NodeData { kind, attrs: attrs.for_type(kind), content, marks, text: None }))
    }

    pub fn text(text: impl Into<Rc<str>>, marks: Vec<Mark>) -> Node {
        let text = text.into();
        assert!(!text.is_empty(), "empty text nodes are not allowed");
        Node(Rc::new(NodeData {
            kind: NodeType::Text,
            attrs: Attrs::default(),
            content: Fragment::empty(),
            marks,
            text: Some(text),
        }))
    }

    pub fn leaf(kind: NodeType) -> Node {
        Node::new(kind, Attrs::defaults(kind), Fragment::empty(), Vec::new())
    }

    pub fn simple(kind: NodeType, content: Vec<Node>) -> Node {
        Node::new(kind, Attrs::defaults(kind), Fragment::from_vec(content), Vec::new())
    }

    /// `NodeType.createAndFill` without content (all types here can be filled).
    pub fn create_and_fill(kind: NodeType) -> Node {
        Node::create_and_fill_with(kind, Attrs::defaults(kind), Fragment::empty()).unwrap()
    }

    pub fn create_and_fill_with(kind: NodeType, attrs: Attrs, content: Fragment) -> Option<Node> {
        let start = kind.content_match();
        let before = start.fill_before(&content, false, 0)?;
        let content = before.append(&content);
        let m = start.match_fragment_all(&content)?;
        let after = m.fill_before(&Fragment::empty(), true, 0)?;
        Some(Node::new(kind, attrs, content.append(&after), Vec::new()))
    }

    pub fn node_type(&self) -> NodeType {
        self.0.kind
    }
    pub fn attrs(&self) -> &Attrs {
        &self.0.attrs
    }
    pub fn content(&self) -> &Fragment {
        &self.0.content
    }
    pub fn marks(&self) -> &[Mark] {
        &self.0.marks
    }
    pub fn text_str(&self) -> &str {
        self.0.text.as_deref().unwrap_or("")
    }
    pub fn is_text(&self) -> bool {
        self.0.kind == NodeType::Text
    }
    pub fn is_inline(&self) -> bool {
        self.0.kind.is_inline()
    }
    pub fn is_block(&self) -> bool {
        self.0.kind.is_block()
    }
    pub fn is_textblock(&self) -> bool {
        self.0.kind.is_textblock()
    }
    pub fn is_leaf(&self) -> bool {
        self.0.kind.is_leaf()
    }
    pub fn is_atom(&self) -> bool {
        self.0.kind.is_atom()
    }
    pub fn inline_content(&self) -> bool {
        self.0.kind.inline_content()
    }

    pub fn node_size(&self) -> usize {
        if let Some(t) = &self.0.text {
            t.len()
        } else if self.is_leaf() {
            1
        } else {
            2 + self.0.content.size
        }
    }

    pub fn child_count(&self) -> usize {
        self.0.content.child_count()
    }
    pub fn child(&self, i: usize) -> &Node {
        self.0.content.child(i)
    }
    pub fn maybe_child(&self, i: usize) -> Option<&Node> {
        self.0.content.maybe_child(i)
    }
    pub fn first_child(&self) -> Option<&Node> {
        self.0.content.first_child()
    }
    pub fn last_child(&self) -> Option<&Node> {
        self.0.content.last_child()
    }

    pub fn same_markup(&self, other: &Node) -> bool {
        self.has_markup(other.0.kind, &other.0.attrs, &other.0.marks)
    }
    pub fn has_markup(&self, kind: NodeType, attrs: &Attrs, marks: &[Mark]) -> bool {
        self.0.kind == kind && self.0.attrs == *attrs && self.0.marks == marks
    }

    pub fn copy(&self, content: Fragment) -> Node {
        if self.0.text.is_some() {
            return self.clone();
        }
        Node(Rc::new(NodeData {
            kind: self.0.kind,
            attrs: self.0.attrs.clone(),
            content,
            marks: self.0.marks.clone(),
            text: None,
        }))
    }

    pub fn mark(&self, marks: Vec<Mark>) -> Node {
        if marks == self.0.marks {
            return self.clone();
        }
        Node(Rc::new(NodeData {
            kind: self.0.kind,
            attrs: self.0.attrs.clone(),
            content: self.0.content.clone(),
            marks,
            text: self.0.text.clone(),
        }))
    }

    pub fn with_text(&self, text: &str) -> Node {
        if text == self.text_str() {
            return self.clone();
        }
        Node::text(text, self.0.marks.clone())
    }

    pub fn with_attrs(&self, attrs: Attrs) -> Node {
        Node::new(self.0.kind, attrs, self.0.content.clone(), self.0.marks.clone())
    }

    pub fn with_type(&self, kind: NodeType, attrs: Attrs) -> Node {
        Node::new(kind, attrs, self.0.content.clone(), self.0.marks.clone())
    }

    /// `Node.cut`.
    pub fn cut(&self, from: usize, to: Option<usize>) -> Node {
        let to = to.unwrap_or_else(|| self.content_size());
        if let Some(t) = &self.0.text {
            if from == 0 && to == t.len() {
                return self.clone();
            }
            return self.with_text(&t[from..to]);
        }
        if from == 0 && to == self.0.content.size {
            return self.clone();
        }
        self.copy(self.0.content.cut(from, Some(to)))
    }

    pub fn content_size(&self) -> usize {
        if let Some(t) = &self.0.text {
            t.len()
        } else {
            self.0.content.size
        }
    }

    pub fn text_content(&self) -> String {
        if let Some(t) = &self.0.text {
            return t.to_string();
        }
        self.text_between(0, self.0.content.size, Some(""), None)
    }

    pub fn text_between(&self, from: usize, to: usize, block_separator: Option<&str>, leaf_text: Option<&str>) -> String {
        self.0.content.text_between(from, to, block_separator, leaf_text)
    }

    /// `Node.slice`.
    pub fn slice(&self, from: usize, to: usize, include_parents: bool) -> Slice {
        if from == to {
            return Slice::empty();
        }
        let rfrom = self.resolve(from);
        let rto = self.resolve(to);
        let depth = if include_parents { 0 } else { rfrom.shared_depth(to) };
        let start = rfrom.start(depth);
        let node = rfrom.node(depth);
        let content = node.content().cut(rfrom.pos - start, Some(rto.pos - start));
        Slice::new(content, rfrom.depth - depth, rto.depth - depth)
    }

    pub fn replace(&self, from: usize, to: usize, slice: &Slice) -> Result<Node, ReplaceError> {
        replace(&self.resolve(from), &self.resolve(to), slice)
    }

    pub fn node_at(&self, mut pos: usize) -> Option<Node> {
        let mut node = self.clone();
        loop {
            let (index, offset) = node.content().find_index(pos, -1);
            let child = node.maybe_child(index)?.clone();
            if offset == pos || child.is_text() {
                return Some(child);
            }
            pos -= offset + 1;
            node = child;
        }
    }

    /// `(node, index, offset)` of the child directly after `pos`.
    pub fn child_after(&self, pos: usize) -> (Option<Node>, usize, usize) {
        let (index, offset) = self.0.content.find_index(pos, -1);
        (self.maybe_child(index).cloned(), index, offset)
    }

    pub fn child_before(&self, pos: usize) -> (Option<Node>, usize, usize) {
        if pos == 0 {
            return (None, 0, 0);
        }
        let (index, offset) = self.0.content.find_index(pos, -1);
        if offset < pos {
            return (Some(self.child(index).clone()), index, offset);
        }
        let node = self.child(index - 1).clone();
        let size = node.node_size();
        (Some(node), index - 1, offset - size)
    }

    pub fn resolve(&self, pos: usize) -> ResolvedPos {
        ResolvedPos::resolve(self, pos)
    }

    pub fn nodes_between(&self, from: usize, to: usize, f: &mut NodeVisitor<'_>) {
        self.0.content.nodes_between(from, to, f, 0, Some(self));
    }

    pub fn descendants(&self, f: &mut NodeVisitor<'_>) {
        self.nodes_between(0, self.0.content.size, f);
    }

    pub fn range_has_mark(&self, from: usize, to: usize, kind: MarkType) -> bool {
        let mut found = false;
        if to > from {
            self.nodes_between(from, to, &mut |node, _, _, _| {
                if mark_type_in_set(kind, node.marks()).is_some() {
                    found = true;
                }
                !found
            });
        }
        found
    }

    pub fn content_match_at(&self, index: usize) -> crate::schema::ContentMatch {
        self.0
            .kind
            .content_match()
            .match_fragment(&self.0.content, 0, index)
            .expect("Called contentMatchAt on a node with invalid content")
    }

    /// `Node.canReplace`.
    pub fn can_replace(&self, from: usize, to: usize, replacement: &Fragment, start: usize, end: Option<usize>) -> bool {
        let end = end.unwrap_or(replacement.child_count());
        let Some(one) = self.content_match_at(from).match_fragment(replacement, start, end) else { return false };
        let Some(two) = one.match_fragment(&self.0.content, to, self.child_count()) else { return false };
        if !two.valid_end() {
            return false;
        }
        for i in start..end {
            if !self.0.kind.allows_marks() && !replacement.child(i).marks().is_empty() {
                return false;
            }
        }
        true
    }

    pub fn can_replace_with(&self, from: usize, to: usize, kind: NodeType, marks: Option<&[Mark]>) -> bool {
        if let Some(m) = marks {
            if !m.is_empty() && !self.0.kind.allows_marks() {
                return false;
            }
        }
        let Some(start) = self.content_match_at(from).match_type(kind) else { return false };
        let Some(end) = start.match_fragment(&self.0.content, to, self.child_count()) else { return false };
        end.valid_end()
    }

    pub fn can_append(&self, other: &Node) -> bool {
        if other.child_count() > 0 {
            self.can_replace(self.child_count(), self.child_count(), other.content(), 0, None)
        } else {
            self.0.kind.compatible_content(other.0.kind)
        }
    }

    pub fn is_empty_textblock(&self) -> bool {
        self.is_textblock() && self.0.content.size == 0
    }

    fn to_debug_string(&self) -> String {
        if let Some(t) = &self.0.text {
            let mut s = format!("{:?}", t);
            for m in self.0.marks.iter().rev() {
                s = format!("{}({})", m.kind.name(), s);
            }
            return s;
        }
        let mut s = self.0.kind.name().to_string();
        if self.0.content.size > 0 || !self.is_leaf() {
            s.push_str(&format!("({})", {
                let parts: Vec<String> = self.0.content.nodes.iter().map(|n| n.to_debug_string()).collect();
                parts.join(", ")
            }));
        }
        for m in self.0.marks.iter().rev() {
            s = format!("{}({})", m.kind.name(), s);
        }
        s
    }
}

impl Fragment {
    pub fn empty() -> Fragment {
        Fragment::default()
    }

    /// `Fragment.fromArray`: joins adjacent text nodes with the same marks.
    pub fn from_vec(array: Vec<Node>) -> Fragment {
        if array.is_empty() {
            return Fragment::empty();
        }
        let mut joined: Vec<Node> = Vec::with_capacity(array.len());
        let mut size = 0;
        for (i, node) in array.iter().enumerate() {
            size += node.node_size();
            if i > 0 && node.is_text() && array[i - 1].same_markup(node) {
                let last = joined.pop().unwrap();
                let mut t = last.text_str().to_string();
                t.push_str(node.text_str());
                joined.push(node.with_text(&t));
            } else {
                joined.push(node.clone());
            }
        }
        Fragment { nodes: Rc::new(joined), size }
    }

    /// A fragment from nodes that are already normalised.
    fn from_raw(nodes: Vec<Node>) -> Fragment {
        let size = nodes.iter().map(|n| n.node_size()).sum();
        Fragment { nodes: Rc::new(nodes), size }
    }

    pub fn from_node(node: Node) -> Fragment {
        Fragment::from_raw(vec![node])
    }

    pub fn size(&self) -> usize {
        self.size
    }
    pub fn child_count(&self) -> usize {
        self.nodes.len()
    }
    pub fn child(&self, i: usize) -> &Node {
        &self.nodes[i]
    }
    pub fn maybe_child(&self, i: usize) -> Option<&Node> {
        self.nodes.get(i)
    }
    pub fn first_child(&self) -> Option<&Node> {
        self.nodes.first()
    }
    pub fn last_child(&self) -> Option<&Node> {
        self.nodes.last()
    }
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn nodes_between(
        &self,
        from: usize,
        to: usize,
        f: &mut NodeVisitor<'_>,
        node_start: usize,
        parent: Option<&Node>,
    ) {
        let mut pos = 0;
        for (i, child) in self.nodes.iter().enumerate() {
            if pos >= to {
                break;
            }
            let end = pos + child.node_size();
            if end > from && f(child, node_start + pos, parent, i) && child.content().size > 0 {
                let start = pos + 1;
                child.content().nodes_between(
                    from.saturating_sub(start),
                    child.content().size.min(to.saturating_sub(start)),
                    f,
                    node_start + start,
                    Some(child),
                );
            }
            pos = end;
        }
    }

    pub fn descendants(&self, f: &mut NodeVisitor<'_>) {
        self.nodes_between(0, self.size, f, 0, None);
    }

    pub fn text_between(&self, from: usize, to: usize, block_separator: Option<&str>, leaf_text: Option<&str>) -> String {
        let mut text = String::new();
        let mut first = true;
        self.nodes_between(
            from,
            to,
            &mut |node, pos, _, _| {
                let node_text = if node.is_text() {
                    let t = node.text_str();
                    let s = from.max(pos) - pos;
                    let e = (to - pos).min(t.len());
                    t[s..e].to_string()
                } else if !node.is_leaf() {
                    String::new()
                } else if let Some(lt) = leaf_text {
                    lt.to_string()
                } else if node.node_type() == NodeType::HardBreak {
                    // hardBreak's `leafText` is not set; ProseMirror falls back to ""
                    String::new()
                } else {
                    String::new()
                };
                if node.is_block() && (node.is_leaf() && !node_text.is_empty() || node.is_textblock()) {
                    if let Some(sep) = block_separator {
                        if first {
                            first = false;
                        } else {
                            text.push_str(sep);
                        }
                    }
                }
                text.push_str(&node_text);
                true
            },
            0,
            None,
        );
        text
    }

    /// `Fragment.append`.
    pub fn append(&self, other: &Fragment) -> Fragment {
        if other.size == 0 {
            return self.clone();
        }
        if self.size == 0 {
            return other.clone();
        }
        let last = self.last_child().unwrap();
        let first = other.first_child().unwrap();
        let mut content: Vec<Node> = self.nodes.to_vec();
        let mut i = 0;
        if last.is_text() && last.same_markup(first) {
            let mut t = last.text_str().to_string();
            t.push_str(first.text_str());
            let n = content.len();
            content[n - 1] = last.with_text(&t);
            i = 1;
        }
        content.extend(other.nodes[i..].iter().cloned());
        Fragment { nodes: Rc::new(content), size: self.size + other.size }
    }

    /// `Fragment.cut`.
    pub fn cut(&self, from: usize, to: Option<usize>) -> Fragment {
        let to = to.unwrap_or(self.size);
        if from == 0 && to == self.size {
            return self.clone();
        }
        let mut result = Vec::new();
        let mut size = 0;
        if to > from {
            let mut pos = 0;
            for child in self.nodes.iter() {
                if pos >= to {
                    break;
                }
                let end = pos + child.node_size();
                if end > from {
                    let mut c = child.clone();
                    if pos < from || end > to {
                        if c.is_text() {
                            let s = from.saturating_sub(pos);
                            let e = c.text_str().len().min(to - pos);
                            c = c.cut(s, Some(e));
                        } else {
                            let s = from.saturating_sub(pos + 1);
                            let e = c.content().size.min(to.saturating_sub(pos + 1));
                            c = c.cut(s, Some(e));
                        }
                    }
                    size += c.node_size();
                    result.push(c);
                }
                pos = end;
            }
        }
        Fragment { nodes: Rc::new(result), size }
    }

    pub fn cut_by_index(&self, from: usize, to: usize) -> Fragment {
        if from == to {
            return Fragment::empty();
        }
        if from == 0 && to == self.nodes.len() {
            return self.clone();
        }
        Fragment::from_raw(self.nodes[from..to].to_vec())
    }

    pub fn replace_child(&self, index: usize, node: Node) -> Fragment {
        let current = &self.nodes[index];
        if Rc::ptr_eq(&current.0, &node.0) {
            return self.clone();
        }
        let mut copy = self.nodes.to_vec();
        let size = self.size + node.node_size() - current.node_size();
        copy[index] = node;
        Fragment { nodes: Rc::new(copy), size }
    }

    pub fn add_to_start(&self, node: Node) -> Fragment {
        let mut v = vec![node];
        v.extend(self.nodes.iter().cloned());
        Fragment::from_raw(v)
    }

    pub fn add_to_end(&self, node: Node) -> Fragment {
        let mut v = self.nodes.to_vec();
        v.push(node);
        Fragment::from_raw(v)
    }

    /// `Fragment.findIndex`: `(index, offset)` of the child at `pos`.
    pub fn find_index(&self, pos: usize, round: i32) -> (usize, usize) {
        if pos == 0 {
            return (0, pos);
        }
        if pos == self.size {
            return (self.nodes.len(), pos);
        }
        assert!(pos <= self.size, "Position {pos} outside of fragment ({})", self.size);
        let mut cur_pos = 0;
        for (i, cur) in self.nodes.iter().enumerate() {
            let end = cur_pos + cur.node_size();
            if end >= pos {
                if end == pos || round > 0 {
                    return (i + 1, end);
                }
                return (i, cur_pos);
            }
            cur_pos = end;
        }
        unreachable!()
    }

    pub fn for_each(&self, f: &mut dyn FnMut(&Node, usize, usize)) {
        let mut p = 0;
        for (i, n) in self.nodes.iter().enumerate() {
            f(n, p, i);
            p += n.node_size();
        }
    }

    /// `Fragment.findDiffStart`: the first position at which `self` and `other` differ.
    pub fn find_diff_start(&self, other: &Fragment, mut pos: usize) -> Option<usize> {
        let mut i = 0;
        loop {
            if i == self.child_count() || i == other.child_count() {
                return if self.child_count() == other.child_count() { None } else { Some(pos) };
            }
            let (a, b) = (self.child(i), other.child(i));
            i += 1;
            if a == b {
                pos += a.node_size();
                continue;
            }
            if !a.same_markup(b) {
                return Some(pos);
            }
            if a.is_text() && a.text_str() != b.text_str() {
                let (ta, tb) = (a.text_str(), b.text_str());
                let mut j = ta.bytes().zip(tb.bytes()).take_while(|(x, y)| x == y).count();
                while !ta.is_char_boundary(j) || !tb.is_char_boundary(j) {
                    j -= 1;
                }
                return Some(pos + j);
            }
            if a.content().size() > 0 || b.content().size() > 0 {
                if let Some(inner) = a.content().find_diff_start(b.content(), pos + 1) {
                    return Some(inner);
                }
            }
            pos += a.node_size();
        }
    }

    /// `Fragment.findDiffEnd`: the last positions (in `self`, in `other`) at which they differ.
    pub fn find_diff_end(&self, other: &Fragment, mut pos_a: usize, mut pos_b: usize) -> Option<(usize, usize)> {
        let (mut ia, mut ib) = (self.child_count(), other.child_count());
        loop {
            if ia == 0 || ib == 0 {
                return if ia == ib { None } else { Some((pos_a, pos_b)) };
            }
            ia -= 1;
            ib -= 1;
            let (a, b) = (self.child(ia), other.child(ib));
            let size = a.node_size();
            if a == b {
                pos_a -= size;
                pos_b -= size;
                continue;
            }
            if !a.same_markup(b) {
                return Some((pos_a, pos_b));
            }
            if a.is_text() && a.text_str() != b.text_str() {
                let (ta, tb) = (a.text_str().as_bytes(), b.text_str().as_bytes());
                let mut same = ta.iter().rev().zip(tb.iter().rev()).take_while(|(x, y)| x == y).count();
                while !a.text_str().is_char_boundary(ta.len() - same) || !b.text_str().is_char_boundary(tb.len() - same) {
                    same -= 1;
                }
                return Some((pos_a - same, pos_b - same));
            }
            if a.content().size() > 0 || b.content().size() > 0 {
                if let Some(inner) = a.content().find_diff_end(b.content(), pos_a - 1, pos_b - 1) {
                    return Some(inner);
                }
            }
            pos_a -= size;
            pos_b -= size;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Slices

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Slice {
    pub content: Fragment,
    pub open_start: usize,
    pub open_end: usize,
}

impl Slice {
    pub fn new(content: Fragment, open_start: usize, open_end: usize) -> Slice {
        Slice { content, open_start, open_end }
    }
    pub fn empty() -> Slice {
        Slice::default()
    }
    pub fn size(&self) -> usize {
        self.content.size() - self.open_start - self.open_end
    }

    pub fn max_open(fragment: Fragment, open_isolating: bool) -> Slice {
        let _ = open_isolating;
        let mut open_start = 0;
        let mut n = fragment.first_child().cloned();
        while let Some(node) = n {
            if node.is_leaf() {
                break;
            }
            open_start += 1;
            n = node.first_child().cloned();
        }
        let mut open_end = 0;
        let mut n = fragment.last_child().cloned();
        while let Some(node) = n {
            if node.is_leaf() {
                break;
            }
            open_end += 1;
            n = node.last_child().cloned();
        }
        Slice::new(fragment, open_start, open_end)
    }

    pub fn insert_at(&self, pos: usize, fragment: &Fragment) -> Option<Slice> {
        let content = insert_into(&self.content, pos + self.open_start, fragment, self.open_start as isize + 1, self.open_end as isize + 1, None)?;
        Some(Slice::new(content, self.open_start, self.open_end))
    }

    pub fn remove_between(&self, from: usize, to: usize) -> Slice {
        Slice::new(remove_range(&self.content, from + self.open_start, to + self.open_start), self.open_start, self.open_end)
    }
}

fn remove_range(content: &Fragment, from: usize, to: usize) -> Fragment {
    let (index, offset) = content.find_index(from, -1);
    let child = content.maybe_child(index).cloned();
    let (index_to, _offset_to) = content.find_index(to, -1);
    if offset == from || child.as_ref().is_some_and(|c| c.is_text()) {
        return content.cut(0, Some(from)).append(&content.cut(to, None));
    }
    let child = child.unwrap();
    assert_eq!(index, index_to, "Removing non-flat range");
    content.replace_child(index, child.copy(remove_range(child.content(), from - offset - 1, to - offset - 1)))
}

fn insert_into(content: &Fragment, dist: usize, insert: &Fragment, open_start: isize, open_end: isize, parent: Option<&Node>) -> Option<Fragment> {
    let (index, offset) = content.find_index(dist, -1);
    let child = content.maybe_child(index).cloned();
    if offset == dist || child.as_ref().is_some_and(|c| c.is_text()) {
        if let Some(p) = parent {
            if open_start <= 0 && open_end <= 0 && !p.can_replace(index, index, insert, 0, None) {
                return None;
            }
        }
        return Some(content.cut(0, Some(dist)).append(insert).append(&content.cut(dist, None)));
    }
    let child = child.unwrap();
    let inner = insert_into(
        child.content(),
        dist - offset - 1,
        insert,
        if index == 0 { open_start - 1 } else { 0 },
        if index == content.child_count() - 1 { open_end - 1 } else { 0 },
        Some(&child),
    )?;
    Some(content.replace_child(index, child.copy(inner)))
}

// ---------------------------------------------------------------------------------------------
// Resolved positions

#[derive(Clone)]
pub struct ResolvedPos {
    pub pos: usize,
    /// `(node, index, start offset of that node's content)` for each depth.
    path: Vec<(Node, usize, usize)>,
    pub depth: usize,
    pub parent_offset: usize,
}

impl fmt::Debug for ResolvedPos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ResolvedPos({} depth {} parentOffset {})", self.pos, self.depth, self.parent_offset)
    }
}

impl ResolvedPos {
    pub fn resolve(doc: &Node, pos: usize) -> ResolvedPos {
        assert!(pos <= doc.content().size(), "Position {pos} out of range ({})", doc.content().size());
        let mut path = Vec::new();
        let mut start = 0;
        let mut parent_offset = pos;
        let mut node = doc.clone();
        loop {
            let (index, offset) = node.content().find_index(parent_offset, -1);
            let rem = parent_offset - offset;
            path.push((node.clone(), index, start + offset));
            if rem == 0 {
                break;
            }
            let child = node.child(index).clone();
            if child.is_text() {
                break;
            }
            parent_offset = rem - 1;
            start += offset + 1;
            node = child;
        }
        let depth = path.len() - 1;
        ResolvedPos { pos, path, depth, parent_offset }
    }

    fn resolve_depth(&self, depth: Option<isize>) -> usize {
        match depth {
            None => self.depth,
            Some(d) if d < 0 => (self.depth as isize + d) as usize,
            Some(d) => d as usize,
        }
    }

    pub fn parent(&self) -> &Node {
        &self.path[self.depth].0
    }
    pub fn doc(&self) -> &Node {
        &self.path[0].0
    }
    pub fn node(&self, depth: usize) -> &Node {
        &self.path[depth].0
    }
    pub fn node_rel(&self, depth: isize) -> &Node {
        self.node(self.resolve_depth(Some(depth)))
    }
    pub fn index(&self, depth: usize) -> usize {
        self.path[depth].1
    }
    pub fn index_here(&self) -> usize {
        self.path[self.depth].1
    }
    pub fn index_after(&self, depth: usize) -> usize {
        self.index(depth) + if depth == self.depth && self.text_offset() == 0 { 0 } else { 1 }
    }
    pub fn start(&self, depth: usize) -> usize {
        if depth == 0 {
            0
        } else {
            self.path[depth - 1].2 + 1
        }
    }
    pub fn end(&self, depth: usize) -> usize {
        self.start(depth) + self.node(depth).content().size()
    }
    pub fn before(&self, depth: usize) -> usize {
        assert!(depth > 0, "There is no position before the top-level node");
        if depth == self.depth + 1 {
            self.pos
        } else {
            self.path[depth - 1].2
        }
    }
    pub fn after(&self, depth: usize) -> usize {
        assert!(depth > 0, "There is no position after the top-level node");
        if depth == self.depth + 1 {
            self.pos
        } else {
            self.path[depth - 1].2 + self.path[depth].0.node_size()
        }
    }
    pub fn text_offset(&self) -> usize {
        self.pos - self.path[self.depth].2
    }
    pub fn node_after(&self) -> Option<Node> {
        let parent = self.parent();
        let index = self.index(self.depth);
        if index == parent.child_count() {
            return None;
        }
        let d_off = self.pos - self.path[self.depth].2;
        let child = parent.child(index);
        if d_off > 0 {
            Some(child.cut(d_off, None))
        } else {
            Some(child.clone())
        }
    }
    pub fn node_before(&self) -> Option<Node> {
        let index = self.index(self.depth);
        let d_off = self.pos - self.path[self.depth].2;
        if d_off > 0 {
            return Some(self.parent().child(index).cut(0, Some(d_off)));
        }
        if index == 0 {
            None
        } else {
            Some(self.parent().child(index - 1).clone())
        }
    }
    pub fn pos_at_index(&self, index: usize, depth: usize) -> usize {
        let node = &self.path[depth].0;
        let mut pos = if depth == 0 { 0 } else { self.path[depth - 1].2 + 1 };
        for i in 0..index {
            pos += node.child(i).node_size();
        }
        pos
    }

    /// `ResolvedPos.marks`.
    pub fn marks(&self) -> Vec<Mark> {
        let parent = self.parent();
        let index = self.index_here();
        if parent.content().size() == 0 {
            return Vec::new();
        }
        if self.text_offset() > 0 {
            return parent.child(index).marks().to_vec();
        }
        let mut main = if index > 0 { parent.maybe_child(index - 1) } else { None };
        let mut other = parent.maybe_child(index);
        if main.is_none() {
            std::mem::swap(&mut main, &mut other);
        }
        let marks = main.unwrap().marks().to_vec();
        marks
            .into_iter()
            .filter(|m| m.kind.inclusive() || other.is_some_and(|o| m.is_in_set(o.marks())))
            .collect()
    }

    pub fn marks_across(&self, end: &ResolvedPos) -> Option<Vec<Mark>> {
        let after = self.parent().maybe_child(self.index_here())?;
        if !after.is_inline() {
            return None;
        }
        let marks = after.marks().to_vec();
        let next = end.parent().maybe_child(end.index_here());
        Some(
            marks
                .into_iter()
                .filter(|m| m.kind.inclusive() || next.is_some_and(|n| m.is_in_set(n.marks())))
                .collect(),
        )
    }

    pub fn shared_depth(&self, pos: usize) -> usize {
        let mut depth = self.depth;
        while depth > 0 {
            if self.start(depth) <= pos && self.end(depth) >= pos {
                return depth;
            }
            depth -= 1;
        }
        0
    }

    /// `ResolvedPos.blockRange`.
    pub fn block_range(&self, other: Option<&ResolvedPos>, pred: Option<&dyn Fn(&Node) -> bool>) -> Option<NodeRange> {
        let other = other.unwrap_or(self);
        if other.pos < self.pos {
            return other.block_range(Some(self), pred);
        }
        let start_d = self.depth as isize
            - if self.parent().inline_content() || self.pos == other.pos { 1 } else { 0 };
        let mut d = start_d;
        while d >= 0 {
            let du = d as usize;
            if other.pos <= self.end(du) && pred.is_none_or(|p| p(self.node(du))) {
                return Some(NodeRange::new(self.clone(), other.clone(), du));
            }
            d -= 1;
        }
        None
    }

    pub fn same_parent(&self, other: &ResolvedPos) -> bool {
        self.pos - self.parent_offset == other.pos - other.parent_offset
    }

    pub fn max(&self, other: &ResolvedPos) -> ResolvedPos {
        if other.pos > self.pos {
            other.clone()
        } else {
            self.clone()
        }
    }
    pub fn min(&self, other: &ResolvedPos) -> ResolvedPos {
        if other.pos < self.pos {
            other.clone()
        } else {
            self.clone()
        }
    }
}

/// `NodeRange`: a flat range of siblings.
#[derive(Clone, Debug)]
pub struct NodeRange {
    pub from: ResolvedPos,
    pub to: ResolvedPos,
    pub depth: usize,
}

impl NodeRange {
    pub fn new(from: ResolvedPos, to: ResolvedPos, depth: usize) -> NodeRange {
        NodeRange { from, to, depth }
    }
    pub fn start(&self) -> usize {
        self.from.before(self.depth + 1)
    }
    pub fn end(&self) -> usize {
        self.to.after(self.depth + 1)
    }
    pub fn parent(&self) -> &Node {
        self.from.node(self.depth)
    }
    pub fn start_index(&self) -> usize {
        self.from.index(self.depth)
    }
    pub fn end_index(&self) -> usize {
        self.to.index_after(self.depth)
    }
}

// ---------------------------------------------------------------------------------------------
// Replace

#[derive(Debug, Clone)]
pub struct ReplaceError(pub String);

impl fmt::Display for ReplaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub fn replace(rfrom: &ResolvedPos, rto: &ResolvedPos, slice: &Slice) -> Result<Node, ReplaceError> {
    if slice.open_start > rfrom.depth {
        return Err(ReplaceError("Inserted content deeper than insertion position".into()));
    }
    if rfrom.depth as isize - slice.open_start as isize != rto.depth as isize - slice.open_end as isize {
        return Err(ReplaceError("Inconsistent open depths".into()));
    }
    replace_outer(rfrom, rto, slice, 0)
}

fn replace_outer(rfrom: &ResolvedPos, rto: &ResolvedPos, slice: &Slice, depth: usize) -> Result<Node, ReplaceError> {
    let index = rfrom.index(depth);
    let node = rfrom.node(depth).clone();
    if index == rto.index(depth) && (depth as isize) < rfrom.depth as isize - slice.open_start as isize {
        let inner = replace_outer(rfrom, rto, slice, depth + 1)?;
        Ok(node.copy(node.content().replace_child(index, inner)))
    } else if slice.content.size() == 0 {
        close(&node, replace_two_way(rfrom, rto, depth)?)
    } else if slice.open_start == 0 && slice.open_end == 0 && rfrom.depth == depth && rto.depth == depth {
        let parent = rfrom.parent();
        let content = parent.content();
        close(
            parent,
            content.cut(0, Some(rfrom.parent_offset)).append(&slice.content).append(&content.cut(rto.parent_offset, None)),
        )
    } else {
        let (start, end) = prepare_slice_for_replace(slice, rfrom);
        close(&node, replace_three_way(rfrom, &start, &end, rto, depth)?)
    }
}

fn check_join(main: &Node, sub: &Node) -> Result<(), ReplaceError> {
    if !sub.node_type().compatible_content(main.node_type()) {
        return Err(ReplaceError(format!("Cannot join {} onto {}", sub.node_type().name(), main.node_type().name())));
    }
    Ok(())
}

fn joinable(before: &ResolvedPos, after: &ResolvedPos, depth: usize) -> Result<Node, ReplaceError> {
    let node = before.node(depth).clone();
    check_join(&node, after.node(depth))?;
    Ok(node)
}

fn add_node(child: Node, target: &mut Vec<Node>) {
    if let Some(last) = target.last() {
        if child.is_text() && child.same_markup(last) {
            let mut t = last.text_str().to_string();
            t.push_str(child.text_str());
            let n = target.len();
            target[n - 1] = child.with_text(&t);
            return;
        }
    }
    target.push(child);
}

fn add_range(start: Option<&ResolvedPos>, end: Option<&ResolvedPos>, depth: usize, target: &mut Vec<Node>) {
    let node = end.or(start).unwrap().node(depth).clone();
    let mut start_index = 0;
    let end_index = end.map(|e| e.index(depth)).unwrap_or(node.child_count());
    if let Some(s) = start {
        start_index = s.index(depth);
        if s.depth > depth {
            start_index += 1;
        } else if s.text_offset() > 0 {
            add_node(s.node_after().unwrap(), target);
            start_index += 1;
        }
    }
    for i in start_index..end_index {
        add_node(node.child(i).clone(), target);
    }
    if let Some(e) = end {
        if e.depth == depth && e.text_offset() > 0 {
            add_node(e.node_before().unwrap(), target);
        }
    }
}

fn close(node: &Node, content: Fragment) -> Result<Node, ReplaceError> {
    if !node.node_type().valid_content(&content) {
        return Err(ReplaceError(format!("Invalid content for node {}", node.node_type().name())));
    }
    Ok(node.copy(content))
}

fn replace_three_way(rfrom: &ResolvedPos, rstart: &ResolvedPos, rend: &ResolvedPos, rto: &ResolvedPos, depth: usize) -> Result<Fragment, ReplaceError> {
    let open_start = if rfrom.depth > depth { Some(joinable(rfrom, rstart, depth + 1)?) } else { None };
    let open_end = if rto.depth > depth { Some(joinable(rend, rto, depth + 1)?) } else { None };
    let mut content = Vec::new();
    add_range(None, Some(rfrom), depth, &mut content);
    if let (Some(os), Some(oe)) = (&open_start, &open_end) {
        if rstart.index(depth) == rend.index(depth) {
            check_join(os, oe)?;
            add_node(close(os, replace_three_way(rfrom, rstart, rend, rto, depth + 1)?)?, &mut content);
            add_range(Some(rto), None, depth, &mut content);
            return Ok(Fragment::from_raw(content));
        }
    }
    if let Some(os) = &open_start {
        add_node(close(os, replace_two_way(rfrom, rstart, depth + 1)?)?, &mut content);
    }
    add_range(Some(rstart), Some(rend), depth, &mut content);
    if let Some(oe) = &open_end {
        add_node(close(oe, replace_two_way(rend, rto, depth + 1)?)?, &mut content);
    }
    add_range(Some(rto), None, depth, &mut content);
    Ok(Fragment::from_raw(content))
}

fn replace_two_way(rfrom: &ResolvedPos, rto: &ResolvedPos, depth: usize) -> Result<Fragment, ReplaceError> {
    let mut content = Vec::new();
    add_range(None, Some(rfrom), depth, &mut content);
    if rfrom.depth > depth {
        let t = joinable(rfrom, rto, depth + 1)?;
        add_node(close(&t, replace_two_way(rfrom, rto, depth + 1)?)?, &mut content);
    }
    add_range(Some(rto), None, depth, &mut content);
    Ok(Fragment::from_raw(content))
}

fn prepare_slice_for_replace(slice: &Slice, along: &ResolvedPos) -> (ResolvedPos, ResolvedPos) {
    let extra = along.depth - slice.open_start;
    let parent = along.node(extra);
    let mut node = parent.copy(slice.content.clone());
    let mut i = extra as isize - 1;
    while i >= 0 {
        node = along.node(i as usize).copy(Fragment::from_node(node));
        i -= 1;
    }
    let start = node.resolve(slice.open_start + extra);
    let end = node.resolve(node.content().size() - slice.open_end - extra);
    (start, end)
}
