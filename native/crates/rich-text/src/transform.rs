//! Document transforms, a port of prosemirror-transform: step maps and mapping, replace and
//! replace-around steps, mark steps, the replace "Fitter", and the structure helpers (lift,
//! wrap, split, join, setBlockType, …).

use crate::model::{Attrs, Fragment, Mark, Node, NodeRange, ResolvedPos, Slice};
use crate::schema::{ContentMatch, MarkType, NodeType};

// ---------------------------------------------------------------------------------------------
// Mapping

const DEL_BEFORE: u8 = 1;
const DEL_AFTER: u8 = 2;
const DEL_ACROSS: u8 = 4;
const DEL_SIDE: u8 = 8;

#[derive(Clone, Copy, Debug)]
pub struct MapResult {
    pub pos: usize,
    del_info: u8,
}

impl MapResult {
    pub fn deleted(&self) -> bool {
        self.del_info & DEL_SIDE != 0
    }
    pub fn deleted_before(&self) -> bool {
        self.del_info & (DEL_BEFORE | DEL_ACROSS) != 0
    }
    pub fn deleted_after(&self) -> bool {
        self.del_info & (DEL_AFTER | DEL_ACROSS) != 0
    }
    pub fn deleted_across(&self) -> bool {
        self.del_info & DEL_ACROSS != 0
    }
}

/// `StepMap`: `(start, old_size, new_size)` ranges.
#[derive(Clone, Debug, Default)]
pub struct StepMap {
    pub ranges: Vec<(usize, usize, usize)>,
}

impl StepMap {
    pub fn map_result(&self, pos: usize, assoc: i32) -> MapResult {
        let mut diff: isize = 0;
        for &(start, old_size, new_size) in &self.ranges {
            if start > pos {
                break;
            }
            let end = start + old_size;
            if pos <= end {
                let side = if old_size == 0 {
                    assoc
                } else if pos == start {
                    -1
                } else if pos == end {
                    1
                } else {
                    assoc
                };
                let result = (start as isize + diff + if side < 0 { 0 } else { new_size as isize }) as usize;
                let mut del = if pos == start {
                    DEL_AFTER
                } else if pos == end {
                    DEL_BEFORE
                } else {
                    DEL_ACROSS
                };
                if if assoc < 0 { pos != start } else { pos != end } {
                    del |= DEL_SIDE;
                }
                return MapResult { pos: result, del_info: del };
            }
            diff += new_size as isize - old_size as isize;
        }
        MapResult { pos: (pos as isize + diff) as usize, del_info: 0 }
    }

    pub fn map(&self, pos: usize, assoc: i32) -> usize {
        self.map_result(pos, assoc).pos
    }

    /// Calls `f(old_start, old_end, new_start, new_end)` for each changed range.
    pub fn for_each(&self, mut f: impl FnMut(usize, usize, usize, usize)) {
        let mut diff: isize = 0;
        for &(start, old_size, new_size) in &self.ranges {
            let new_start = (start as isize + diff) as usize;
            f(start, start + old_size, new_start, new_start + new_size);
            diff += new_size as isize - old_size as isize;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Mapping {
    pub maps: Vec<StepMap>,
}

impl Mapping {
    pub fn map(&self, pos: usize, assoc: i32) -> usize {
        self.maps.iter().fold(pos, |p, m| m.map(p, assoc))
    }
    pub fn map_result(&self, mut pos: usize, assoc: i32) -> MapResult {
        let mut del = 0;
        for m in &self.maps {
            let r = m.map_result(pos, assoc);
            if r.del_info != 0 {
                del |= r.del_info;
            }
            pos = r.pos;
        }
        MapResult { pos, del_info: del }
    }
    pub fn slice(&self, from: usize) -> Mapping {
        Mapping { maps: self.maps[from.min(self.maps.len())..].to_vec() }
    }
}

// ---------------------------------------------------------------------------------------------
// Steps

#[derive(Clone, Debug)]
pub enum Step {
    Replace { from: usize, to: usize, slice: Slice, structure: bool },
    ReplaceAround { from: usize, to: usize, gap_from: usize, gap_to: usize, slice: Slice, insert: usize, structure: bool },
    AddMark { from: usize, to: usize, mark: Mark },
    RemoveMark { from: usize, to: usize, mark: Mark },
}

#[derive(Debug)]
pub struct StepError(pub String);

fn content_between(doc: &Node, from: usize, to: usize) -> bool {
    let rfrom = doc.resolve(from);
    let mut dist = to as isize - from as isize;
    let mut depth = rfrom.depth;
    while dist > 0 && depth > 0 && rfrom.index_after(depth) == rfrom.node(depth).child_count() {
        depth -= 1;
        dist -= 1;
    }
    if dist > 0 {
        let mut next = rfrom.node(depth).maybe_child(rfrom.index_after(depth)).cloned();
        while dist > 0 {
            match next {
                None => return true,
                Some(n) if n.is_leaf() => return true,
                Some(n) => next = n.first_child().cloned(),
            }
            dist -= 1;
        }
    }
    false
}

fn map_fragment(fragment: &Fragment, f: &dyn Fn(&Node, &Node) -> Node, parent: &Node) -> Fragment {
    let mut mapped = Vec::new();
    for child in fragment.nodes() {
        let mut child = child.clone();
        if child.content().size() > 0 {
            child = child.copy(map_fragment(child.content(), f, &child));
        }
        if child.is_inline() {
            child = f(&child, parent);
        }
        mapped.push(child);
    }
    Fragment::from_vec(mapped)
}

impl Step {
    pub fn apply(&self, doc: &Node) -> Result<Node, StepError> {
        let fail = |e: crate::model::ReplaceError| StepError(e.0);
        match self {
            Step::Replace { from, to, slice, structure } => {
                if *structure && content_between(doc, *from, *to) {
                    return Err(StepError("Structure replace would overwrite content".into()));
                }
                doc.replace(*from, *to, slice).map_err(fail)
            }
            Step::ReplaceAround { from, to, gap_from, gap_to, slice, insert, structure } => {
                if *structure && (content_between(doc, *from, *gap_from) || content_between(doc, *gap_to, *to)) {
                    return Err(StepError("Structure gap-replace would overwrite content".into()));
                }
                let gap = doc.slice(*gap_from, *gap_to, false);
                if gap.open_start > 0 || gap.open_end > 0 {
                    return Err(StepError("Gap is not a flat range".into()));
                }
                let inserted = slice.insert_at(*insert, &gap.content).ok_or_else(|| StepError("Content does not fit in gap".into()))?;
                doc.replace(*from, *to, &inserted).map_err(fail)
            }
            Step::AddMark { from, to, mark } => {
                let old = doc.slice(*from, *to, false);
                let rfrom = doc.resolve(*from);
                let parent = rfrom.node(rfrom.shared_depth(*to)).clone();
                let m = mark.clone();
                let content = map_fragment(
                    &old.content,
                    &|node, parent| {
                        if !node.is_atom() || !parent.node_type().allows_mark_type(m.kind) {
                            return node.clone();
                        }
                        node.mark(m.add_to_set(node.marks()))
                    },
                    &parent,
                );
                doc.replace(*from, *to, &Slice::new(content, old.open_start, old.open_end)).map_err(fail)
            }
            Step::RemoveMark { from, to, mark } => {
                let old = doc.slice(*from, *to, false);
                let m = mark.clone();
                let content = map_fragment(&old.content, &|node, _| node.mark(m.remove_from_set(node.marks())), doc);
                doc.replace(*from, *to, &Slice::new(content, old.open_start, old.open_end)).map_err(fail)
            }
        }
    }

    /// `Step.invert(doc)`: the step that undoes this one, given the document it was applied to.
    pub fn invert(&self, doc: &Node) -> Step {
        match self {
            Step::Replace { from, to, slice, .. } => {
                Step::Replace { from: *from, to: from + slice.size(), slice: doc.slice(*from, *to, false), structure: false }
            }
            Step::ReplaceAround { from, to, gap_from, gap_to, slice, insert, structure } => {
                let gap = gap_to - gap_from;
                Step::ReplaceAround {
                    from: *from,
                    to: from + slice.size() + gap,
                    gap_from: from + insert,
                    gap_to: from + insert + gap,
                    slice: doc.slice(*from, *to, false).remove_between(gap_from - from, gap_to - from),
                    insert: gap_from - from,
                    structure: *structure,
                }
            }
            Step::AddMark { from, to, mark } => Step::RemoveMark { from: *from, to: *to, mark: mark.clone() },
            Step::RemoveMark { from, to, mark } => Step::AddMark { from: *from, to: *to, mark: mark.clone() },
        }
    }

    pub fn get_map(&self) -> StepMap {
        match self {
            Step::Replace { from, to, slice, .. } => StepMap { ranges: vec![(*from, to - from, slice.size())] },
            Step::ReplaceAround { from, to, gap_from, gap_to, slice, insert, .. } => StepMap {
                ranges: vec![(*from, gap_from - from, *insert), (*gap_to, to - gap_to, slice.size() - insert)],
            },
            _ => StepMap::default(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Transform

#[derive(Clone, Debug)]
pub struct Transform {
    pub doc: Node,
    pub steps: Vec<Step>,
    pub docs: Vec<Node>,
    pub mapping: Mapping,
    /// The first step that failed to apply (ProseMirror throws; this port skips the step and
    /// records the error so an editing command can never bring the editor down).
    pub failed: Option<String>,
}

impl Transform {
    pub fn new(doc: Node) -> Transform {
        Transform { doc, steps: Vec::new(), docs: Vec::new(), mapping: Mapping::default(), failed: None }
    }

    pub fn doc_changed(&self) -> bool {
        !self.steps.is_empty()
    }

    pub fn before(&self) -> &Node {
        self.docs.first().unwrap_or(&self.doc)
    }

    pub fn maybe_step(&mut self, step: Step) -> Result<(), StepError> {
        let doc = step.apply(&self.doc)?;
        self.docs.push(std::mem::replace(&mut self.doc, doc));
        self.mapping.maps.push(step.get_map());
        self.steps.push(step);
        Ok(())
    }

    pub fn step(&mut self, step: Step) {
        if let Err(e) = self.maybe_step(step) {
            if self.failed.is_none() {
                self.failed = Some(e.0);
            }
        }
    }

    pub fn replace(&mut self, from: usize, to: usize, slice: Slice) {
        if let Some(step) = replace_step(&self.doc, from, to, &slice) {
            self.step(step);
        }
    }

    pub fn replace_with(&mut self, from: usize, to: usize, content: Fragment) {
        self.replace(from, to, Slice::new(content, 0, 0));
    }

    pub fn delete(&mut self, from: usize, to: usize) {
        self.replace(from, to, Slice::empty());
    }

    pub fn insert(&mut self, pos: usize, content: Fragment) {
        self.replace_with(pos, pos, content);
    }

    /// `Transform.replaceRange`.
    pub fn replace_range(&mut self, from: usize, to: usize, slice: Slice) {
        if slice.size() == 0 {
            self.delete_range(from, to);
            return;
        }
        let rfrom = self.doc.resolve(from);
        let rto = self.doc.resolve(to);
        if fits_trivially(&rfrom, &rto, &slice) {
            self.step(Step::Replace { from, to, slice, structure: false });
            return;
        }
        let mut target_depths: Vec<isize> = covered_depths(&rfrom, &rto).into_iter().map(|d| d as isize).collect();
        if target_depths.last() == Some(&0) {
            target_depths.pop();
        }
        let mut preferred_target = -(rfrom.depth as isize + 1);
        target_depths.insert(0, preferred_target);
        let mut d = rfrom.depth;
        let mut pos = rfrom.pos as isize - 1;
        while d > 0 {
            let t = rfrom.node(d).node_type();
            if t.defining() || t.isolating() {
                break;
            }
            if target_depths.contains(&(d as isize)) {
                preferred_target = d as isize;
            } else if rfrom.before(d) as isize == pos {
                target_depths.insert(1, -(d as isize));
            }
            d -= 1;
            pos -= 1;
        }
        let preferred_target_index = target_depths.iter().position(|&t| t == preferred_target).unwrap();
        let mut left_nodes: Vec<Option<Node>> = Vec::new();
        let mut preferred_depth = slice.open_start;
        {
            let mut content = slice.content.clone();
            let mut i = 0;
            loop {
                // At the slice's deepest open level the current fragment may be empty (an
                // empty paragraph at the start of pasted text, for example). Keep the hole
                // in `left_nodes`, as ProseMirror's list of nullable nodes does, and skip
                // it below instead of forcing a node that isn't there.
                let node = content.first_child().cloned();
                left_nodes.push(node.clone());
                if i == slice.open_start {
                    break;
                }
                let Some(node) = node else { break };
                content = node.content().clone();
                i += 1;
            }
        }
        let mut dd = preferred_depth as isize - 1;
        while dd >= 0 {
            let Some(Some(left)) = left_nodes.get(dd as usize) else { break };
            let def = left.node_type().defining();
            let target_node = rfrom.node((preferred_target.unsigned_abs()) - 1);
            if def && !left.same_markup(target_node) {
                preferred_depth = dd as usize;
            } else if def || !left.node_type().is_textblock() {
                break;
            }
            dd -= 1;
        }
        let mut j = slice.open_start as isize;
        while j >= 0 {
            let open_depth = (j as usize + preferred_depth + 1) % (slice.open_start + 1);
            if let Some(Some(insert)) = left_nodes.get(open_depth) {
                for i in 0..target_depths.len() {
                    let mut target_depth = target_depths[(i + preferred_target_index) % target_depths.len()];
                    let mut expand = true;
                    if target_depth < 0 {
                        expand = false;
                        target_depth = -target_depth;
                    }
                    let td = target_depth as usize;
                    let parent = rfrom.node(td - 1);
                    let index = rfrom.index(td - 1);
                    if parent.can_replace_with(index, index, insert.node_type(), Some(insert.marks())) {
                        let new_slice = Slice::new(
                            close_fragment(&slice.content, 0, slice.open_start, open_depth, None),
                            open_depth,
                            slice.open_end,
                        );
                        let end = if expand { rto.after(td) } else { to };
                        self.replace(rfrom.before(td), end, new_slice);
                        return;
                    }
                }
            }
            j -= 1;
        }
        let start_steps = self.steps.len();
        let mut from = from;
        let mut to = to;
        for i in (0..target_depths.len()).rev() {
            self.replace(from, to, slice.clone());
            if self.steps.len() > start_steps {
                break;
            }
            let depth = target_depths[i];
            if depth < 0 {
                continue;
            }
            from = rfrom.before(depth as usize);
            to = rto.after(depth as usize);
        }
    }

    /// `Transform.replaceRangeWith`.
    pub fn replace_range_with(&mut self, mut from: usize, mut to: usize, node: Node) {
        if !node.is_inline() && from == to && self.doc.resolve(from).parent().content().size() > 0 {
            if let Some(point) = insert_point(&self.doc, from, node.node_type()) {
                from = point;
                to = point;
            }
        }
        self.replace_range(from, to, Slice::new(Fragment::from_node(node), 0, 0));
    }

    /// `Transform.deleteRange`.
    pub fn delete_range(&mut self, mut from: usize, mut to: usize) {
        let mut rfrom = self.doc.resolve(from);
        let mut rto = self.doc.resolve(to);
        if rfrom.parent().is_textblock()
            && rto.parent().is_textblock()
            && rfrom.start(rfrom.depth) != rto.start(rto.depth)
            && rfrom.parent_offset == 0
            && rto.parent_offset == 0
        {
            let mut d = rfrom.depth;
            while d > 0 && from == rfrom.start(d) {
                from = rfrom.before(d);
                d -= 1;
            }
            let mut d = rto.depth;
            while d > 0 && to == rto.start(d) {
                to = rto.before(d);
                d -= 1;
            }
            rfrom = self.doc.resolve(from);
            rto = self.doc.resolve(to);
        }
        let covered = covered_depths(&rfrom, &rto);
        for (i, &depth) in covered.iter().enumerate() {
            let last = i == covered.len() - 1;
            if (last && depth == 0) || rfrom.node(depth).node_type().content_match().valid_end() {
                self.delete(rfrom.start(depth), rto.end(depth));
                return;
            }
            if depth > 0
                && (last
                    || rfrom.node(depth - 1).can_replace(rfrom.index(depth - 1), rto.index_after(depth - 1), &Fragment::empty(), 0, None))
            {
                self.delete(rfrom.before(depth), rto.after(depth));
                return;
            }
        }
        let mut d = 1;
        while d <= rfrom.depth && d <= rto.depth {
            if from - rfrom.start(d) == rfrom.depth - d
                && to > rfrom.end(d)
                && rto.end(d) - to != rto.depth - d
                && rfrom.start(d - 1) == rto.start(d - 1)
                && rfrom.node(d - 1).can_replace(rfrom.index(d - 1), rto.index(d - 1), &Fragment::empty(), 0, None)
            {
                self.delete(rfrom.before(d), to);
                return;
            }
            d += 1;
        }
        self.delete(from, to);
    }

    /// `Transform.lift`.
    pub fn lift(&mut self, range: &NodeRange, target: usize) {
        let (rfrom, rto, depth) = (&range.from, &range.to, range.depth);
        let gap_start = rfrom.before(depth + 1);
        let gap_end = rto.after(depth + 1);
        let mut start = gap_start;
        let mut end = gap_end;
        let mut before = Fragment::empty();
        let mut open_start = 0;
        let mut splitting = false;
        let mut d = depth;
        while d > target {
            if splitting || rfrom.index(d) > 0 {
                splitting = true;
                before = Fragment::from_node(rfrom.node(d).copy(before));
                open_start += 1;
            } else {
                start -= 1;
            }
            d -= 1;
        }
        let mut after = Fragment::empty();
        let mut open_end = 0;
        let mut splitting = false;
        let mut d = depth;
        while d > target {
            if splitting || rto.after(d + 1) < rto.end(d) {
                splitting = true;
                after = Fragment::from_node(rto.node(d).copy(after));
                open_end += 1;
            } else {
                end += 1;
            }
            d -= 1;
        }
        let insert = before.size() - open_start;
        self.step(Step::ReplaceAround {
            from: start,
            to: end,
            gap_from: gap_start,
            gap_to: gap_end,
            slice: Slice::new(before.append(&after), open_start, open_end),
            insert,
            structure: true,
        });
    }

    /// `Transform.wrap`.
    pub fn wrap(&mut self, range: &NodeRange, wrappers: &[(NodeType, Attrs)]) {
        let mut content = Fragment::empty();
        for (t, attrs) in wrappers.iter().rev() {
            content = Fragment::from_node(Node::new(*t, attrs.clone(), content, Vec::new()));
        }
        let start = range.start();
        let end = range.end();
        self.step(Step::ReplaceAround {
            from: start,
            to: end,
            gap_from: start,
            gap_to: end,
            slice: Slice::new(content, 0, 0),
            insert: wrappers.len(),
            structure: true,
        });
    }

    /// `Transform.setBlockType`.
    pub fn set_block_type(&mut self, from: usize, to: usize, t: NodeType, attrs: &dyn Fn(&Node) -> Attrs) {
        assert!(t.is_textblock());
        let map_from = self.steps.len();
        let mut targets: Vec<(Node, usize)> = Vec::new();
        self.doc.nodes_between(from, to, &mut |node, pos, _, _| {
            if node.is_textblock() {
                targets.push((node.clone(), pos));
                return false;
            }
            true
        });
        for (node, pos) in targets {
            let attrs_here = attrs(&node).for_type(t);
            let mapped = self.mapping.slice(map_from).map(pos, 1);
            if node.has_markup(t, &attrs_here, &[]) || !can_change_type(&self.doc, mapped, t) {
                continue;
            }
            let pre = t.whitespace_pre();
            let support_linebreak = t.content_match().match_type(NodeType::HardBreak).is_some();
            let convert_newlines = if pre && !support_linebreak {
                Some(false)
            } else if !pre && support_linebreak {
                Some(true)
            } else {
                None
            };
            if convert_newlines == Some(false) {
                self.replace_linebreaks(&node, pos, map_from);
            }
            let p = self.mapping.slice(map_from).map(pos, 1);
            self.clear_incompatible(p, t, None, convert_newlines.is_none());
            let mapping = self.mapping.slice(map_from);
            let start = mapping.map(pos, 1);
            let end = mapping.map(pos + node.node_size(), 1);
            self.step(Step::ReplaceAround {
                from: start,
                to: end,
                gap_from: start + 1,
                gap_to: end - 1,
                slice: Slice::new(Fragment::from_node(Node::new(t, attrs_here, Fragment::empty(), node.marks().to_vec())), 0, 0),
                insert: 1,
                structure: true,
            });
            if convert_newlines == Some(true) {
                self.replace_newlines(&node, pos, map_from);
            }
        }
    }

    fn replace_newlines(&mut self, node: &Node, pos: usize, map_from: usize) {
        let mut offsets = Vec::new();
        node.content().for_each(&mut |child, offset, _| {
            if child.is_text() {
                for (i, c) in child.text_str().char_indices() {
                    if c == '\n' || c == '\r' {
                        offsets.push(offset + i);
                    }
                }
            }
        });
        for off in offsets {
            let start = self.mapping.slice(map_from).map(pos + 1 + off, 1);
            self.replace_with(start, start + 1, Fragment::from_node(Node::leaf(NodeType::HardBreak)));
        }
    }

    fn replace_linebreaks(&mut self, node: &Node, pos: usize, map_from: usize) {
        let mut offsets = Vec::new();
        node.content().for_each(&mut |child, offset, _| {
            if child.node_type() == NodeType::HardBreak {
                offsets.push(offset);
            }
        });
        for off in offsets {
            let start = self.mapping.slice(map_from).map(pos + 1 + off, 1);
            self.replace_with(start, start + 1, Fragment::from_node(Node::text("\n", Vec::new())));
        }
    }

    /// `Transform.setNodeMarkup`.
    pub fn set_node_markup(&mut self, pos: usize, t: Option<NodeType>, attrs: Attrs, marks: Option<Vec<Mark>>) {
        let node = self.doc.node_at(pos).expect("No node at given position");
        let t = t.unwrap_or(node.node_type());
        let new_node = Node::new(t, attrs, Fragment::empty(), marks.unwrap_or_else(|| node.marks().to_vec()));
        if node.is_leaf() {
            self.replace_with(pos, pos + node.node_size(), Fragment::from_node(new_node));
            return;
        }
        self.step(Step::ReplaceAround {
            from: pos,
            to: pos + node.node_size(),
            gap_from: pos + 1,
            gap_to: pos + node.node_size() - 1,
            slice: Slice::new(Fragment::from_node(new_node), 0, 0),
            insert: 1,
            structure: true,
        });
    }

    /// `Transform.split`.
    pub fn split(&mut self, pos: usize, depth: usize, types_after: Option<&[Option<(NodeType, Attrs)>]>) {
        let rpos = self.doc.resolve(pos);
        let mut before = Fragment::empty();
        let mut after = Fragment::empty();
        let mut d = rpos.depth;
        let e = rpos.depth - depth;
        let mut i = depth as isize - 1;
        while d > e {
            before = Fragment::from_node(rpos.node(d).copy(before));
            let type_after = types_after.and_then(|t| t.get(i as usize).cloned().flatten());
            after = Fragment::from_node(match type_after {
                Some((t, a)) => Node::new(t, a, after, Vec::new()),
                None => rpos.node(d).copy(after),
            });
            d -= 1;
            i -= 1;
        }
        self.step(Step::Replace { from: pos, to: pos, slice: Slice::new(before.append(&after), depth, depth), structure: true });
    }

    /// `Transform.join`.
    pub fn join(&mut self, pos: usize, depth: usize) {
        let rbefore = self.doc.resolve(pos - depth);
        let before_type = rbefore.parent().node_type();
        let mut convert_newlines = None;
        if before_type.inline_content() {
            let pre = before_type.whitespace_pre();
            let support = before_type.content_match().match_type(NodeType::HardBreak).is_some();
            if pre && !support {
                convert_newlines = Some(false);
            } else if !pre && support {
                convert_newlines = Some(true);
            }
        }
        let map_from = self.steps.len();
        if convert_newlines == Some(false) {
            let rafter = self.doc.resolve(pos + depth);
            let node = rafter.parent().clone();
            let before = rafter.before(rafter.depth);
            self.replace_linebreaks(&node, before, map_from);
        }
        if before_type.inline_content() {
            let m = rbefore.parent().content_match_at(rbefore.index_here());
            self.clear_incompatible(pos + depth - 1, before_type, Some(m), convert_newlines.is_none());
        }
        let mapping = self.mapping.slice(map_from);
        let start = mapping.map(pos - depth, 1);
        let end = mapping.map(pos + depth, -1);
        self.step(Step::Replace { from: start, to: end, slice: Slice::empty(), structure: true });
        if convert_newlines == Some(true) {
            let rfull = self.doc.resolve(start);
            let node = rfull.parent().clone();
            let before = rfull.before(rfull.depth);
            let mf = self.steps.len();
            self.replace_newlines(&node, before, mf);
        }
    }

    /// `Transform.addMark`.
    pub fn add_mark(&mut self, from: usize, to: usize, mark: Mark) {
        let mut added: Vec<(usize, usize)> = Vec::new();
        self.doc.nodes_between(from, to, &mut |node, pos, parent, _| {
            if !node.is_inline() {
                return true;
            }
            if !mark.is_in_set(node.marks()) && parent.unwrap().node_type().allows_mark_type(mark.kind) {
                let start = pos.max(from);
                let end = (pos + node.node_size()).min(to);
                if let Some(last) = added.last_mut() {
                    if last.1 == start {
                        last.1 = end;
                        return true;
                    }
                }
                added.push((start, end));
            }
            true
        });
        for (f, t) in added {
            self.step(Step::AddMark { from: f, to: t, mark: mark.clone() });
        }
    }

    /// `Transform.removeMark` with a mark type (`None` removes every mark).
    pub fn remove_mark(&mut self, from: usize, to: usize, kind: Option<MarkType>) {
        self.remove_mark_impl(from, to, |marks| match kind {
            Some(k) => marks.iter().filter(|m| m.kind == k).cloned().collect(),
            None => marks.to_vec(),
        });
    }

    /// `Transform.removeMark` with a specific mark.
    pub fn remove_exact_mark(&mut self, from: usize, to: usize, mark: &Mark) {
        let m = mark.clone();
        self.remove_mark_impl(from, to, move |marks| if m.is_in_set(marks) { vec![m.clone()] } else { Vec::new() });
    }

    fn remove_mark_impl(&mut self, from: usize, to: usize, select: impl Fn(&[Mark]) -> Vec<Mark>) {
        struct Matched {
            style: Mark,
            from: usize,
            to: usize,
            step: usize,
        }
        let mut matched: Vec<Matched> = Vec::new();
        let mut step = 0;
        self.doc.nodes_between(from, to, &mut |node, pos, _, _| {
            if !node.is_inline() || !node.is_atom() {
                return true;
            }
            step += 1;
            let to_remove = select(node.marks());
            if !to_remove.is_empty() {
                let end = (pos + node.node_size()).min(to);
                for style in to_remove {
                    if let Some(found) = matched.iter_mut().rev().find(|m| m.step + 1 == step && m.style == style) {
                        found.to = end;
                        found.step = step;
                    } else {
                        matched.push(Matched { style, from: pos.max(from), to: end, step });
                    }
                }
            }
            true
        });
        for m in matched {
            self.step(Step::RemoveMark { from: m.from, to: m.to, mark: m.style });
        }
    }

    /// `Transform.clearIncompatible`.
    pub fn clear_incompatible(&mut self, pos: usize, parent_type: NodeType, m: Option<ContentMatch>, clear_newlines: bool) {
        let node = self.doc.node_at(pos).unwrap();
        let mut matcher = m.unwrap_or(parent_type.content_match());
        let mut repl_steps: Vec<Step> = Vec::new();
        let mut cur = pos + 1;
        for i in 0..node.child_count() {
            let child = node.child(i).clone();
            let end = cur + child.node_size();
            match matcher.match_type(child.node_type()) {
                None => repl_steps.push(Step::Replace { from: cur, to: end, slice: Slice::empty(), structure: false }),
                Some(allowed) => {
                    matcher = allowed;
                    for mk in child.marks() {
                        if !parent_type.allows_mark_type(mk.kind) {
                            self.step(Step::RemoveMark { from: cur, to: end, mark: mk.clone() });
                        }
                    }
                    if clear_newlines && child.is_text() && !parent_type.whitespace_pre() {
                        let text = child.text_str();
                        let bytes = text.as_bytes();
                        let mut k = 0;
                        while k < bytes.len() {
                            let len = if bytes[k] == b'\r' && bytes.get(k + 1) == Some(&b'\n') {
                                2
                            } else if bytes[k] == b'\n' || bytes[k] == b'\r' {
                                1
                            } else {
                                0
                            };
                            if len > 0 {
                                let marks = if parent_type.allows_marks() { child.marks().to_vec() } else { Vec::new() };
                                repl_steps.push(Step::Replace {
                                    from: cur + k,
                                    to: cur + k + len,
                                    slice: Slice::new(Fragment::from_node(Node::text(" ", marks)), 0, 0),
                                    structure: false,
                                });
                                k += len;
                            } else {
                                k += 1;
                            }
                        }
                    }
                }
            }
            cur = end;
        }
        if !matcher.valid_end() {
            let fill = matcher.fill_before(&Fragment::empty(), true, 0).unwrap();
            self.replace(cur, cur, Slice::new(fill, 0, 0));
        }
        for s in repl_steps.into_iter().rev() {
            self.step(s);
        }
    }
}

fn can_change_type(doc: &Node, pos: usize, t: NodeType) -> bool {
    let rpos = doc.resolve(pos);
    let index = rpos.index_here();
    rpos.parent().can_replace_with(index, index + 1, t, None)
}

// ---------------------------------------------------------------------------------------------
// Structure helpers

fn can_cut(node: &Node, start: usize, end: usize) -> bool {
    (start == 0 || node.can_replace(start, node.child_count(), &Fragment::empty(), 0, None))
        && (end == node.child_count() || node.can_replace(0, end, &Fragment::empty(), 0, None))
}

/// `liftTarget`.
pub fn lift_target(range: &NodeRange) -> Option<usize> {
    let parent = range.parent();
    let content = parent.content().cut_by_index(range.start_index(), range.end_index());
    let mut depth = range.depth;
    let mut content_before = 0;
    let mut content_after = 0;
    loop {
        let node = range.from.node(depth);
        let index = range.from.index(depth) + content_before;
        let end_index = range.to.index_after(depth) - content_after;
        if depth < range.depth && node.can_replace(index, end_index, &content, 0, None) {
            return Some(depth);
        }
        if depth == 0 || node.node_type().isolating() || !can_cut(node, index, end_index) {
            break;
        }
        if index > 0 {
            content_before = 1;
        }
        if end_index < node.child_count() {
            content_after = 1;
        }
        depth -= 1;
    }
    None
}

/// `findWrapping`.
pub fn find_wrapping(range: &NodeRange, t: NodeType, attrs: Attrs, inner_range: Option<&NodeRange>) -> Option<Vec<(NodeType, Attrs)>> {
    let around = find_wrapping_outside(range, t)?;
    let inner = find_wrapping_inside(inner_range.unwrap_or(range), t)?;
    let mut out: Vec<(NodeType, Attrs)> = around.into_iter().map(|t| (t, Attrs::defaults(t))).collect();
    out.push((t, attrs));
    out.extend(inner.into_iter().map(|t| (t, Attrs::defaults(t))));
    Some(out)
}

fn find_wrapping_outside(range: &NodeRange, t: NodeType) -> Option<Vec<NodeType>> {
    let parent = range.parent();
    let around = parent.content_match_at(range.start_index()).find_wrapping(t)?;
    let outer = around.first().copied().unwrap_or(t);
    if parent.can_replace_with(range.start_index(), range.end_index(), outer, None) {
        Some(around)
    } else {
        None
    }
}

fn find_wrapping_inside(range: &NodeRange, t: NodeType) -> Option<Vec<NodeType>> {
    let parent = range.parent();
    let inner = parent.child(range.start_index());
    let inside = t.content_match().find_wrapping(inner.node_type())?;
    let last = inside.last().copied().unwrap_or(t);
    let mut m = Some(last.content_match());
    let mut i = range.start_index();
    while let Some(mm) = m {
        if i >= range.end_index() {
            break;
        }
        m = mm.match_type(parent.child(i).node_type());
        i += 1;
    }
    match m {
        Some(mm) if mm.valid_end() => Some(inside),
        _ => None,
    }
}

/// `canSplit`.
pub fn can_split(doc: &Node, pos: usize, depth: usize, types_after: Option<&[Option<(NodeType, Attrs)>]>) -> bool {
    let rpos = doc.resolve(pos);
    let base = rpos.depth as isize - depth as isize;
    let inner_type = types_after
        .and_then(|t| t.last().cloned().flatten())
        .map(|(t, _)| t)
        .unwrap_or(rpos.parent().node_type());
    if base < 0
        || rpos.parent().node_type().isolating()
        || !rpos.parent().can_replace(rpos.index_here(), rpos.parent().child_count(), &Fragment::empty(), 0, None)
        || !inner_type.valid_content(&rpos.parent().content().cut_by_index(rpos.index_here(), rpos.parent().child_count()))
    {
        return false;
    }
    let base = base as usize;
    let mut d = rpos.depth as isize - 1;
    let mut i = depth as isize - 2;
    while d > base as isize {
        let du = d as usize;
        let node = rpos.node(du);
        let index = rpos.index(du);
        if node.node_type().isolating() {
            return false;
        }
        let mut rest = node.content().cut_by_index(index, node.child_count());
        let override_child = if i + 1 >= 0 { types_after.and_then(|t| t.get((i + 1) as usize).cloned().flatten()) } else { None };
        if let Some((ot, oa)) = override_child {
            rest = rest.replace_child(0, Node::new(ot, oa, Fragment::empty(), Vec::new()));
        }
        let after = if i >= 0 { types_after.and_then(|t| t.get(i as usize).cloned().flatten()).map(|(t, _)| t) } else { None }
            .unwrap_or(node.node_type());
        if !node.can_replace(index + 1, node.child_count(), &Fragment::empty(), 0, None) || !after.valid_content(&rest) {
            return false;
        }
        d -= 1;
        i -= 1;
    }
    let index = rpos.index_after(base);
    let base_type = types_after.and_then(|t| t.first().cloned().flatten()).map(|(t, _)| t);
    rpos.node(base).can_replace_with(index, index, base_type.unwrap_or(rpos.node(base + 1).node_type()), None)
}

fn can_append_with_substituted_linebreaks(a: &Node, b: &Node) -> bool {
    let mut m = Some(a.content_match_at(a.child_count()));
    for i in 0..b.child_count() {
        let child = b.child(i);
        // ProseMirror substitutes the schema's linebreak replacement (hardBreak) with text.
        let ty = if child.node_type() == NodeType::HardBreak { NodeType::Text } else { child.node_type() };
        m = m.and_then(|mm| mm.match_type(ty));
        if m.is_none() {
            return false;
        }
        if !child.marks().is_empty() && !a.node_type().allows_marks() {
            return false;
        }
    }
    m.unwrap().valid_end()
}

fn joinable(a: Option<&Node>, b: Option<&Node>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => !a.is_leaf() && can_append_with_substituted_linebreaks(a, b),
        _ => false,
    }
}

/// `canJoin`.
pub fn can_join(doc: &Node, pos: usize) -> bool {
    let rpos = doc.resolve(pos);
    let index = rpos.index_here();
    joinable(rpos.node_before().as_ref(), rpos.node_after().as_ref())
        && rpos.parent().can_replace(index, index + 1, &Fragment::empty(), 0, None)
}

/// `joinPoint`.
pub fn join_point(doc: &Node, mut pos: usize, dir: i32) -> Option<usize> {
    let rpos = doc.resolve(pos);
    let mut d = rpos.depth;
    loop {
        let mut index = rpos.index(d);
        let (before, after) = if d == rpos.depth {
            (rpos.node_before(), rpos.node_after())
        } else if dir > 0 {
            index += 1;
            (Some(rpos.node(d + 1).clone()), rpos.node(d).maybe_child(index).cloned())
        } else {
            (if index > 0 { rpos.node(d).maybe_child(index - 1).cloned() } else { None }, Some(rpos.node(d + 1).clone()))
        };
        if let Some(b) = &before {
            if !b.is_textblock() && joinable(Some(b), after.as_ref()) && rpos.node(d).can_replace(index, index + 1, &Fragment::empty(), 0, None) {
                return Some(pos);
            }
        }
        if d == 0 {
            break;
        }
        pos = if dir < 0 { rpos.before(d) } else { rpos.after(d) };
        d -= 1;
    }
    None
}

/// `insertPoint`.
pub fn insert_point(doc: &Node, pos: usize, t: NodeType) -> Option<usize> {
    let rpos = doc.resolve(pos);
    if rpos.parent().can_replace_with(rpos.index_here(), rpos.index_here(), t, None) {
        return Some(pos);
    }
    if rpos.parent_offset == 0 {
        let mut d = rpos.depth as isize - 1;
        while d >= 0 {
            let du = d as usize;
            let index = rpos.index(du);
            if rpos.node(du).can_replace_with(index, index, t, None) {
                return Some(rpos.before(du + 1));
            }
            if index > 0 {
                return None;
            }
            d -= 1;
        }
    }
    if rpos.parent_offset == rpos.parent().content().size() {
        let mut d = rpos.depth as isize - 1;
        while d >= 0 {
            let du = d as usize;
            let index = rpos.index_after(du);
            if rpos.node(du).can_replace_with(index, index, t, None) {
                return Some(rpos.after(du + 1));
            }
            if index < rpos.node(du).child_count() {
                return None;
            }
            d -= 1;
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// The Fitter (replaceStep)

fn fits_trivially(rfrom: &ResolvedPos, rto: &ResolvedPos, slice: &Slice) -> bool {
    slice.open_start == 0
        && slice.open_end == 0
        && rfrom.start(rfrom.depth) == rto.start(rto.depth)
        && rfrom.parent().can_replace(rfrom.index_here(), rto.index_here(), &slice.content, 0, None)
}

/// `replaceStep`.
pub fn replace_step(doc: &Node, from: usize, to: usize, slice: &Slice) -> Option<Step> {
    if from == to && slice.size() == 0 {
        return None;
    }
    let rfrom = doc.resolve(from);
    let rto = doc.resolve(to);
    if fits_trivially(&rfrom, &rto, slice) {
        return Some(Step::Replace { from, to, slice: slice.clone(), structure: false });
    }
    Fitter::new(rfrom, rto, slice.clone()).fit()
}

struct Frontier {
    ty: NodeType,
    m: ContentMatch,
}

struct Fittable {
    slice_depth: usize,
    frontier_depth: usize,
    parent: Option<Node>,
    inject: Option<Fragment>,
    wrap: Option<Vec<NodeType>>,
}

struct Fitter {
    rfrom: ResolvedPos,
    rto: ResolvedPos,
    unplaced: Slice,
    frontier: Vec<Frontier>,
    placed: Fragment,
}

fn drop_from_fragment(fragment: &Fragment, depth: usize, count: usize) -> Fragment {
    if depth == 0 {
        return fragment.cut_by_index(count, fragment.child_count());
    }
    let first = fragment.first_child().unwrap();
    fragment.replace_child(0, first.copy(drop_from_fragment(first.content(), depth - 1, count)))
}

fn add_to_fragment(fragment: &Fragment, depth: usize, content: &Fragment) -> Fragment {
    if depth == 0 {
        return fragment.append(content);
    }
    let last = fragment.last_child().unwrap();
    fragment.replace_child(fragment.child_count() - 1, last.copy(add_to_fragment(last.content(), depth - 1, content)))
}

fn content_at(fragment: &Fragment, depth: usize) -> Fragment {
    let mut f = fragment.clone();
    for _ in 0..depth {
        f = f.first_child().unwrap().content().clone();
    }
    f
}

fn close_node_start(node: &Node, open_start: isize, open_end: isize) -> Node {
    if open_start <= 0 {
        return node.clone();
    }
    let mut frag = node.content().clone();
    if open_start > 1 {
        let first = frag.first_child().unwrap().clone();
        let oe = if frag.child_count() == 1 { open_end - 1 } else { 0 };
        frag = frag.replace_child(0, close_node_start(&first, open_start - 1, oe));
    }
    let start = node.node_type().content_match();
    frag = start.fill_before(&frag, false, 0).unwrap().append(&frag);
    if open_end <= 0 {
        let m = start.match_fragment_all(&frag).unwrap();
        frag = frag.append(&m.fill_before(&Fragment::empty(), true, 0).unwrap());
    }
    node.copy(frag)
}

fn content_after_fits(rto: &ResolvedPos, depth: usize, t: NodeType, m: ContentMatch, open: bool) -> Option<Fragment> {
    let node = rto.node(depth);
    let index = if open { rto.index_after(depth) } else { rto.index(depth) };
    if index == node.child_count() && !t.compatible_content(node.node_type()) {
        return None;
    }
    let fit = m.fill_before(node.content(), true, index)?;
    if invalid_marks(t, node.content(), index) {
        return None;
    }
    Some(fit)
}

fn invalid_marks(t: NodeType, fragment: &Fragment, start: usize) -> bool {
    (start..fragment.child_count()).any(|i| !fragment.child(i).marks().is_empty() && !t.allows_marks())
}

fn max_open(frag: &Fragment, side: i32) -> usize {
    let mut count = 0;
    let mut f = frag.clone();
    loop {
        let ch = if side < 0 { f.first_child() } else { f.last_child() };
        match ch {
            None => return count,
            Some(c) if c.is_atom() => return count,
            Some(c) => f = c.content().clone(),
        }
        count += 1;
    }
}

fn allowed_marks(t: NodeType, marks: &[Mark]) -> Vec<Mark> {
    if t.allows_marks() {
        marks.to_vec()
    } else {
        Vec::new()
    }
}

struct CloseLevel {
    depth: usize,
    fit: Fragment,
    mv: ResolvedPos,
}

impl Fitter {
    fn new(rfrom: ResolvedPos, rto: ResolvedPos, unplaced: Slice) -> Fitter {
        let mut frontier = Vec::new();
        for i in 0..=rfrom.depth {
            let node = rfrom.node(i);
            frontier.push(Frontier { ty: node.node_type(), m: node.content_match_at(rfrom.index_after(i)) });
        }
        let mut placed = Fragment::empty();
        let mut i = rfrom.depth;
        while i > 0 {
            placed = Fragment::from_node(rfrom.node(i).copy(placed));
            i -= 1;
        }
        Fitter { rfrom, rto, unplaced, frontier, placed }
    }

    fn depth(&self) -> usize {
        self.frontier.len() - 1
    }

    fn fit(mut self) -> Option<Step> {
        while self.unplaced.size() > 0 {
            if let Some(fit) = self.find_fittable() {
                self.place_nodes(fit);
            } else if !self.open_more() {
                self.drop_node();
            }
        }
        let move_inline = self.must_move_inline();
        let placed_size = self.placed.size() as isize - self.depth() as isize - self.rfrom.depth as isize;
        let rfrom = self.rfrom.clone();
        let target = match move_inline {
            Some(p) => rfrom.doc().resolve(p),
            None => self.rto.clone(),
        };
        let rto = self.close(target)?;
        let mut content = self.placed.clone();
        let mut open_start = rfrom.depth;
        let mut open_end = rto.depth;
        while open_start > 0 && open_end > 0 && content.child_count() == 1 {
            content = content.first_child().unwrap().content().clone();
            open_start -= 1;
            open_end -= 1;
        }
        let slice = Slice::new(content, open_start, open_end);
        if let Some(mi) = move_inline {
            return Some(Step::ReplaceAround {
                from: rfrom.pos,
                to: mi,
                gap_from: self.rto.pos,
                gap_to: self.rto.end(self.rto.depth),
                slice,
                insert: placed_size as usize,
                structure: false,
            });
        }
        if slice.size() > 0 || rfrom.pos != self.rto.pos {
            return Some(Step::Replace { from: rfrom.pos, to: rto.pos, slice, structure: false });
        }
        None
    }

    fn find_fittable(&self) -> Option<Fittable> {
        let start_depth = self.unplaced.open_start;
        // No isolating nodes in this schema, so the start depth is never reduced.
        for pass in 1..=2 {
            let first_depth = if pass == 1 { start_depth } else { self.unplaced.open_start };
            let mut slice_depth = first_depth as isize;
            while slice_depth >= 0 {
                let sd = slice_depth as usize;
                let (fragment, parent) = if sd > 0 {
                    let p = content_at(&self.unplaced.content, sd - 1).first_child().unwrap().clone();
                    (p.content().clone(), Some(p))
                } else {
                    (self.unplaced.content.clone(), None)
                };
                let first = fragment.first_child().cloned();
                let mut frontier_depth = self.depth() as isize;
                while frontier_depth >= 0 {
                    let fd = frontier_depth as usize;
                    let Frontier { ty, m } = &self.frontier[fd];
                    if pass == 1 {
                        let mut inject = None;
                        let ok = match &first {
                            Some(f) => {
                                m.match_type(f.node_type()).is_some() || {
                                    inject = m.fill_before(&Fragment::from_node(f.clone()), false, 0);
                                    inject.is_some()
                                }
                            }
                            None => parent.as_ref().is_some_and(|p| ty.compatible_content(p.node_type())),
                        };
                        if ok {
                            return Some(Fittable { slice_depth: sd, frontier_depth: fd, parent, inject, wrap: None });
                        }
                    } else if let Some(f) = &first {
                        if let Some(wrap) = m.find_wrapping(f.node_type()) {
                            return Some(Fittable { slice_depth: sd, frontier_depth: fd, parent, inject: None, wrap: Some(wrap) });
                        }
                    }
                    if let Some(p) = &parent {
                        if m.match_type(p.node_type()).is_some() {
                            break;
                        }
                    }
                    frontier_depth -= 1;
                }
                slice_depth -= 1;
            }
        }
        None
    }

    fn open_more(&mut self) -> bool {
        let Slice { content, open_start, mut open_end } = self.unplaced.clone();
        if max_open(&content, -1) <= open_start {
            return false;
        }
        if self.unplaced.size() > 1 && max_open(&content, 1) > open_end {
            open_end += 1;
        }
        self.unplaced = Slice::new(content, open_start + 1, open_end);
        true
    }

    fn drop_node(&mut self) {
        let Slice { content, open_start, open_end } = self.unplaced.clone();
        let inner = content_at(&content, open_start);
        if inner.child_count() <= 1 && open_start > 0 {
            let open_at_end = content.size() - open_start <= open_start + inner.size();
            self.unplaced = Slice::new(
                drop_from_fragment(&content, open_start - 1, 1),
                open_start - 1,
                if open_at_end { open_start - 1 } else { open_end },
            );
        } else {
            self.unplaced = Slice::new(drop_from_fragment(&content, open_start, 1), open_start, open_end);
        }
    }

    fn place_nodes(&mut self, fit: Fittable) {
        let Fittable { slice_depth, frontier_depth, parent, inject, wrap } = fit;
        while self.depth() > frontier_depth {
            self.close_frontier_node();
        }
        if let Some(w) = &wrap {
            for t in w {
                self.open_frontier_node(*t, Attrs::defaults(*t), None);
            }
        }
        let slice = self.unplaced.clone();
        let fragment = match &parent {
            Some(p) => p.content().clone(),
            None => slice.content.clone(),
        };
        let open_start = slice.open_start as isize - slice_depth as isize;
        let mut taken = 0;
        let mut add: Vec<Node> = Vec::new();
        let ty = self.frontier[frontier_depth].ty;
        let mut m = self.frontier[frontier_depth].m;
        if let Some(inj) = &inject {
            for n in inj.nodes() {
                add.push(n.clone());
            }
            m = m.match_fragment_all(inj).unwrap();
        }
        let mut open_end_count =
            (fragment.size() + slice_depth) as isize - (slice.content.size() as isize - slice.open_end as isize);
        while taken < fragment.child_count() {
            let next = fragment.child(taken).clone();
            let Some(matches) = m.match_type(next.node_type()) else { break };
            taken += 1;
            if taken > 1 || open_start == 0 || next.content().size() > 0 {
                m = matches;
                add.push(close_node_start(
                    &next.mark(allowed_marks(ty, next.marks())),
                    if taken == 1 { open_start } else { 0 },
                    if taken == fragment.child_count() { open_end_count } else { -1 },
                ));
            }
        }
        let to_end = taken == fragment.child_count();
        if !to_end {
            open_end_count = -1;
        }
        self.placed = add_to_fragment(&self.placed, frontier_depth, &Fragment::from_vec(add.clone()));
        self.frontier[frontier_depth].m = m;
        if to_end
            && open_end_count < 0
            && parent.as_ref().is_some_and(|p| p.node_type() == self.frontier[self.depth()].ty)
            && self.frontier.len() > 1
        {
            self.close_frontier_node();
        }
        let mut cur = add.last().cloned();
        let mut i = 0;
        while let Some(c) = cur {
            if i >= open_end_count {
                break;
            }
            self.frontier.push(Frontier { ty: c.node_type(), m: c.content_match_at(c.child_count()) });
            cur = c.last_child().cloned();
            i += 1;
        }
        self.unplaced = if !to_end {
            Slice::new(drop_from_fragment(&slice.content, slice_depth, taken), slice_depth, slice.open_end)
        } else if slice_depth == 0 {
            Slice::empty()
        } else {
            Slice::new(
                drop_from_fragment(&slice.content, slice_depth - 1, 1),
                slice_depth - 1,
                if open_end_count < 0 { slice.open_end } else { slice_depth - 1 },
            )
        };
    }

    fn must_move_inline(&self) -> Option<usize> {
        if !self.rto.parent().is_textblock() {
            return None;
        }
        let top = &self.frontier[self.depth()];
        if !top.ty.is_textblock() || content_after_fits(&self.rto, self.rto.depth, top.ty, top.m, false).is_none() {
            return None;
        }
        if self.rto.depth == self.depth() {
            if let Some(level) = self.find_close_level(&self.rto) {
                if level.depth == self.depth() {
                    return None;
                }
            }
        }
        let mut depth = self.rto.depth;
        let mut after = self.rto.after(depth);
        while depth > 1 {
            depth -= 1;
            if after == self.rto.end(depth) {
                after += 1;
            } else {
                break;
            }
        }
        Some(after)
    }

    fn find_close_level(&self, rto: &ResolvedPos) -> Option<CloseLevel> {
        let mut i = self.depth().min(rto.depth) as isize;
        'scan: while i >= 0 {
            let iu = i as usize;
            let Frontier { ty, m } = &self.frontier[iu];
            let drop_inner = iu < rto.depth && rto.end(iu + 1) == rto.pos + (rto.depth - (iu + 1));
            let fit = content_after_fits(rto, iu, *ty, *m, drop_inner);
            let Some(fit) = fit else {
                i -= 1;
                continue;
            };
            let mut d = iu as isize - 1;
            while d >= 0 {
                let Frontier { ty, m } = &self.frontier[d as usize];
                let matches = content_after_fits(rto, d as usize, *ty, *m, true);
                if matches.as_ref().is_none_or(|f| f.child_count() > 0) {
                    i -= 1;
                    continue 'scan;
                }
                d -= 1;
            }
            let mv = if drop_inner { rto.doc().resolve(rto.after(iu + 1)) } else { rto.clone() };
            return Some(CloseLevel { depth: iu, fit, mv });
        }
        None
    }

    fn close(&mut self, rto: ResolvedPos) -> Option<ResolvedPos> {
        let close = self.find_close_level(&rto)?;
        while self.depth() > close.depth {
            self.close_frontier_node();
        }
        if close.fit.child_count() > 0 {
            self.placed = add_to_fragment(&self.placed, close.depth, &close.fit);
        }
        let rto = close.mv;
        for d in close.depth + 1..=rto.depth {
            let node = rto.node(d).clone();
            let add = node.node_type().content_match().fill_before(node.content(), true, rto.index(d)).unwrap();
            self.open_frontier_node(node.node_type(), node.attrs().clone(), Some(add));
        }
        Some(rto)
    }

    fn open_frontier_node(&mut self, t: NodeType, attrs: Attrs, content: Option<Fragment>) {
        let depth = self.depth();
        let top = &mut self.frontier[depth];
        top.m = top.m.match_type(t).unwrap();
        self.placed = add_to_fragment(&self.placed, depth, &Fragment::from_node(Node::new(t, attrs, content.unwrap_or_default(), Vec::new())));
        self.frontier.push(Frontier { ty: t, m: t.content_match() });
    }

    fn close_frontier_node(&mut self) {
        let open = self.frontier.pop().unwrap();
        let add = open.m.fill_before(&Fragment::empty(), true, 0).unwrap();
        if add.child_count() > 0 {
            self.placed = add_to_fragment(&self.placed, self.frontier.len(), &add);
        }
    }
}

fn close_fragment(fragment: &Fragment, depth: usize, old_open: usize, new_open: usize, parent: Option<&Node>) -> Fragment {
    let mut fragment = fragment.clone();
    if depth < old_open {
        let first = fragment.first_child().unwrap().clone();
        fragment = fragment.replace_child(0, first.copy(close_fragment(first.content(), depth + 1, old_open, new_open, Some(&first))));
    }
    if depth > new_open {
        let m = parent.unwrap().content_match_at(0);
        let start = m.fill_before(&fragment, false, 0).unwrap().append(&fragment);
        let end = m.match_fragment_all(&start).unwrap().fill_before(&Fragment::empty(), true, 0).unwrap();
        fragment = start.append(&end);
    }
    fragment
}

fn covered_depths(rfrom: &ResolvedPos, rto: &ResolvedPos) -> Vec<usize> {
    let mut result = Vec::new();
    let min_depth = rfrom.depth.min(rto.depth);
    let mut d = min_depth as isize;
    while d >= 0 {
        let du = d as usize;
        let start = rfrom.start(du);
        if start < rfrom.pos - (rfrom.depth - du)
            || rto.end(du) > rto.pos + (rto.depth - du)
            || rfrom.node(du).node_type().isolating()
            || rto.node(du).node_type().isolating()
        {
            break;
        }
        if start == rto.start(du)
            || (du == rfrom.depth
                && du == rto.depth
                && rfrom.parent().inline_content()
                && rto.parent().inline_content()
                && du > 0
                && rto.start(du - 1) == start - 1)
        {
            result.push(du);
        }
        d -= 1;
    }
    result
}
