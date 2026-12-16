use blitz_traits::node_id::NodeId;
use markup5ever::local_name;
use parley::{FloatedBox, FontContext, InlineBox, InlineGlue, LayoutContext, WhiteSpaceCollapse};
use style::{
    computed_values::position::T as PositionProperty,
    values::{
        computed::{Display, Float},
        specified::box_::{DisplayInside, DisplayOutside},
    },
};
use stylo_taffy::CopyStyleGetters;

use crate::{
    NodeData,
    layout::list::BULLET_FONT_FAMILY,
    layout::replaced::is_inline_box_element,
    node::{
        InlineEdge, InlineLayoutBox, InlineLayoutBoxKind, ListItemLayout, ListItemLayoutPosition,
        Marker, TextBrush, TextLayout, inline_edge_id,
    },
    text::parley::stylo_to_parley,
};
use parley_web::{CaseTransform, InlineBuilder, InlineBuilderScratch};

type Builder<'a> = InlineBuilder<'a, TextBrush, NodeId>;

/// WAFTMAIL: keeps a line for the marker of a list item without content: U+2060 WORD JOINER,
/// which has no width.
const MARKER_LINE: &str = "\u{2060}";

/// WAFTMAIL: pushes edge `edge` (margin, border and padding) of the inline box of `node` as a
/// Parley inline box glued to the inline's content. Inline layout sizes it; it has no height,
/// sits on the baseline, and takes no part in white space collapsing or line breaking.
fn push_edge(builder: &mut Builder, node: NodeId, edge: InlineEdge) {
    builder.push_edge(InlineBox {
        id: inline_edge_id(node, edge),
        index: 0,
        width: 0.0,
        height: 0.0,
        baseline: None,
        vertical_align: Default::default(),
        glue: match edge {
            InlineEdge::Start => InlineGlue::Next,
            InlineEdge::End => InlineGlue::Previous,
        },
    });
}

pub(crate) fn build_inline_layout_into(
    nodes: &crate::NodeTree,
    layout_ctx: &mut LayoutContext<TextBrush>,
    font_ctx: &mut FontContext,
    inline_scratch: &mut InlineBuilderScratch,
    text_layout: &mut TextLayout,
    scale: f32,
    inline_context_root_node_id: NodeId,
) {
    // Get the inline context's root node's text styles
    let root_node = &nodes[inline_context_root_node_id];
    let root_node_style = root_node.primary_styles().or_else(|| {
        root_node
            .parent
            .and_then(|parent_id| nodes[parent_id].primary_styles())
    });

    let parley_style = root_node_style
        .as_ref()
        .map(|s| stylo_to_parley::style(inline_context_root_node_id, s))
        .unwrap_or_else(|| parley::TextStyle {
            white_space_collapse: WhiteSpaceCollapse::Collapse,
            ..Default::default()
        });

    let text_transform = root_node_style
        .as_deref()
        .map(|s| stylo_to_parley::case_transform(s))
        .unwrap_or(CaseTransform::NONE);

    let mut runs = layout_ctx.style_run_builder(font_ctx, scale, true);
    // WAFTMAIL: a wide message fitted to a narrow reader keeps WebKit's
    // minimum logical font size. Deliberately tiny text still shrinks.
    #[cfg(target_os = "macos")]
    if scale < 1.0 {
        runs.set_minimum_logical_font_size(9.0);
    }
    // WAFTMAIL: break lines as the WebView the reader replaces does: WebView2 (Chromium) on
    // Windows, WebKit elsewhere.
    #[cfg(target_os = "windows")]
    runs.set_line_break_override(Some(parley::CHROMIUM_LINE_BREAK_OVERRIDE));
    #[cfg(not(target_os = "windows"))]
    runs.set_line_breaking(if crate::stylo::whole_css_metrics() {
        parley::LineBreaking::WebKit26
    } else {
        parley::LineBreaking::WebKit
    });
    let mut builder = InlineBuilder::new(
        runs,
        inline_scratch,
        parley_style,
        text_transform,
        std::mem::take(&mut text_layout.text),
    );
    if let Some(style) = root_node_style.as_deref() {
        builder.set_base_direction(stylo_to_parley::base_direction(
            style.clone_direction(),
            style.clone_unicode_bidi(),
        ));
    }

    // Render position-inside list items
    if let Some(ListItemLayout {
        marker,
        position: ListItemLayoutPosition::Inside,
        ..
    }) = root_node
        .element_data()
        .and_then(|el| el.list_item_data.as_deref())
    {
        match marker {
            // Bullet glyphs live in the bundled bullet font. The position-outside
            // path already asks for it; without the same span here a marker like
            // disclosure-closed (U+25B8) falls back to the element's own font and
            // renders as a missing glyph.
            Marker::Char(char) => {
                builder.push_modified_span(
                    [parley::StyleProperty::FontFamily(BULLET_FONT_FAMILY.into())],
                    CaseTransform::NONE,
                );
                builder.push_generated_text(inline_context_root_node_id, &format!("{char} "));
                builder.pop_span();
            }
            Marker::String(str) => builder.push_generated_text(inline_context_root_node_id, str),
        }
    };
    // The marker is a separate box, so words in the content don't continue from it.
    builder.push_word_boundary();
    let boxes = &mut text_layout.boxes;
    boxes.clear();

    if matches!(root_node.data, NodeData::AnonymousBlock(_)) {
        build_anonymous_block_children(&mut builder, boxes, nodes, root_node);
    } else {
        build_inline_children(&mut builder, boxes, nodes, root_node);
        // WAFTMAIL: a list item without content keeps a line for its marker
        if root_node
            .element_data()
            .is_some_and(|el| !el.split_inline_edges.is_empty())
        {
            builder.push_generated_text(inline_context_root_node_id, MARKER_LINE);
        }
    }

    let (text, offset_map) = builder.build_into(&mut text_layout.layout);
    text_layout.text = text;
    text_layout.offset_map = offset_map;
    return;

    /// WAFTMAIL: an anonymous block may hold children hoisted out of split inlines
    /// (inlines holding blocks). Each such child is laid out inside spans for the split
    /// inlines between it and the container, so it keeps their style, as browsers do.
    fn build_anonymous_block_children(
        builder: &mut Builder,
        boxes: &mut Vec<InlineLayoutBox>,
        nodes: &crate::NodeTree,
        anon: &crate::Node,
    ) {
        let container = anon.parent;
        let mut open: Vec<NodeId> = Vec::new();
        let mut chain: Vec<NodeId> = Vec::new();
        // An edge (margin, border or padding) of a split inline takes up its width where it
        // falls among the children, and gives this block a line box even without text.
        let edges = anon
            .element_data()
            .map_or(&[][..], |el| el.split_inline_edges.as_slice());
        let mut next_edge = 0;
        let mut push_edges_before =
            |builder: &mut Builder, open: &mut Vec<NodeId>, chain: &mut Vec<NodeId>, position| {
                while let Some(edge) = edges.get(next_edge).filter(|e| e.position <= position) {
                    next_edge += 1;
                    split_inline_chain(nodes, container, Some(edge.inline), chain);
                    sync_spans(builder, nodes, open, chain);
                    let side = if edge.start {
                        InlineEdge::Start
                    } else {
                        InlineEdge::End
                    };
                    push_edge(builder, edge.inline, side);
                }
            };
        for (position, &child_id) in anon.children.iter().enumerate() {
            push_edges_before(builder, &mut open, &mut chain, position);
            split_inline_chain(nodes, container, nodes[child_id].parent, &mut chain);
            sync_spans(builder, nodes, &mut open, &chain);
            build_inline_layout_recursive(builder, boxes, nodes, child_id);
        }
        push_edges_before(builder, &mut open, &mut chain, usize::MAX);
        for _ in open.drain(..) {
            builder.pop_span();
        }
    }

    /// The split inlines from `from` up to (not including) `container`, outermost first.
    /// Empty when `from` doesn't descend from `container`.
    ///
    /// WAFTMAIL: and the `display: contents` elements among them, whose text inherits from
    /// them (see the `Contents` case in `build_inline_layout_recursive`): a `display: contents`
    /// heading holding a block, inside a split link, sets its text at heading size in WebKit.
    fn split_inline_chain(
        nodes: &crate::NodeTree,
        container: Option<NodeId>,
        from: Option<NodeId>,
        chain: &mut Vec<NodeId>,
    ) {
        chain.clear();
        let mut ancestor = from;
        while let Some(id) = ancestor {
            if Some(id) == container {
                break;
            }
            let node = &nodes[id];
            if node.is_split_inline() || is_display_contents(node) {
                chain.push(id);
            }
            ancestor = node.parent;
        }
        if ancestor != container {
            chain.clear();
        }
        chain.reverse();
    }

    /// WAFTMAIL: whether `node` is an element with `display: contents`.
    fn is_display_contents(node: &crate::Node) -> bool {
        node.display_style().is_some_and(|display| {
            display.outside() == DisplayOutside::None && display.inside() == DisplayInside::Contents
        })
    }

    /// Closes and opens spans so that exactly the split inlines in `chain` are open.
    fn sync_spans(
        builder: &mut Builder,
        nodes: &crate::NodeTree,
        open: &mut Vec<NodeId>,
        chain: &[NodeId],
    ) {
        let common = open
            .iter()
            .zip(chain.iter())
            .take_while(|(a, b)| a == b)
            .count();
        while open.len() > common {
            open.pop();
            builder.pop_span();
        }
        for &id in &chain[common..] {
            let node = &nodes[id];
            let style = node.primary_styles();
            let text_transform = style
                .as_ref()
                .map(|s| stylo_to_parley::case_transform(s))
                .unwrap_or(CaseTransform::NONE);
            let mut parley_style = style
                .as_ref()
                .map(|s| stylo_to_parley::style(id, s))
                .unwrap_or_else(|| parley::TextStyle {
                    white_space_collapse: WhiteSpaceCollapse::Collapse,
                    ..Default::default()
                });
            if is_display_contents(node) {
                // No box, so not shifted by its own `vertical-align`.
                parley_style.vertical_align = parley::VerticalAlign::default();
            }
            builder.push_span(parley_style, text_transform);
            open.push(id);
        }
    }

    fn build_inline_children(
        builder: &mut Builder,
        boxes: &mut Vec<InlineLayoutBox>,
        nodes: &crate::NodeTree,
        node: &crate::Node,
    ) {
        if let Some(before_id) = node.before() {
            build_inline_layout_recursive(builder, boxes, nodes, before_id);
        }
        for &child_id in node.children.iter() {
            build_inline_layout_recursive(builder, boxes, nodes, child_id);
        }
        if let Some(after_id) = node.after() {
            build_inline_layout_recursive(builder, boxes, nodes, after_id);
        }
    }

    fn build_inline_layout_recursive(
        builder: &mut Builder,
        boxes: &mut Vec<InlineLayoutBox>,
        nodes: &crate::NodeTree,
        node_id: NodeId,
    ) {
        let node = &nodes[node_id];

        let style = node.primary_styles();
        let style = style.as_ref();

        let text_transform = style
            .map(|s| stylo_to_parley::case_transform(s))
            .unwrap_or(CaseTransform::NONE);

        match &node.data {
            NodeData::Element(element_data) | NodeData::AnonymousBlock(element_data) => {
                // if the input type is hidden, hide it
                if *element_data.name.local == *"input" {
                    if let Some("hidden") = element_data.attr(local_name!("type")) {
                        return;
                    }
                }

                let display = node.display_style().unwrap_or(Display::inline());
                let tag_name = &element_data.name.local;
                match (display.outside(), display.inside()) {
                    (DisplayOutside::None, DisplayInside::None) => {}
                    (DisplayOutside::None, DisplayInside::Contents) => {
                        // WAFTMAIL: the element has no box, but its text inherits from it as
                        // usual, so the text is set in the element's font, size, weight and
                        // colour (a `display: contents` heading's text is heading-sized in
                        // WebKit), not in the enclosing inline's. Having no box, it isn't
                        // shifted by its own `vertical-align`.
                        match style {
                            Some(s) => {
                                let mut span = stylo_to_parley::style(node.id, s);
                                span.vertical_align = parley::VerticalAlign::default();
                                builder.push_span(span, text_transform);
                            }
                            None => builder.push_modified_span([], text_transform),
                        }
                        build_inline_children(builder, boxes, nodes, node);
                        builder.pop_span();
                    }
                    (DisplayOutside::Inline, DisplayInside::Flow)
                        if !is_inline_box_element(tag_name) =>
                    {
                        if *tag_name == local_name!("br") {
                            // TODO: update span id for br spans
                            builder.push_line_break(node_id);
                        } else {
                            // WAFTMAIL: an inline box edge (margin, border and padding) takes up
                            // its width, and gives the line a box even when the inline is empty,
                            // as in browsers.
                            let (start_edge, end_edge) =
                                crate::layout::construct::split_inline_edges(node);
                            if node.before().is_some()
                                || !node.children.is_empty()
                                || node.after().is_some()
                                || start_edge
                                || end_edge
                            {
                                let style = style
                                    .map(|s| stylo_to_parley::style(node.id, s))
                                    .unwrap_or_else(|| parley::TextStyle {
                                        white_space_collapse: WhiteSpaceCollapse::Collapse,
                                        ..Default::default()
                                    });
                                builder.push_span(style, text_transform);
                                if start_edge {
                                    push_edge(builder, node_id, InlineEdge::Start);
                                }
                                build_inline_children(builder, boxes, nodes, node);
                                if end_edge {
                                    push_edge(builder, node_id, InlineEdge::End);
                                }
                                builder.pop_span();
                            }
                        }
                    }
                    (_, _) => {
                        let position = style
                            .map(|s| s.clone_position())
                            .unwrap_or(PositionProperty::Static);
                        let float = style.map(|s| s.clone_float()).unwrap_or(Float::None);
                        let (kind, text_index) = if position.is_absolutely_positioned() {
                            (
                                InlineLayoutBoxKind::Absolute,
                                builder.push_out_of_flow_box(node_id),
                            )
                        } else if cfg!(feature = "floats") && float.is_floating() {
                            let floated_box = FloatedBox {
                                id: node_id.as_u64(),
                                index: 0,
                            };
                            (
                                InlineLayoutBoxKind::Floated,
                                builder.push_floated_box(node_id, floated_box),
                            )
                        } else {
                            let inline_box = InlineBox {
                                id: node_id.as_u64(),
                                index: 0,
                                width: 0.0,
                                height: 0.0,
                                baseline: None,
                                vertical_align: style
                                    .map(|s| stylo_to_parley::vertical_align(s))
                                    .unwrap_or_default(),
                                glue: InlineGlue::None,
                            };
                            (
                                InlineLayoutBoxKind::Inline,
                                builder.push_inline_box(node_id, inline_box),
                            )
                        };
                        boxes.push(InlineLayoutBox {
                            node_id,
                            text_index,
                            kind,
                        });
                    }
                };
            }
            // WAFTMAIL: WebKit shapes each text node on its own (a text box per node), so
            // kerning and ligatures never reach across elements: `<b>A</b>V` is not kerned
            NodeData::Text(data) => {
                builder.push_shaping_split();
                builder.push_text(node_id, &data.content);
                builder.push_shaping_split();
            }
            NodeData::Comment { .. } => {
                // node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            }
            NodeData::Document(_) => unreachable!(),
        }
    }
}
