//! Text selection in a mail body as WebKit selects text in the WebView reader
//! (`SandboxedEmailFrame.tsx` shows each body in an iframe; the user selects in it with the
//! mouse, Select All and the keyboard).
//!
//! The pieces follow WebKit's own:
//!
//! - **Positions.** Selectable content is laid out on one axis in document order: the text of
//!   each inline formatting context (Blitz's inline roots, with inline-block content at its
//!   box's place) and block-level replaced elements. A point maps to a position as
//!   `RenderBlock::positionForPoint` maps it: between blocks into the next block, above a
//!   block's first line to its start, below its last line to its end, otherwise into the line
//!   under the point by x (the end of a soft-wrapped line is before its trailing space).
//! - **Granularity.** A double click selects the ICU word (dictionary segmentation for CJK, as
//!   WebKit's `UBRK_WORD` iterator) at or after the position (`RightWordIfOnBoundary`, so the
//!   right half of a word's last letter selects the space after it), with the paragraph break
//!   after the last word of a paragraph; a triple click selects the paragraph and its break.
//!   Dragging and shift-clicking keep the granularity; shift-click keeps the end of the
//!   selection farther from the click (macOS: selections aren't directional).
//! - **Text.** What a copy puts on the pasteboard and what `Selection.toString()` returns, as
//!   WebKit's `TextIterator` builds them: newlines before and after blocks (an extra one after a
//!   `p` or heading whose bottom margin is at least half its font size), tabs between table
//!   cells, newlines between rows, `<br>` as a newline, collapsed white space as laid out. The
//!   pasteboard string has image alt text and no-break spaces as spaces.
//! - **Highlight.** The selected part of each text box over its line's selection height (from
//!   the line's content top, or the previous line's content bottom, to its content bottom),
//!   the gaps left and right of selected lines and between selected blocks filled up to the
//!   selection root's content box (`RenderBlock::selectionGaps`), and a tint over selected
//!   images, all snapped to device pixels.
//! - **Client rects.** `Range.getClientRects()` of the selection, which the reader's text
//!   menu hit-tests and anchors to (`readMailTextSelection` in `src/lib/mailTextSelection.ts`).

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use blitz_dom::node::{Node, NodeData};
use blitz_dom::selection_paint::{NodeSelectionPaint, SelectionPaint};
use blitz_dom::{local_name, BaseDocument, CopyStyleGetters, NodeId};
use parley_web::Affinity;
use style::values::specified::box_::{DisplayInside, DisplayOutside};

/// U+FFFC, which stands in the layout text for an inline box (an atomic inline or the edge of a
/// padded inline).
const BOX_CHAR: char = '\u{FFFC}';

/// A rectangle in CSS px.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

impl Rect {
    pub fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x0, y0, x1, y1 }
    }
    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }
    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x0 && x <= self.x1 && y >= self.y0 && y <= self.y1
    }
    fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
}

/// How far a click selects: a caret (then drag), a word (double click) or a paragraph (triple
/// click).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Granularity {
    #[default]
    Character,
    Word,
    Paragraph,
}

/// Which string a selection is read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFlavor {
    /// What a copy writes (`Editor::stringSelectionForPasteboardWithImageAltText`): image alt
    /// text included, no-break spaces as spaces.
    Pasteboard,
    /// `getSelection().toString()`, which the reader's text menu copies.
    SelectionString,
}

/// A position on the selection axis: an inline root and a byte offset in its layout text, or
/// a block-level replaced element and 0 (before it) or 1 (after it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Pos {
    pub node: NodeId,
    pub offset: usize,
}

/// A position that survives relayout: a DOM leaf (a text node and a byte offset in its text,
/// or a `<br>`, inline box or replaced element and 0 or 1) or, for content without one, the
/// inline root itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DomPoint {
    pub node: NodeId,
    pub offset: usize,
}

/// The current selection: where it was started (`base`), at which granularity, and the range
/// that is selected (`start..end`, the base and the point it was extended to, expanded to the
/// granularity).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectionState {
    pub base: DomPoint,
    pub granularity: Granularity,
    pub start: DomPoint,
    pub end: DomPoint,
    /// Made by Select All, whose ends WebKit places before and after a table that starts or
    /// ends the document rather than inside its cells.
    pub whole: bool,
}

/// A piece of the selection axis, as [`Model::text_runs`] lists it.
pub(crate) enum AxisRun {
    Text { root: NodeId, range: Range<usize> },
    Atom(NodeId),
}

#[derive(Clone, Copy, Debug)]
enum RunKind {
    /// `start..end` of the layout text of `roots[root]`.
    Text { root: usize, start: usize, end: usize },
    /// A block-level replaced element.
    Atom { node: NodeId },
}

/// A piece of the selection axis. Pieces are separated by one unit, so the end of one
/// block's text and the start of the next are distinct positions, as in WebKit.
#[derive(Clone, Copy, Debug)]
struct Run {
    kind: RunKind,
    g: usize,
}

impl Run {
    fn len(&self) -> usize {
        match self.kind {
            RunKind::Text { start, end, .. } => end - start,
            RunKind::Atom { .. } => 1,
        }
    }
    fn end_g(&self) -> usize {
        self.g + self.len()
    }
}

/// A line of an inline root, in absolute CSS px.
#[derive(Clone, Debug)]
struct LineInfo {
    /// The layout text of the line.
    range: Range<usize>,
    /// The content of the line: without a leading collapsible space, the trailing white space
    /// of a soft-wrapped line and a hard break.
    content: Range<usize>,
    /// Content area (the inline boxes' fonts' ascent and descent; a line of atomic inlines
    /// alone is just their boxes).
    top: f32,
    bottom: f32,
    /// Selection extent: from the content top (first line) or the previous line's content
    /// bottom, to the content bottom.
    sel_top: f32,
    sel_bottom: f32,
    /// The line ends with a forced break.
    hard: bool,
}

/// One cluster or inline box of a line, in visual order, in absolute CSS px.
#[derive(Clone, Debug)]
struct Piece {
    x0: f32,
    x1: f32,
    range: Range<usize>,
    kind: PieceKind,
    /// The content area of the text's font (top, bottom), absolute.
    top: f32,
    bottom: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PieceKind {
    Text,
    /// An atomic inline (image, inline-block); its node.
    Box(NodeId),
    /// The edge (padding, border, margin) of an inline element, or a float/abs placeholder.
    Edge,
    /// A forced break, or white space that CSS removes at a line's start or end.
    Hidden,
}

#[derive(Clone, Debug)]
struct RootInfo {
    id: NodeId,
    /// Absolute CSS px of the layout's origin.
    origin: (f32, f32),
    /// Layout units per CSS px.
    scale: f32,
    text_len: usize,
    lines: Vec<LineInfo>,
    /// Indices into `Model::runs`.
    runs: Vec<usize>,
}

/// The selection axis of a laid out document.
pub(crate) struct Model {
    runs: Vec<Run>,
    roots: Vec<RootInfo>,
    root_of: HashMap<NodeId, usize>,
    atom_of: HashMap<NodeId, usize>,
    /// The axis range `(first, last)` covered by each box that holds selectable content.
    extent_of: HashMap<NodeId, (usize, usize)>,
}

// ----- the document -----------------------------------------------------------------------

fn node(doc: &BaseDocument, id: NodeId) -> Option<&Node> {
    doc.get_node(id)
}

fn tag(node: &Node) -> Option<&str> {
    node.element_data().map(|e| &*e.name.local)
}

fn is_replaced(node: &Node) -> bool {
    matches!(
        tag(node),
        Some("img" | "svg" | "video" | "audio" | "canvas" | "iframe" | "embed" | "object" | "input" | "textarea" | "select" | "meter" | "progress")
    )
}

fn display(node: &Node) -> Option<(DisplayOutside, DisplayInside)> {
    let styles = node.primary_styles()?;
    let d = styles.clone_display();
    Some((d.outside(), d.inside()))
}

fn layout_children(node: &Node) -> Vec<NodeId> {
    match node.layout_children.borrow().as_ref() {
        Some(children) => children.iter().copied().collect(),
        None => node.children.iter().copied().collect(),
    }
}

fn layout_parent(doc: &BaseDocument, node: &Node) -> Option<NodeId> {
    node.layout_parent.get().or(node.parent).filter(|p| doc.get_node(*p).is_some())
}

/// Absolute border box in CSS px.
fn border_box(node: &Node) -> Rect {
    let p = node.absolute_position(0.0, 0.0);
    let l = node.final_layout();
    Rect::new(p.x, p.y, p.x + l.size.width, p.y + l.size.height)
}

/// Absolute content box in CSS px.
fn content_box(node: &Node) -> Rect {
    let b = border_box(node);
    let l = node.final_layout();
    Rect::new(
        b.x0 + l.border.left + l.padding.left,
        b.y0 + l.border.top + l.padding.top,
        b.x1 - l.border.right - l.padding.right,
        b.y1 - l.border.bottom - l.padding.bottom,
    )
}

fn is_floating_or_out_of_flow(node: &Node) -> bool {
    use style::computed_values::float::T as Float;
    use style::computed_values::position::T as Position;
    node.primary_styles().is_some_and(|s| {
        let b = s.get_box();
        !matches!(b.float, Float::None) || matches!(b.position, Position::Absolute | Position::Fixed)
    })
}

/// WebKit's `RenderBlock::isSelectionRoot`: the boxes that fill the selection gaps of the
/// content inside them.
fn is_selection_root(doc: &BaseDocument, node: &Node) -> bool {
    use style::computed_values::overflow_x::T as Overflow;
    use style::computed_values::position::T as Position;
    if matches!(tag(node), Some("body" | "html")) {
        return true;
    }
    let Some(styles) = node.primary_styles() else { return false };
    let d = styles.clone_display();
    if d.inside() == DisplayInside::Table {
        return false;
    }
    let b = styles.get_box();
    if !matches!(b.position, Position::Static) || is_floating_or_out_of_flow(node) {
        return true;
    }
    if !matches!(b.overflow_x, Overflow::Visible) || !matches!(b.overflow_y, Overflow::Visible) {
        return true;
    }
    if d.inside() == DisplayInside::TableCell || d.outside() == DisplayOutside::Inline {
        // Table cells, inline-blocks and inline tables.
        return true;
    }
    if !b.transform.0.is_empty() {
        return true;
    }
    // Flex and grid items.
    if let Some(parent) = node.layout_parent.get().and_then(|p| doc.get_node(p)) {
        if let Some((_, inside)) = display(parent) {
            if matches!(inside, DisplayInside::Flex | DisplayInside::Grid | DisplayInside::WebkitBox) {
                return true;
            }
        }
    }
    false
}

impl Model {
    pub(crate) fn build(doc: &BaseDocument) -> Model {
        let mut model = Model {
            runs: Vec::new(),
            roots: Vec::new(),
            root_of: HashMap::new(),
            atom_of: HashMap::new(),
            extent_of: HashMap::new(),
        };
        let root = doc.root_element().id;
        model.visit(doc, root, false);
        model
    }

    fn next_g(&self) -> usize {
        self.runs.last().map_or(0, |r| r.end_g() + 1)
    }

    fn push_run(&mut self, kind: RunKind) -> usize {
        let g = self.next_g();
        self.runs.push(Run { kind, g });
        self.runs.len() - 1
    }

    fn visit(&mut self, doc: &BaseDocument, id: NodeId, inline_box: bool) {
        let Some(n) = node(doc, id) else { return };
        if n.is_element() || n.is_anonymous() {
            match display(n) {
                Some((DisplayOutside::None, _)) => return,
                None if n.is_element() => return,
                _ => {}
            }
        }
        let first = self.runs.len();
        let is_root = n.flags.is_inline_root()
            && n.element_data().is_some_and(|e| e.inline_layout_data.is_some());
        if is_root {
            self.visit_root(doc, n);
        } else if is_replaced(n) && n.is_element() {
            if !inline_box {
                let index = self.push_run(RunKind::Atom { node: id });
                self.atom_of.insert(id, index);
            }
        } else {
            for child in layout_children(n) {
                self.visit(doc, child, false);
            }
        }
        if self.runs.len() > first {
            let g0 = self.runs[first].g;
            let g1 = self.runs.last().unwrap().end_g();
            self.extent_of.insert(id, (g0, g1));
        }
    }

    fn visit_root(&mut self, doc: &BaseDocument, n: &Node) {
        let tl = n.element_data().unwrap().inline_layout_data.as_ref().unwrap();
        let index = self.roots.len();
        let l = n.final_layout();
        let b = border_box(n);
        let scale = tl.layout.scale().max(1e-3);
        let origin = (
            b.x0 + l.border.left + l.padding.left + tl.content_box_subpixel_offset.x,
            b.y0 + l.border.top + l.padding.top + tl.content_box_subpixel_offset.y + tl.block_offset,
        );
        self.roots.push(RootInfo {
            id: n.id,
            origin,
            scale,
            text_len: tl.text.len(),
            lines: Vec::new(),
            runs: Vec::new(),
        });
        self.root_of.insert(n.id, index);
        let lines = line_infos(doc, n, origin, scale);
        self.roots[index].lines = lines;

        let mut boxes: Vec<(usize, NodeId)> = tl.boxes_in_document_order().collect();
        boxes.sort_by_key(|b| b.0);
        let mut cursor = 0;
        for (at, child) in boxes {
            let Some(c) = node(doc, child) else { continue };
            if is_replaced(c) && tl.inline_box_char_index(child).is_some() {
                continue;
            }
            let run = self.push_run(RunKind::Text { root: index, start: cursor, end: at.max(cursor) });
            self.roots[index].runs.push(run);
            cursor = at.max(cursor);
            self.visit(doc, child, true);
        }
        let run = self.push_run(RunKind::Text { root: index, start: cursor, end: tl.text.len().max(cursor) });
        self.roots[index].runs.push(run);
    }

    // ----- positions ---------------------------------------------------------------------

    fn g(&self, pos: Pos) -> Option<usize> {
        if let Some(&root) = self.root_of.get(&pos.node) {
            let info = &self.roots[root];
            let offset = pos.offset.min(info.text_len);
            for &r in &info.runs {
                let run = self.runs[r];
                if let RunKind::Text { start, end, .. } = run.kind {
                    if start <= offset && offset <= end {
                        return Some(run.g + offset - start);
                    }
                }
            }
            return info.runs.last().map(|&r| self.runs[r].end_g());
        }
        let &run = self.atom_of.get(&pos.node)?;
        Some(self.runs[run].g + pos.offset.min(1))
    }

    /// The position at axis coordinate `g` (clamped into the run that holds it or, between
    /// runs, the end of the run before).
    fn pos_at(&self, g: usize) -> Option<Pos> {
        let index = self.runs.partition_point(|r| r.g <= g).checked_sub(1)?;
        let run = self.runs[index];
        let offset = (g - run.g).min(run.len());
        Some(match run.kind {
            RunKind::Text { root, start, .. } => Pos { node: self.roots[root].id, offset: start + offset },
            RunKind::Atom { node } => Pos { node, offset },
        })
    }

    fn last_pos(&self) -> Option<Pos> {
        self.pos_at(self.runs.last()?.end_g())
    }

    /// A position as a DOM point.
    fn dom_point(&self, doc: &BaseDocument, pos: Pos, affinity: Affinity) -> DomPoint {
        if self.root_of.contains_key(&pos.node) {
            if let Some(tl) = node(doc, pos.node).and_then(|n| n.element_data()).and_then(|e| e.inline_layout_data.as_ref()) {
                let found = tl
                    .offset_map
                    .source_position(pos.offset, affinity)
                    .or_else(|| tl.offset_map.source_position(pos.offset, flip(affinity)));
                if let Some((leaf, offset)) = found {
                    // A position must map back to where it was (generated text such as list
                    // markers has no source extent).
                    if tl.offset_map.layout_offset(leaf, offset) == Some(pos.offset) {
                        return DomPoint { node: leaf, offset };
                    }
                }
            }
        }
        DomPoint { node: pos.node, offset: pos.offset }
    }

    pub(crate) fn dom_point_pub(&self, doc: &BaseDocument, pos: Pos, start: bool) -> DomPoint {
        self.dom_point(doc, pos, if start { Affinity::Downstream } else { Affinity::Upstream })
    }

    /// [`Model::pos`], for the document's other modules.
    pub(crate) fn pos_pub(&self, doc: &BaseDocument, point: DomPoint) -> Option<Pos> {
        self.pos(doc, point)
    }

    /// A DOM point as a position, if its content is still laid out.
    fn pos(&self, doc: &BaseDocument, point: DomPoint) -> Option<Pos> {
        if self.root_of.contains_key(&point.node) || self.atom_of.contains_key(&point.node) {
            return Some(Pos { node: point.node, offset: point.offset });
        }
        // The inline root that lays the leaf out.
        let mut current = node(doc, point.node)?;
        for _ in 0..64 {
            let parent = layout_parent(doc, current)?;
            current = node(doc, parent)?;
            if self.root_of.contains_key(&current.id) {
                let tl = current.element_data()?.inline_layout_data.as_ref()?;
                if let Some(offset) = tl.offset_map.layout_offset(point.node, point.offset) {
                    return Some(Pos { node: current.id, offset });
                }
            }
        }
        None
    }

    // ----- hit testing -------------------------------------------------------------------

    /// The position for a point in absolute CSS px, as `positionForPoint` finds it.
    pub(crate) fn pos_for_point(&self, doc: &BaseDocument, x: f32, y: f32) -> Option<Pos> {
        let start = doc
            .hit(x, y)
            .map(|h| h.node_id)
            .or_else(|| doc.find_body_node().map(|b| b.id))
            .unwrap_or_else(|| doc.root_element().id);
        // The nearest box that holds selectable content: an inline root, a replaced element
        // or a block whose children do.
        let mut current = node(doc, start)?;
        loop {
            if self.root_of.contains_key(&current.id) || self.atom_of.contains_key(&current.id) {
                break;
            }
            if self.extent_of.contains_key(&current.id) && !current.is_text_node() {
                let inline = display(current).is_some_and(|(o, i)| o == DisplayOutside::Inline && i == DisplayInside::Flow);
                if !inline || current.is_anonymous() {
                    break;
                }
            }
            match layout_parent(doc, current) {
                Some(parent) => current = node(doc, parent)?,
                None => break,
            }
        }
        self.pos_in(doc, current, x, y, 0)
    }

    fn pos_in(&self, doc: &BaseDocument, n: &Node, x: f32, y: f32, depth: usize) -> Option<Pos> {
        if depth > 200 {
            return None;
        }
        if let Some(&root) = self.root_of.get(&n.id) {
            return Some(self.pos_in_root(doc, root, x, y));
        }
        if self.atom_of.contains_key(&n.id) {
            let b = border_box(n);
            let after = x > (b.x0 + b.x1) / 2.0 || y > b.y1;
            return Some(Pos { node: n.id, offset: after as usize });
        }
        // Children that hold selectable content.
        let candidates: Vec<&Node> = layout_children(n)
            .into_iter()
            .filter_map(|c| node(doc, c))
            .filter(|c| self.extent_of.contains_key(&c.id) && !is_floating_or_out_of_flow(c))
            .collect();
        if candidates.is_empty() {
            // A block without content: its first position after (or the last before) it.
            let (g0, _) = *self.extent_of.get(&n.id)?;
            return self.pos_at(g0);
        }
        let by_distance = display(n).is_some_and(|(_, inside)| {
            matches!(
                inside,
                DisplayInside::Table
                    | DisplayInside::TableRowGroup
                    | DisplayInside::TableHeaderGroup
                    | DisplayInside::TableFooterGroup
                    | DisplayInside::TableRow
            )
        });
        let child = if by_distance {
            // `RenderBox::positionForPoint`: the closest child box.
            candidates
                .iter()
                .min_by(|a, b| {
                    let da = distance(border_box(a), x, y);
                    let db = distance(border_box(b), x, y);
                    da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
                })
                .copied()?
        } else {
            // `RenderBlock::positionForPoint`: the last child if the point is below its top,
            // otherwise the first child whose bottom is below the point.
            let last = *candidates.last()?;
            if y > border_box(last).y0 {
                last
            } else {
                candidates.iter().copied().find(|c| y < border_box(c).y1).unwrap_or(last)
            }
        };
        self.pos_in(doc, child, x, y, depth + 1)
    }

    fn pos_in_root(&self, doc: &BaseDocument, root: usize, x: f32, y: f32) -> Pos {
        let info = &self.roots[root];
        let at = |offset| Pos { node: info.id, offset };
        let (Some(first), Some(last)) = (info.lines.first(), info.lines.last()) else {
            return at(0);
        };
        if y < first.sel_top.min(first.top) {
            return at(first.content.start);
        }
        if y >= last.sel_bottom {
            return at(last.content.end);
        }
        let index = info.lines.iter().position(|l| y < l.sel_bottom).unwrap_or(info.lines.len() - 1);
        let line = &info.lines[index];
        let pieces = self.pieces(doc, root, index);
        let content: Vec<&Piece> = pieces.iter().filter(|p| p.kind != PieceKind::Hidden && p.kind != PieceKind::Edge).collect();
        let (Some(left), Some(right)) = (content.first(), content.last()) else {
            return at(line.content.start);
        };
        if x < left.x0 {
            return at(if left.kind == PieceKind::Text && is_rtl_piece(left, line) { left.range.end } else { line.content.start.min(left.range.start) });
        }
        if x >= right.x1 {
            return at(line.content.end);
        }
        for piece in &content {
            if x < piece.x1 {
                let left_half = x < (piece.x0 + piece.x1) / 2.0;
                let rtl = is_rtl_piece(piece, line);
                return at(if left_half != rtl { piece.range.start } else { piece.range.end });
            }
        }
        at(line.content.end)
    }

    // ----- line geometry -----------------------------------------------------------------

    /// The clusters and inline boxes of line `index` of `roots[root]`, in visual order.
    fn pieces(&self, doc: &BaseDocument, root: usize, index: usize) -> Vec<Piece> {
        let info = &self.roots[root];
        let Some(n) = node(doc, info.id) else { return Vec::new() };
        let Some(tl) = n.element_data().and_then(|e| e.inline_layout_data.as_ref()) else { return Vec::new() };
        line_pieces(tl, index, info.origin, info.scale, &info.lines[index])
    }
}

/// The outermost table (below the body) that holds `n`.
fn outermost_table(doc: &BaseDocument, n: NodeId) -> Option<NodeId> {
    let mut found = None;
    let mut current = doc.get_node(n)?.parent;
    while let Some(id) = current {
        let node = doc.get_node(id)?;
        if is_body(node) {
            break;
        }
        if display(node).is_some_and(|(_, inside)| inside == DisplayInside::Table) {
            found = Some(id);
        }
        current = node.parent;
    }
    found
}

/// Whether the layout text in `range` is a space that white space of more than one source
/// character collapsed to (LFC's `TrailingWhitespace::Type::Collapsed`).
fn is_collapsed_white_space(doc: &BaseDocument, tl: &TextLayout, range: Range<usize>) -> bool {
    if tl.text.get(range.clone()) != Some(" ") || !tl.offset_map.is_collapsible_space(range.start, ' ') {
        return false;
    }
    // The white space in its text node from where the space's source starts.
    let Some((leaf, from)) = tl.offset_map.source_position(range.start, Affinity::Downstream) else { return false };
    let Some(text) = doc.get_node(leaf).and_then(|n| n.text_data()).map(|t| t.content.as_str()) else { return false };
    let rest = text.as_bytes().get(from..).unwrap_or_default();
    rest.iter().take_while(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')).count() > 1
}

/// The border box of a table row or row group, which Blitz lays out as part of its table's
/// grid: across the table's padding box, from its first cell's top to its last cell's bottom.
fn table_part_rect(doc: &BaseDocument, n: &Node) -> Option<Rect> {
    let (_, inside) = display(n)?;
    if !matches!(
        inside,
        DisplayInside::TableRow | DisplayInside::TableRowGroup | DisplayInside::TableHeaderGroup | DisplayInside::TableFooterGroup
    ) {
        return None;
    }
    let own = border_box(n);
    if own.width() > 0.0 && own.height() > 0.0 {
        return Some(own);
    }
    let mut table = n.parent;
    while let Some(t) = table.and_then(|t| doc.get_node(t)) {
        if display(t).is_some_and(|(_, i)| i == DisplayInside::Table) {
            break;
        }
        table = t.parent;
    }
    let table = doc.get_node(table?)?;
    let inner = content_box(table);
    let (x0, x1) = (inner.x0, inner.x1);
    let (mut y0, mut y1) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut stack = n.children.clone();
    while let Some(c) = stack.pop() {
        let Some(c) = doc.get_node(c) else { continue };
        if is_table_cell(c) {
            let cb = border_box(c);
            y0 = y0.min(cb.y0);
            y1 = y1.max(cb.y1);
        } else {
            stack.extend(c.children.iter().copied());
        }
    }
    (y0 < y1).then(|| Rect::new(x0, y0, x1, y1))
}

/// Whether a line has a visible position in the layout range `start..end`: some content
/// there, or nothing but a forced break (a `<br>` on a line of its own) that starts there.
fn line_has_position(l: &LineInfo, start: usize, end: usize) -> bool {
    if l.content.end > l.content.start {
        l.content.end > start && l.content.start < end
    } else {
        l.hard && l.content.start >= start && l.content.start < end
    }
}

fn flip(a: Affinity) -> Affinity {
    match a {
        Affinity::Upstream => Affinity::Downstream,
        Affinity::Downstream => Affinity::Upstream,
    }
}

fn is_rtl_piece(_piece: &Piece, _line: &LineInfo) -> bool {
    false
}

fn distance(r: Rect, x: f32, y: f32) -> f32 {
    let dx = if x < r.x0 { r.x0 - x } else if x > r.x1 { x - r.x1 } else { 0.0 };
    let dy = if y < r.y0 { r.y0 - y } else if y > r.y1 { y - r.y1 } else { 0.0 };
    dx * dx + dy * dy
}

type TextLayout = blitz_dom::node::TextLayout;

fn is_edge_box(tl: &TextLayout, index: usize) -> bool {
    tl.is_inline_box_char(index) && !tl.boxes_in_document_order().any(|(i, _)| i == index)
}

fn box_node(tl: &TextLayout, index: usize) -> Option<NodeId> {
    tl.boxes_in_document_order().find(|&(i, node)| i == index && tl.inline_box_char_index(node) == Some(i)).map(|(_, n)| n)
}

/// The lines of an inline root with their content and selection extents.
fn line_infos(doc: &BaseDocument, n: &Node, origin: (f32, f32), scale: f32) -> Vec<LineInfo> {
    let Some(tl) = n.element_data().and_then(|e| e.inline_layout_data.as_ref()) else { return Vec::new() };
    let layout = &tl.layout;
    let root_metrics = layout.root_span_metrics();
    let text = tl.text.as_str();
    let mut lines: Vec<LineInfo> = Vec::new();
    for line in layout.lines() {
        let m = line.metrics();
        let range = line.text_range();
        let hard = matches!(line.break_reason(), parley::BreakReason::Explicit);
        // The content: without the forced break, the white space hanging at a line end and a
        // collapsible space at a line start.
        let mut start = range.start;
        let mut end = range.end;
        if hard && end > start && text[..end].ends_with('\n') {
            end -= 1;
        }
        while end > start {
            let Some(c) = text[..end].chars().next_back() else { break };
            if tl.offset_map.is_collapsible_space(end - c.len_utf8(), c) {
                end -= c.len_utf8();
            } else {
                break;
            }
        }
        while start < end {
            let Some(c) = text[start..].chars().next() else { break };
            if tl.offset_map.is_collapsible_space(start, c) && (lines.last().is_none_or(|l: &LineInfo| l.hard)) {
                start += c.len_utf8();
            } else {
                break;
            }
        }
        // The content area: the root inline box's and the text's font extents and the atomic
        // inlines' boxes. A line of atomic inlines alone (an image on a line of its own) is just
        // their boxes, as WebKit's empty root inline box has no content: its selection ends at
        // the image's bottom, not at the strut's descent.
        let mut text_extent = (f32::INFINITY, f32::NEG_INFINITY);
        let mut box_extent = (f32::INFINITY, f32::NEG_INFINITY);
        let mut has_text = false;
        if let Some(root) = root_metrics {
            text_extent = (m.baseline - root.ascent, m.baseline + root.descent);
        }
        for item in line.items() {
            match item {
                parley::PositionedLayoutItem::GlyphRun(run) => {
                    let s = run.span_metrics();
                    text_extent = (text_extent.0.min(run.baseline() - s.ascent), text_extent.1.max(run.baseline() + s.descent));
                    let r = run.run().text_range();
                    has_text |= r.start < end && r.end > start;
                }
                parley::PositionedLayoutItem::InlineBox(b) => {
                    if b.height > 0.0 && b.id & (1 << 63) == 0 {
                        box_extent = (box_extent.0.min(b.y), box_extent.1.max(b.y + b.height));
                    }
                }
            }
        }
        let (mut top, mut bottom) = if !has_text && !hard && box_extent.0.is_finite() {
            box_extent
        } else {
            (text_extent.0.min(box_extent.0), text_extent.1.max(box_extent.1))
        };
        if !top.is_finite() || !bottom.is_finite() {
            top = m.block_min_coord;
            bottom = m.block_max_coord;
        }
        let (top, bottom) = (origin.1 + top / scale, origin.1 + bottom / scale);
        let sel_top = lines.last().map_or(top, |l| l.bottom);
        lines.push(LineInfo {
            range: range.clone(),
            content: start..end.max(start),
            top,
            bottom,
            sel_top: sel_top.min(bottom),
            sel_bottom: bottom,
            hard,
        });
    }
    let _ = doc;
    lines
}

fn line_pieces(tl: &TextLayout, index: usize, origin: (f32, f32), scale: f32, info: &LineInfo) -> Vec<Piece> {
    let layout = &tl.layout;
    let Some(line) = layout.get(index) else { return Vec::new() };
    let m = line.metrics();
    // The content area of each style's text on this line.
    let mut style_area: HashMap<u16, (f32, f32)> = HashMap::new();
    for item in line.items() {
        if let parley::PositionedLayoutItem::GlyphRun(run) = item {
            let s = run.span_metrics();
            style_area.entry(run.style_index()).or_insert((run.baseline() - s.ascent, run.baseline() + s.descent));
        }
    }
    let root_area = layout
        .root_span_metrics()
        .map_or((m.block_min_coord, m.block_max_coord), |s| (m.baseline - s.ascent, m.baseline + s.descent));
    let mut pieces = Vec::new();
    let mut x = m.offset + m.inline_min_coord;
    for run in line.runs() {
        for cluster in run.visual_clusters() {
            let advance = cluster.advance();
            let range = cluster.text_range();
            let kind = if tl.is_inline_box_char(range.start) {
                match box_node(tl, range.start) {
                    Some(node) => PieceKind::Box(node),
                    None => PieceKind::Edge,
                }
            } else if range.start < info.content.start || range.end > info.content.end {
                PieceKind::Hidden
            } else if range.is_empty() {
                PieceKind::Edge
            } else {
                PieceKind::Text
            };
            let (top, bottom) = style_area.get(&cluster.style_index()).copied().unwrap_or(root_area);
            pieces.push(Piece {
                x0: origin.0 + x / scale,
                x1: origin.0 + (x + advance) / scale,
                range,
                kind,
                top: origin.1 + top / scale,
                bottom: origin.1 + bottom / scale,
            });
            x += advance;
        }
    }
    pieces
}

// ----- word and paragraph boundaries ---------------------------------------------------------

/// The layout text of an inline root prepared for ICU: inline boxes as `,` (WebKit's
/// `EmitsCharactersBetweenAllVisiblePositions`), inline edges left out.
struct Segmentable {
    text: String,
    /// Layout offset of each byte of `text` (and of its end).
    layout: Vec<usize>,
}

fn segmentable(tl: &TextLayout, range: Range<usize>) -> Segmentable {
    let mut text = String::new();
    let mut layout = Vec::new();
    let source = &tl.text[range.clone()];
    for (i, c) in source.char_indices() {
        let at = range.start + i;
        if c == BOX_CHAR && tl.is_inline_box_char(at) {
            if is_edge_box(tl, at) {
                continue;
            }
            layout.push(at);
            text.push(',');
            continue;
        }
        for _ in 0..c.len_utf8() {
            layout.push(at);
        }
        text.push(c);
    }
    layout.push(range.end);
    Segmentable { text, layout }
}

fn word_breaks(text: &str) -> Vec<usize> {
    let segmenter = icu_segmenter::WordSegmenter::new_dictionary(icu_segmenter::options::WordBreakInvariantOptions::default());
    let mut breaks: Vec<usize> = segmenter.segment_str(text).collect();
    if breaks.first() != Some(&0) {
        breaks.insert(0, 0);
    }
    if breaks.last() != Some(&text.len()) {
        breaks.push(text.len());
    }
    breaks
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WordSide {
    Left,
    Right,
}

impl Model {
    fn root_layout<'a>(&self, doc: &'a BaseDocument, pos: Pos) -> Option<&'a TextLayout> {
        self.root_of.get(&pos.node)?;
        node(doc, pos.node)?.element_data()?.inline_layout_data.as_deref()
    }

    /// The paragraph (between forced breaks) of a root position, as a layout range.
    fn paragraph(&self, doc: &BaseDocument, pos: Pos) -> Option<Range<usize>> {
        let tl = self.root_layout(doc, pos)?;
        let text = tl.text.as_str();
        let offset = pos.offset.min(text.len());
        let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
        let end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
        Some(start..end)
    }

    /// The word boundaries around a position (`startOfWord` / `endOfWord`).
    fn word(&self, doc: &BaseDocument, pos: Pos, side: WordSide) -> Option<(Pos, Pos)> {
        let tl = self.root_layout(doc, pos)?;
        let para = self.paragraph(doc, pos)?;
        let seg = segmentable(tl, para.clone());
        let breaks = word_breaks(&seg.text);
        // The offset of `pos` in the segmentable text.
        let local = seg.layout.iter().position(|&l| l >= pos.offset).unwrap_or(seg.text.len());
        let mut found = None;
        for pair in breaks.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let inside = match side {
                WordSide::Right => a <= local && local < b,
                WordSide::Left => a < local && local <= b,
            };
            if inside {
                found = Some((a, b));
                break;
            }
        }
        let (a, b) = found.unwrap_or_else(|| {
            let n = breaks.len();
            if n >= 2 && local >= breaks[n - 1] {
                (breaks[n - 2], breaks[n - 1])
            } else {
                (local, local)
            }
        });
        let at = |i: usize| Pos { node: pos.node, offset: seg.layout[i.min(seg.layout.len() - 1)] };
        Some((at(a), at(b)))
    }

    fn line_of(&self, pos: Pos) -> Option<&LineInfo> {
        let &root = self.root_of.get(&pos.node)?;
        let lines = &self.roots[root].lines;
        lines
            .iter()
            .find(|l| pos.offset < l.range.end || (pos.offset == l.range.end && l.hard))
            .or(lines.last())
    }

    fn is_end_of_paragraph(&self, doc: &BaseDocument, pos: Pos) -> bool {
        if self.atom_of.contains_key(&pos.node) {
            return pos.offset == 1;
        }
        self.paragraph(doc, pos).is_some_and(|p| {
            // Trailing collapsed white space is not a position of its own.
            let line = self.line_of(pos);
            pos.offset >= p.end || line.is_some_and(|l| (l.hard || l.range.end >= p.end) && pos.offset >= l.content.end && p.end <= l.range.end)
        })
    }

    fn is_start_of_paragraph(&self, doc: &BaseDocument, pos: Pos) -> bool {
        if self.atom_of.contains_key(&pos.node) {
            return pos.offset == 0;
        }
        self.paragraph(doc, pos).is_some_and(|p| {
            // Leading collapsed white space is not a position of its own.
            let line = self.line_of(pos);
            pos.offset <= p.start || line.is_some_and(|l| l.range.start <= p.start && pos.offset <= l.content.start)
        })
    }

    fn is_end_of_line(&self, pos: Pos) -> bool {
        self.line_of(pos).is_some_and(|l| pos.offset >= l.content.end)
    }

    fn is_start_of_line(&self, pos: Pos) -> bool {
        self.line_of(pos).is_some_and(|l| pos.offset <= l.content.start)
    }

    /// The next visible position after the end of a paragraph (`VisiblePosition::next`): past
    /// its forced break, or the start of the next content.
    fn after_paragraph_break(&self, doc: &BaseDocument, end: Pos) -> Option<Pos> {
        if let Some(tl) = self.root_layout(doc, end) {
            // Past the break, when a line of this root follows it (after a `<br>` that ends a
            // block, the next position is in the next block).
            if tl.text[end.offset.min(tl.text.len())..].starts_with('\n') {
                let after = end.offset + 1;
                let lines = self.root_of.get(&end.node).map(|&r| &self.roots[r].lines);
                if lines.is_some_and(|lines| lines.iter().any(|l| line_has_position(l, after, usize::MAX))) {
                    return Some(Pos { node: end.node, offset: after });
                }
            }
        }
        let g = self.g(end)?;
        let index = self.runs.partition_point(|r| r.g <= g);
        for run in &self.runs[index..] {
            match run.kind {
                RunKind::Atom { node } => return Some(Pos { node, offset: 0 }),
                RunKind::Text { root, start, end: run_end } => {
                    let info = &self.roots[root];
                    if Some(info.id) == Some(end.node) {
                        continue;
                    }
                    // The first visible content of the run.
                    let first = info.lines.iter().find(|l| line_has_position(l, start, run_end));
                    if let Some(line) = first {
                        return Some(Pos { node: info.id, offset: line.content.start.max(start) });
                    }
                }
            }
        }
        None
    }

    /// Expands `start..end` to a granularity (`VisibleSelection::expandUsingGranularity`).
    pub(crate) fn expand(&self, doc: &BaseDocument, start: Pos, end: Pos, granularity: Granularity) -> (Pos, Pos) {
        match granularity {
            Granularity::Character => (start, end),
            Granularity::Word => {
                let side_for = |p: Pos| {
                    let at_end = Some(p) == self.last_pos();
                    if at_end || (self.is_end_of_line(p) && !self.is_start_of_line(p) && !self.is_end_of_paragraph(doc, p)) {
                        WordSide::Left
                    } else {
                        WordSide::Right
                    }
                };
                // `startOfWord` / `endOfWord`: at a paragraph's end the word to the right is
                // empty (the paragraph break), and at its start so is the word to the left.
                let start_side = side_for(start);
                let new_start = if start_side == WordSide::Right && self.is_end_of_paragraph(doc, start) {
                    start
                } else {
                    self.word(doc, start, start_side).map_or(start, |w| w.0)
                };
                let end_side = side_for(end);
                let word_end = if (end_side == WordSide::Right && self.is_end_of_paragraph(doc, end))
                    || (end_side == WordSide::Left && self.is_start_of_paragraph(doc, end))
                {
                    end
                } else {
                    self.word(doc, end, end_side).map_or(end, |w| w.1)
                };
                let mut new_end = word_end;
                if self.is_end_of_paragraph(doc, end) {
                    new_end = self.after_paragraph_break(doc, word_end).unwrap_or(word_end);
                }
                if self.cmp(new_end, new_start) == std::cmp::Ordering::Less {
                    (new_start, new_start)
                } else {
                    (new_start, new_end)
                }
            }
            Granularity::Paragraph => {
                let new_start = self.paragraph(doc, start).map_or(start, |p| Pos { node: start.node, offset: p.start });
                let para_end = self.paragraph(doc, end).map_or(end, |p| Pos { node: end.node, offset: p.end });
                let new_end = self.after_paragraph_break(doc, para_end).unwrap_or(para_end);
                (new_start, new_end)
            }
        }
    }

    /// The selection axis in document order, for find in the body (`document/find.rs`): each
    /// text run as its inline root, the root's index and the run's range of the root's layout
    /// text, or a block-level replaced element.
    pub(crate) fn text_runs(&self) -> impl Iterator<Item = AxisRun> + '_ {
        self.runs.iter().map(|run| match run.kind {
            RunKind::Text { root, start, end } => AxisRun::Text { root: self.roots[root].id, range: start..end },
            RunKind::Atom { node } => AxisRun::Atom(node),
        })
    }

    pub(crate) fn cmp(&self, a: Pos, b: Pos) -> std::cmp::Ordering {
        self.g(a).unwrap_or(0).cmp(&self.g(b).unwrap_or(0))
    }

    /// The whole document's content (Select All).
    pub(crate) fn all(&self) -> Option<(Pos, Pos)> {
        // From the first to the last visible position.
        let first = self.runs.iter().find_map(|r| self.visible_start(r))?;
        let last = self.runs.iter().rev().find_map(|r| self.visible_end(r))?;
        Some((first, last))
    }

    fn visible_start(&self, run: &Run) -> Option<Pos> {
        match run.kind {
            RunKind::Atom { node } => Some(Pos { node, offset: 0 }),
            RunKind::Text { root, start, end } => {
                let info = &self.roots[root];
                info.lines
                    .iter()
                    .find(|l| line_has_position(l, start, end))
                    .map(|l| Pos { node: info.id, offset: l.content.start.max(start) })
            }
        }
    }

    fn visible_end(&self, run: &Run) -> Option<Pos> {
        match run.kind {
            RunKind::Atom { node } => Some(Pos { node, offset: 1 }),
            RunKind::Text { root, start, end } => {
                let info = &self.roots[root];
                info.lines
                    .iter()
                    .rev()
                    .find(|l| line_has_position(l, start, end))
                    .map(|l| Pos { node: info.id, offset: l.content.end.min(end) })
            }
        }
    }

    // ----- selected ranges ------------------------------------------------------------------

    /// The selected layout range of each inline root in `start..end`, in order, and the
    /// selected block-level replaced elements.
    fn selected_ranges(&self, start: Pos, end: Pos) -> (Vec<(usize, Range<usize>)>, Vec<NodeId>) {
        let (Some(gs), Some(ge)) = (self.g(start), self.g(end)) else { return (Vec::new(), Vec::new()) };
        let mut roots: Vec<(usize, Range<usize>)> = Vec::new();
        let mut atoms = Vec::new();
        for run in &self.runs {
            if run.end_g() < gs || run.g > ge {
                continue;
            }
            match run.kind {
                RunKind::Text { root, start, end } => {
                    let s = start + gs.saturating_sub(run.g).min(end - start);
                    let e = start + ge.saturating_sub(run.g).min(end - start);
                    if let Some(last) = roots.iter_mut().find(|(r, _)| *r == root) {
                        last.1.start = last.1.start.min(s);
                        last.1.end = last.1.end.max(e);
                    } else {
                        roots.push((root, s..e));
                    }
                }
                RunKind::Atom { node } => {
                    if run.g >= gs && run.end_g() <= ge {
                        atoms.push(node);
                    }
                }
            }
        }
        (roots, atoms)
    }
}

// ----- the selection's text (WebKit's TextIterator) ------------------------------------------

struct TextIter<'a> {
    doc: &'a BaseDocument,
    model: &'a Model,
    flavor: TextFlavor,
    /// Selected layout range of each inline root.
    selected: HashMap<NodeId, Range<usize>>,
    out: String,
    has_emitted: bool,
    last_char: Option<char>,
    last_text_node: bool,
    start_container: NodeId,
}

fn first_child(doc: &BaseDocument, n: NodeId) -> Option<NodeId> {
    doc.get_node(n)?.children.first().copied()
}

fn next_sibling(doc: &BaseDocument, n: NodeId) -> Option<NodeId> {
    let node = doc.get_node(n)?;
    let parent = doc.get_node(node.parent?)?;
    let i = parent.children.iter().position(|&c| c == n)?;
    parent.children.get(i + 1).copied()
}

fn previous_sibling(doc: &BaseDocument, n: NodeId) -> Option<NodeId> {
    let node = doc.get_node(n)?;
    let parent = doc.get_node(node.parent?)?;
    let i = parent.children.iter().position(|&c| c == n)?;
    i.checked_sub(1).map(|i| parent.children[i])
}

fn next_skipping_children(doc: &BaseDocument, mut n: NodeId) -> Option<NodeId> {
    loop {
        if let Some(s) = next_sibling(doc, n) {
            return Some(s);
        }
        n = doc.get_node(n)?.parent?;
    }
}

fn next_in_preorder(doc: &BaseDocument, n: NodeId) -> Option<NodeId> {
    first_child(doc, n).or_else(|| next_skipping_children(doc, n))
}

fn is_descendant_of(doc: &BaseDocument, n: NodeId, ancestor: NodeId) -> bool {
    let mut current = doc.get_node(n).and_then(|n| n.parent);
    while let Some(id) = current {
        if id == ancestor {
            return true;
        }
        current = doc.get_node(id).and_then(|n| n.parent);
    }
    false
}

fn is_visible(node: &Node) -> bool {
    use style::computed_values::visibility::T as Visibility;
    node.primary_styles().is_none_or(|s| matches!(s.get_inherited_box().visibility, Visibility::Visible))
}

/// Whether WebKit gives an element a renderer.
fn element_has_renderer(node: &Node) -> bool {
    match display(node) {
        Some((DisplayOutside::None, _)) | None => false,
        Some((_, DisplayInside::Contents)) => false,
        Some(_) => true,
    }
}

fn is_display_contents(node: &Node) -> bool {
    matches!(display(node), Some((_, DisplayInside::Contents)))
}

/// The element a text node is rendered in (skipping `display: contents` ancestors).
fn rendered_parent(doc: &BaseDocument, n: &Node) -> Option<NodeId> {
    let mut parent = n.parent?;
    loop {
        let p = doc.get_node(parent)?;
        if is_display_contents(p) {
            parent = p.parent?;
            continue;
        }
        return element_has_renderer(p).then_some(parent);
    }
}

fn is_inline_level(node: &Node) -> bool {
    if node.is_text_node() {
        return true;
    }
    matches!(display(node), Some((DisplayOutside::Inline, _))) && !is_floating_or_out_of_flow(node)
}

/// Whether WebKit gives a text node a renderer (`Text::textRendererIsNeeded`).
fn text_has_renderer(doc: &BaseDocument, n: &Node) -> bool {
    use style::computed_values::white_space_collapse::T as Collapse;
    let Some(text) = n.text_data() else { return false };
    let Some(parent_id) = rendered_parent(doc, n) else { return false };
    let Some(parent) = doc.get_node(parent_id) else { return false };
    if !text.content.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')) {
        return true;
    }
    if text.content.is_empty() {
        return false;
    }
    if let Some((_, inside)) = display(parent) {
        if matches!(
            inside,
            DisplayInside::Table
                | DisplayInside::TableRow
                | DisplayInside::TableRowGroup
                | DisplayInside::TableHeaderGroup
                | DisplayInside::TableFooterGroup
                | DisplayInside::TableColumn
                | DisplayInside::TableColumnGroup
        ) {
            return false;
        }
    }
    if parent.primary_styles().is_some_and(|s| !matches!(s.get_inherited_text().white_space_collapse, Collapse::Collapse)) {
        return true;
    }
    // The previous and next siblings that are rendered.
    let rendered = |id: NodeId| {
        doc.get_node(id).is_some_and(|c| if c.is_text_node() { c.text_data().is_some_and(|t| !t.content.trim().is_empty()) } else { c.is_element() && element_has_renderer(c) })
    };
    let mut previous = previous_sibling(doc, n.id);
    while let Some(p) = previous {
        if rendered(p) {
            break;
        }
        previous = previous_sibling(doc, p);
    }
    let previous = previous.and_then(|p| doc.get_node(p));
    if previous.is_some_and(|p| tag(p) == Some("br")) {
        return false;
    }
    let parent_inline = matches!(display(parent), Some((DisplayOutside::Inline, DisplayInside::Flow)));
    if parent_inline {
        return !previous.is_some_and(|p| !is_inline_level(p));
    }
    let children_inline = parent.flags.is_inline_root();
    if !children_inline && previous.is_none_or(|p| !is_inline_level(p)) {
        return false;
    }
    // White space at the start of a block goes away.
    previous.is_some()
}

fn has_renderer(doc: &BaseDocument, id: NodeId) -> bool {
    let Some(n) = doc.get_node(id) else { return false };
    match &n.data {
        NodeData::Text(_) => text_has_renderer(doc, n),
        NodeData::Element(_) => element_has_renderer(n),
        _ => false,
    }
}

fn is_table_cell(node: &Node) -> bool {
    matches!(display(node), Some((_, DisplayInside::TableCell)))
}

fn is_body(node: &Node) -> bool {
    tag(node) == Some("body")
}

/// `shouldEmitNewlinesBeforeAndAfterNode`.
fn newlines_around(doc: &BaseDocument, id: NodeId) -> bool {
    let Some(n) = doc.get_node(id) else { return false };
    if !n.is_element() {
        return false;
    }
    if !element_has_renderer(n) {
        return matches!(
            tag(n),
            Some("blockquote" | "dd" | "div" | "dl" | "dt" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr" | "li" | "listing" | "ol" | "p" | "pre" | "tr" | "ul")
        );
    }
    if is_table_cell(n) {
        return false;
    }
    let Some((outside, inside)) = display(n) else { return false };
    if inside == DisplayInside::TableRow {
        // Rows of a block-level table.
        let mut table = n.parent.and_then(|p| doc.get_node(p));
        while let Some(t) = table {
            if matches!(display(t), Some((_, DisplayInside::Table))) {
                return !matches!(display(t), Some((DisplayOutside::Inline, _)));
            }
            table = t.parent.and_then(|p| doc.get_node(p));
        }
        return true;
    }
    if outside == DisplayOutside::Inline || is_replaced(n) {
        return false;
    }
    let block = matches!(
        inside,
        DisplayInside::Flow | DisplayInside::FlowRoot | DisplayInside::Table | DisplayInside::Flex | DisplayInside::Grid | DisplayInside::WebkitBox
    ) && matches!(outside, DisplayOutside::Block | DisplayOutside::TableCaption);
    block && !is_floating_or_out_of_flow(n) && !is_body(n) && !matches!(tag(n), Some("input" | "textarea"))
}

/// `shouldEmitNewlineAfterNode`: and some later node is rendered.
fn newline_after(doc: &BaseDocument, id: NodeId) -> bool {
    if !newlines_around(doc, id) {
        return false;
    }
    let mut next = next_skipping_children(doc, id);
    while let Some(n) = next {
        if has_renderer(doc, n) {
            return true;
        }
        next = next_in_preorder(doc, n);
    }
    false
}

/// `shouldEmitExtraNewlineForNode`: a paragraph or heading whose collapsed bottom margin is at
/// least half its font size.
fn extra_newline(doc: &BaseDocument, id: NodeId) -> bool {
    let Some(n) = doc.get_node(id) else { return false };
    if !matches!(tag(n), Some("p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6")) || !element_has_renderer(n) {
        return false;
    }
    let l = n.final_layout();
    if l.size.height <= 0.0 {
        return false;
    }
    let margin = collapsed_margin_after(doc, n) as i32;
    let font_size = n.primary_styles().map_or(16.0, |s| s.get_font().font_size.computed_size().px()) as i32;
    margin * 2 >= font_size
}

/// A block's bottom margin collapsed with its last child's (`collapsedMarginAfter`).
fn collapsed_margin_after(doc: &BaseDocument, n: &Node) -> f32 {
    let l = n.final_layout();
    let mut margin = l.margin.bottom.max(0.0);
    if l.padding.bottom == 0.0 && l.border.bottom == 0.0 && !n.flags.is_inline_root() {
        let last = layout_children(n)
            .into_iter()
            .rev()
            .filter_map(|c| doc.get_node(c))
            .find(|c| (c.is_element() || c.is_anonymous()) && element_or_anon_in_flow(c));
        if let Some(last) = last {
            if matches!(display(last), Some((DisplayOutside::Block, DisplayInside::Flow))) {
                margin = margin.max(collapsed_margin_after(doc, last));
            }
        }
    }
    margin
}

fn element_or_anon_in_flow(n: &Node) -> bool {
    !is_floating_or_out_of_flow(n) && display(n).is_some_and(|(o, _)| o != DisplayOutside::None)
}

fn table_of(doc: &BaseDocument, cell: &Node) -> Option<NodeId> {
    let mut current = cell.parent.and_then(|p| doc.get_node(p));
    while let Some(c) = current {
        if matches!(display(c), Some((_, DisplayInside::Table))) {
            return Some(c.id);
        }
        current = c.parent.and_then(|p| doc.get_node(p));
    }
    None
}

/// `shouldEmitTabBeforeNode`: every table cell but the table's first.
fn tab_before(doc: &BaseDocument, id: NodeId) -> bool {
    let Some(n) = doc.get_node(id) else { return false };
    if !is_table_cell(n) || !element_has_renderer(n) {
        return false;
    }
    let Some(table) = table_of(doc, n) else { return false };
    // The first rendered cell of the table, in tree order.
    let mut current = first_child(doc, table);
    while let Some(c) = current {
        if c == id {
            return false;
        }
        if doc.get_node(c).is_some_and(|c| is_table_cell(c) && element_has_renderer(c)) {
            return true;
        }
        current = next_in_preorder(doc, c).filter(|&n| is_descendant_of(doc, n, table));
    }
    false
}

/// `shouldEmitSpaceBeforeAndAfterNode`: inline tables.
fn space_around(doc: &BaseDocument, id: NodeId) -> bool {
    doc.get_node(id).is_some_and(|n| matches!(display(n), Some((DisplayOutside::Inline, DisplayInside::Table))))
}

/// The inline root that lays out a node (its nearest layout ancestor that is one).
fn inline_root_of<'a>(doc: &'a BaseDocument, n: &'a Node) -> Option<&'a Node> {
    let mut current = n;
    for _ in 0..64 {
        let parent = layout_parent(doc, current)?;
        current = doc.get_node(parent)?;
        if current.flags.is_inline_root() && current.element_data().is_some_and(|e| e.inline_layout_data.is_some()) {
            return Some(current);
        }
    }
    None
}

impl TextIter<'_> {
    fn emit(&mut self, c: char) {
        self.out.push(c);
        self.has_emitted = true;
        self.last_char = Some(c);
    }

    fn run(&mut self, start: NodeId, end: NodeId, end_exclusive: bool) {
        let doc = self.doc;
        let past_end = if end_exclusive { Some(end) } else { next_in_preorder(doc, end) };
        let mut current = Some(start);
        while let Some(n) = current {
            if Some(n) == past_end {
                break;
            }
            let mut handled_children = false;
            if !has_renderer(doc, n) {
                handled_children = doc.get_node(n).is_some_and(|n| !is_display_contents(n));
            } else {
                let node = doc.get_node(n).unwrap();
                if node.is_text_node() {
                    self.handle_text(node);
                } else if is_replaced(node) {
                    self.handle_replaced(node);
                } else {
                    self.handle_element(node);
                }
            }
            // Next node in a depth-first walk, exiting the nodes climbed out of.
            let mut next = if handled_children { None } else { first_child(doc, n) };
            if next.is_none() {
                next = next_sibling(doc, n);
                if next.is_none() {
                    let past_end_reached = next_in_preorder(doc, n) == past_end;
                    let mut cur = n;
                    let mut parent = doc.get_node(n).and_then(|n| n.parent);
                    while next.is_none() {
                        let Some(p) = parent else { break };
                        if (past_end_reached && p == end) || is_descendant_of(doc, end, p) {
                            return;
                        }
                        let have_renderer = has_renderer(doc, cur);
                        cur = p;
                        parent = doc.get_node(cur).and_then(|n| n.parent);
                        if have_renderer {
                            self.exit(cur);
                        }
                        next = next_sibling(doc, cur);
                    }
                }
            }
            current = next;
        }
    }

    fn handle_text(&mut self, n: &Node) {
        let doc = self.doc;
        if rendered_parent(doc, n).and_then(|p| doc.get_node(p)).is_some_and(|p| !is_visible(p)) {
            return;
        }
        self.last_text_node = true;
        let Some(root) = inline_root_of(doc, n) else { return };
        let Some(selected) = self.selected.get(&root.id).cloned() else { return };
        let Some(tl) = root.element_data().and_then(|e| e.inline_layout_data.as_ref()) else { return };
        let Some(range) = tl.offset_map.layout_range(n.id) else { return };
        let start = range.start.max(selected.start);
        let end = range.end.min(selected.end);
        if start >= end {
            return;
        }
        let Some(&ri) = self.model.root_of.get(&root.id) else { return };
        let lines = &self.model.roots[ri].lines;
        let text = &tl.text[start..end];
        for (i, c) in text.char_indices() {
            let at = start + i;
            if c == BOX_CHAR && tl.is_inline_box_char(at) {
                continue;
            }
            // Collapsible white space that CSS removes at a line's start or end isn't text
            // WebKit emits; at a soft wrap it emits one space between the lines' text.
            if tl.offset_map.is_collapsible_space(at, c) {
                let index = lines.iter().position(|l| l.range.start <= at && at < l.range.end);
                if let Some(index) = index {
                    let line = &lines[index];
                    let soft_wrap = !line.hard && index + 1 < lines.len() && at == line.content.end;
                    if at < line.content.start || (at >= line.content.end && !soft_wrap) {
                        continue;
                    }
                }
            }
            let c = if c == '\u{a0}' && self.flavor == TextFlavor::Pasteboard { ' ' } else { c };
            self.emit(c);
        }
    }

    fn handle_replaced(&mut self, n: &Node) {
        if !is_visible(n) {
            return;
        }
        self.has_emitted = true;
        if self.flavor == TextFlavor::Pasteboard && tag(n) == Some("img") {
            if let Some(alt) = n.attr(local_name!("alt")).filter(|a| !a.is_empty()) {
                let alt = alt.to_owned();
                self.out.push_str(&alt);
                self.last_char = alt.chars().last();
                return;
            }
        }
        self.last_char = None;
    }

    fn handle_element(&mut self, n: &Node) {
        if tag(n) == Some("br") {
            self.emit('\n');
            return;
        }
        // `representNodeOffsetZero`.
        let doc = self.doc;
        let c = if tab_before(doc, n.id) {
            '\t'
        } else if newlines_around(doc, n.id) {
            '\n'
        } else if space_around(doc, n.id) {
            ' '
        } else {
            return;
        };
        if self.represent_offset_zero(n.id) {
            self.emit(c);
        }
    }

    /// `shouldRepresentNodeOffsetZero`.
    fn represent_offset_zero(&self, n: NodeId) -> bool {
        if self.last_char == Some('\n') {
            return false;
        }
        if self.has_emitted {
            return true;
        }
        if n == self.start_container {
            return false;
        }
        !is_descendant_of(self.doc, n, self.start_container)
    }

    fn exit(&mut self, n: NodeId) {
        if !self.has_emitted {
            return;
        }
        let doc = self.doc;
        let mut emitted = false;
        if self.last_text_node && newline_after(doc, n) {
            let extra = extra_newline(doc, n);
            if self.last_char != Some('\n') {
                self.emit('\n');
                emitted = true;
                if extra {
                    self.emit('\n');
                }
            } else if extra {
                self.emit('\n');
                emitted = true;
            }
        }
        if !emitted && space_around(doc, n) {
            self.emit(' ');
        }
    }
}

impl Model {
    /// The selection's text, as WebKit's `TextIterator` writes it.
    pub(crate) fn text(&self, doc: &BaseDocument, start: Pos, end: Pos, flavor: TextFlavor) -> String {
        let (roots, _) = self.selected_ranges(start, end);
        let selected: HashMap<NodeId, Range<usize>> = roots.into_iter().map(|(r, range)| (self.roots[r].id, range)).collect();
        let start_point = self.dom_point(doc, start, Affinity::Downstream);
        let end_point = self.dom_point(doc, end, Affinity::Upstream);
        let start_leaf = self.leaf(doc, start_point, true);
        let end_leaf = self.leaf(doc, end_point, false);
        let (Some(start_leaf), Some(end_leaf)) = (start_leaf, end_leaf) else { return String::new() };
        let end_exclusive = self.ends_before(doc, end_point);
        let mut iter = TextIter {
            doc,
            model: self,
            flavor,
            selected,
            out: String::new(),
            has_emitted: false,
            last_char: None,
            last_text_node: false,
            start_container: start_leaf,
        };
        iter.run(start_leaf, end_leaf, end_exclusive);
        iter.out.replace('\0', "")
    }

    /// Whether a range ending at `point` ends before its leaf (a `<br>`, inline box or replaced
    /// element at offset 0) rather than in or after it.
    fn ends_before(&self, doc: &BaseDocument, point: DomPoint) -> bool {
        point.offset == 0 && !self.root_of.contains_key(&point.node) && doc.get_node(point.node).is_some_and(|n| n.is_element())
    }

    /// The DOM node a boundary point's walk starts (or ends) at.
    fn leaf(&self, doc: &BaseDocument, point: DomPoint, start: bool) -> Option<NodeId> {
        let n = doc.get_node(point.node)?;
        if n.is_text_node() {
            return Some(point.node);
        }
        if self.root_of.contains_key(&point.node) {
            // An inline root without text nodes: its first (or last) descendant.
            let mut current = point.node;
            loop {
                let node = doc.get_node(current)?;
                let child = if start { node.children.first() } else { node.children.last() };
                match child {
                    Some(&c) => current = c,
                    None => return Some(current),
                }
            }
        }
        // A `<br>`, inline box or replaced element: before (0) or after (1) it.
        if start && point.offset >= 1 && !is_replaced(n) {
            return next_skipping_children(doc, point.node).or(Some(point.node));
        }
        Some(point.node)
    }

    // ----- client rects ----------------------------------------------------------------------

    /// `Range.getClientRects()` of the selection, in absolute CSS px: the boxes of elements
    /// selected whole (whose parent isn't) and the selected part of each text node per line.
    pub(crate) fn client_rects(&self, doc: &BaseDocument, start: Pos, end: Pos, whole: bool) -> Vec<Rect> {
        let (roots, atoms) = self.selected_ranges(start, end);
        let start_leaf = self.leaf(doc, self.dom_point(doc, start, Affinity::Downstream), true);
        let end_point = self.dom_point(doc, end, Affinity::Upstream);
        let end_leaf = self.leaf(doc, end_point, false);
        let (Some(mut first), Some(mut last)) = (start_leaf, end_leaf) else { return Vec::new() };
        let mut end_exclusive = self.ends_before(doc, end_point);
        // Select All's ends: before and after the outermost table that starts or ends the
        // document (tables' outer edges are candidate positions in WebKit's editing).
        let mut end_container = last;
        if whole {
            if let Some(table) = outermost_table(doc, first) {
                first = table;
            }
            if let Some(table) = outermost_table(doc, last) {
                end_container = table;
                let mut deepest = table;
                while let Some(&child) = doc.get_node(deepest).and_then(|n| n.children.last()) {
                    deepest = child;
                }
                last = deepest;
                end_exclusive = false;
            }
        }
        let stop = if end_exclusive { Some(last) } else { next_in_preorder(doc, last) };
        // Elements inside the range, less the ancestors of its end.
        let mut nodes = Vec::new();
        let mut current = Some(first);
        while let Some(n) = current {
            if Some(n) == stop {
                break;
            }
            nodes.push(n);
            current = next_in_preorder(doc, n);
        }
        let mut selected_elements: HashSet<NodeId> = nodes.iter().copied().filter(|&n| doc.get_node(n).is_some_and(|n| n.is_element())).collect();
        let mut ancestor = doc.get_node(end_container).and_then(|n| n.parent);
        while let Some(a) = ancestor {
            selected_elements.remove(&a);
            ancestor = doc.get_node(a).and_then(|n| n.parent);
        }
        let selected: HashMap<NodeId, Range<usize>> = roots.iter().map(|(r, range)| (self.roots[*r].id, range.clone())).collect();
        let mut rects = Vec::new();
        for &n in &nodes {
            let Some(node) = doc.get_node(n) else { continue };
            if node.is_element() {
                if selected_elements.contains(&n) && node.parent.is_none_or(|p| !selected_elements.contains(&p)) && element_has_renderer(node) {
                    if let Some(fragments) = doc.inline_fragment_rects(n) {
                        rects.extend(fragments.map(|r| Rect::new(r.x as f32, r.y as f32, (r.x + r.width) as f32, (r.y + r.height) as f32)));
                    } else if let Some(r) = table_part_rect(doc, node) {
                        rects.push(r);
                    } else if let Some(r) = doc.get_client_bounding_rect(n) {
                        rects.push(Rect::new(r.x as f32, r.y as f32, (r.x + r.width) as f32, (r.y + r.height) as f32));
                    }
                }
            } else if node.is_text_node() && text_has_renderer(doc, node) {
                let Some(root) = inline_root_of(doc, node) else { continue };
                let Some(&ri) = self.root_of.get(&root.id) else { continue };
                let Some(sel) = selected.get(&root.id) else { continue };
                let Some(tl) = root.element_data().and_then(|e| e.inline_layout_data.as_ref()) else { continue };
                let Some(range) = tl.offset_map.layout_range(n) else { continue };
                let (s, e) = (range.start.max(sel.start), range.end.min(sel.end));
                if s >= e && !(range.is_empty() && sel.start <= range.start && range.start <= sel.end) {
                    continue;
                }
                for index in 0..self.roots[ri].lines.len() {
                    let line = &self.roots[ri].lines[index];
                    if line.range.end <= s && !(s == e && line.range.end == s) || line.range.start >= e && s != e {
                        continue;
                    }
                    // One rect per text box: WebKit's inline layout ends a text box after
                    // white space that collapsed (a run of more than one character), and white
                    // space hanging at a line end is in none.
                    let pieces = self.pieces(doc, ri, index);
                    let mut current: Option<Rect> = None;
                    for p in pieces.iter().filter(|p| p.kind == PieceKind::Text) {
                        if !(p.range.start >= s && p.range.end <= e && p.range.start < p.range.end) {
                            continue;
                        }
                        let r = current.get_or_insert(Rect::new(p.x0, p.top, p.x1, p.bottom));
                        r.x0 = r.x0.min(p.x0);
                        r.x1 = r.x1.max(p.x1);
                        r.y0 = p.top;
                        r.y1 = p.bottom;
                        if is_collapsed_white_space(doc, tl, p.range.clone()) {
                            rects.extend(current.take());
                        }
                    }
                    rects.extend(current);
                }
            }
        }
        for atom in atoms {
            if !nodes.contains(&atom) {
                if let Some(n) = doc.get_node(atom) {
                    rects.push(border_box(n));
                }
            }
        }
        rects
    }

    // ----- the highlight ------------------------------------------------------------------------

    /// The selection highlight: rectangles per node for blitz-paint, snapped to device pixels
    /// (`device` per CSS px).
    pub(crate) fn paint(&self, doc: &BaseDocument, start: Pos, end: Pos, color: [f32; 4], device: f32) -> SelectionPaint {
        // Per node: the rects drawn under its text, and over its content.
        let mut groups: HashMap<NodeId, (Vec<Rect>, Vec<Rect>)> = HashMap::new();
        let (Some(gs), Some(ge)) = (self.g(start), self.g(end)) else { return SelectionPaint::default() };
        if gs >= ge {
            return SelectionPaint::default();
        }
        let (roots, atoms) = self.selected_ranges(start, end);
        let snap = |v: f32| (v * device).round() / device;
        let mut selection_roots: Vec<NodeId> = Vec::new();

        // Text boxes and line gaps.
        for (ri, range) in &roots {
            let info = &self.roots[*ri];
            let Some(root_node) = doc.get_node(info.id) else { continue };
            let sr = selection_root_of(doc, root_node);
            if !selection_roots.contains(&sr) {
                selection_roots.push(sr);
            }
            let sr_box = doc.get_node(sr).map(content_box).unwrap_or_default();
            for index in 0..info.lines.len() {
                let line = &info.lines[index];
                if line.content.start >= line.content.end && !line.range.is_empty() && line.content.is_empty() {
                    // A line with nothing but a break or white space.
                    if line.range.start >= range.end || line.range.end <= range.start {
                        continue;
                    }
                }
                let pieces = self.pieces(doc, *ri, index);
                let boxes: Vec<&Piece> = pieces.iter().filter(|p| matches!(p.kind, PieceKind::Text | PieceKind::Box(_))).collect();
                // A `<br>` ending the line is a box of its own, which a selection ending just
                // after it ends in (a preserved newline isn't).
                let line_end = boxes.iter().map(|p| p.range.end).max().map(|o| if self.ends_with_br(doc, info.id, line) { line.range.end } else { o });
                let (Some(lg0), Some(lg1)) = (
                    boxes.iter().map(|p| p.range.start).min().and_then(|o| self.g(Pos { node: info.id, offset: o })),
                    line_end.and_then(|o| self.g(Pos { node: info.id, offset: o })),
                ) else {
                    continue;
                };
                // A selection starting just after an atomic inline that ends the line (an image
                // on a line of its own) starts in that line: WebKit's start renderer is the image
                // (the upstream position), whose state is Start whatever the offset, so the line
                // fills its right gap from the image, which isn't tinted.
                let trailing_box = boxes.iter().filter(|p| matches!(p.kind, PieceKind::Box(_))).find(|p| Some(p.range.end) == line_end && self.g(Pos { node: info.id, offset: p.range.end }) == Some(gs));
                let contains_start = (lg0 <= gs && gs < lg1) || (gs == lg1 && trailing_box.is_some());
                let contains_end = lg0 < ge && ge <= lg1;
                let state = match (contains_start, contains_end) {
                    (true, true) => State::Both,
                    (true, false) => State::Start,
                    (false, true) => State::End,
                    _ if gs < lg0 && ge > lg1 => State::Inside,
                    _ => State::None,
                };
                if state == State::None {
                    continue;
                }
                let selected: Vec<&&Piece> = boxes.iter().filter(|p| p.range.start < range.end && p.range.end > range.start).collect();
                let mut tints = Vec::new();
                let group = groups.entry(info.id).or_default();
                for p in &selected {
                    match p.kind {
                        PieceKind::Text => group.0.push(Rect::new(snap(p.x0), snap(line.sel_top), snap(p.x1), snap(line.sel_bottom))),
                        PieceKind::Box(node) => {
                            if let Some(n) = doc.get_node(node) {
                                if is_replaced(n) {
                                    let b = border_box(n);
                                    tints.push((node, Rect::new(snap(b.x0), snap(b.y0), snap(b.x1), snap(b.y1))));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                for (node, r) in tints {
                    groups.entry(node).or_default().1.push(r);
                }
                let group = groups.entry(info.id).or_default();
                let (left, right) = gap_info(state);
                let first_left = selected.iter().map(|p| p.x0).fold(f32::INFINITY, f32::min);
                let last_right = selected.iter().map(|p| p.x1).chain(trailing_box.map(|p| p.x1)).fold(f32::NEG_INFINITY, f32::max);
                if left && first_left.is_finite() {
                    group.0.push(Rect::new(snap(sr_box.x0), snap(line.sel_top), snap(first_left), snap(line.sel_bottom)));
                }
                if right && last_right.is_finite() {
                    group.0.push(Rect::new(snap(last_right), snap(line.sel_top), snap(sr_box.x1), snap(line.sel_bottom)));
                }
            }
        }
        for atom in &atoms {
            if let Some(n) = doc.get_node(*atom) {
                let b = border_box(n);
                groups.entry(*atom).or_default().1.push(Rect::new(snap(b.x0), snap(b.y0), snap(b.x1), snap(b.y1)));
                let sr = n.layout_parent.get().and_then(|p| doc.get_node(p)).map_or(n.id, |p| selection_root_of(doc, p));
                if !selection_roots.contains(&sr) {
                    selection_roots.push(sr);
                }
            }
        }
        // Every selection root around the selected content fills its gaps.
        let mut i = 0;
        while i < selection_roots.len() {
            let sr = selection_roots[i];
            if let Some(parent) = doc.get_node(sr).and_then(|n| layout_parent(doc, n)).and_then(|p| doc.get_node(p)) {
                let outer = selection_root_of(doc, parent);
                if outer != sr && !selection_roots.contains(&outer) {
                    selection_roots.push(outer);
                }
            }
            i += 1;
        }
        for sr in selection_roots {
            let Some(n) = doc.get_node(sr) else { continue };
            let sr_box = content_box(n);
            let mut cursor = GapCursor { top: border_box(n).y0 };
            let mut gaps: Vec<(NodeId, Rect)> = Vec::new();
            let cx = GapContext { model: self, doc, gs, ge, sr_box };
            cx.selection_gaps(n, &mut cursor, &mut gaps);
            let state = self.state(sr, gs, ge);
            if !matches!(state, State::Both | State::End) {
                let b = border_box(n);
                cx.block_gap(n.id, cursor.top, b.y1, &mut gaps);
            }
            // WebKit paints a selection root's gaps after its contents (`paintSelection` in
            // the foreground phase), so over the backgrounds of the blocks in it.
            for (_, r) in gaps {
                groups.entry(sr).or_default().1.push(Rect::new(snap(r.x0), snap(r.y0), snap(r.x1), snap(r.y1)));
            }
        }

        let mut paint = SelectionPaint { color, nodes: HashMap::new() };
        for (id, (under_text, over_content)) in groups {
            let Some(n) = doc.get_node(id) else { continue };
            let origin = border_box(n);
            let local = |rects: Vec<Rect>| -> Vec<kurbo::Rect> {
                union_rects(rects)
                    .into_iter()
                    .map(|r| kurbo::Rect::new((r.x0 - origin.x0) as f64, (r.y0 - origin.y0) as f64, (r.x1 - origin.x0) as f64, (r.y1 - origin.y0) as f64))
                    .collect()
            };
            paint.nodes.insert(
                id,
                NodeSelectionPaint { under_text: local(under_text), over_content: local(over_content) },
            );
        }
        paint
    }

    /// Whether a line ends with a forced break that is a `<br>`.
    fn ends_with_br(&self, doc: &BaseDocument, root: NodeId, line: &LineInfo) -> bool {
        if !line.hard || line.range.is_empty() {
            return false;
        }
        let Some(tl) = doc.get_node(root).and_then(|n| n.element_data()).and_then(|e| e.inline_layout_data.as_ref()) else { return false };
        tl.offset_map
            .source_position(line.range.end - 1, Affinity::Downstream)
            .and_then(|(leaf, _)| doc.get_node(leaf))
            .is_some_and(|n| n.is_element())
    }

    fn state(&self, id: NodeId, gs: usize, ge: usize) -> State {
        let Some(&(g0, g1)) = self.extent_of.get(&id) else { return State::None };
        let cs = g0 <= gs && gs <= g1;
        let ce = g0 <= ge && ge <= g1;
        match (cs, ce) {
            (true, true) => State::Both,
            (true, false) => State::Start,
            (false, true) => State::End,
            _ if gs < g0 && g1 < ge => State::Inside,
            _ => State::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    None,
    Start,
    Inside,
    End,
    Both,
}

/// `getSelectionGapInfo` (left to right): which sides of a line or box to fill.
fn gap_info(state: State) -> (bool, bool) {
    match state {
        State::Inside => (true, true),
        State::End => (true, false),
        State::Start => (false, true),
        _ => (false, false),
    }
}

fn selection_root_of(doc: &BaseDocument, n: &Node) -> NodeId {
    let mut current = n;
    for _ in 0..256 {
        if is_selection_root(doc, current) {
            return current.id;
        }
        match layout_parent(doc, current).and_then(|p| doc.get_node(p)) {
            Some(p) => current = p,
            None => break,
        }
    }
    current.id
}

struct GapCursor {
    top: f32,
}

struct GapContext<'a> {
    model: &'a Model,
    doc: &'a BaseDocument,
    gs: usize,
    ge: usize,
    sr_box: Rect,
}

impl GapContext<'_> {
    fn block_gap(&self, owner: NodeId, top: f32, bottom: f32, out: &mut Vec<(NodeId, Rect)>) {
        let r = Rect::new(self.sr_box.x0, top, self.sr_box.x1, bottom);
        if !r.is_empty() {
            out.push((owner, r));
        }
    }

    /// `RenderBlock::selectionGaps` for a block in the selection root.
    fn selection_gaps(&self, block: &Node, cursor: &mut GapCursor, out: &mut Vec<(NodeId, Rect)>) {
        if let Some(&root) = self.model.root_of.get(&block.id) {
            self.inline_gaps(block, root, cursor, out);
            return;
        }
        let block_flow = display(block).is_none_or(|(_, inside)| matches!(inside, DisplayInside::Flow | DisplayInside::FlowRoot | DisplayInside::TableCell))
            || block.is_anonymous();
        if !block_flow {
            return;
        }
        self.block_gaps(block, cursor, out);
    }

    /// `RenderBlock::blockSelectionGaps`.
    fn block_gaps(&self, block: &Node, cursor: &mut GapCursor, out: &mut Vec<(NodeId, Rect)>) {
        let doc = self.doc;
        let children: Vec<&Node> = layout_children(block).into_iter().filter_map(|c| doc.get_node(c)).filter(|c| c.is_element() || c.is_anonymous()).collect();
        let mut started = false;
        let mut saw_end = false;
        for child in children {
            let state = self.model.state(child.id, self.gs, self.ge);
            if !started {
                if state == State::None {
                    continue;
                }
                started = true;
            }
            if saw_end {
                break;
            }
            if matches!(state, State::Both | State::End) {
                saw_end = true;
            }
            if is_floating_or_out_of_flow(child) || display(child).is_some_and(|(o, _)| o == DisplayOutside::None) {
                continue;
            }
            // `shouldPaintSelectionGaps` needs some of the child selected.
            let paints_own = state != State::None && (is_selection_root(doc, child) || matches!(display(child), Some((_, DisplayInside::Table))));
            let leaf = self.model.atom_of.contains_key(&child.id);
            let b = border_box(child);
            if paints_own || (leaf && state != State::None) {
                if matches!(state, State::End | State::Inside) {
                    self.block_gap(block.id, cursor.top, b.y0, out);
                }
                let mut st = state;
                if paints_own && (st == State::Start || saw_end) {
                    st = State::None;
                }
                let (left, right) = gap_info(st);
                if left && b.x0 > self.sr_box.x0 {
                    out.push((block.id, Rect::new(self.sr_box.x0, b.y0, b.x0, b.y1)));
                }
                if right && self.sr_box.x1 > b.x1 {
                    out.push((block.id, Rect::new(b.x1, b.y0, self.sr_box.x1, b.y1)));
                }
                cursor.top = b.y1;
            } else if state != State::None {
                self.selection_gaps(child, cursor, out);
            }
        }
    }

    /// `RenderBlockFlow::inlineSelectionGaps` (the gaps beside lines are with the text).
    fn inline_gaps(&self, block: &Node, root: usize, cursor: &mut GapCursor, out: &mut Vec<(NodeId, Rect)>) {
        let state = self.model.state(block.id, self.gs, self.ge);
        let contains_start = matches!(state, State::Start | State::Both);
        let info = &self.model.roots[root];
        if info.lines.is_empty() {
            if contains_start {
                cursor.top = border_box(block).y1;
            }
            return;
        }
        let owner = block.layout_parent.get().unwrap_or(block.id);
        let mut last_selected: Option<usize> = None;
        for (index, line) in info.lines.iter().enumerate() {
            let content: Vec<Range<usize>> = vec![line.content.clone()];
            let (Some(lg0), Some(lg1)) = (
                self.model.g(Pos { node: info.id, offset: content[0].start }),
                self.model.g(Pos { node: info.id, offset: content[0].end }),
            ) else {
                continue;
            };
            if lg0 >= lg1 {
                continue;
            }
            let selected = (lg0 <= self.gs && self.gs < lg1) || (lg0 < self.ge && self.ge <= lg1) || (self.gs < lg0 && self.ge > lg1);
            if !selected {
                continue;
            }
            if !contains_start && last_selected.is_none() {
                self.block_gap(owner, cursor.top, line.sel_top, out);
            }
            last_selected = Some(index);
        }
        if contains_start && last_selected.is_none() {
            last_selected = Some(info.lines.len() - 1);
        }
        if let Some(index) = last_selected {
            if !matches!(state, State::End | State::Both) {
                cursor.top = info.lines[index].sel_bottom;
            }
        }
    }
}

/// The union of rectangles as rectangles that don't overlap (so a translucent highlight isn't
/// drawn twice anywhere).
fn union_rects(rects: Vec<Rect>) -> Vec<Rect> {
    let rects: Vec<Rect> = rects.into_iter().filter(|r| !r.is_empty()).collect();
    if rects.len() <= 1 {
        return rects;
    }
    let mut ys: Vec<f32> = rects.iter().flat_map(|r| [r.y0, r.y1]).collect();
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    ys.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    let mut out: Vec<Rect> = Vec::new();
    for band in ys.windows(2) {
        let (y0, y1) = (band[0], band[1]);
        let mut spans: Vec<(f32, f32)> = rects.iter().filter(|r| r.y0 <= y0 + 1e-4 && r.y1 >= y1 - 1e-4).map(|r| (r.x0, r.x1)).collect();
        if spans.is_empty() {
            continue;
        }
        spans.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let mut merged: Vec<(f32, f32)> = Vec::new();
        for (a, b) in spans {
            match merged.last_mut() {
                Some(last) if a <= last.1 + 1e-4 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        for (x0, x1) in merged {
            // Extend a rectangle of the band above with the same span.
            if let Some(prev) = out.iter_mut().rev().find(|r| (r.y1 - y0).abs() < 1e-4 && (r.x0 - x0).abs() < 1e-4 && (r.x1 - x1).abs() < 1e-4) {
                prev.y1 = y1;
            } else {
                out.push(Rect::new(x0, y0, x1, y1));
            }
        }
    }
    out
}

// ----- selecting -------------------------------------------------------------------------------

impl Model {
    pub(crate) fn state_for(&self, doc: &BaseDocument, base: Pos, extent: Pos, granularity: Granularity) -> SelectionState {
        let (a, b) = if self.cmp(base, extent) == std::cmp::Ordering::Greater { (extent, base) } else { (base, extent) };
        let (start, end) = self.expand(doc, a, b, granularity);
        SelectionState {
            base: self.dom_point(doc, base, Affinity::Downstream),
            granularity,
            start: self.dom_point(doc, start, Affinity::Downstream),
            end: self.dom_point(doc, end, Affinity::Upstream),
            whole: false,
        }
    }

    /// The selected range of a selection, if its content is still laid out.
    pub(crate) fn range(&self, doc: &BaseDocument, s: &SelectionState) -> Option<(Pos, Pos)> {
        let start = self.pos(doc, s.start)?;
        let end = self.pos(doc, s.end)?;
        if self.cmp(start, end) == std::cmp::Ordering::Greater {
            return Some((end, start));
        }
        Some((start, end))
    }

    pub(crate) fn base_pos(&self, doc: &BaseDocument, s: &SelectionState) -> Option<Pos> {
        self.pos(doc, s.base)
    }

    /// The distance in characters along the axis, for shift-click.
    pub(crate) fn distance(&self, a: Pos, b: Pos) -> usize {
        self.g(a).unwrap_or(0).abs_diff(self.g(b).unwrap_or(0))
    }
}

/// The number of UTF-16 code units of text under `<body>` before a DOM point (WebKit's
/// `Range(body, 0, point).cloneContents().textContent.length`), for tests.
pub(crate) fn body_text_offset(doc: &BaseDocument, point: DomPoint) -> Option<usize> {
    let body = doc.find_body_node()?.id;
    let mut count = 0;
    let mut current = first_child(doc, body);
    while let Some(id) = current {
        let n = doc.get_node(id)?;
        if id == point.node {
            if let Some(text) = n.text_data() {
                let end = point.offset.min(text.content.len());
                return Some(count + text.content[..end].encode_utf16().count());
            }
            if point.offset == 0 {
                return Some(count);
            }
            return Some(count + n.text_content().encode_utf16().count());
        }
        if let Some(text) = n.text_data() {
            count += text.content.encode_utf16().count();
        }
        current = next_in_preorder(doc, id).filter(|&next| is_descendant_of(doc, next, body));
    }
    None
}
