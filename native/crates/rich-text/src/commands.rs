//! Editing commands: ports of prosemirror-commands, prosemirror-schema-list and the TipTap
//! commands the compose editor's extensions use. Every command works on a shared
//! [`Transaction`], like TipTap's chainable commands, and returns whether it applied.

use crate::model::{mark_type_in_set, Attrs, Fragment, Mark, Node, NodeRange, ResolvedPos, Slice};
use crate::schema::{ContentMatch, MarkType, NodeType};
use crate::state::{Selection, Transaction};
use crate::transform::{can_join, can_split, find_wrapping, join_point, lift_target, replace_step, Step};

// ---------------------------------------------------------------------------------------------
// Attribute arguments

/// The attribute names of a node type, as ProseMirror stores them on `node.attrs`.
pub fn attr_keys(t: NodeType) -> &'static [&'static str] {
    match t {
        NodeType::Paragraph => &["textAlign"],
        NodeType::Heading => &["textAlign", "level"],
        NodeType::CodeBlock => &["language"],
        NodeType::OrderedList => &["start", "type"],
        _ => &[],
    }
}

/// An attributes object handed to `setNode`/`setBlockType`. ProseMirror compares it with
/// `node.attrs` key by key (`hasMarkup`), so the keys it defines matter, not only the values.
#[derive(Clone, Debug)]
pub struct AttrsArg {
    pub attrs: Attrs,
    /// `None` for a `null` attrs argument (compared with the type's defaults).
    pub keys: Option<Vec<&'static str>>,
}

impl AttrsArg {
    pub fn null() -> AttrsArg {
        AttrsArg { attrs: Attrs::default(), keys: None }
    }

    pub fn empty() -> AttrsArg {
        AttrsArg { attrs: Attrs::default(), keys: Some(Vec::new()) }
    }

    pub fn of_node(node: &Node) -> AttrsArg {
        AttrsArg { attrs: node.attrs().clone(), keys: Some(attr_keys(node.node_type()).to_vec()) }
    }

    fn add_key(&mut self, k: &'static str) {
        let keys = self.keys.get_or_insert_with(Vec::new);
        if !keys.contains(&k) {
            keys.push(k);
        }
    }

    pub fn level(mut self, level: u8) -> AttrsArg {
        self.attrs.level = level;
        self.add_key("level");
        self
    }

    pub fn text_align(mut self, align: Option<String>) -> AttrsArg {
        self.attrs.text_align = align;
        self.add_key("textAlign");
        self
    }

    pub fn language(mut self, language: Option<String>) -> AttrsArg {
        self.attrs.language = language;
        self.add_key("language");
        self
    }

    /// The attributes a node of type `t` gets from this object (`type.create(attrs)`).
    pub fn create(&self, t: NodeType) -> Attrs {
        match &self.keys {
            None => Attrs::defaults(t),
            Some(keys) => {
                let mut a = Attrs::defaults(t);
                for k in keys {
                    match *k {
                        "textAlign" => a.text_align = self.attrs.text_align.clone(),
                        "level" if self.attrs.level != 0 => a.level = self.attrs.level,
                        "language" => a.language = self.attrs.language.clone(),
                        "start" => a.start = self.attrs.start,
                        "type" => a.list_type = self.attrs.list_type.clone(),
                        _ => {}
                    }
                }
                a.for_type(t)
            }
        }
    }

    /// `node.hasMarkup(t, attrs)`.
    pub fn has_markup(&self, node: &Node, t: NodeType) -> bool {
        if node.node_type() != t || !node.marks().is_empty() {
            return false;
        }
        let a = node.attrs();
        match &self.keys {
            None => a.for_type(t) == Attrs::defaults(t),
            Some(keys) => {
                let own = attr_keys(t);
                if keys.len() != own.len() || !keys.iter().all(|k| own.contains(k)) {
                    return false;
                }
                keys.iter().all(|k| match *k {
                    "textAlign" => a.text_align == self.attrs.text_align,
                    "level" => a.level == self.attrs.level,
                    "language" => a.language == self.attrs.language,
                    "start" => a.start == self.attrs.start,
                    "type" => a.list_type == self.attrs.list_type,
                    _ => true,
                })
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Queries

/// A parent node found by `findParentNode`.
#[derive(Clone, Debug)]
pub struct ParentNode {
    pub pos: usize,
    pub start: usize,
    pub depth: usize,
    pub node: Node,
}

/// `findParentNodeClosestToPos(selection.$from, predicate)`.
pub fn find_parent_node(doc: &Node, sel: &Selection, pred: impl Fn(&Node) -> bool) -> Option<ParentNode> {
    let rpos = sel.rfrom(doc);
    let mut i = rpos.depth;
    while i > 0 {
        let node = rpos.node(i);
        if pred(node) {
            return Some(ParentNode { pos: rpos.before(i), start: rpos.start(i), depth: i, node: node.clone() });
        }
        i -= 1;
    }
    None
}

/// TipTap's `isMarkActive`.
pub fn is_mark_active(doc: &Node, sel: &Selection, stored: Option<&Vec<Mark>>, kind: MarkType) -> bool {
    if sel.empty(doc) {
        let marks = match stored {
            Some(m) => m.clone(),
            None => sel.rfrom(doc).marks(),
        };
        return marks.iter().any(|m| m.kind == kind);
    }
    let (from, to) = (sel.from(doc), sel.to(doc));
    let mut selection_range = 0usize;
    let mut mark_ranges: Vec<(MarkType, usize)> = Vec::new();
    doc.nodes_between(from, to, &mut |node, pos, _, _| {
        if node.inline_content() && !node.node_type().allows_mark_type(kind) {
            return false;
        }
        if !node.is_text() && node.marks().is_empty() {
            return true;
        }
        let rf = from.max(pos);
        let rt = to.min(pos + node.node_size());
        selection_range += rt - rf;
        for m in node.marks() {
            mark_ranges.push((m.kind, rt - rf));
        }
        true
    });
    if selection_range == 0 {
        return false;
    }
    let matched: usize = mark_ranges.iter().filter(|(k, _)| *k == kind).map(|(_, r)| r).sum();
    let excluded: usize = mark_ranges.iter().filter(|(k, _)| *k != kind && k.excludes(kind)).map(|(_, r)| r).sum();
    let range = if matched > 0 { matched + excluded } else { matched };
    range >= selection_range
}

/// TipTap's `isNodeActive` (attribute filters via `pred`).
pub fn is_node_active(doc: &Node, sel: &Selection, t: Option<NodeType>, pred: Option<&dyn Fn(&Node) -> bool>) -> bool {
    let (from, to) = (sel.from(doc), sel.to(doc));
    let mut ranges: Vec<(Node, usize, usize)> = Vec::new();
    doc.nodes_between(from, to, &mut |node, pos, _, _| {
        if node.is_text() {
            return true;
        }
        ranges.push((node.clone(), from.max(pos), to.min(pos + node.node_size())));
        true
    });
    let matched: Vec<_> = ranges
        .iter()
        .filter(|(n, _, _)| t.is_none_or(|t| n.node_type() == t))
        .filter(|(n, _, _)| pred.is_none_or(|p| p(n)))
        .collect();
    if from == to {
        return !matched.is_empty();
    }
    let range: usize = matched.iter().map(|(_, f, t)| t - f).sum();
    range >= to - from
}

/// TipTap's `isNodeEmpty` with default options.
pub fn is_node_empty(node: &Node) -> bool {
    if node.is_text() {
        return node.text_str().is_empty();
    }
    if node.is_atom() || node.is_leaf() {
        return false;
    }
    if node.content().child_count() == 0 {
        return true;
    }
    node.content().nodes().iter().all(is_node_empty)
}

fn default_block_at(m: ContentMatch) -> Option<NodeType> {
    m.edges().iter().copied().find(|t| t.is_textblock())
}

fn textblock_at(node: &Node, start: bool, only: bool) -> bool {
    let mut scan = Some(node.clone());
    while let Some(n) = scan {
        if n.is_textblock() {
            return true;
        }
        if only && n.child_count() != 1 {
            return false;
        }
        scan = if start { n.first_child().cloned() } else { n.last_child().cloned() };
    }
    false
}

fn find_cut_before(rpos: &ResolvedPos) -> Option<ResolvedPos> {
    let mut i = rpos.depth as isize - 1;
    while i >= 0 {
        let iu = i as usize;
        if rpos.index(iu) > 0 {
            return Some(rpos.doc().resolve(rpos.before(iu + 1)));
        }
        i -= 1;
    }
    None
}

fn find_cut_after(rpos: &ResolvedPos) -> Option<ResolvedPos> {
    let mut i = rpos.depth as isize - 1;
    while i >= 0 {
        let iu = i as usize;
        let parent = rpos.node(iu);
        if rpos.index(iu) + 1 < parent.child_count() {
            return Some(rpos.doc().resolve(rpos.after(iu + 1)));
        }
        i -= 1;
    }
    None
}

/// Marks that survive a split (`splittableMarks`: every mark but link).
pub fn splittable(marks: &[Mark]) -> Vec<Mark> {
    marks.iter().filter(|m| m.kind.keep_on_split()).cloned().collect()
}

/// `state.storedMarks || (selection.$to.parentOffset && selection.$from.marks())`.
fn marks_to_keep(doc: &Node, sel: &Selection, stored: Option<&Vec<Mark>>) -> Option<Vec<Mark>> {
    if let Some(m) = stored {
        return Some(m.clone());
    }
    if sel.rto(doc).parent_offset > 0 {
        Some(sel.rfrom(doc).marks())
    } else {
        None
    }
}

// ---------------------------------------------------------------------------------------------
// prosemirror-commands

/// TipTap's `deleteSelection`.
pub fn delete_selection(tr: &mut Transaction) -> bool {
    let sel = tr.selection();
    let doc = tr.doc.clone();
    if sel.empty(&doc) {
        return false;
    }
    let marks = if sel.is_text() { sel.rfrom(&doc).marks_across(&sel.rto(&doc)) } else { None };
    let (from, to) = (sel.from(&doc), sel.to(&doc));
    tr.delete_range(from, to);
    let s = tr.selection();
    if !s.empty(&tr.doc) {
        let r = tr.doc.resolve(s.from(&tr.doc));
        tr.set_selection(Selection::near(&r, 1));
    }
    if let Some(m) = marks {
        tr.ensure_marks(m);
    }
    true
}

fn is_del_step(step: &Option<Step>) -> bool {
    match step {
        Some(Step::Replace { from, to, slice, .. }) | Some(Step::ReplaceAround { from, to, slice, .. }) => slice.size() < to - from,
        _ => false,
    }
}

pub fn join_backward(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let Some(c) = tr.selection().cursor_pos() else { return false };
    let rc = doc.resolve(c);
    if rc.parent_offset > 0 {
        return false;
    }
    let Some(cut) = find_cut_before(&rc) else {
        let range = rc.block_range(None, None);
        if let Some(r) = range {
            if let Some(target) = lift_target(&r) {
                tr.lift(&r, target);
                return true;
            }
        }
        return false;
    };
    let before = cut.node_before().unwrap();
    if delete_barrier(tr, &cut, -1) {
        return true;
    }
    if rc.parent().content().size() == 0 && (textblock_at(&before, false, false) || Selection::is_selectable(&before)) {
        let mut depth = rc.depth;
        loop {
            let step = replace_step(&doc, rc.before(depth), rc.after(depth), &Slice::empty());
            if is_del_step(&step) {
                let map_from = tr.steps.len();
                tr.step(step.unwrap());
                let sel = if textblock_at(&before, false, false) {
                    let p = tr.mapping.slice(map_from).map(cut.pos, -1);
                    Selection::find_from(&tr.doc.resolve(p), -1, false).unwrap_or(Selection::All)
                } else {
                    Selection::Node { pos: cut.pos - before.node_size() }
                };
                tr.set_selection(sel);
                return true;
            }
            if depth == 1 || rc.node(depth - 1).child_count() > 1 {
                break;
            }
            depth -= 1;
        }
    }
    if before.is_atom() && cut.depth == rc.depth - 1 {
        tr.delete(cut.pos - before.node_size(), cut.pos);
        return true;
    }
    false
}

pub fn join_forward(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let Some(c) = tr.selection().cursor_pos() else { return false };
    let rc = doc.resolve(c);
    if rc.parent_offset < rc.parent().content().size() {
        return false;
    }
    let Some(cut) = find_cut_after(&rc) else { return false };
    let after = cut.node_after().unwrap();
    if delete_barrier(tr, &cut, 1) {
        return true;
    }
    if rc.parent().content().size() == 0 && (textblock_at(&after, true, false) || Selection::is_selectable(&after)) {
        let step = replace_step(&doc, rc.before(rc.depth), rc.after(rc.depth), &Slice::empty());
        if is_del_step(&step) {
            let map_from = tr.steps.len();
            tr.step(step.unwrap());
            let p = tr.mapping.slice(map_from).map(cut.pos, 1);
            let sel = if textblock_at(&after, true, false) {
                Selection::find_from(&tr.doc.resolve(p), 1, false).unwrap_or(Selection::All)
            } else {
                Selection::Node { pos: p }
            };
            tr.set_selection(sel);
            return true;
        }
    }
    if after.is_atom() && cut.depth == rc.depth - 1 {
        tr.delete(cut.pos, cut.pos + after.node_size());
        return true;
    }
    false
}

fn join_textblocks_around(tr: &mut Transaction, cut: &ResolvedPos) -> bool {
    let doc = tr.doc.clone();
    let mut before_text = cut.node_before().unwrap();
    let mut before_pos = cut.pos - 1;
    while !before_text.is_textblock() {
        let Some(child) = before_text.last_child().cloned() else { return false };
        before_text = child;
        before_pos -= 1;
    }
    let mut after_text = cut.node_after().unwrap();
    let mut after_pos = cut.pos + 1;
    while !after_text.is_textblock() {
        let Some(child) = after_text.first_child().cloned() else { return false };
        after_text = child;
        after_pos += 1;
    }
    let step = replace_step(&doc, before_pos, after_pos, &Slice::empty());
    match &step {
        None => return false,
        Some(Step::Replace { from, slice, .. }) => {
            if *from != before_pos || slice.size() >= after_pos - before_pos {
                return false;
            }
        }
        Some(Step::ReplaceAround { from, .. }) => {
            if *from != before_pos {
                return false;
            }
        }
        _ => return false,
    }
    tr.step(step.unwrap());
    tr.set_selection(Selection::cursor(before_pos));
    true
}

pub fn join_textblock_backward(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let Some(c) = tr.selection().cursor_pos() else { return false };
    let rc = doc.resolve(c);
    if rc.parent_offset > 0 {
        return false;
    }
    match find_cut_before(&rc) {
        Some(cut) => join_textblocks_around(tr, &cut),
        None => false,
    }
}

pub fn join_textblock_forward(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let Some(c) = tr.selection().cursor_pos() else { return false };
    let rc = doc.resolve(c);
    if rc.parent_offset < rc.parent().content().size() {
        return false;
    }
    match find_cut_after(&rc) {
        Some(cut) => join_textblocks_around(tr, &cut),
        None => false,
    }
}

pub fn select_node_backward(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    if !sel.empty(&doc) {
        return false;
    }
    let rhead = sel.rhead(&doc);
    let mut cut = Some(rhead.clone());
    if rhead.parent().is_textblock() {
        if rhead.parent_offset > 0 {
            return false;
        }
        cut = find_cut_before(&rhead);
    }
    let Some(cut) = cut else { return false };
    let Some(node) = cut.node_before() else { return false };
    if !Selection::is_selectable(&node) {
        return false;
    }
    tr.set_selection(Selection::Node { pos: cut.pos - node.node_size() });
    true
}

pub fn select_node_forward(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    if !sel.empty(&doc) {
        return false;
    }
    let rhead = sel.rhead(&doc);
    let mut cut = Some(rhead.clone());
    if rhead.parent().is_textblock() {
        if rhead.parent_offset < rhead.parent().content().size() {
            return false;
        }
        cut = find_cut_after(&rhead);
    }
    let Some(cut) = cut else { return false };
    let Some(node) = cut.node_after() else { return false };
    if !Selection::is_selectable(&node) {
        return false;
    }
    tr.set_selection(Selection::Node { pos: cut.pos });
    true
}

fn join_maybe_clear(tr: &mut Transaction, rpos: &ResolvedPos) -> bool {
    let (Some(before), Some(after)) = (rpos.node_before(), rpos.node_after()) else { return false };
    let index = rpos.index_here();
    if !before.node_type().compatible_content(after.node_type()) {
        return false;
    }
    if before.content().size() == 0 && rpos.parent().can_replace(index - 1, index, &Fragment::empty(), 0, None) {
        tr.delete(rpos.pos - before.node_size(), rpos.pos);
        return true;
    }
    if !rpos.parent().can_replace(index, index + 1, &Fragment::empty(), 0, None)
        || !(after.is_textblock() || can_join(rpos.doc(), rpos.pos))
    {
        return false;
    }
    tr.join(rpos.pos, 1);
    true
}

fn delete_barrier(tr: &mut Transaction, cut: &ResolvedPos, dir: i32) -> bool {
    let before = cut.node_before().unwrap();
    let after = cut.node_after().unwrap();
    if join_maybe_clear(tr, cut) {
        return true;
    }
    let can_del_after = cut.parent().can_replace(cut.index_here(), cut.index_here() + 1, &Fragment::empty(), 0, None);
    if can_del_after {
        let m = before.content_match_at(before.child_count());
        if let Some(conn) = m.find_wrapping(after.node_type()) {
            let first = conn.first().copied().unwrap_or(after.node_type());
            if m.match_type(first).is_some_and(|mm| mm.valid_end()) {
                let end = cut.pos + after.node_size();
                let mut wrap = Fragment::empty();
                for t in conn.iter().rev() {
                    wrap = Fragment::from_node(Node::new(*t, Attrs::defaults(*t), wrap, Vec::new()));
                }
                wrap = Fragment::from_node(before.copy(wrap));
                tr.step(Step::ReplaceAround {
                    from: cut.pos - 1,
                    to: end,
                    gap_from: cut.pos,
                    gap_to: end,
                    slice: Slice::new(wrap, 1, 0),
                    insert: conn.len(),
                    structure: true,
                });
                let join_at = tr.doc.resolve(end + 2 * conn.len());
                if join_at.node_after().is_some_and(|n| n.node_type() == before.node_type()) && can_join(&tr.doc, join_at.pos) {
                    tr.join(join_at.pos, 1);
                }
                return true;
            }
        }
    }
    let _ = dir;
    let sel_after = Selection::find_from(cut, 1, false);
    if let Some(sa) = sel_after {
        let doc = tr.doc.clone();
        let range = sa.rfrom(&doc).block_range(Some(&sa.rto(&doc)), None);
        if let Some(range) = range {
            if let Some(target) = lift_target(&range) {
                if target >= cut.depth {
                    tr.lift(&range, target);
                    return true;
                }
            }
        }
    }
    if can_del_after && textblock_at(&after, true, true) && textblock_at(&before, false, false) {
        let mut at = before.clone();
        let mut wrap = Vec::new();
        loop {
            wrap.push(at.clone());
            if at.is_textblock() {
                break;
            }
            at = at.last_child().unwrap().clone();
        }
        let mut after_text = after.clone();
        let mut after_depth = 1;
        while !after_text.is_textblock() {
            after_text = after_text.first_child().unwrap().clone();
            after_depth += 1;
        }
        if at.can_replace(at.child_count(), at.child_count(), after_text.content(), 0, None) {
            let mut end = Fragment::empty();
            for w in wrap.iter().rev() {
                end = Fragment::from_node(w.copy(end));
            }
            tr.step(Step::ReplaceAround {
                from: cut.pos - wrap.len(),
                to: cut.pos + after.node_size(),
                gap_from: cut.pos + after_depth,
                gap_to: cut.pos + after.node_size() - after_depth,
                slice: Slice::new(end, wrap.len(), 0),
                insert: 0,
                structure: true,
            });
            return true;
        }
    }
    false
}

/// ProseMirror's `lift`.
pub fn lift(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let range = sel.rfrom(&doc).block_range(Some(&sel.rto(&doc)), None);
    let Some(range) = range else { return false };
    let Some(target) = lift_target(&range) else { return false };
    tr.lift(&range, target);
    true
}

pub fn newline_in_code(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let rhead = sel.rhead(&doc);
    if !rhead.parent().node_type().is_code() || !rhead.same_parent(&sel.ranchor(&doc)) {
        return false;
    }
    tr.insert_text("\n", None);
    true
}

pub fn exit_code(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let rhead = sel.rhead(&doc);
    if !rhead.parent().node_type().is_code() || !rhead.same_parent(&sel.ranchor(&doc)) {
        return false;
    }
    let above = rhead.node(rhead.depth - 1);
    let after = rhead.index_after(rhead.depth - 1);
    let Some(t) = default_block_at(above.content_match_at(after)) else { return false };
    if !above.can_replace_with(after, after, t, None) {
        return false;
    }
    let pos = rhead.after(rhead.depth);
    tr.replace_with(pos, pos, Fragment::from_node(Node::create_and_fill(t)));
    let sel = Selection::near(&tr.doc.resolve(pos), 1);
    tr.set_selection(sel);
    true
}

pub fn create_paragraph_near(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let (rfrom, rto) = (sel.rfrom(&doc), sel.rto(&doc));
    if sel == Selection::All || rfrom.parent().inline_content() || rto.parent().inline_content() {
        return false;
    }
    let Some(t) = default_block_at(rto.parent().content_match_at(rto.index_after(rto.depth))) else { return false };
    let side = if rfrom.parent_offset == 0 && rto.index_here() < rto.parent().child_count() { rfrom.pos } else { rto.pos };
    tr.insert(side, Fragment::from_node(Node::create_and_fill(t)));
    tr.set_selection(Selection::cursor(side + 1));
    true
}

pub fn lift_empty_block(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let Some(c) = tr.selection().cursor_pos() else { return false };
    let rc = doc.resolve(c);
    if rc.parent().content().size() > 0 {
        return false;
    }
    if rc.depth > 1 && rc.after(rc.depth) != rc.end(rc.depth - 1) {
        let before = rc.before(rc.depth);
        if can_split(&doc, before, 1, None) {
            tr.split(before, 1, None);
            return true;
        }
    }
    let Some(range) = rc.block_range(None, None) else { return false };
    let Some(target) = lift_target(&range) else { return false };
    tr.lift(&range, target);
    true
}

pub fn select_all(tr: &mut Transaction) -> bool {
    tr.set_selection(Selection::All);
    true
}

/// `selectTextblockStart` / `selectTextblockEnd`.
pub fn select_textblock_side(tr: &mut Transaction, side: i32) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let rpos = if side < 0 { sel.rfrom(&doc) } else { sel.rto(&doc) };
    let mut depth = rpos.depth;
    while rpos.node(depth).is_inline() {
        if depth == 0 {
            return false;
        }
        depth -= 1;
    }
    if !rpos.node(depth).is_textblock() {
        return false;
    }
    let p = if side < 0 { rpos.start(depth) } else { rpos.end(depth) };
    tr.set_selection(Selection::cursor(p));
    true
}

/// ProseMirror's `wrapIn`.
pub fn wrap_in(tr: &mut Transaction, t: NodeType, attrs: Attrs) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let Some(range) = sel.rfrom(&doc).block_range(Some(&sel.rto(&doc)), None) else { return false };
    let Some(wrapping) = find_wrapping(&range, t, attrs, None) else { return false };
    tr.wrap(&range, &wrapping);
    true
}

/// ProseMirror's `setBlockType` command (dry run when `dispatch` is false).
pub fn set_block_type(tr: &mut Transaction, t: NodeType, attrs: &AttrsArg, dispatch: bool) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let (from, to) = (sel.from(&doc), sel.to(&doc));
    let mut applicable = false;
    doc.nodes_between(from, to, &mut |node, pos, _, _| {
        if applicable {
            return false;
        }
        if !node.is_textblock() || attrs.has_markup(node, t) {
            return true;
        }
        if node.node_type() == t {
            applicable = true;
        } else {
            let rpos = doc.resolve(pos);
            let index = rpos.index_here();
            applicable = rpos.parent().can_replace_with(index, index + 1, t, None);
        }
        true
    });
    if !applicable {
        return false;
    }
    if dispatch {
        set_block_type_tr(tr, from, to, t, attrs);
    }
    true
}

/// `Transform.setBlockType` with an [`AttrsArg`].
fn set_block_type_tr(tr: &mut Transaction, from: usize, to: usize, t: NodeType, attrs: &AttrsArg) {
    let map_from = tr.steps.len();
    let mut targets: Vec<(Node, usize)> = Vec::new();
    tr.doc.nodes_between(from, to, &mut |node, pos, _, _| {
        if node.is_textblock() {
            targets.push((node.clone(), pos));
            return false;
        }
        true
    });
    for (node, pos) in targets {
        if attrs.has_markup(&node, t) {
            continue;
        }
        let created = attrs.create(t);
        let mapped = tr.mapping.slice(map_from).map(pos, 1);
        let rpos = tr.doc.resolve(mapped);
        let index = rpos.index_here();
        if !rpos.parent().can_replace_with(index, index + 1, t, None) {
            continue;
        }
        let mut sub = TransformRange { node: node.clone(), pos, end: pos + node.node_size() };
        set_one_block_type(tr, &mut sub, map_from, t, created);
    }
}

/// `Transform.setBlockType` for the single textblock `node` at `pos` (already checked).
pub fn set_block_type_at(tr: &mut Transaction, pos: usize, node: &Node, t: NodeType, created: Attrs) {
    let map_from = tr.steps.len();
    let mut sub = TransformRange { node: node.clone(), pos, end: pos + node.node_size() };
    set_one_block_type(tr, &mut sub, map_from, t, created);
}

struct TransformRange {
    node: Node,
    pos: usize,
    end: usize,
}

fn set_one_block_type(tr: &mut Transaction, r: &mut TransformRange, map_from: usize, t: NodeType, created: Attrs) {
    let pre = t.whitespace_pre();
    let support_linebreak = t.content_match().match_type(NodeType::HardBreak).is_some();
    let convert = if pre && !support_linebreak {
        Some(false)
    } else if !pre && support_linebreak {
        Some(true)
    } else {
        None
    };
    if convert == Some(false) {
        let mut offsets = Vec::new();
        r.node.content().for_each(&mut |child, offset, _| {
            if child.node_type() == NodeType::HardBreak {
                offsets.push(offset);
            }
        });
        for off in offsets {
            let start = tr.mapping.slice(map_from).map(r.pos + 1 + off, 1);
            tr.replace_with(start, start + 1, Fragment::from_node(Node::text("\n", Vec::new())));
        }
    }
    let p = tr.mapping.slice(map_from).map(r.pos, 1);
    tr.clear_incompatible(p, t, None, convert.is_none());
    let mapping = tr.mapping.slice(map_from);
    let start = mapping.map(r.pos, 1);
    let end = mapping.map(r.end, 1);
    tr.step(Step::ReplaceAround {
        from: start,
        to: end,
        gap_from: start + 1,
        gap_to: end - 1,
        slice: Slice::new(Fragment::from_node(Node::new(t, created, Fragment::empty(), r.node.marks().to_vec())), 0, 0),
        insert: 1,
        structure: true,
    });
    if convert == Some(true) {
        let mut offsets = Vec::new();
        r.node.content().for_each(&mut |child, offset, _| {
            if child.is_text() {
                for (i, c) in child.text_str().char_indices() {
                    if c == '\n' || c == '\r' {
                        offsets.push(offset + i);
                    }
                }
            }
        });
        for off in offsets {
            let start = tr.mapping.slice(map_from).map(r.pos + 1 + off, 1);
            tr.replace_with(start, start + 1, Fragment::from_node(Node::leaf(NodeType::HardBreak)));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// prosemirror-schema-list

fn is_item(t: NodeType) -> bool {
    t == NodeType::ListItem
}

/// `wrapInList`.
pub fn wrap_in_list(tr: &mut Transaction, list_type: NodeType, attrs: Attrs, dispatch: bool) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let Some(mut range) = sel.rfrom(&doc).block_range(Some(&sel.rto(&doc)), None) else { return false };
    let mut do_join = false;
    let mut outer_range = range.clone();
    if range.depth >= 2
        && range.from.node(range.depth - 1).node_type().compatible_content(list_type)
        && range.start_index() == 0
    {
        if range.from.index(range.depth - 1) == 0 {
            return false;
        }
        let insert = doc.resolve(range.start() - 2);
        outer_range = NodeRange::new(insert.clone(), insert, range.depth);
        if range.end_index() < range.parent().child_count() {
            range = NodeRange::new(range.from.clone(), doc.resolve(range.to.end(range.depth)), range.depth);
        }
        do_join = true;
    }
    let Some(wrap) = find_wrapping(&outer_range, list_type, attrs, Some(&range)) else { return false };
    if dispatch {
        do_wrap_in_list(tr, &range, &wrap, do_join, list_type);
    }
    true
}

fn do_wrap_in_list(tr: &mut Transaction, range: &NodeRange, wrappers: &[(NodeType, Attrs)], join_before: bool, list_type: NodeType) {
    let mut content = Fragment::empty();
    for (t, a) in wrappers.iter().rev() {
        content = Fragment::from_node(Node::new(*t, a.clone(), content, Vec::new()));
    }
    let jb = if join_before { 2 } else { 0 };
    tr.step(Step::ReplaceAround {
        from: range.start() - jb,
        to: range.end(),
        gap_from: range.start(),
        gap_to: range.end(),
        slice: Slice::new(content, 0, 0),
        insert: wrappers.len(),
        structure: true,
    });
    let mut found = 0;
    for (i, (t, _)) in wrappers.iter().enumerate() {
        if *t == list_type {
            found = i + 1;
        }
    }
    let split_depth = wrappers.len() - found;
    let mut split_pos = range.start() + wrappers.len() - jb;
    let parent = range.parent().clone();
    let mut first = true;
    for i in range.start_index()..range.end_index() {
        if !first && split_depth > 0 && can_split(&tr.doc, split_pos, split_depth, None) {
            tr.split(split_pos, split_depth, None);
            split_pos += 2 * split_depth;
        }
        split_pos += parent.child(i).node_size();
        first = false;
    }
}

fn list_item_range(doc: &Node, sel: &Selection) -> Option<NodeRange> {
    let pred = |n: &Node| n.child_count() > 0 && is_item(n.first_child().unwrap().node_type());
    sel.rfrom(doc).block_range(Some(&sel.rto(doc)), Some(&pred))
}

/// `liftListItem`.
pub fn lift_list_item(tr: &mut Transaction, dispatch: bool) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let Some(range) = list_item_range(&doc, &sel) else { return false };
    if !dispatch {
        return true;
    }
    if is_item(sel.rfrom(&doc).node(range.depth - 1).node_type()) {
        lift_to_outer_list(tr, range)
    } else {
        lift_out_of_list(tr, range)
    }
}

fn lift_to_outer_list(tr: &mut Transaction, mut range: NodeRange) -> bool {
    let end = range.end();
    let end_of_list = range.to.end(range.depth);
    let item_type = range.parent().child(range.end_index() - 1).node_type();
    if end < end_of_list {
        let parent_copy = range.parent().copy(Fragment::empty());
        tr.step(Step::ReplaceAround {
            from: end - 1,
            to: end_of_list,
            gap_from: end,
            gap_to: end_of_list,
            slice: Slice::new(
                Fragment::from_node(Node::new(item_type, Attrs::defaults(item_type), Fragment::from_node(parent_copy), Vec::new())),
                1,
                0,
            ),
            insert: 1,
            structure: true,
        });
        range = NodeRange::new(tr.doc.resolve(range.from.pos), tr.doc.resolve(end_of_list), range.depth);
    }
    let Some(target) = lift_target(&range) else { return false };
    let map_from = tr.steps.len();
    let _ = map_from;
    tr.lift(&range, target);
    let p = tr.mapping.map(end, -1) - 1;
    let after = tr.doc.resolve(p);
    if can_join(&tr.doc, after.pos)
        && after.node_before().map(|n| n.node_type()) == after.node_after().map(|n| n.node_type())
    {
        tr.join(after.pos, 1);
    }
    true
}

fn lift_out_of_list(tr: &mut Transaction, range: NodeRange) -> bool {
    let list = range.parent().clone();
    let mut pos = range.end();
    let mut i = range.end_index() - 1;
    while i > range.start_index() {
        pos -= list.child(i).node_size();
        tr.delete(pos - 1, pos + 1);
        i -= 1;
    }
    let start = tr.doc.resolve(range.start());
    let item = start.node_after().unwrap();
    if tr.mapping.map(range.end(), 1) != range.start() + item.node_size() {
        return false;
    }
    let at_start = range.start_index() == 0;
    let at_end = range.end_index() == list.child_count();
    let parent = start.node(start.depth - 1);
    let index_before = start.index(start.depth - 1);
    let replacement = item.content().append(&if at_end { Fragment::empty() } else { Fragment::from_node(list.clone()) });
    if !parent.can_replace(index_before + if at_start { 0 } else { 1 }, index_before + 1, &replacement, 0, None) {
        return false;
    }
    let s = start.pos;
    let e = s + item.node_size();
    let before_frag = if at_start { Fragment::empty() } else { Fragment::from_node(list.copy(Fragment::empty())) };
    let after_frag = if at_end { Fragment::empty() } else { Fragment::from_node(list.copy(Fragment::empty())) };
    tr.step(Step::ReplaceAround {
        from: s - if at_start { 1 } else { 0 },
        to: e + if at_end { 1 } else { 0 },
        gap_from: s + 1,
        gap_to: e - 1,
        slice: Slice::new(before_frag.append(&after_frag), if at_start { 0 } else { 1 }, if at_end { 0 } else { 1 }),
        insert: if at_start { 0 } else { 1 },
        structure: true,
    });
    true
}

/// `sinkListItem`.
pub fn sink_list_item(tr: &mut Transaction, dispatch: bool) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let Some(range) = list_item_range(&doc, &sel) else { return false };
    let start_index = range.start_index();
    if start_index == 0 {
        return false;
    }
    let parent = range.parent().clone();
    let node_before = parent.child(start_index - 1).clone();
    if !is_item(node_before.node_type()) {
        return false;
    }
    if dispatch {
        let nested_before = node_before.last_child().is_some_and(|c| c.node_type() == parent.node_type());
        let inner = if nested_before {
            let t = node_before.last_child().unwrap().last_child().unwrap().node_type();
            Fragment::from_node(Node::new(t, Attrs::defaults(t), Fragment::empty(), Vec::new()))
        } else {
            Fragment::empty()
        };
        let list = Node::new(parent.node_type(), Attrs::defaults(parent.node_type()), inner, Vec::new());
        let item = Node::new(node_before.node_type(), Attrs::defaults(node_before.node_type()), Fragment::from_node(list), Vec::new());
        let open = if nested_before { 3 } else { 1 };
        let slice = Slice::new(Fragment::from_node(item), open, 0);
        let (before, after) = (range.start(), range.end());
        tr.step(Step::ReplaceAround { from: before - open, to: after, gap_from: before, gap_to: after, slice, insert: 1, structure: true });
    }
    true
}

/// TipTap's `splitListItem`.
pub fn split_list_item(tr: &mut Transaction, orig_stored: Option<&Vec<Mark>>) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let (rfrom, rto) = (sel.rfrom(&doc), sel.rto(&doc));
    if sel.node(&doc).is_some_and(|n| n.is_block()) || rfrom.depth < 2 || !rfrom.same_parent(&rto) {
        return false;
    }
    let d = rfrom.depth;
    let grand_parent = rfrom.node(d - 1).clone();
    if grand_parent.node_type() != NodeType::ListItem {
        return false;
    }
    if rfrom.parent().content().size() == 0 && rfrom.node(d - 1).child_count() == rfrom.index_after(d - 1) {
        if d == 2 || rfrom.node(d - 3).node_type() != NodeType::ListItem || rfrom.index(d - 2) != rfrom.node(d - 2).child_count() - 1 {
            return false;
        }
        let mut wrap = Fragment::empty();
        let depth_before = if rfrom.index(d - 1) > 0 {
            1
        } else if rfrom.index(d - 2) > 0 {
            2
        } else {
            3
        };
        let mut dd = d - depth_before;
        loop {
            wrap = Fragment::from_node(rfrom.node(dd).copy(wrap));
            if dd == d - 3 {
                break;
            }
            dd -= 1;
        }
        let depth_after = if rfrom.index_after(d - 1) < rfrom.node(d - 2).child_count() {
            1
        } else if rfrom.index_after(d - 2) < rfrom.node(d - 3).child_count() {
            2
        } else {
            3
        };
        let next_attrs = rfrom.parent().attrs().clone();
        let next_type = NodeType::ListItem.content_match().default_type();
        let next = next_type.and_then(|t| Node::create_and_fill_with(t, next_attrs.for_type(t), Fragment::empty()));
        let item = Node::create_and_fill_with(
            NodeType::ListItem,
            Attrs::defaults(NodeType::ListItem),
            next.map(Fragment::from_node).unwrap_or_default(),
        );
        wrap = wrap.append(&item.map(Fragment::from_node).unwrap_or_default());
        let start = rfrom.before(d - (depth_before - 1));
        let end = rfrom.after(d - depth_after);
        tr.replace(start, end, Slice::new(wrap, 4 - depth_before, 0));
        let mut sel_pos: Option<usize> = None;
        let size = tr.doc.content().size();
        tr.doc.nodes_between(start, size, &mut |n, pos, _, _| {
            if sel_pos.is_some() {
                return false;
            }
            if n.is_textblock() && n.content().size() == 0 {
                sel_pos = Some(pos + 1);
            }
            true
        });
        if let Some(p) = sel_pos {
            let s = Selection::near(&tr.doc.resolve(p), 1);
            tr.set_selection(s);
        }
        return true;
    }
    let next_type = if rto.pos == rfrom.end(d) { grand_parent.content_match_at(0).default_type() } else { None };
    let new_type_attrs = grand_parent.attrs().clone();
    let new_next_attrs = rfrom.parent().attrs().clone();
    let splits_at_start = rfrom.parent_offset == 0 && rfrom.index(d - 1) == 0;
    let item_start = rfrom.before(d - 1);
    tr.delete(rfrom.pos, rto.pos);
    let trailing = if splits_at_start { grand_parent.attrs().clone() } else { new_type_attrs.clone() };
    let mut types: Vec<Option<(NodeType, Attrs)>> = vec![Some((NodeType::ListItem, trailing))];
    if let Some(nt) = next_type {
        types.push(Some((nt, new_next_attrs.for_type(nt))));
    }
    if !can_split(&tr.doc, rfrom.pos, 2, None) {
        return false;
    }
    let marks = marks_to_keep(&doc, &sel, orig_stored);
    tr.split(rfrom.pos, 2, Some(&types));
    if splits_at_start {
        tr.set_node_markup(item_start, None, new_type_attrs, None);
    }
    if let Some(m) = marks {
        tr.ensure_marks(splittable(&m));
    }
    true
}

// ---------------------------------------------------------------------------------------------
// TipTap commands

/// TipTap's `clearNodes`.
pub fn clear_nodes(tr: &mut Transaction) -> bool {
    let sel = tr.selection();
    let doc0 = tr.doc.clone();
    let (from, to) = (sel.from(&doc0), sel.to(&doc0));
    let start_maps = tr.mapping.maps.len();
    let depth_mapping = tr.mapping.slice(start_maps);
    let mut max_sweeps = 1;
    {
        let doc = tr.doc.clone();
        doc.nodes_between(depth_mapping.map(from, 1), depth_mapping.map(to, 1), &mut |_, pos, _, _| {
            max_sweeps = max_sweeps.max(doc.resolve(pos).depth + 1);
            true
        });
    }
    for _ in 0..max_sweeps {
        let doc_before = tr.doc.clone();
        let sweep_maps = tr.mapping.maps.len();
        let range_mapping = tr.mapping.slice(start_maps);
        let mapped_from = range_mapping.map(from, 1);
        let mapped_to = range_mapping.map(to, 1);
        let mut visits: Vec<(Node, usize)> = Vec::new();
        doc_before.nodes_between(mapped_from, mapped_to, &mut |node, pos, _, _| {
            if !node.is_text() {
                visits.push((node.clone(), pos));
            }
            true
        });
        for (node, pos) in visits {
            let sweep_mapping = tr.mapping.slice(sweep_maps);
            let rmf = tr.doc.resolve(sweep_mapping.map(pos, 1));
            let rmt = tr.doc.resolve(sweep_mapping.map(pos + node.node_size(), 1));
            let Some(node_range) = rmf.block_range(Some(&rmt), None) else { continue };
            let target = lift_target(&node_range);
            if node.is_textblock() {
                let default_type = rmf.parent().content_match_at(rmf.index_here()).default_type();
                let target_node = tr.doc.node_at(node_range.start());
                if let (Some(dt), Some(tn)) = (default_type, target_node) {
                    if !AttrsArg::null().has_markup(&tn, dt) && dt.valid_content(tn.content()) {
                        tr.set_node_markup(node_range.start(), Some(dt), Attrs::defaults(dt), None);
                    }
                }
            }
            if let Some(t) = target {
                tr.lift(&node_range, t);
            }
        }
        if tr.doc == doc_before {
            break;
        }
    }
    true
}

/// TipTap's `deleteCurrentNode`.
pub fn delete_current_node(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let ranchor = tr.selection().ranchor(&doc);
    let current = ranchor.parent().clone();
    if current.content().size() > 0 {
        return false;
    }
    let mut depth = ranchor.depth;
    while depth > 0 {
        if ranchor.node(depth).node_type() == current.node_type() {
            tr.delete(ranchor.before(depth), ranchor.after(depth));
            return true;
        }
        depth -= 1;
    }
    false
}

/// TipTap's `splitBlock({ keepMarks: true })`.
pub fn split_block(tr: &mut Transaction, orig_stored: Option<&Vec<Mark>>) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let (rfrom, rto) = (sel.rfrom(&doc), sel.rto(&doc));
    let new_attrs = rfrom.parent().attrs().clone();
    let keep = marks_to_keep(&doc, &sel, orig_stored);
    if let Some(node) = sel.node(&doc) {
        if node.is_block() {
            if rfrom.parent_offset == 0 || !can_split(&doc, rfrom.pos, 1, None) {
                return false;
            }
            if let Some(m) = &keep {
                tr.ensure_marks(splittable(m));
            }
            tr.split(rfrom.pos, 1, None);
            return true;
        }
    }
    if !rfrom.parent().is_block() {
        return false;
    }
    let at_end = rto.parent_offset == rto.parent().content().size();
    let deflt = if rfrom.depth == 0 {
        None
    } else {
        default_block_at(rfrom.node(rfrom.depth - 1).content_match_at(rfrom.index_after(rfrom.depth - 1)))
    };
    let mut types: Option<Vec<Option<(NodeType, Attrs)>>> = match (at_end, deflt) {
        (true, Some(d)) => Some(vec![Some((d, new_attrs.for_type(d)))]),
        _ => None,
    };
    let will_delete = sel.is_text() && !sel.empty(&doc);
    let (split_doc, split_pos) = if will_delete {
        let mut t2 = crate::state::EditorState { doc: doc.clone(), selection: sel.clone(), stored_marks: None }.tr(0);
        t2.delete_selection();
        let p = t2.mapping.map(rfrom.pos, 1);
        (t2.doc.clone(), p)
    } else {
        (doc.clone(), rfrom.pos)
    };
    let mut can = can_split(&split_doc, split_pos, 1, types.as_deref());
    if types.is_none() && !can {
        let alt: Option<Vec<Option<(NodeType, Attrs)>>> = deflt.map(|d| vec![Some((d, Attrs::defaults(d)))]);
        if can_split(&split_doc, split_pos, 1, alt.as_deref()) {
            can = true;
            types = deflt.map(|d| vec![Some((d, new_attrs.for_type(d)))]);
        }
    }
    if can {
        let map_from = tr.steps.len();
        if sel.is_text() {
            tr.delete_selection();
        }
        let p = tr.mapping.slice(map_from).map(rfrom.pos, 1);
        tr.split(p, 1, types.as_deref());
        if let Some(d) = deflt {
            if !at_end && rfrom.parent_offset == 0 && rfrom.parent().node_type() != d {
                let first = tr.mapping.slice(map_from).map(rfrom.before(rfrom.depth), 1);
                let rfirst = tr.doc.resolve(first);
                if rfrom.node(rfrom.depth - 1).can_replace_with(rfirst.index_here(), rfirst.index_here() + 1, d, None) {
                    let p = tr.mapping.slice(map_from).map(rfrom.before(rfrom.depth), 1);
                    tr.set_node_markup(p, Some(d), Attrs::defaults(d), None);
                }
            }
        }
    }
    if let Some(m) = &keep {
        tr.ensure_marks(splittable(m));
    }
    can
}

/// TipTap's `setMark`.
pub fn set_mark(tr: &mut Transaction, mark: Mark) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let kind = mark.kind;
    if sel.empty(&doc) {
        tr.add_stored_mark(mark.clone());
    } else {
        let (from, to) = (sel.from(&doc), sel.to(&doc));
        let mut ops: Vec<(usize, usize, Mark)> = Vec::new();
        doc.nodes_between(from, to, &mut |node, pos, _, _| {
            let tf = pos.max(from);
            let tt = (pos + node.node_size()).min(to);
            let has = node.marks().iter().any(|m| m.kind == kind);
            if has {
                for m in node.marks() {
                    if m.kind == kind {
                        ops.push((tf, tt, merge_mark_attrs(m, &mark)));
                    }
                }
            } else {
                ops.push((tf, tt, mark.clone()));
            }
            true
        });
        for (f, t, m) in ops {
            tr.add_mark(f, t, m);
        }
    }
    can_set_mark(tr, kind)
}

fn merge_mark_attrs(old: &Mark, new: &Mark) -> Mark {
    match (old.link_attrs(), new.link_attrs()) {
        (Some(o), Some(n)) => {
            let mut a = o.clone();
            a.href = n.href.clone();
            Mark::link(a)
        }
        _ => new.clone(),
    }
}

fn can_set_mark(tr: &Transaction, kind: MarkType) -> bool {
    let doc = &tr.doc;
    let sel = tr.selection();
    if let Some(c) = sel.cursor_pos() {
        let rc = doc.resolve(c);
        let current = match tr.stored_marks() {
            Some(m) => m.clone(),
            None => rc.marks(),
        };
        return rc.parent().node_type().allows_mark_type(kind)
            && (mark_type_in_set(kind, &current).is_some() || !current.iter().any(|m| m.kind.excludes(kind)));
    }
    let (from, to) = (sel.from(doc), sel.to(doc));
    let mut ok = false;
    doc.nodes_between(from, to, &mut |node, _, parent, _| {
        if ok {
            return false;
        }
        if node.is_inline() {
            let parent_allows = parent.is_none_or(|p| p.node_type().allows_mark_type(kind));
            let marks_allow = mark_type_in_set(kind, node.marks()).is_some() || !node.marks().iter().any(|m| m.kind.excludes(kind));
            ok = parent_allows && marks_allow;
        }
        !ok
    });
    ok
}

/// TipTap's `unsetMark`.
pub fn unset_mark(tr: &mut Transaction, kind: MarkType) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    tr.remove_mark(sel.from(&doc), sel.to(&doc), Some(kind));
    tr.remove_stored_mark(kind);
    true
}

/// TipTap's `toggleMark`.
pub fn toggle_mark(tr: &mut Transaction, mark: Mark) -> bool {
    let active = is_mark_active(&tr.doc, &tr.selection(), tr.stored_marks(), mark.kind);
    if active {
        unset_mark(tr, mark.kind)
    } else {
        set_mark(tr, mark)
    }
}

/// TipTap's `setNode`.
pub fn set_node(tr: &mut Transaction, t: NodeType, attrs: impl Fn(AttrsArg) -> AttrsArg) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let base = if sel.ranchor(&doc).same_parent(&sel.rhead(&doc)) { AttrsArg::of_node(sel.ranchor(&doc).parent()) } else { AttrsArg::empty() };
    let arg = attrs(base);
    if !t.is_textblock() {
        return false;
    }
    let can_set = {
        let mut probe = tr.clone();
        set_block_type(&mut probe, t, &arg, false)
    };
    let first = if can_set { true } else { clear_nodes(tr) };
    let second = set_block_type(tr, t, &arg, true);
    first && second
}

/// TipTap's `toggleNode(type, toggleType, attrs)`.
pub fn toggle_node(tr: &mut Transaction, t: NodeType, toggle: NodeType, attrs: impl Fn(AttrsArg) -> AttrsArg, active_pred: Option<&dyn Fn(&Node) -> bool>) -> bool {
    let active = is_node_active(&tr.doc, &tr.selection(), Some(t), active_pred);
    if active {
        set_node(tr, toggle, |a| a)
    } else {
        set_node(tr, t, attrs)
    }
}

/// TipTap's `lift(type)`: lifts only when `type` is active.
pub fn lift_type(tr: &mut Transaction, t: NodeType) -> bool {
    if !is_node_active(&tr.doc, &tr.selection(), Some(t), None) {
        return false;
    }
    lift(tr)
}

/// TipTap's `toggleWrap`.
pub fn toggle_wrap(tr: &mut Transaction, t: NodeType) -> bool {
    if is_node_active(&tr.doc, &tr.selection(), Some(t), None) {
        lift_type(tr, t)
    } else {
        wrap_in(tr, t, Attrs::defaults(t))
    }
}

fn join_list_backwards(tr: &mut Transaction, list_type: NodeType) -> bool {
    let doc = tr.doc.clone();
    let Some(list) = find_parent_node(&doc, &tr.selection(), |n| n.node_type() == list_type) else { return true };
    let r = doc.resolve(list.pos.saturating_sub(1));
    if list.depth > r.depth + 1 {
        return true;
    }
    let before = r.before(list.depth);
    let node_before = doc.node_at(before);
    let can = node_before.as_ref().is_some_and(|n| n.node_type() == list.node.node_type()) && can_join(&doc, list.pos);
    if !can {
        return true;
    }
    let norm = |t: &Option<String>| match t.as_deref() {
        None | Some("") | Some("1") => None,
        Some(x) => Some(x.to_string()),
    };
    if norm(&list.node.attrs().list_type) != norm(&node_before.unwrap().attrs().list_type) {
        return true;
    }
    tr.join(list.pos, 1);
    true
}

fn join_list_forwards(tr: &mut Transaction, list_type: NodeType) -> bool {
    let doc = tr.doc.clone();
    let Some(list) = find_parent_node(&doc, &tr.selection(), |n| n.node_type() == list_type) else { return true };
    let r = doc.resolve(list.start);
    if list.depth > r.depth {
        return true;
    }
    let after = r.after(list.depth);
    let node_after = doc.node_at(after);
    let can = node_after.as_ref().is_some_and(|n| n.node_type() == list.node.node_type()) && can_join(&doc, after);
    if !can {
        return true;
    }
    let norm = |t: &Option<String>| match t.as_deref() {
        None | Some("") | Some("1") => None,
        Some(x) => Some(x.to_string()),
    };
    if norm(&list.node.attrs().list_type) != norm(&node_after.unwrap().attrs().list_type) {
        return true;
    }
    tr.join(after, 1);
    true
}

/// TipTap's `toggleList(listType, 'listItem', keepMarks = false)`.
pub fn toggle_list(tr: &mut Transaction, list_type: NodeType) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let Some(range) = sel.rfrom(&doc).block_range(Some(&sel.rto(&doc)), None) else { return false };
    let parent_list = find_parent_node(&doc, &sel, |n| n.node_type().is_list());
    let is_all = sel.from(&doc) == 0 && sel.to(&doc) == doc.content().size();
    let sole = if doc.child_count() == 1 { Some(doc.child(0).clone()) } else { None };
    let all_selection_list = if is_all && sole.as_ref().is_some_and(|n| n.node_type().is_list()) {
        Some(ParentNode { pos: 0, start: 1, depth: 0, node: sole.unwrap() })
    } else {
        None
    };
    let inside_existing = parent_list.as_ref().is_some_and(|p| range.depth >= 1 && range.depth as isize - p.depth as isize <= 1);
    let has_whole = all_selection_list.is_some();
    let current = parent_list.clone().or(all_selection_list);
    if inside_existing || has_whole {
        if let Some(cur) = current {
            if cur.node.node_type() == list_type {
                if is_all && has_whole {
                    let list = tr.doc.first_child().cloned();
                    let ok1 = if let Some(list) = list {
                        let s = Selection::between(&tr.doc.clone(), 1, list.node_size() - 1, None);
                        tr.set_selection(s);
                        true
                    } else {
                        false
                    };
                    let ok2 = lift_list_item(tr, true);
                    return ok1 && ok2;
                }
                return lift_list_item(tr, true);
            }
            if cur.node.node_type().is_list() && list_type.valid_content(cur.node.content()) {
                tr.set_node_markup(cur.pos, Some(list_type), cur.node.attrs().clone(), None);
                let a = join_list_backwards(tr, list_type);
                let b = join_list_forwards(tr, list_type);
                return a && b;
            }
        }
    }
    let can_wrap = {
        let mut probe = tr.clone();
        wrap_in_list(&mut probe, list_type, Attrs::defaults(list_type), false)
    };
    let first = if can_wrap { true } else { clear_nodes(tr) };
    let second = wrap_in_list(tr, list_type, Attrs::defaults(list_type), true);
    let third = join_list_backwards(tr, list_type);
    let fourth = join_list_forwards(tr, list_type);
    first && second && third && fourth
}

/// TipTap's `setHardBreak` (`first([exitCode, insert hardBreak])`).
pub fn set_hard_break(tr: &mut Transaction, orig_stored: Option<&Vec<Mark>>) -> bool {
    if exit_code(tr) {
        return true;
    }
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let marks = marks_to_keep(&doc, &sel, orig_stored);
    let (from, to) = (sel.from(&doc), sel.to(&doc));
    let map_from = tr.steps.len();
    tr.replace_with(from, to, Fragment::from_node(Node::leaf(NodeType::HardBreak)));
    selection_to_insertion_end(tr, map_from, -1);
    if let Some(m) = marks {
        tr.ensure_marks(splittable(&m));
    }
    true
}

/// TipTap's `selectionToInsertionEnd(tr, startLen, bias)`.
pub fn selection_to_insertion_end(tr: &mut Transaction, start_len: usize, bias: i32) {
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
        let s = Selection::near(&tr.doc.resolve(end), bias);
        tr.set_selection(s);
    }
}

/// TipTap's `updateAttributes(type, { textAlign })` for paragraph or heading.
pub fn update_text_align(tr: &mut Transaction, t: NodeType, align: Option<&str>) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let (from, to) = (sel.from(&doc), sel.to(&doc));
    let empty = from == to;
    let mut can = false;
    let mut last: Option<(usize, Node)> = None;
    let mut updates: Vec<(usize, Node)> = Vec::new();
    doc.nodes_between(from, to, &mut |node, pos, _, _| {
        if empty {
            if node.node_type() == t {
                can = true;
                last = Some((pos, node.clone()));
            }
        } else {
            if pos < from && node.node_type() == t {
                can = true;
                last = Some((pos, node.clone()));
            }
            if pos >= from && pos <= to && node.node_type() == t {
                can = true;
                updates.push((pos, node.clone()));
            }
        }
        true
    });
    for (pos, node) in updates {
        let mut a = node.attrs().clone();
        a.text_align = align.map(str::to_string);
        tr.set_node_markup(pos, None, a, None);
    }
    if let Some((pos, node)) = last {
        let mut a = node.attrs().clone();
        a.text_align = align.map(str::to_string);
        tr.set_node_markup(pos, None, a, None);
    }
    can
}

/// TipTap's `setTextAlign(alignment)`.
pub fn set_text_align(tr: &mut Transaction, align: &str) -> bool {
    if !["left", "center", "right", "justify"].contains(&align) {
        return false;
    }
    let a = update_text_align(tr, NodeType::Heading, Some(align));
    let b = update_text_align(tr, NodeType::Paragraph, Some(align));
    a || b
}

/// TipTap's `joinItemForward` / `joinItemBackward`.
pub fn join_item(tr: &mut Transaction, dir: i32) -> bool {
    let doc = tr.doc.clone();
    let from = tr.selection().from(&doc);
    let Some(point) = join_point(&doc, from, dir) else { return false };
    let rp = doc.resolve(point);
    if rp.node_before().is_none() || rp.node_after().is_none() {
        return false;
    }
    if point < 2 {
        return false;
    }
    let mut probe = tr.clone();
    let failed_before = probe.failed.is_some();
    probe.join(point, 2);
    if !failed_before && probe.failed.is_some() {
        return false;
    }
    *tr = probe;
    true
}

/// TipTap's `getPreviousBlockSibling`.
pub fn previous_block_sibling(rpos: &ResolvedPos) -> Option<Node> {
    if rpos.depth == 0 {
        return None;
    }
    let parent_depth = rpos.depth - 1;
    let index = rpos.index(parent_depth);
    if index == 0 {
        return None;
    }
    Some(rpos.node(parent_depth).child(index - 1).clone())
}

/// TipTap's `TextStyle.removeEmptyTextStyle`.
pub fn remove_empty_text_style(tr: &mut Transaction) -> bool {
    let doc = tr.doc.clone();
    let sel = tr.selection();
    let mut ranges = Vec::new();
    doc.nodes_between(sel.from(&doc), sel.to(&doc), &mut |node, pos, _, _| {
        if !node.is_inline() {
            return true;
        }
        let has_value = node.marks().iter().any(|m| m.kind == MarkType::TextStyle && m.color_attr().is_some_and(|c| !c.is_empty()));
        if !has_value {
            ranges.push((pos, pos + node.node_size()));
        }
        true
    });
    for (f, t) in ranges {
        tr.remove_mark(f, t, Some(MarkType::TextStyle));
    }
    true
}
