//! Editor state, selections and transactions — a port of prosemirror-state.

use std::ops::{Deref, DerefMut};

use crate::model::{same_mark_set, Fragment, Mark, Node, ResolvedPos, Slice};
use crate::schema::MarkType;
use crate::transform::{Mapping, Step, Transform};

/// A selection, as ProseMirror's `TextSelection`, `NodeSelection` and `AllSelection`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    Text { anchor: usize, head: usize },
    /// Selects the node that starts at `pos`.
    Node { pos: usize },
    All,
}

impl Selection {
    pub fn cursor(pos: usize) -> Selection {
        Selection::Text { anchor: pos, head: pos }
    }

    pub fn text(anchor: usize, head: usize) -> Selection {
        Selection::Text { anchor, head }
    }

    pub fn anchor(&self, _doc: &Node) -> usize {
        match self {
            Selection::Text { anchor, .. } => *anchor,
            Selection::Node { pos } => *pos,
            Selection::All => 0,
        }
    }

    pub fn head(&self, doc: &Node) -> usize {
        match self {
            Selection::Text { head, .. } => *head,
            Selection::Node { pos } => pos + doc.node_at(*pos).map(|n| n.node_size()).unwrap_or(0),
            Selection::All => doc.content().size(),
        }
    }

    pub fn from(&self, doc: &Node) -> usize {
        self.anchor(doc).min(self.head(doc))
    }

    pub fn to(&self, doc: &Node) -> usize {
        self.anchor(doc).max(self.head(doc))
    }

    pub fn empty(&self, doc: &Node) -> bool {
        self.from(doc) == self.to(doc)
    }

    pub fn is_text(&self) -> bool {
        matches!(self, Selection::Text { .. })
    }

    /// `TextSelection.$cursor`.
    pub fn cursor_pos(&self) -> Option<usize> {
        match self {
            Selection::Text { anchor, head } if anchor == head => Some(*head),
            _ => None,
        }
    }

    pub fn rfrom(&self, doc: &Node) -> ResolvedPos {
        doc.resolve(self.from(doc))
    }

    pub fn rto(&self, doc: &Node) -> ResolvedPos {
        doc.resolve(self.to(doc))
    }

    pub fn ranchor(&self, doc: &Node) -> ResolvedPos {
        doc.resolve(self.anchor(doc))
    }

    pub fn rhead(&self, doc: &Node) -> ResolvedPos {
        doc.resolve(self.head(doc))
    }

    /// The selected node of a node selection.
    pub fn node(&self, doc: &Node) -> Option<Node> {
        match self {
            Selection::Node { pos } => doc.node_at(*pos),
            _ => None,
        }
    }

    /// `Selection.content()`.
    pub fn content(&self, doc: &Node) -> Slice {
        doc.slice(self.from(doc), self.to(doc), true)
    }

    /// `Selection.map(doc, mapping)`, `doc` being the new document.
    pub fn map(&self, doc: &Node, mapping: &Mapping) -> Selection {
        match self {
            Selection::Text { anchor, head } => {
                let rhead = doc.resolve(mapping.map(*head, 1));
                if !rhead.parent().inline_content() {
                    return Selection::near(&rhead, 1);
                }
                let ranchor = doc.resolve(mapping.map(*anchor, 1));
                Selection::Text { anchor: if ranchor.parent().inline_content() { ranchor.pos } else { rhead.pos }, head: rhead.pos }
            }
            Selection::Node { pos } => {
                let r = mapping.map_result(*pos, 1);
                let rpos = doc.resolve(r.pos);
                if r.deleted() || rpos.node_after().is_none() {
                    return Selection::near(&rpos, 1);
                }
                Selection::Node { pos: r.pos }
            }
            Selection::All => Selection::All,
        }
    }

    /// `Selection.near`.
    pub fn near(rpos: &ResolvedPos, bias: i32) -> Selection {
        Selection::find_from(rpos, bias, false)
            .or_else(|| Selection::find_from(rpos, -bias, false))
            .unwrap_or(Selection::All)
    }

    /// `Selection.findFrom`.
    pub fn find_from(rpos: &ResolvedPos, dir: i32, text_only: bool) -> Option<Selection> {
        if rpos.parent().inline_content() {
            return Some(Selection::cursor(rpos.pos));
        }
        if let Some(s) = find_selection_in(rpos.parent(), rpos.pos, rpos.index_here(), dir, text_only) {
            return Some(s);
        }
        let mut depth = rpos.depth as isize - 1;
        while depth >= 0 {
            let d = depth as usize;
            let found = if dir < 0 {
                find_selection_in(rpos.node(d), rpos.before(d + 1), rpos.index(d), dir, text_only)
            } else {
                find_selection_in(rpos.node(d), rpos.after(d + 1), rpos.index(d) + 1, dir, text_only)
            };
            if found.is_some() {
                return found;
            }
            depth -= 1;
        }
        None
    }

    pub fn at_start(doc: &Node) -> Selection {
        find_selection_in(doc, 0, 0, 1, false).unwrap_or(Selection::All)
    }

    pub fn at_end(doc: &Node) -> Selection {
        find_selection_in(doc, doc.content().size(), doc.child_count(), -1, false).unwrap_or(Selection::All)
    }

    /// `TextSelection.between`.
    pub fn between(doc: &Node, anchor: usize, head: usize, bias: Option<i32>) -> Selection {
        let mut ranchor = doc.resolve(anchor);
        let mut rhead = doc.resolve(head);
        let d_pos = anchor as isize - head as isize;
        let mut bias = bias.unwrap_or(0);
        if bias == 0 || d_pos != 0 {
            bias = if d_pos >= 0 { 1 } else { -1 };
        }
        if !rhead.parent().inline_content() {
            let found = Selection::find_from(&rhead, bias, true).or_else(|| Selection::find_from(&rhead, -bias, true));
            match found {
                Some(s) => rhead = doc.resolve(s.head(doc)),
                None => return Selection::near(&rhead, bias),
            }
        }
        if !ranchor.parent().inline_content() {
            if d_pos == 0 {
                ranchor = rhead.clone();
            } else {
                let found = Selection::find_from(&ranchor, -bias, true).or_else(|| Selection::find_from(&ranchor, bias, true));
                ranchor = doc.resolve(found.map(|s| s.anchor(doc)).unwrap_or(rhead.pos));
                if (ranchor.pos < rhead.pos) != (d_pos < 0) {
                    ranchor = rhead.clone();
                }
            }
        }
        Selection::Text { anchor: ranchor.pos, head: rhead.pos }
    }

    /// `NodeSelection.isSelectable`.
    pub fn is_selectable(node: &Node) -> bool {
        !node.is_text() && node.node_type().selectable()
    }

    /// `Selection.replace`.
    pub fn replace(&self, tr: &mut Transaction, content: Slice) {
        if *self == Selection::All && content.size() == 0 && content.content.child_count() == 0 {
            let size = tr.doc.content().size();
            tr.delete(0, size);
            let sel = Selection::at_start(&tr.doc);
            if sel != tr.selection() {
                tr.set_selection(sel);
            }
            return;
        }
        let mut last_node = content.content.last_child().cloned();
        let mut last_parent: Option<Node> = None;
        for _ in 0..content.open_end {
            last_parent = last_node.clone();
            last_node = last_node.and_then(|n| n.last_child().cloned());
        }
        let map_from = tr.steps.len();
        let doc = tr.doc.clone();
        let (from, to) = (self.from(&doc), self.to(&doc));
        let mapping = tr.mapping.slice(map_from);
        tr.replace_range(mapping.map(from, 1), mapping.map(to, 1), content);
        let bias = match (&last_node, &last_parent) {
            (Some(n), _) if n.is_inline() => -1,
            (None, Some(p)) if p.is_textblock() => -1,
            _ => 1,
        };
        selection_to_insertion_end(tr, map_from, bias);
    }

    /// `Selection.replaceWith`.
    pub fn replace_with(&self, tr: &mut Transaction, node: Node) {
        let map_from = tr.steps.len();
        let doc = tr.doc.clone();
        let mapping = tr.mapping.slice(map_from);
        let from = mapping.map(self.from(&doc), 1);
        let to = mapping.map(self.to(&doc), 1);
        let inline = node.is_inline();
        tr.replace_range_with(from, to, node);
        selection_to_insertion_end(tr, map_from, if inline { -1 } else { 1 });
    }
}

fn find_selection_in(node: &Node, mut pos: usize, index: usize, dir: i32, text: bool) -> Option<Selection> {
    if node.inline_content() {
        return Some(Selection::cursor(pos));
    }
    let mut i = index as isize - if dir > 0 { 0 } else { 1 };
    while if dir > 0 { (i as usize) < node.child_count() } else { i >= 0 } {
        let child = node.child(i as usize);
        if !child.is_atom() {
            let start = if dir > 0 { pos + 1 } else { pos - 1 };
            if let Some(inner) = find_selection_in(child, start, if dir < 0 { child.child_count() } else { 0 }, dir, text) {
                return Some(inner);
            }
        } else if !text && Selection::is_selectable(child) {
            return Some(Selection::Node { pos: if dir < 0 { pos - child.node_size() } else { pos } });
        }
        if dir > 0 {
            pos += child.node_size();
        } else {
            pos -= child.node_size();
        }
        i += dir as isize;
    }
    None
}

fn selection_to_insertion_end(tr: &mut Transaction, start_len: usize, bias: i32) {
    if tr.steps.len() <= start_len {
        return;
    }
    let last = tr.steps.len() - 1;
    if !matches!(tr.steps[last], Step::Replace { .. } | Step::ReplaceAround { .. }) {
        return;
    }
    let mut end = None;
    tr.mapping.maps[last].for_each(|_, _, _, new_to| {
        if end.is_none() {
            end = Some(new_to);
        }
    });
    if let Some(end) = end {
        let sel = Selection::near(&tr.doc.resolve(end), bias);
        tr.set_selection(sel);
    }
}

/// What an input rule transaction stores so Backspace can undo it (`undoInputRule`).
#[derive(Clone, Debug)]
pub struct InputRuleUndo {
    pub steps: Vec<Step>,
    pub docs: Vec<Node>,
    pub from: usize,
    pub to: usize,
    pub text: String,
}

/// Transaction metadata used by the plugins.
#[derive(Clone, Debug)]
pub struct Meta {
    pub add_to_history: bool,
    pub close_history: bool,
    pub input_rule: Option<InputRuleUndo>,
    pub is_input_rule: bool,
    pub prevent_autolink: bool,
    pub paste: bool,
    pub prevent_clear_document: bool,
    /// The IME composition this transaction belongs to (ProseMirror's `composition` meta).
    pub composition: Option<u32>,
    /// Set on transactions appended by plugins (`appendedTransaction`).
    pub appended: bool,
    /// Set on undo/redo transactions: `Some(true)` for redo.
    pub history: Option<bool>,
}

impl Default for Meta {
    fn default() -> Self {
        Meta {
            add_to_history: true,
            close_history: false,
            input_rule: None,
            is_input_rule: false,
            prevent_autolink: false,
            paste: false,
            prevent_clear_document: false,
            composition: None,
            appended: false,
            history: None,
        }
    }
}

/// `Transaction`: a transform plus selection, stored marks, time and metadata.
#[derive(Clone, Debug)]
pub struct Transaction {
    pub transform: Transform,
    cur_selection: Selection,
    cur_selection_for: usize,
    stored_marks: Option<Vec<Mark>>,
    stored_marks_for: usize,
    pub stored_marks_set: bool,
    pub selection_set: bool,
    pub time: u64,
    pub meta: Meta,
}

impl Deref for Transaction {
    type Target = Transform;
    fn deref(&self) -> &Transform {
        &self.transform
    }
}

impl DerefMut for Transaction {
    fn deref_mut(&mut self) -> &mut Transform {
        &mut self.transform
    }
}

impl Transaction {
    pub fn selection(&self) -> Selection {
        if self.cur_selection_for < self.steps.len() {
            self.cur_selection.map(&self.doc, &self.mapping.slice(self.cur_selection_for))
        } else {
            self.cur_selection.clone()
        }
    }

    pub fn set_selection(&mut self, sel: Selection) {
        self.cur_selection = sel;
        self.cur_selection_for = self.steps.len();
        self.selection_set = true;
        self.stored_marks = None;
        self.stored_marks_for = self.steps.len();
    }

    pub fn stored_marks(&self) -> Option<&Vec<Mark>> {
        if self.stored_marks_for == self.steps.len() {
            self.stored_marks.as_ref()
        } else {
            None
        }
    }

    pub fn set_stored_marks(&mut self, marks: Option<Vec<Mark>>) {
        self.stored_marks = marks;
        self.stored_marks_for = self.steps.len();
        self.stored_marks_set = true;
    }

    /// `ensureMarks`.
    pub fn ensure_marks(&mut self, marks: Vec<Mark>) {
        let current = match self.stored_marks() {
            Some(m) => m.clone(),
            None => self.selection().rhead(&self.doc).marks(),
        };
        if !same_mark_set(&current, &marks) {
            self.set_stored_marks(Some(marks));
        }
    }

    pub fn add_stored_mark(&mut self, mark: Mark) {
        let current = match self.stored_marks() {
            Some(m) => m.clone(),
            None => self.selection().rhead(&self.doc).marks(),
        };
        self.set_stored_marks(Some(mark.add_to_set(&current)));
    }

    pub fn remove_stored_mark(&mut self, kind: MarkType) {
        let current = match self.stored_marks() {
            Some(m) => m.clone(),
            None => self.selection().rhead(&self.doc).marks(),
        };
        self.set_stored_marks(Some(crate::model::remove_mark_type(kind, &current)));
    }

    pub fn replace_selection(&mut self, slice: Slice) {
        let sel = self.selection();
        sel.replace(self, slice);
    }

    pub fn replace_selection_with(&mut self, node: Node, inherit_marks: bool) {
        let sel = self.selection();
        let mut node = node;
        if inherit_marks {
            let marks = match self.stored_marks() {
                Some(m) => m.clone(),
                None => {
                    if sel.empty(&self.doc) {
                        sel.rfrom(&self.doc).marks()
                    } else {
                        sel.rfrom(&self.doc).marks_across(&sel.rto(&self.doc)).unwrap_or_default()
                    }
                }
            };
            node = node.mark(marks);
        }
        sel.replace_with(self, node);
    }

    pub fn delete_selection(&mut self) {
        let sel = self.selection();
        sel.replace(self, Slice::empty());
    }

    /// `insertText(text, from, to)`.
    pub fn insert_text(&mut self, text: &str, range: Option<(usize, usize)>) {
        match range {
            None => {
                if text.is_empty() {
                    self.delete_selection();
                } else {
                    self.replace_selection_with(Node::text(text, Vec::new()), true);
                }
            }
            Some((from, to)) => {
                if text.is_empty() {
                    self.delete_range(from, to);
                    return;
                }
                let marks = match self.stored_marks() {
                    Some(m) => m.clone(),
                    None => {
                        let rfrom = self.doc.resolve(from);
                        if to == from {
                            rfrom.marks()
                        } else {
                            rfrom.marks_across(&self.doc.resolve(to)).unwrap_or_default()
                        }
                    }
                };
                self.replace_range_with(from, to, Node::text(text, marks));
                let sel = self.selection();
                if !sel.empty(&self.doc) && sel.to(&self.doc) == from + text.len() {
                    let rto = sel.rto(&self.doc);
                    self.set_selection(Selection::near(&rto, 1));
                }
            }
        }
    }

    /// Replace a range with a text node, keeping marks (`tr.replaceWith(from, to, schema.text(text, marks))`).
    pub fn replace_with_text(&mut self, from: usize, to: usize, text: &str, marks: Vec<Mark>) {
        self.replace_with(from, to, Fragment::from_node(Node::text(text, marks)));
    }
}

/// The editor's state: document, selection and stored marks.
#[derive(Clone, Debug)]
pub struct EditorState {
    pub doc: Node,
    pub selection: Selection,
    pub stored_marks: Option<Vec<Mark>>,
}

impl EditorState {
    pub fn new(doc: Node) -> EditorState {
        let selection = Selection::at_start(&doc);
        EditorState { doc, selection, stored_marks: None }
    }

    pub fn tr(&self, time: u64) -> Transaction {
        Transaction {
            transform: Transform::new(self.doc.clone()),
            cur_selection: self.selection.clone(),
            cur_selection_for: 0,
            stored_marks: self.stored_marks.clone(),
            stored_marks_for: 0,
            stored_marks_set: false,
            selection_set: false,
            time,
            meta: Meta::default(),
        }
    }

    /// `applyInner` without plugins.
    pub fn apply(&self, tr: &Transaction) -> EditorState {
        let selection = tr.selection();
        let stored_marks = if selection.cursor_pos().is_some() { tr.stored_marks().cloned() } else { None };
        EditorState { doc: tr.doc.clone(), selection, stored_marks }
    }

    pub fn rfrom(&self) -> ResolvedPos {
        self.selection.rfrom(&self.doc)
    }
}
