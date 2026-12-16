use blitz_traits::node_id::NodeId;
use parley::ContentWidths;

use super::TextBrush;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum InlineLayoutBoxKind {
    Inline,
    Floated,
    Absolute,
}

#[derive(Clone, Copy)]
pub(crate) struct InlineLayoutBox {
    pub node_id: NodeId,
    pub text_index: usize,
    pub kind: InlineLayoutBoxKind,
}

#[derive(Clone, Default)]
pub struct TextLayout {
    pub text: String,
    pub content_widths: Option<ContentWidths>,
    pub layout: parley::layout::Layout<TextBrush>,
    pub(crate) boxes: Vec<InlineLayoutBox>,
    /// Block-axis offset (in CSS px) of the line boxes from the top of the container's content
    /// box, as applied by `align-content`.
    pub block_offset: f32,
    /// The out-of-flow positions for which some inline span with an inline box below it is a
    /// containing block (as `SPAN_*_CB` flags). The inline root claims those boxes in its place.
    /// Set by each `RunMode::PerformLayout` run of inline layout.
    pub span_cb_flags: stylo_taffy::StyleFlags,
    /// Offset (in physical CSS px) of the unrounded content box origin from the rounded one in
    /// `final_layout`. Paint draws text from the unrounded origin so that it keeps its sub-pixel
    /// position while box edges stay snapped. Set by the `writing-mode` layout pass; zero otherwise.
    pub content_box_subpixel_offset: taffy::Point<f32>,
    /// Maps DOM offsets in the formatting context to byte offsets in `text`.
    pub offset_map: TextOffsetMap,
}

impl TextLayout {
    pub fn new() -> Self {
        Default::default()
    }

    pub fn content_widths(&mut self) -> ContentWidths {
        *self
            .content_widths
            .get_or_insert_with(|| self.layout.calculate_content_widths())
    }

    /// Whether `byte_index` of `text` is the U+FFFC character that stands in for an in-flow
    /// inline box.
    pub fn is_inline_box_char(&self, byte_index: usize) -> bool {
        self.text
            .get(byte_index..)
            .is_some_and(|rest| rest.starts_with(INLINE_BOX_CHAR))
            && (self
                .boxes
                .iter()
                .any(|b| b.text_index == byte_index && b.kind == InlineLayoutBoxKind::Inline)
                // WAFTMAIL: or that stands in for an inline box edge.
                || self
                    .layout
                    .inline_boxes()
                    .any(|b| b.index == byte_index && inline_edge(b.id).is_some()))
    }

    /// The byte index in `text` of the U+FFFC character that stands in for `node_id`, if it is
    /// an in-flow inline box of this layout.
    pub fn inline_box_char_index(&self, node_id: NodeId) -> Option<usize> {
        self.boxes
            .iter()
            .find(|b| b.node_id == node_id && b.kind == InlineLayoutBoxKind::Inline)
            .map(|b| b.text_index)
    }

    /// The byte index and node id of each box in document order.
    pub fn boxes_in_document_order(&self) -> impl Iterator<Item = (usize, NodeId)> + '_ {
        self.boxes.iter().map(|b| (b.text_index, b.node_id))
    }
}

pub use parley_web::INLINE_BOX_CHAR;

/// WAFTMAIL: the bit set in the id of a Parley inline box that stands for an edge (margin,
/// border and padding) of an inline box rather than for an atomic inline.
const EDGE_BIT: u64 = 1 << 63;
/// WAFTMAIL: the bit set, along with [`EDGE_BIT`], in the id of an end edge.
const EDGE_END_BIT: u64 = 1 << 62;

/// WAFTMAIL: which edge of an inline box a Parley inline box stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineEdge {
    /// The inline-start edge.
    Start,
    /// The inline-end edge.
    End,
}

/// WAFTMAIL: the Parley inline box id of edge `edge` of the inline box of `node`.
pub fn inline_edge_id(node: NodeId, edge: InlineEdge) -> u64 {
    let id = node.as_u64() | EDGE_BIT;
    match edge {
        InlineEdge::Start => id,
        InlineEdge::End => id | EDGE_END_BIT,
    }
}

/// WAFTMAIL: the node and edge a Parley inline box stands for, if it stands for an edge of an
/// inline box rather than for an atomic inline.
pub fn inline_edge(id: u64) -> Option<(NodeId, InlineEdge)> {
    if id & EDGE_BIT == 0 {
        return None;
    }
    let edge = if id & EDGE_END_BIT != 0 {
        InlineEdge::End
    } else {
        InlineEdge::Start
    };
    Some((NodeId::from_u64(id & !(EDGE_BIT | EDGE_END_BIT)), edge))
}

/// Maps DOM offsets in an inline formatting context to offsets in its layout text, and back.
pub type TextOffsetMap = parley_web::TextOffsetMap<NodeId>;

impl std::fmt::Debug for TextLayout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TextLayout")
    }
}

/// WAFTMAIL: the margin, border and padding (in CSS px) on one edge of an inline box.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InlineEdgeParts {
    pub margin: f32,
    pub border: f32,
    pub padding: f32,
}

impl InlineEdgeParts {
    /// The width the edge takes up in the line.
    pub fn width(&self) -> f32 {
        self.margin + self.border + self.padding
    }
}

/// WAFTMAIL: the white space that hangs at the end of a line is removed in CSS (CSS Text 3
/// §4.1.3), so the fragments of inline boxes end before it (WebKit doesn't paint an inline's
/// background under it, nor count it in its client rects). This is a clip for the inline
/// extent of a glyph run on `line` of a layout with base direction `rtl`.
#[derive(Clone, Copy, Debug)]
pub struct HangingWhitespace {
    /// Where the hanging white space starts (LTR) or ends (RTL), or `None` when there is none.
    edge: Option<f32>,
    rtl: bool,
}

impl HangingWhitespace {
    pub fn of_line(line: &parley::Line<'_, TextBrush>, rtl: bool) -> Self {
        let hanging = line.metrics().hanging_advance;
        if !(hanging > 0.0) {
            return Self { edge: None, rtl };
        }
        // The hanging white space is at the end of the line's glyph runs; its own end is
        // measured from them rather than from the line's advance, which leaves out the space
        // that justification adds.
        let (mut min, mut max) = (f32::INFINITY, f32::NEG_INFINITY);
        for item in line.items() {
            if let parley::PositionedLayoutItem::GlyphRun(run) = item {
                min = min.min(run.offset());
                max = max.max(run.offset() + run.advance());
            }
        }
        let edge = if !min.is_finite() {
            None
        } else if rtl {
            Some(min + hanging)
        } else {
            Some(max - hanging)
        };
        Self { edge, rtl }
    }

    /// `x0..x1` without the part that hangs.
    pub fn clip(&self, x0: f32, x1: f32) -> (f32, f32) {
        match self.edge {
            None => (x0, x1),
            Some(edge) if self.rtl => (x0.max(edge), x1.max(edge)),
            Some(edge) => (x0.min(edge), x1.min(edge)),
        }
    }
}

/// WAFTMAIL: the margin, border and padding on edge `edge` of the inline box of `node`, with
/// percentages of `basis` (the containing block's inline size).
pub fn inline_edge_parts(node: &crate::Node, edge: InlineEdge, basis: f32) -> InlineEdgeParts {
    use style::values::computed::{Length, Margin};
    use style::values::generics::length::GenericMargin;
    use stylo_taffy::CopyStyleGetters as _;

    let Some(style) = node.primary_styles() else {
        return InlineEdgeParts::default();
    };
    let rtl = style.clone_direction() == style::computed_values::direction::T::Rtl;
    let left = (edge == InlineEdge::Start) != rtl;
    let basis = Length::new(basis);
    let margin = style.get_margin();
    let padding = style.get_padding();
    let border = style.get_border();
    let margin_px = |m: &Margin| match m {
        GenericMargin::LengthPercentage(lp) => lp.resolve(basis).px(),
        _ => 0.0,
    };
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let parts = if left {
        InlineEdgeParts {
            margin: margin_px(&margin.margin_left),
            border: if border.border_left_style.none_or_hidden() {
                0.0
            } else {
                border.border_left_width.0.to_f32_px()
            },
            padding: padding.padding_left.0.resolve(basis).px(),
        }
    } else {
        InlineEdgeParts {
            margin: margin_px(&margin.margin_right),
            border: if border.border_right_style.none_or_hidden() {
                0.0
            } else {
                border.border_right_width.0.to_f32_px()
            },
            padding: padding.padding_right.0.resolve(basis).px(),
        }
    };
    InlineEdgeParts {
        margin: finite(parts.margin),
        border: finite(parts.border),
        padding: finite(parts.padding),
    }
}

/// WAFTMAIL: the block-axis padding and border (in CSS px) of an inline box, whose fragments
/// cover the content area of its font plus these (CSS 2.1 §10.6.1).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InlineBlockEdges {
    pub padding_top: f32,
    pub padding_bottom: f32,
    pub border_top: f32,
    pub border_bottom: f32,
}

/// WAFTMAIL: the block-axis padding and border of the inline box of `node`, with percentages
/// of `basis` (the containing block's inline size).
pub fn inline_block_edges(node: &crate::Node, basis: f32) -> InlineBlockEdges {
    use style::values::computed::Length;

    let Some(style) = node.primary_styles() else {
        return InlineBlockEdges::default();
    };
    let basis = Length::new(basis);
    let padding = style.get_padding();
    let border = style.get_border();
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let width = |style: style::values::computed::BorderStyle, width: f32| {
        if style.none_or_hidden() { 0.0 } else { finite(width) }
    };
    InlineBlockEdges {
        padding_top: finite(padding.padding_top.0.resolve(basis).px()),
        padding_bottom: finite(padding.padding_bottom.0.resolve(basis).px()),
        border_top: width(border.border_top_style, border.border_top_width.0.to_f32_px()),
        border_bottom: width(border.border_bottom_style, border.border_bottom_width.0.to_f32_px()),
    }
}

/// WAFTMAIL: the part of a non-atomic inline box on one line of an inline formatting context
/// (CSS 2.1 §9.4.2), in the coordinates of its (scaled) text layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InlineFragment {
    pub node: NodeId,
    /// How many inline ancestors (within the inline root) the node has, plus one.
    pub depth: usize,
    pub line: usize,
    pub x0: f32,
    pub x1: f32,
    /// Whether the node's own inline-start and inline-end edge boxes are on this line.
    pub has_start_edge: bool,
    pub has_end_edge: bool,
    /// Baseline, ascent and descent of the inline's font on this line: from a glyph run of
    /// the node itself when there is one, or else of a descendant, or else of the line's first
    /// glyph run (or its line box when it has none).
    pub metrics: (f32, f32, f32),
}

impl InlineFragment {
    /// The block-axis extent (top, bottom) of the fragment's border box: the content area of
    /// its font plus `edges`, which are in CSS px, scaled by `scale`.
    pub fn block_extent(&self, edges: InlineBlockEdges, scale: f32) -> (f32, f32) {
        let (baseline, ascent, descent) = self.metrics;
        (
            baseline - ascent - (edges.padding_top + edges.border_top) * scale,
            baseline + descent + (edges.padding_bottom + edges.border_bottom) * scale,
        )
    }
}

/// WAFTMAIL: the fragments of the non-atomic inline boxes in `layout`, the inline layout of
/// `root`, ordered outer inlines first and then by line (the order they paint in). An
/// inline's fragment on a line spans its glyph runs, edge boxes and atomic inlines there,
/// without the white space hanging at the end of the line. `get_node` looks a node up.
pub fn inline_fragments<'a>(
    root: NodeId,
    layout: &parley::Layout<TextBrush>,
    get_node: impl Fn(NodeId) -> Option<&'a crate::Node>,
) -> Vec<InlineFragment> {
    use parley::PositionedLayoutItem;

    let mut fragments: Vec<InlineFragment> = Vec::new();
    // Whether a fragment's metrics are from a glyph run of its own node
    let mut own_metrics: Vec<Option<bool>> = Vec::new();
    // Of each line: (baseline, ascent, descent) of its first glyph run, if it has one; its
    // baseline; and its line box's extents above and below that.
    let mut line_metrics: Vec<(Option<(f32, f32, f32)>, f32, (f32, f32))> = Vec::new();
    let mut chain: Vec<NodeId> = Vec::new();

    let rtl = layout.is_rtl();
    for (line_index, line) in layout.lines().enumerate() {
        let line_start = fragments.len();
        let metrics = line.metrics();
        let hanging = HangingWhitespace::of_line(&line, rtl);
        let mut first_run_metrics = None;
        for item in line.items() {
            let (leaf, x0, x1, run_metrics, edge) = match item {
                PositionedLayoutItem::GlyphRun(run) => {
                    let font = run.run().font_metrics();
                    let run_metrics = (run.baseline(), font.ascent, font.descent);
                    first_run_metrics.get_or_insert(run_metrics);
                    let (x0, x1) = hanging.clip(run.offset(), run.offset() + run.advance());
                    (run.style().brush.id, x0, x1, Some(run_metrics), None)
                }
                PositionedLayoutItem::InlineBox(ibox) => match inline_edge(ibox.id) {
                    Some((node, edge)) => (node, ibox.x, ibox.x + ibox.width, None, Some(edge)),
                    None => {
                        // An atomic inline is inside the fragments of its inline ancestors.
                        let Some(parent) =
                            get_node(NodeId::from_u64(ibox.id)).and_then(|node| node.parent)
                        else {
                            continue;
                        };
                        (parent, ibox.x, ibox.x + ibox.width, None, None)
                    }
                },
            };

            // The inline ancestors of the item, innermost first. The walk stops at the inline
            // root or at the first box that isn't inline (which also covers the content of
            // split inlines in anonymous blocks).
            chain.clear();
            let mut id = leaf;
            while id != root {
                let Some(node) = get_node(id) else {
                    break;
                };
                let display = node.display_style();
                // An element with `display: contents` has no box: its text is in the boxes of
                // its inline ancestors.
                let contents = display.is_some_and(|display| {
                    display.outside() == style::values::specified::box_::DisplayOutside::None
                        && display.inside() == style::values::specified::box_::DisplayInside::Contents
                });
                if !contents && !display.is_some_and(|display| display.is_inline_flow()) {
                    break;
                }
                if !contents {
                    chain.push(id);
                }
                let Some(parent) = node.parent else {
                    break;
                };
                id = parent;
            }

            for (index, &node) in chain.iter().enumerate() {
                let position = match fragments[line_start..]
                    .iter()
                    .position(|fragment| fragment.node == node)
                {
                    Some(position) => line_start + position,
                    None => {
                        fragments.push(InlineFragment {
                            node,
                            depth: chain.len() - index,
                            line: line_index,
                            x0,
                            x1,
                            has_start_edge: false,
                            has_end_edge: false,
                            metrics: (0.0, 0.0, 0.0),
                        });
                        own_metrics.push(None);
                        fragments.len() - 1
                    }
                };
                let fragment = &mut fragments[position];
                fragment.x0 = fragment.x0.min(x0);
                fragment.x1 = fragment.x1.max(x1);
                let own = index == 0;
                if own {
                    match edge {
                        Some(InlineEdge::Start) => fragment.has_start_edge = true,
                        Some(InlineEdge::End) => fragment.has_end_edge = true,
                        None => {}
                    }
                }
                if let Some(run_metrics) = run_metrics
                    && (own_metrics[position].is_none() || (own && own_metrics[position] == Some(false)))
                {
                    fragment.metrics = run_metrics;
                    own_metrics[position] = Some(own);
                }
            }
        }
        line_metrics.push((
            first_run_metrics,
            metrics.baseline,
            (
                metrics.baseline - metrics.block_min_coord,
                metrics.block_max_coord - metrics.baseline,
            ),
        ));
    }

    for (fragment, own) in fragments.iter_mut().zip(&own_metrics) {
        if own.is_none() {
            let (line_run, baseline, line_box) = line_metrics[fragment.line];
            if let Some(line_run) = line_run {
                fragment.metrics = line_run;
                continue;
            }
            // WAFTMAIL: a line without text (an inline holding only an atomic inline there, such
            // as an inline-block): the fragment is still the content area of the inline's own
            // font at the baseline, as in browsers, not the line box the atomic inline makes
            // tall. The line box only if the inline has no style of its own in the layout.
            let (ascent, descent) = layout
                .styles()
                .iter()
                .position(|style| style.brush.id == fragment.node)
                .and_then(|index| layout.style_content_extents(index))
                .unwrap_or(line_box);
            fragment.metrics = (baseline, ascent, descent);
        }
    }
    fragments.sort_by_key(|fragment| (fragment.depth, fragment.line));
    fragments
}
