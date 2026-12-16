use blitz_traits::node_id::NodeId;
use core::str;
use std::sync::Arc;
use stylo_taffy::CopyStyleGetters;

use markup5ever::{QualName, local_name, ns};
use parley::StyleProperty;
use style::{
    computed_values::position::T as PositionProperty,
    data::ElementData as StyloElementData,
    shared_lock::StylesheetGuards,
    values::{
        computed::{Content, ContentItem, Display, Float},
        specified::box_::{DisplayInside, DisplayOutside},
    },
};
use thin_vec::ThinVec;

use crate::stylo::BlitzNode;

use crate::{
    BaseDocument, ElementData, Node, NodeData,
    layout::damage::{
        CONSTRUCT_BOX, CONSTRUCT_DESCENDENT, CONSTRUCT_FC, sort_layout_children_by_order,
    },
    node::{
        ListItemLayoutPosition, NodeFlags, NodeKind, SpecialElementData, TextInputData,
        TextLayout,
    },
    qual_name,
    text::parley::stylo_to_parley,
    traversal::iter_children_and_pseudos,
};

use super::{
    damage::ALL_DAMAGE, list::collect_list_item_children, replaced::is_inline_box_element,
    table::build_table_context,
};

const DUMMY_NAME: QualName = qual_name!("div", html);

#[derive(Clone)]
pub(crate) struct ConstructionTask {
    pub(crate) node_id: NodeId,
    pub(crate) data: ConstructionTaskData,
}

pub(crate) struct ConstructionTaskResult {
    pub(crate) node_id: NodeId,
    pub(crate) data: ConstructionTaskResultData,
}

#[derive(Clone)]
pub(crate) enum ConstructionTaskData {
    InlineLayout(Box<TextLayout>),
}

pub(crate) enum ConstructionTaskResultData {
    InlineLayout(Box<TextLayout>),
}

/// Accumulator threaded through layout-child collection.
///
/// `children` is the list of layout children being built up, and
/// `anonymous_block_id` is the currently-open anonymous block container (if
/// any) that wrapping children are being appended to.
#[derive(Default)]
pub(crate) struct LayoutChildren {
    pub(crate) children: ThinVec<NodeId>,
    pub(crate) anonymous_block_id: Option<NodeId>,
    /// All anonymous blocks created while collecting these layout children.
    ///
    /// These are recorded on the container node so they can be deallocated the
    /// next time it is reconstructed.
    pub(crate) anonymous_blocks: ThinVec<NodeId>,
    /// WAFTMAIL: the currently-open anonymous table (if any) that table parts outside a
    /// table (rows, cells, row groups, columns) are being appended to.
    pub(crate) anonymous_table_id: Option<NodeId>,
}

impl LayoutChildren {
    /// Append a single layout child.
    fn push(&mut self, child_id: NodeId, doc: &mut BaseDocument) {
        self.maybe_push_anon_block(doc);
        self.anonymous_table_id = None;
        self.children.push(child_id);
    }

    /// Append all layout children in `slice`.
    fn extend(&mut self, slice: &[NodeId], doc: &mut BaseDocument) {
        self.maybe_push_anon_block(doc);
        self.anonymous_table_id = None;
        self.children.extend_from_slice(slice);
    }

    /// WAFTMAIL: append a table part (row group, row, cell, column or column group) that
    /// isn't in a table. Consecutive ones are wrapped in one anonymous table, as browsers do
    /// (CSS 2.1 §17.2.1): `<table style="display: inline-block">` lays its rows out as a
    /// table inside the inline-block, and `<div style="display: table-cell">` sits in a
    /// table of its own.
    fn push_table_part(
        &mut self,
        container_node_id: NodeId,
        child_id: NodeId,
        doc: &mut BaseDocument,
    ) {
        self.maybe_push_anon_block(doc);
        let table_id = match self.anonymous_table_id {
            Some(table_id) => table_id,
            None => {
                use style::selector_parser::PseudoElement;
                let table_id =
                    self.create_anonymous_box(container_node_id, PseudoElement::ServoAnonymousTable, doc);
                self.anonymous_table_id = Some(table_id);
                table_id
            }
        };
        doc.nodes[table_id].children.push(child_id);
    }

    fn maybe_push_anon_block(&mut self, doc: &mut BaseDocument) {
        fn block_is_only_whitespace(doc: &BaseDocument, node_id: NodeId) -> bool {
            for child_id in doc.nodes[node_id].children.iter().copied() {
                let child = &doc.nodes[child_id];
                if !child.is_collapsible_whitespace_node() {
                    return false;
                }
            }

            true
        }

        // If anonymous block node only contains whitespace then delete it
        if let Some(anon_id) = self.anonymous_block_id {
            let holds_edge = doc.nodes[anon_id]
                .element_data()
                .is_some_and(|el| !el.split_inline_edges.is_empty());
            if !holds_edge && block_is_only_whitespace(doc, anon_id) {
                // Remove by identity, not pop(): hoisted display:contents
                // children may have been pushed after the anon block.
                if let Some(pos) = self.children.iter().rposition(|id| *id == anon_id) {
                    self.children.remove(pos);
                }
                self.anonymous_blocks.retain(|id| *id != anon_id);
                doc.remove_node_from_tree(anon_id);
            }
        }

        self.anonymous_block_id = None;
    }

    /// WAFTMAIL: record that the start (or end) edge of split inline `inline_id` falls in
    /// the current anonymous block (opening one if needed), after the children it holds so
    /// far, so the block keeps a line box for it and lays it out in place.
    fn mark_split_inline_edge(
        &mut self,
        container_node_id: NodeId,
        inline_id: NodeId,
        start: bool,
        doc: &mut BaseDocument,
    ) {
        if self.anonymous_block_id.is_none() {
            self.create_anonymous_block(container_node_id, doc);
        }
        let anon_id = self.anonymous_block_id.unwrap();
        let position = doc.nodes[anon_id].children.len();
        if let Some(el) = doc.nodes[anon_id].element_data_mut() {
            el.split_inline_edges.push(crate::node::SplitInlineEdge {
                inline: inline_id,
                start,
                position,
            });
        }
    }

    fn push_wrapped(
        &mut self,
        container_node_id: NodeId,
        child_id: NodeId,
        doc: &mut BaseDocument,
    ) {
        self.anonymous_table_id = None;
        if self.anonymous_block_id.is_none() {
            self.create_anonymous_block(container_node_id, doc);
        }
        doc.nodes[self.anonymous_block_id.unwrap()]
            .children
            .push(child_id);
    }

    fn create_anonymous_block(&mut self, container_node_id: NodeId, doc: &mut BaseDocument) {
        use style::selector_parser::PseudoElement;
        let node_id =
            self.create_anonymous_box(container_node_id, PseudoElement::ServoAnonymousBox, doc);
        self.anonymous_block_id = Some(node_id);
    }

    /// Creates an anonymous box styled as `pseudo` of the container and appends it to the
    /// layout children.
    fn create_anonymous_box(
        &mut self,
        container_node_id: NodeId,
        pseudo: style::selector_parser::PseudoElement,
        doc: &mut BaseDocument,
    ) -> NodeId {
        let node_id = create_anonymous_node(doc, container_node_id, pseudo);
        self.children.push(node_id);
        self.anonymous_blocks.push(node_id);
        node_id
    }
}

/// An anonymous box styled as `pseudo` of `container_node_id`, which it inherits from. The
/// caller owns it: it must end up in some node's `anonymous_blocks`, which frees it when that
/// node's layout children are constructed again.
pub(crate) fn create_anonymous_node(
    doc: &mut BaseDocument,
    container_node_id: NodeId,
    pseudo: style::selector_parser::PseudoElement,
) -> NodeId {
    const NAME: QualName = QualName {
        prefix: None,
        ns: ns!(html),
        local: local_name!("div"),
    };
    let node_id = doc.create_node(NodeData::AnonymousBlock(Box::new(ElementData::new(
        NAME,
        Vec::new(),
    ))));

    // Set style data
    let parent_style = doc.nodes[container_node_id].primary_styles().unwrap();
    let read_guard = doc.guard.read();
    let guards = StylesheetGuards::same(&read_guard);
    let style = doc
        .stylist
        .style_for_anonymous::<BlitzNode>(&guards, &pseudo, &parent_style);
    let mut stylo_element_data = StyloElementData {
        damage: ALL_DAMAGE,
        ..Default::default()
    };
    drop(parent_style);

    stylo_element_data.styles.primary = Some(style);
    stylo_element_data.set_restyled();

    *doc.nodes[node_id]
        .stylo_element_data_mut()
        .ensure_init_mut() = stylo_element_data;

    if doc.nodes[container_node_id]
        .flags
        .contains(NodeFlags::IS_IN_DOCUMENT)
    {
        doc.nodes[node_id].flags.insert(NodeFlags::IS_IN_DOCUMENT);
    }
    doc.nodes[node_id].parent = Some(container_node_id);
    doc.nodes[node_id]
        .layout_parent
        .set(Some(container_node_id));
    node_id
}

fn push_children_and_pseudos(layout_children: &mut ThinVec<NodeId>, node: &Node) {
    if let Some(before) = node.before() {
        layout_children.push(before);
    }
    layout_children.extend(node.children.iter().copied().filter(|child_id| {
        let child_node = node.with(*child_id);
        child_node.data.kind() != NodeKind::Comment
    }));
    if let Some(after) = node.after() {
        layout_children.push(after);
    }
}

/// Wrapping policy of the nearest non-contents ancestor container. Children
/// hoisted out of display:contents nodes must be wrapped in anonymous blocks
/// exactly as if they were direct children of that container: without this,
/// a bare text node could end up as the layout child of a block/flex/grid
/// container, which cannot be laid out (text nodes carry no style).
#[derive(Copy, Clone)]
struct WrapContext {
    /// The container whose style anonymous blocks inherit from.
    container_node_id: NodeId,
    needs_wrap: fn(&Node, DisplayOutside, bool) -> bool,
    /// WAFTMAIL: the container lays its children out in block flow, where an inline
    /// holding blocks is split around them instead of becoming a block itself.
    split_inlines: bool,
}

/// WAFTMAIL: whether `node` is an in-flow `display: inline` element holding block-level
/// content. Browsers split such an inline around its blocks (CSS 2.1 §9.2.1.1): the text
/// before a block joins the line before it, and the inline's box model applies only to
/// its inline fragments. Blitz used to turn the whole inline into one block instead.
pub(super) fn is_split_inline_candidate(node: &Node) -> bool {
    let Some(element) = node.element_data() else {
        return false;
    };
    if crate::layout::replaced::is_inline_box_element(&element.name.local) {
        return false;
    }
    node.display_style()
        .is_some_and(|display| display.is_inline_flow())
        && node.is_or_contains_block()
}

/// WAFTMAIL: hoist a split inline's children into the enclosing block container, wrapping
/// its text and inline-level children into the container's anonymous blocks.
fn hoist_split_inline(
    doc: &mut BaseDocument,
    node_id: NodeId,
    out: &mut LayoutChildren,
    wrap: WrapContext,
) {
    if let Some(display) = doc.nodes[node_id].display_style() {
        *doc.nodes[node_id].display_constructed_as_mut() = display;
    }
    doc.nodes[node_id].flags.reset_construction_flags();
    if let Some(element_data) = doc.nodes[node_id].element_data_mut() {
        element_data.take_inline_layout();
    }
    flush_pseudo_elements(doc, node_id);

    let mut classification = FlowClassification::default();
    classify_flow_children(doc, node_id, &mut classification);
    let flags = &mut doc.nodes[node_id].flags;
    flags.insert(NodeFlags::IS_SPLIT_INLINE);
    if !classification.all_inline && !classification.has_inline_level {
        flags.insert(NodeFlags::IS_INLINE_WITH_ONLY_BLOCK_CHILDREN);
    }
    doc.nodes[node_id].remove_damage(CONSTRUCT_BOX | CONSTRUCT_DESCENDENT | CONSTRUCT_FC);

    let (start_edge, end_edge) = split_inline_edges(&doc.nodes[node_id]);
    if start_edge {
        out.mark_split_inline_edge(wrap.container_node_id, node_id, true, doc);
    }

    // Unlike display:contents hoisting, whitespace text is kept: it separates words of
    // the inline content, and anonymous blocks holding only whitespace are dropped anyway.
    let wrap = Some(wrap);
    if let Some(before) = doc.nodes[node_id].before() {
        push_hoisted_child(doc, before, out, wrap);
    }
    let children = std::mem::take(&mut doc.nodes[node_id].children);
    for child_id in children.iter().copied() {
        if doc.nodes[child_id].data.kind() == NodeKind::Comment {
            continue;
        }
        push_hoisted_child(doc, child_id, out, wrap);
    }
    doc.nodes[node_id].children = children;
    if let Some(after) = doc.nodes[node_id].after() {
        push_hoisted_child(doc, after, out, wrap);
    }
    if end_edge {
        if let Some(wrap) = wrap {
            out.mark_split_inline_edge(wrap.container_node_id, node_id, false, doc);
        }
    }
}

/// WAFTMAIL: whether an inline box has a non-zero inline-start and inline-end edge
/// (margin + border + padding), which gives its first and last fragments a line box
/// even without text (CSS 2.1 §9.4.2).
pub(crate) fn split_inline_edges(node: &Node) -> (bool, bool) {
    let Some(style) = node.primary_styles() else {
        return (false, false);
    };
    let zero = style::values::computed::Length::new(0.0);
    let margin = style.get_margin();
    let padding = style.get_padding();
    let border = style.get_border();
    let margin_px = |m: &style::values::computed::Margin| match m {
        style::values::generics::length::GenericMargin::LengthPercentage(lp) => {
            lp.resolve(zero).px()
        }
        _ => 0.0,
    };
    let left = margin_px(&margin.margin_left) != 0.0
        || padding.padding_left.0.resolve(zero).px() != 0.0
        || (border.border_left_style.none_or_hidden() == false
            && border.border_left_width.0.to_f32_px() != 0.0);
    let right = margin_px(&margin.margin_right) != 0.0
        || padding.padding_right.0.resolve(zero).px() != 0.0
        || (border.border_right_style.none_or_hidden() == false
            && border.border_right_width.0.to_f32_px() != 0.0);
    let rtl = style.clone_direction() == style::computed_values::direction::T::Rtl;
    if rtl { (right, left) } else { (left, right) }
}

/// The wrap rules take the child, its outer display, and whether an anonymous
/// block is open (the previous child was wrapped).
fn block_item_needs_wrap(child: &Node, display_outside: DisplayOutside, _open: bool) -> bool {
    child.data.kind() == NodeKind::Text || display_outside == DisplayOutside::Inline
}

/// Used for flex/grid containers, and for flow containers whose in-flow
/// children are all out-of-flow (where inline elements are pushed raw, but
/// bare text still cannot be laid out directly).
///
/// A `<br>` after text goes into the text's anonymous block, so that it
/// breaks the line as in browsers instead of becoming an item of its own
/// that splits the text into separate items. (Chromium also wraps a `<br>`
/// with no text before it; Firefox does not.)
fn text_item_needs_wrap(child: &Node, _display_outside: DisplayOutside, open: bool) -> bool {
    child.data.kind() == NodeKind::Text
        || (open && child.data.is_element_with_tag_name(&local_name!("br")))
}

/// Push a single hoisted child, recursing through display:contents nodes and
/// wrapping text/inline children per the ancestor container's `WrapContext`.
fn push_hoisted_child(
    doc: &mut BaseDocument,
    child_id: NodeId,
    out: &mut LayoutChildren,
    wrap: Option<WrapContext>,
) {
    let child = &doc.nodes[child_id];
    let child_display = child.display_style().unwrap_or(Display::inline());
    if matches!(child_display.inside(), DisplayInside::Contents) {
        collect_layout_children_with_wrap(doc, child_id, out, wrap);
        return;
    }
    // WAFTMAIL: a table part outside a table goes in an anonymous table
    if let Some(wrap_ctx) = wrap
        && child_display.outside() == DisplayOutside::InternalTable
    {
        out.push_table_part(wrap_ctx.container_node_id, child_id, doc);
        return;
    }
    if let Some(wrap_ctx) = wrap.filter(|w| w.split_inlines) {
        if is_split_inline_candidate(child) {
            hoist_split_inline(doc, child_id, out, wrap_ctx);
            return;
        }
    }
    if let Some(wrap_ctx) = wrap {
        let display_outside = if child.is_or_contains_block() {
            DisplayOutside::Block
        } else {
            child_display.outside()
        };
        if (wrap_ctx.needs_wrap)(child, display_outside, out.anonymous_block_id.is_some()) {
            out.push_wrapped(wrap_ctx.container_node_id, child_id, doc);
            return;
        }
    }
    out.push(child_id, doc);
}

/// Push the container's children (and ::before/::after pseudos) as layout
/// children, hoisting transparently through display:contents nodes and
/// filtering out comments and whitespace.
fn push_hoisted_children_and_pseudos(
    doc: &mut BaseDocument,
    container_node_id: NodeId,
    out: &mut LayoutChildren,
    wrap: Option<WrapContext>,
) {
    if let Some(before) = doc.nodes[container_node_id].before() {
        push_hoisted_child(doc, before, out, wrap);
    }
    // Take children array from node to avoid borrow checker issues.
    let children = std::mem::take(&mut doc.nodes[container_node_id].children);
    for child_id in children.iter().copied() {
        let child = &doc.nodes[child_id];
        if child.data.kind() == NodeKind::Comment || child.is_collapsible_whitespace_node() {
            continue;
        }
        push_hoisted_child(doc, child_id, out, wrap);
    }
    doc.nodes[container_node_id].children = children;
    if let Some(after) = doc.nodes[container_node_id].after() {
        push_hoisted_child(doc, after, out, wrap);
    }
}

fn push_non_whitespace_children_and_pseudos(layout_children: &mut ThinVec<NodeId>, node: &Node) {
    if let Some(before) = node.before() {
        layout_children.push(before);
    }
    layout_children.extend(node.children.iter().copied().filter(|child_id| {
        let child_node = node.with(*child_id);
        !child_node.is_whitespace_node() && child_node.data.kind() != NodeKind::Comment
    }));
    if let Some(after) = node.after() {
        layout_children.push(after);
    }
}

/// Result of classifying the in-flow children of a flow container as
/// all-block, all-inline and/or all-out-of-flow.
struct FlowClassification {
    all_block: bool,
    all_inline: bool,
    all_out_of_flow: bool,
    has_contents: bool,
    /// An in-flow inline-level child that is laid out in an anonymous block (text, or an inline box without block content).
    has_inline_level: bool,
    /// WAFTMAIL: an in-flow table part (row, cell, ...) outside a table, which goes in an
    /// anonymous table.
    has_table_parts: bool,
}

impl Default for FlowClassification {
    fn default() -> Self {
        Self {
            all_block: true,
            all_inline: true,
            all_out_of_flow: true,
            has_contents: false,
            has_inline_level: false,
            has_table_parts: false,
        }
    }
}

/// Classify a flow container's children (including its ::before/::after
/// pseudo-elements) for inline-vs-block layout, recursing transparently
/// through display:contents nodes (whose children participate in the
/// container's formatting context).
fn classify_flow_children(
    doc: &BaseDocument,
    container_node_id: NodeId,
    classification: &mut FlowClassification,
) {
    let node = &doc.nodes[container_node_id];
    // ::before/::after pseudos vote like children: a pseudo with display:contents is
    // transparent for box generation, so its children (e.g. generated text) participate
    // in the container's formatting context, and any other pseudo generates its own
    // inline or block box in that formatting context.
    let pseudo_ids = node.before().into_iter().chain(node.after());
    let child_ids = node.children.iter().copied().chain(pseudo_ids);
    for child_id in child_ids {
        let child = &doc.nodes[child_id];

        // Comment nodes generate no boxes and must not affect the
        // inline-vs-block classification: an unstyled comment would
        // default to display:inline below and force an inline
        // formatting context on the container, swallowing element
        // siblings into the inline layout (zero-sizing any
        // out-of-flow ones).
        if child.data.kind() == NodeKind::Comment {
            continue;
        }

        // Unwraps on Text and SVG nodes
        let style = child.primary_styles();
        let style = style.as_ref();
        let display = child.display_style().unwrap_or(Display::inline());
        if matches!(display.inside(), DisplayInside::Contents) {
            // Transparent for box generation: the contents node casts
            // no vote itself — its children decide.
            classification.has_contents = true;
            classify_flow_children(doc, child_id, classification);
        } else if matches!(display.inside(), DisplayInside::None) {
            // display:none children generate no boxes and cast no vote.
            continue;
        } else {
            let position = style
                .map(|s| s.clone_position())
                .unwrap_or(PositionProperty::Static);
            let float = style.map(|s| s.clone_float()).unwrap_or(Float::None);

            // Ignore nodes whose whitespace is entirely collapsed away
            if child.is_collapsible_whitespace_node() {
                continue;
            }

            // display:none children generate no boxes and cast no vote
            if matches!(display.outside(), DisplayOutside::None) {
                continue;
            }

            let is_in_flow = matches!(
                position,
                PositionProperty::Static | PositionProperty::Relative | PositionProperty::Sticky
            ) && matches!(float, Float::None);

            if !is_in_flow {
                continue;
            }

            classification.all_out_of_flow = false;
            match display.outside() {
                DisplayOutside::None => {}
                DisplayOutside::Block | DisplayOutside::TableCaption => {
                    classification.all_inline = false
                }
                DisplayOutside::InternalTable => {
                    classification.all_inline = false;
                    classification.has_table_parts = true;
                }
                DisplayOutside::Inline | DisplayOutside::InternalRuby => {
                    classification.all_block = false;

                    // We need the "complex" tree fixing when an inline contains a block
                    if child.is_or_contains_block() {
                        classification.all_inline = false;
                    } else {
                        classification.has_inline_level = true;
                    }
                }
            }
        }
    }
}

pub(crate) fn collect_layout_children(
    doc: &mut BaseDocument,
    container_node_id: NodeId,
    out: &mut LayoutChildren,
) {
    collect_layout_children_with_wrap(doc, container_node_id, out, None)
}

fn collect_layout_children_with_wrap(
    doc: &mut BaseDocument,
    container_node_id: NodeId,
    out: &mut LayoutChildren,
    wrap: Option<WrapContext>,
) {
    // Record the `display` the box is being constructed with
    if let Some(display) = doc.nodes[container_node_id].display_style() {
        if display.is_none() {
            doc.iter_subtree_mut(container_node_id, |id, doc| doc.reset_node_scroll_state(id));
        } else if matches!(display.inside(), DisplayInside::Contents) {
            doc.reset_node_scroll_state(container_node_id);
        }
        *doc.nodes[container_node_id].display_constructed_as_mut() = display;
    }

    // Reset construction flags
    // TODO: make incremental and only remove this if the element is no longer an inline root
    doc.nodes[container_node_id]
        .flags
        .reset_construction_flags();
    if let Some(element_data) = doc.nodes[container_node_id].element_data_mut() {
        element_data.take_inline_layout();
    }

    flush_pseudo_elements(doc, container_node_id);

    if let Some(el) = doc.nodes[container_node_id].data.downcast_element() {
        // Handle text inputs
        let tag_name = el.name.local.as_ref();
        if matches!(tag_name, "input" | "textarea") {
            let type_attr: Option<&str> = doc.nodes[container_node_id]
                .data
                .downcast_element()
                .and_then(|el| el.attr(local_name!("type")));
            if tag_name == "textarea" {
                create_text_editor(doc, container_node_id, true);
                return;
            } else if matches!(
                type_attr,
                None | Some("text" | "password" | "email" | "number" | "search" | "tel" | "url")
            ) {
                create_text_editor(doc, container_node_id, false);
                return;
            } else if matches!(type_attr, Some("checkbox" | "radio")) {
                create_checkbox_input(doc, container_node_id);
                return;
            }
        }

        #[cfg(feature = "svg")]
        if matches!(tag_name, "svg") {
            let outer_html = doc.get_node(container_node_id).unwrap().svg_source();

            // Remove contruction damage from subtree
            doc.iter_subtree_mut(container_node_id, |id: NodeId, doc: &mut BaseDocument| {
                doc.nodes[id].remove_damage(CONSTRUCT_BOX | CONSTRUCT_DESCENDENT | CONSTRUCT_FC);
            });

            match crate::util::parse_svg(
                outer_html.as_bytes(),
                &doc.font_ctx,
                Some((&doc.url, &doc.image_cache)),
            ) {
                Ok(svg) => {
                    doc.get_node_mut(container_node_id)
                        .unwrap()
                        .element_data_mut()
                        .unwrap()
                        .special_data =
                        SpecialElementData::Image(Box::new(crate::node::ImageData::Svg(svg)));
                }
                Err(err) => {
                    #[cfg(feature = "tracing")]
                    tracing::warn!(
                        node_id = ?container_node_id,
                        html = outer_html,
                        error = ?err,
                        "SVG parse failed",
                    );
                    #[cfg(not(feature = "tracing"))]
                    let _ = err;
                }
            };
            return;
        }

        //Only ol tags have start and reversed attributes
        let (mut index, reversed) = if tag_name == "ol" {
            (
                el.attr_parsed(local_name!("start"))
                    .map(|start: usize| start - 1)
                    .unwrap_or(0),
                el.attr_parsed(local_name!("reversed")).unwrap_or(false),
            )
        } else {
            (0, false)
        };
        collect_list_item_children(doc, &mut index, reversed, container_node_id);
    }

    // WAFTMAIL: a list item without in-flow content still has a line box for its marker
    // (browsers draw the bullet and give the item a line's height); record that as an edge
    // so the item lays out a line. Empty inlines don't count as content: WebKit gives
    // `<li><font></font></li>` a line too. An outside marker can also end up in a block
    // inside the item instead (see `marker_host`), which `place_outside_marker` handles
    // once the item's layout children are collected.
    if matches!(doc.nodes[container_node_id].data, NodeData::Element(_)) {
        let node = &doc.nodes[container_node_id];
        let marker_line = match node
            .element_data()
            .and_then(|el| el.list_item_data.as_deref())
            .map(|item| &item.position)
        {
            None => false,
            Some(ListItemLayoutPosition::Outside(_)) => {
                matches!(marker_host(doc, container_node_id), MarkerHost::ListItem)
            }
            // An inside marker is inline content of the item itself
            Some(ListItemLayoutPosition::Inside) => {
                node.before().is_none()
                    && node.after().is_none()
                    && node
                        .children
                        .iter()
                        .all(|&child_id| makes_no_line(doc, child_id))
            }
        };
        if let Some(el) = doc.nodes[container_node_id].element_data_mut() {
            el.split_inline_edges.clear();
            if marker_line {
                el.split_inline_edges.push(crate::node::SplitInlineEdge {
                    inline: container_node_id,
                    start: true,
                    position: 0,
                });
            }
        }
    }

    // Skip further construction if the node has no children or psuedo-children
    {
        let node = &doc.nodes[container_node_id];
        // WAFTMAIL: except an anonymous block holding a split inline's edge, which has a line
        let holds_edge = node
            .element_data()
            .is_some_and(|el| !el.split_inline_edges.is_empty());
        if node.children.is_empty() && node.before().is_none() && node.after().is_none() && !holds_edge {
            return;
        }
    }

    let container_display = doc.nodes[container_node_id].display_style().unwrap_or(
        match doc.nodes[container_node_id].data.kind() {
            NodeKind::AnonymousBlock => Display::Block,
            _ => Display::Inline,
        },
    );

    match container_display.inside() {
        DisplayInside::None => {}
        DisplayInside::Contents => {
            doc.nodes[container_node_id]
                .remove_damage(CONSTRUCT_BOX | CONSTRUCT_DESCENDENT | CONSTRUCT_FC);
            // display:contents is transparent for box generation: hoist the
            // children THEMSELVES (not their layout children) into the
            // parent, recursing only through nested contents nodes.
            push_hoisted_children_and_pseudos(doc, container_node_id, out, wrap);
        }
        DisplayInside::Flex | DisplayInside::Grid => {
            // ::before/::after pseudos must be checked too: a pseudo with
            // display:contents hoists its text content into the container.
            let container = &doc.nodes[container_node_id];
            let has_text_node_or_contents = container
                .children
                .iter()
                .copied()
                .chain(container.before())
                .chain(container.after())
                .map(|child_id| &doc.nodes[child_id])
                .any(|child| {
                    let display = child.display_style().unwrap_or(Display::inline());
                    let node_kind = child.data.kind();
                    display.inside() == DisplayInside::Contents || node_kind == NodeKind::Text
                });

            if !has_text_node_or_contents {
                push_non_whitespace_children_and_pseudos(
                    &mut out.children,
                    &doc.nodes[container_node_id],
                );
            } else {
                collect_complex_layout_children(
                    doc,
                    container_node_id,
                    out,
                    ChildFlow::FlexOrGrid,
                    text_item_needs_wrap,
                );
            }

            // Flex/grid items are laid out in order-modified document order.
            sort_layout_children_by_order(&doc.nodes, &mut out.children);
        }

        DisplayInside::Table => {
            let (table_context, tlayout_children, anonymous) =
                build_table_context(doc, container_node_id);
            out.anonymous_blocks.extend(anonymous);
            #[allow(clippy::arc_with_non_send_sync)]
            let data = SpecialElementData::TableRoot(Arc::new(table_context));
            doc.nodes[container_node_id]
                .flags
                .insert(NodeFlags::IS_TABLE_ROOT);
            doc.nodes[container_node_id]
                .data
                .downcast_element_mut()
                .unwrap()
                .special_data = data;
            if let Some(before) = doc.nodes[container_node_id].before() {
                out.push(before, doc);
            }
            out.extend(&tlayout_children, doc);
            if let Some(after) = doc.nodes[container_node_id].after() {
                out.push(after, doc);
            }
        }

        // Flow, FlowRoot and TableCell, plus internal table displays (row,
        // row group, column, ...) occurring outside of a table. Blitz does
        // not yet generate anonymous table wrapper boxes for the latter, so
        // they are laid out as flow containers, which crucially ensures
        // their text children get wrapped rather than being pushed as bare
        // layout children (text nodes carry no style and cannot be laid out
        // as block/flex/grid items).
        _ => {
            let mut classification = FlowClassification::default();
            classify_flow_children(doc, container_node_id, &mut classification);
            // WAFTMAIL: an anonymous block holding a split inline's edge lays out a line
            // for it even when it has no in-flow content.
            if doc.nodes[container_node_id]
                .element_data()
                .is_some_and(|el| !el.split_inline_edges.is_empty())
                && !classification.has_contents
                && classification.all_inline
            {
                classification.all_out_of_flow = false;
            }

            // Inline box whose in-flow content is block-level only: it is laid out as block
            // boxes, so paint must not draw its own box over them.
            if doc.nodes[container_node_id]
                .display_style()
                .is_some_and(|display| display.is_inline_flow())
                && !classification.all_inline
                && !classification.has_inline_level
            {
                doc.nodes[container_node_id]
                    .flags
                    .insert(NodeFlags::IS_INLINE_WITH_ONLY_BLOCK_CHILDREN);
            }
            // WAFTMAIL: any inline box holding a block is split around it by browsers
            if !classification.all_inline
                && doc.nodes[container_node_id]
                    .display_style()
                    .is_some_and(|display| display.is_inline_flow())
            {
                doc.nodes[container_node_id]
                    .flags
                    .insert(NodeFlags::IS_SPLIT_INLINE);
            }

            if classification.all_out_of_flow {
                // Contents-transparent: a display:contents child may be
                // holding the out-of-flow elements (otherwise the contents
                // node itself would be pushed as a layout box).
                let wrap = Some(WrapContext {
                    container_node_id,
                    needs_wrap: text_item_needs_wrap,
                    split_inlines: false,
                });
                return push_hoisted_children_and_pseudos(doc, container_node_id, out, wrap);
            }

            // TODO: fix display:contents
            if classification.all_inline {
                let existing_layout = doc.nodes[container_node_id]
                    .element_data_mut()
                    .and_then(|el| el.inline_layout_data.take());
                let layout = existing_layout.unwrap_or_else(|| Box::new(TextLayout::new()));

                // Queue node for inline layout construction. Deferring construction of inline layouts to a
                // dedicated phase allows us to multithread the expensive text shaping step.
                doc.deferred_construction_nodes.push(ConstructionTask {
                    node_id: container_node_id,
                    data: ConstructionTaskData::InlineLayout(layout),
                });
                doc.nodes[container_node_id]
                    .flags
                    .insert(NodeFlags::IS_INLINE_ROOT);

                find_inline_layout_embedded_boxes(doc, container_node_id, &mut out.children);
                return;
            }

            // If the children are either all inline or all block then simply return the regular children
            // as the layout children
            if classification.all_block
                & !classification.has_contents
                & !classification.has_table_parts
            {
                return push_non_whitespace_children_and_pseudos(
                    &mut out.children,
                    &doc.nodes[container_node_id],
                );
            } else if classification.all_inline & !classification.has_contents {
                return push_children_and_pseudos(&mut out.children, &doc.nodes[container_node_id]);
            }

            collect_complex_layout_children(
                doc,
                container_node_id,
                out,
                ChildFlow::Block,
                block_item_needs_wrap,
            );
        }
    }
}

/// Extract the text generated by a pseudo-element's `content` property
/// (only string content items are currently supported; other item types
/// are skipped).
fn pe_content_text(style: &style::properties::ComputedValues) -> Option<String> {
    match &style.get_counters().content {
        Content::Items(item_data) => {
            let items = &item_data.items[0..item_data.alt_start];
            let mut text = String::new();
            let mut has_string = false;
            for item in items {
                // TODO: other types of content
                if let ContentItem::String(owned_str) = item {
                    text.push_str(owned_str);
                    has_string = true;
                }
            }
            has_string.then_some(text)
        }
        _ => None,
    }
}

fn flush_pseudo_elements(doc: &mut BaseDocument, node_id: NodeId) {
    let (before_style, after_style, before_node_id, after_node_id) = {
        let node = &doc.nodes[node_id];

        let before_node_id = node.before();
        let after_node_id = node.after();

        // Note: yes these are kinda backwards
        let style_data = node.try_stylo_element_data().and_then(|s| s.get());
        let before_style = style_data
            .as_ref()
            .and_then(|d| d.styles.pseudos.as_array()[1].clone());
        let after_style = style_data
            .as_ref()
            .and_then(|d| d.styles.pseudos.as_array()[0].clone());

        (before_style, after_style, before_node_id, after_node_id)
    };

    // Sync pseudo element
    // TODO: Make incremental
    for (idx, pe_style, pe_node_id) in [
        (1, before_style, before_node_id),
        (0, after_style, after_node_id),
    ] {
        // Delete psuedo element if it exists but shouldn't
        if let (Some(pe_node_id), None) = (pe_node_id, &pe_style) {
            doc.remove_and_drop_pe(pe_node_id);
            let node = &mut doc.nodes[node_id];
            node.set_pe_by_index(idx, None);
            node.insert_damage(ALL_DAMAGE);
        }

        // Create pseudo element if it should exist but doesn't
        if let (None, Some(pe_style)) = (pe_node_id, &pe_style) {
            let new_node_id = doc.create_node(NodeData::AnonymousBlock(Box::new(
                ElementData::new(DUMMY_NAME, Vec::new()),
            )));
            doc.nodes[new_node_id].parent = Some(node_id);
            doc.nodes[new_node_id].layout_parent.set(Some(node_id));
            if doc.nodes[node_id].flags.contains(NodeFlags::IS_IN_DOCUMENT) {
                doc.nodes[new_node_id]
                    .flags
                    .insert(NodeFlags::IS_IN_DOCUMENT);
            }

            if let Some(text) = pe_content_text(pe_style) {
                let text_node_id = doc.create_text_node(&text);
                doc.nodes[text_node_id].parent = Some(new_node_id);
                doc.nodes[new_node_id].children.push(text_node_id);
            }

            doc.nodes[new_node_id].record_out_of_flow(pe_style);
            let mut element_data = StyloElementData::default();
            element_data.styles.primary = Some(pe_style.clone());
            element_data.set_restyled();
            element_data.damage = ALL_DAMAGE;
            *doc.nodes[new_node_id]
                .stylo_element_data_mut()
                .ensure_init_mut() = element_data;

            let node = &mut doc.nodes[node_id];
            node.set_pe_by_index(idx, Some(new_node_id));
            node.insert_damage(ALL_DAMAGE);

            doc.pending_style_image_nodes.push(new_node_id);
        }

        // Else: Update psuedo element
        if let (Some(pe_node_id), Some(pe_style)) = (pe_node_id, pe_style) {
            // Sync the pseudo-element's text node with its `content` style, which
            // may have changed (e.g. `details[open] summary::after { content: ... }`).
            //
            // Note: this deliberately compares the text itself rather than relying on
            // the style-pointer comparison below, as the pseudo-element's style may
            // already have been updated by `sync_pseudo_element_styles` during the
            // style traversal without the text having been updated.
            let new_text = pe_content_text(&pe_style);
            let existing_text_node_id = doc.nodes[pe_node_id]
                .children
                .first()
                .copied()
                .filter(|&child_id| doc.nodes[child_id].is_text_node());
            match (existing_text_node_id, new_text) {
                (Some(text_node_id), Some(new_text)) => {
                    let text_data = doc.nodes[text_node_id].text_data_mut().unwrap();
                    if text_data.content != new_text {
                        text_data.content = new_text;
                        doc.nodes[node_id].insert_damage(ALL_DAMAGE);
                    }
                }
                (None, Some(new_text)) => {
                    let text_node_id = doc.create_text_node(&new_text);
                    doc.nodes[text_node_id].parent = Some(pe_node_id);
                    doc.nodes[pe_node_id].children.push(text_node_id);
                    doc.nodes[node_id].insert_damage(ALL_DAMAGE);
                }
                (Some(text_node_id), None) => {
                    doc.nodes[pe_node_id]
                        .children
                        .retain(|&child_id| child_id != text_node_id);
                    doc.remove_node_from_tree(text_node_id);
                    doc.nodes[node_id].insert_damage(ALL_DAMAGE);
                }
                (None, None) => {}
            }

            doc.nodes[pe_node_id].record_out_of_flow(&pe_style);
            let mut node_styles = doc.nodes[pe_node_id]
                .try_stylo_element_data_mut()
                .and_then(|s| s.get_mut());
            let node_styles = &mut node_styles.as_mut().unwrap();
            node_styles.damage.insert(ALL_DAMAGE);
            let primary_styles = &mut node_styles.styles.primary;

            if !std::ptr::eq(&**primary_styles.as_ref().unwrap(), &*pe_style) {
                *primary_styles = Some(pe_style);
                node_styles.set_restyled();
                doc.pending_style_image_nodes.push(pe_node_id);
            }
        }
    }
}

/// Whether the `display: contents` node `node_id` holds in-flow inline content and nothing
/// block-level, looking through nested `display: contents` children and pseudo-elements.
fn contents_holds_only_inlines(doc: &BaseDocument, node_id: NodeId) -> bool {
    let mut classification = FlowClassification::default();
    classify_flow_children(doc, node_id, &mut classification);
    classification.all_inline && classification.has_inline_level
}

/// The kind of container whose children `collect_complex_layout_children` is collecting.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChildFlow {
    /// A flow container: runs of text and inline-level children share an anonymous block.
    Block,
    /// A flex or grid container: every child is its own item and whitespace-only text is dropped.
    FlexOrGrid,
}

/// Handles the cases where there are text nodes or inline nodes that need to be wrapped in an anonymous block node
fn collect_complex_layout_children(
    doc: &mut BaseDocument,
    container_node_id: NodeId,
    out: &mut LayoutChildren,
    child_flow: ChildFlow,
    needs_wrap: fn(&Node, DisplayOutside, bool) -> bool,
) {
    doc.iter_children_and_pseudos_mut(container_node_id, |child_id, doc| {
        // Get node kind (text, element, comment, etc)
        let child_node_kind = doc.nodes[child_id].data.kind();

        // Get Display style. Default to inline because nodes without styles are probably text nodes
        let contains_block = doc.nodes[child_id].is_or_contains_block();
        let child_display = &doc.nodes[child_id]
            .display_style()
            .unwrap_or(Display::inline());
        let display_inside = child_display.inside();
        let display_outside = if contains_block {
            DisplayOutside::Block
        } else {
            child_display.outside()
        };

        let is_whitespace_node = doc.nodes[child_id].is_whitespace_node();

        // Skip comment nodes. Note that we do *not* skip `Display::None` nodes as they may need to be hidden.
        // Taffy knows how to deal with `Display::None` children.
        //
        // Also hide all-whitespace flexbox children as these should be ignored
        if child_node_kind == NodeKind::Comment
            || (child_flow == ChildFlow::FlexOrGrid && is_whitespace_node)
        {
            // return;
        } else if child_display.outside() == DisplayOutside::InternalTable {
            // WAFTMAIL: a table part outside a table goes in an anonymous table
            out.push_table_part(container_node_id, child_id, doc);
        } else if out.anonymous_table_id.is_some()
            && doc.nodes[child_id].is_collapsible_whitespace_node()
        {
            // WAFTMAIL: white space between the table parts of an anonymous table is dropped
        } else if child_flow == ChildFlow::Block && is_split_inline_candidate(&doc.nodes[child_id]) {
            let wrap = WrapContext {
                container_node_id,
                needs_wrap,
                split_inlines: true,
            };
            hoist_split_inline(doc, child_id, out, wrap);
        } else if display_inside == DisplayInside::Contents {
            // A `display: contents` node in block flow that holds only inline
            // content goes into the anonymous block whole, so that its text
            // keeps the style it inherits from the node.
            if child_flow == ChildFlow::Block && contents_holds_only_inlines(doc, child_id) {
                out.push_wrapped(container_node_id, child_id, doc);
            }
            // Otherwise recurse into the node, wrapping hoisted text and inline
            // children as if they were direct children of this container
            else {
                let wrap = Some(WrapContext {
                    container_node_id,
                    needs_wrap,
                    split_inlines: child_flow == ChildFlow::Block,
                });
                collect_layout_children_with_wrap(doc, child_id, out, wrap)
            }
        }
        // Push nodes that need wrapping into the current "anonymous block container".
        // If there is not an open one then we create one.
        else if needs_wrap(
            &doc.nodes[child_id],
            display_outside,
            out.anonymous_block_id.is_some(),
        ) {
            out.push_wrapped(container_node_id, child_id, doc);
        }
        // Else push the child directly (and close any open "anonymous block container")
        else {
            out.push(child_id, doc);
        }
    });

    // If anonymous block node only contains whitespace then delete it, else push it
    out.maybe_push_anon_block(doc);
}

fn create_text_editor(doc: &mut BaseDocument, input_element_id: NodeId, is_multiline: bool) {
    let node = &mut doc.nodes[input_element_id];
    let parley_style = node
        .primary_styles()
        .as_ref()
        .map(|s| stylo_to_parley::style(node.id, s))
        .unwrap_or_default();
    let alignment = node
        .primary_styles()
        .map(|s| stylo_to_parley::text_align(s.clone_text_align()))
        .unwrap_or(parley::layout::Alignment::Start);
    let base_direction = node
        .primary_styles()
        .map(|s| stylo_to_parley::base_direction(s.clone_direction(), s.clone_unicode_bidi()))
        .unwrap_or(parley::BaseDirection::Auto);

    let initial_text = if is_multiline {
        node.text_content()
    } else {
        node.attr(local_name!("value")).unwrap_or("").to_string()
    };
    let is_focussed = node.is_focussed();
    let element = &mut node.data.downcast_element_mut().unwrap();
    if !matches!(element.special_data, SpecialElementData::TextInput(_)) {
        let mut text_input_data = TextInputData::new(is_multiline);
        let editor = &mut text_input_data.editor;
        editor.set_text(&initial_text);
        element.special_data = SpecialElementData::TextInput(text_input_data);

        // An input focused before its editor existed (e.g. focused before the first layout)
        // could not enable IME when it was focused, so enable it now.
        if is_focussed {
            doc.shell_provider.set_ime_enabled(true);
        }
    }

    let SpecialElementData::TextInput(text_input_data) = &mut element.special_data else {
        unreachable!();
    };

    text_input_data.set_scale(doc.viewport.scale());
    text_input_data.set_wrap_width(None);
    let editor = &mut text_input_data.editor;

    let styles = editor.edit_styles();
    styles.retain(|_| false);
    styles.insert(StyleProperty::FontFamily(parley_style.font_family));
    styles.insert(StyleProperty::FontSize(parley_style.font_size));
    styles.insert(StyleProperty::FontWidth(parley_style.font_width));
    styles.insert(StyleProperty::FontStyle(parley_style.font_style));
    styles.insert(StyleProperty::FontWeight(parley_style.font_weight));
    styles.insert(StyleProperty::FontVariations(parley_style.font_variations));
    styles.insert(StyleProperty::FontFeatures(parley_style.font_features));
    styles.insert(StyleProperty::LineHeight(parley_style.line_height));
    styles.insert(StyleProperty::WordSpacing(parley_style.word_spacing));
    styles.insert(StyleProperty::LetterSpacing(parley_style.letter_spacing));
    styles.insert(StyleProperty::WordBreak(parley_style.word_break));
    styles.insert(StyleProperty::OverflowWrap(parley_style.overflow_wrap));
    styles.insert(StyleProperty::TextWrapMode(parley_style.text_wrap_mode));
    styles.insert(StyleProperty::WhiteSpaceCollapse(
        parley_style.white_space_collapse,
    ));
    styles.insert(StyleProperty::Brush(parley_style.brush));
    editor.set_alignment(alignment);
    editor.set_base_direction(base_direction);

    // A single-line input never wraps, so its text is laid out now. A textarea's is laid out once
    // layout knows its width.
    if !is_multiline {
        editor.refresh_layout(&mut doc.font_ctx.lock().unwrap(), &mut doc.layout_ctx);
    }
}

fn create_checkbox_input(doc: &mut BaseDocument, input_element_id: NodeId) {
    let node = &mut doc.nodes[input_element_id];

    let element = &mut node.data.downcast_element_mut().unwrap();
    if !matches!(element.special_data, SpecialElementData::CheckboxInput(_)) {
        let checked = element.has_attr(local_name!("checked"));
        element.special_data = SpecialElementData::CheckboxInput(checked);
        element.set_checkbox_input_checked(checked);
    }
}

/// Find and return the "layout_children" (inline boxes) for an inline layout
/// without actually constructing the layout. This allows us to defer the expensive
/// construction of the Parley layout (which invokes text shaping) to a paralell phase.
pub(crate) fn find_inline_layout_embedded_boxes(
    doc: &mut BaseDocument,
    inline_context_root_node_id: NodeId,
    layout_children: &mut ThinVec<NodeId>,
) {
    flush_inline_pseudos_recursive(doc, inline_context_root_node_id);

    iter_children_and_pseudos!(doc.nodes[inline_context_root_node_id], |child_id| {
        find_inline_layout_embedded_boxes_recursive(
            &mut doc.nodes,
            inline_context_root_node_id,
            child_id,
            layout_children,
        );
    });

    fn flush_inline_pseudos_recursive(doc: &mut BaseDocument, node_id: NodeId) {
        doc.iter_children_mut(node_id, |child_id, doc| {
            flush_pseudo_elements(doc, child_id);
            let display = doc.nodes[node_id]
                .display_style()
                .unwrap_or(Display::inline());
            let do_recurse = match (display.outside(), display.inside()) {
                (DisplayOutside::None, DisplayInside::Contents) => true,
                (DisplayOutside::Inline, DisplayInside::Flow) => true,
                (_, _) => false,
            };
            if do_recurse {
                flush_inline_pseudos_recursive(doc, child_id);
            }
        });
    }

    fn find_inline_layout_embedded_boxes_recursive(
        nodes: &mut crate::NodeTree,
        parent_id: NodeId,
        node_id: NodeId,
        layout_children: &mut ThinVec<NodeId>,
    ) {
        let node = &mut nodes[node_id];

        // Set layout_parent for node.
        node.layout_parent.set(Some(parent_id));

        match &node.data {
            NodeData::Element(element_data) | NodeData::AnonymousBlock(element_data) => {
                // if the input type is hidden, hide it
                if *element_data.name.local == *"input" {
                    if let Some("hidden") = element_data.attr(local_name!("type")) {
                        return;
                    }
                }

                let display = node.display_style().unwrap_or(Display::inline());

                match (display.outside(), display.inside()) {
                    (DisplayOutside::None, DisplayInside::None) => {
                        node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
                    }
                    (DisplayOutside::None, DisplayInside::Contents) => {
                        node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
                        iter_children_and_pseudos!(nodes[node_id], |child_id| {
                            find_inline_layout_embedded_boxes_recursive(
                                nodes,
                                parent_id,
                                child_id,
                                layout_children,
                            );
                        });
                    }
                    (DisplayOutside::Inline, DisplayInside::Flow) => {
                        let tag_name = &element_data.name.local;

                        if is_inline_box_element(tag_name) {
                            layout_children.push(node_id);
                        } else if *tag_name == local_name!("br") {
                            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
                        } else {
                            node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
                            iter_children_and_pseudos!(nodes[node_id], |child_id| {
                                find_inline_layout_embedded_boxes_recursive(
                                    nodes,
                                    node_id,
                                    child_id,
                                    layout_children,
                                );
                            });
                        }
                    }
                    // Inline box
                    (_, _) => {
                        layout_children.push(node_id);
                    }
                };
            }
            NodeData::Comment { .. } | NodeData::Text(_) => {
                node.remove_damage(CONSTRUCT_DESCENDENT | CONSTRUCT_FC | CONSTRUCT_BOX);
            }
            NodeData::Document(_) => unreachable!(),
        }
    }
}

/// WAFTMAIL: where a list item's outside marker goes, as WebKit decides it: on the item's
/// first formatted line, found by descending into its first in-flow block children (and
/// into a block an inline begins with), and stopping at a table or replaced element. When
/// the content makes no such line, the marker goes into the first block that makes no
/// line at all (holding nothing, collapsible whitespace or empty inlines), and failing
/// that into a line ahead of the item's content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkerHost {
    /// A line the content makes: nothing to build, the marker aligns with it
    Line,
    /// The item makes no line but has inline content only: it gets a line of its own
    ListItem,
    /// A block making no line: it gets one holding just the marker, which takes no height
    /// but keeps the block's margins from collapsing through it (`<li><p></p><table>`
    /// keeps both of the paragraph's margins ahead of the table)
    Collapsed(NodeId),
    /// The item's run of empty inline children starting at this one: the anonymous block
    /// wrapping it gets a full line (`<li><span></span><p></p>`)
    Run(NodeId),
    /// An inline that begins with a block (split around it): the anonymous block holding
    /// the inline's start gets a collapsed line, just ahead of that block, which keeps the
    /// block's top margin below it (`<li><span><p>x</p></span>`)
    Before(NodeId),
    /// None: the item gets a collapsed line ahead of its first child (a table or a
    /// replaced element), which keeps that child's top margin inside the item
    Leading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MarkerSearchItem {
    /// Generates no box in the flow (comments, `display: none`, floats, out-of-flow boxes)
    Skip,
    /// Collapsible whitespace
    Space,
    /// An inline that puts nothing on a line
    EmptyInline,
    /// Content of a line (text, an atomic inline, a line break)
    Line,
    /// A block container to look into
    Block(NodeId),
    /// An inline beginning with this block, table or replaced element (split around it):
    /// WebKit takes the line of the anonymous block holding the inline's start
    Split(NodeId),
    /// A table, table part or replaced element: the search stops there
    Opaque,
}

/// The children and pseudo-elements of `node_id` in box order, through `display: contents`.
fn marker_search_children(doc: &BaseDocument, node_id: NodeId, out: &mut Vec<NodeId>) {
    let node = &doc.nodes[node_id];
    let ids = node
        .before()
        .into_iter()
        .chain(node.children.iter().copied())
        .chain(node.after());
    for child_id in ids {
        let child = &doc.nodes[child_id];
        if child.data.kind() == NodeKind::Element
            && child
                .display_style()
                .is_some_and(|display| display.inside() == DisplayInside::Contents)
        {
            marker_search_children(doc, child_id, out);
        } else {
            out.push(child_id);
        }
    }
}

fn marker_search_item(doc: &BaseDocument, node_id: NodeId) -> MarkerSearchItem {
    let node = &doc.nodes[node_id];
    match node.data.kind() {
        NodeKind::Text if node.is_collapsible_whitespace_node() => MarkerSearchItem::Space,
        NodeKind::Text => MarkerSearchItem::Line,
        NodeKind::Element => {
            let Some(display) = node.display_style() else {
                return MarkerSearchItem::Skip;
            };
            if display.outside() == DisplayOutside::None || display.inside() == DisplayInside::None
            {
                return MarkerSearchItem::Skip;
            }
            if let Some(style) = node.primary_styles() {
                let in_flow = matches!(
                    style.clone_position(),
                    PositionProperty::Static | PositionProperty::Relative | PositionProperty::Sticky
                ) && style.clone_float() == Float::None;
                if !in_flow {
                    return MarkerSearchItem::Skip;
                }
            }
            let tag = &node.element_data().expect("an element").name.local;
            match display.outside() {
                DisplayOutside::Inline | DisplayOutside::InternalRuby => {
                    if display.inside() != DisplayInside::Flow
                        || is_inline_box_element(tag)
                        || *tag == local_name!("br")
                        || *tag == local_name!("wbr")
                    {
                        return MarkerSearchItem::Line;
                    }
                    // A non-atomic inline: what it begins with decides
                    let mut children = Vec::new();
                    marker_search_children(doc, node_id, &mut children);
                    let first = children
                        .into_iter()
                        .map(|child_id| (child_id, marker_search_item(doc, child_id)))
                        .find(|(_, item)| {
                            !matches!(
                                item,
                                MarkerSearchItem::Skip
                                    | MarkerSearchItem::Space
                                    | MarkerSearchItem::EmptyInline
                            )
                        });
                    match first {
                        None => MarkerSearchItem::EmptyInline,
                        Some((child_id, MarkerSearchItem::Block(_) | MarkerSearchItem::Opaque)) => {
                            MarkerSearchItem::Split(child_id)
                        }
                        Some((_, item)) => item,
                    }
                }
                DisplayOutside::InternalTable => MarkerSearchItem::Opaque,
                _ if display.inside() == DisplayInside::Table || is_inline_box_element(tag) => {
                    MarkerSearchItem::Opaque
                }
                _ => MarkerSearchItem::Block(node_id),
            }
        }
        _ => MarkerSearchItem::Skip,
    }
}

/// Search `block_id` for the marker's line: the line found, or else the first block making
/// no line (`MarkerHost::ListItem` standing for the item itself).
fn search_marker_host(
    doc: &BaseDocument,
    block_id: NodeId,
    is_item: bool,
) -> Result<MarkerHost, Option<MarkerHost>> {
    let mut children = Vec::new();
    marker_search_children(doc, block_id, &mut children);
    let items: Vec<(NodeId, MarkerSearchItem)> = children
        .into_iter()
        .map(|child_id| (child_id, marker_search_item(doc, child_id)))
        .collect();
    // With block-level children, runs of inline children are wrapped in anonymous blocks
    // (and collapsible whitespace between blocks makes none)
    let has_blocks = items.iter().any(|(_, item)| {
        matches!(
            item,
            MarkerSearchItem::Block(_) | MarkerSearchItem::Split(_) | MarkerSearchItem::Opaque
        )
    });
    let own = if is_item {
        MarkerHost::ListItem
    } else {
        MarkerHost::Collapsed(block_id)
    };
    let mut fallback = None;
    for (index, (child_id, item)) in items.iter().copied().enumerate() {
        match item {
            MarkerSearchItem::Skip => {}
            MarkerSearchItem::Space if has_blocks => {}
            MarkerSearchItem::Space => {
                fallback.get_or_insert(own);
            }
            MarkerSearchItem::EmptyInline if !has_blocks => {
                fallback.get_or_insert(own);
            }
            // Only the item's own anonymous blocks are followed: one deeper down would
            // only be built after the item
            MarkerSearchItem::EmptyInline if is_item => {
                fallback.get_or_insert(MarkerHost::Run(child_id));
            }
            MarkerSearchItem::EmptyInline => {}
            MarkerSearchItem::Line => return Ok(MarkerHost::Line),
            // In 21624 the initial block of a split inline can still
            // collapse through the start of the list item.
            MarkerSearchItem::Split(leading) if crate::stylo::whole_css_metrics() => {
                // When a following block supplies a line, an empty block
                // inside the split keeps its bottom margin in the item.
                // A following table or image stops the search instead.
                let next = items[index + 1..]
                    .iter()
                    .map(|&(_, item)| item)
                    .find(|item| !matches!(item, MarkerSearchItem::Skip | MarkerSearchItem::Space));
                if let Some(MarkerSearchItem::Block(sibling)) = next {
                    if matches!(marker_search_item(doc, leading), MarkerSearchItem::Block(_))
                        && matches!(search_marker_host(doc, leading, false),
                            Err(Some(MarkerHost::Collapsed(id))) if id == leading)
                        && matches!(search_marker_host(doc, sibling, false), Ok(MarkerHost::Line))
                    {
                        return Ok(MarkerHost::Collapsed(leading));
                    }
                }
                return Ok(MarkerHost::Line);
            }
            MarkerSearchItem::Split(leading) => return Ok(MarkerHost::Before(leading)),
            MarkerSearchItem::Block(child_block) => match search_marker_host(doc, child_block, false)
            {
                Ok(found) => return Ok(found),
                Err(nested) => {
                    if fallback.is_none() {
                        fallback = nested;
                    }
                }
            },
            MarkerSearchItem::Opaque => return Err(fallback),
        }
    }
    if !has_blocks && fallback.is_none() {
        fallback = Some(own);
    }
    Err(fallback)
}

/// Where the outside marker of list item `item_id` goes (see `MarkerHost`).
pub(crate) fn marker_host(doc: &BaseDocument, item_id: NodeId) -> MarkerHost {
    match search_marker_host(doc, item_id, true) {
        Ok(found) => found,
        Err(Some(host)) => host,
        Err(None) => MarkerHost::Leading,
    }
}

/// WAFTMAIL: once list item `item_id`'s layout children are collected, give the block its
/// outside marker goes into the line WebKit gives it (see `MarkerHost`).
pub(crate) fn place_outside_marker(
    doc: &mut BaseDocument,
    item_id: NodeId,
    collected: &mut LayoutChildren,
) {
    // Undo what an earlier construction did
    let previous = doc.nodes[item_id]
        .element_data_mut()
        .and_then(|el| el.marker_host.take());
    if let Some(el) = previous
        .and_then(|id| doc.nodes.get_mut(id))
        .and_then(|node| node.element_data_mut())
    {
        el.holds_collapsed_marker_line = false;
        el.marker_line_before = false;
    }

    let is_outside = doc.nodes[item_id]
        .element_data()
        .and_then(|el| el.list_item_data.as_deref())
        .is_some_and(|item| matches!(item.position, ListItemLayoutPosition::Outside(_)));
    if !is_outside {
        return;
    }
    let host = match marker_host(doc, item_id) {
        MarkerHost::Line | MarkerHost::ListItem => None,
        MarkerHost::Collapsed(block_id) => {
            if let Some(el) = doc.nodes[block_id].element_data_mut() {
                el.holds_collapsed_marker_line = true;
            }
            Some(block_id)
        }
        MarkerHost::Run(child_id) => {
            let anon_id = collected
                .anonymous_blocks
                .iter()
                .copied()
                .find(|&anon_id| doc.nodes[anon_id].children.contains(&child_id));
            if let Some(el) = anon_id.and_then(|id| doc.nodes[id].element_data_mut()) {
                el.split_inline_edges.insert(
                    0,
                    crate::node::SplitInlineEdge {
                        inline: anon_id.unwrap(),
                        start: true,
                        position: 0,
                    },
                );
            }
            anon_id
        }
        MarkerHost::Before(block_id) => {
            // The line goes in an anonymous block ahead of it, made when its parent's
            // layout children are collected (`insert_marker_lines`), maybe this item's
            if let Some(el) = doc.nodes[block_id].element_data_mut() {
                el.marker_line_before = true;
            }
            Some(block_id)
        }
        MarkerHost::Leading => {
            use style::selector_parser::PseudoElement;
            let anon_id =
                collected.create_anonymous_box(item_id, PseudoElement::ServoAnonymousBox, doc);
            collected.children.pop();
            collected.children.insert(0, anon_id);
            if let Some(el) = doc.nodes[anon_id].element_data_mut() {
                if crate::stylo::whole_css_metrics() {
                    // On macOS 26 a marker before a table or block image
                    // creates a full line, just as an empty inline run does.
                    el.split_inline_edges.push(crate::node::SplitInlineEdge {
                        inline: anon_id,
                        start: true,
                        position: 0,
                    });
                } else {
                    el.holds_collapsed_marker_line = true;
                }
            }
            Some(anon_id)
        }
    };
    if let Some(el) = doc.nodes[item_id].element_data_mut() {
        el.marker_host = host;
    }
}

/// WAFTMAIL: ahead of each of a block's layout children that a list item's outside marker
/// is to sit just before (`MarkerHost::Before`), add an anonymous block holding the
/// collapsed line for it.
pub(crate) fn insert_marker_lines(
    doc: &mut BaseDocument,
    container_id: NodeId,
    collected: &mut LayoutChildren,
) {
    let mut index = 0;
    while index < collected.children.len() {
        let child_id = collected.children[index];
        if doc.nodes[child_id]
            .element_data()
            .is_some_and(|el| el.marker_line_before)
        {
            use style::selector_parser::PseudoElement;
            let anon_id = collected.create_anonymous_box(
                container_id,
                PseudoElement::ServoAnonymousBox,
                doc,
            );
            collected.children.pop();
            collected.children.insert(index, anon_id);
            if let Some(el) = doc.nodes[anon_id].element_data_mut() {
                el.holds_collapsed_marker_line = true;
            }
            index += 1;
        }
        index += 1;
    }
}

/// WAFTMAIL: whether `node_id` puts nothing on a line and makes no block: a comment, collapsible
/// whitespace, an element that isn't rendered, or an empty non-atomic inline (one without
/// pseudo-elements, holding only such nodes). See the list item marker line above.
fn makes_no_line(doc: &BaseDocument, node_id: NodeId) -> bool {
    let node = &doc.nodes[node_id];
    match node.data.kind() {
        NodeKind::Comment => true,
        NodeKind::Text => node.is_collapsible_whitespace_node(),
        NodeKind::Element => {
            let Some(display) = node.display_style() else {
                return false;
            };
            if display.outside() == DisplayOutside::None && display.inside() == DisplayInside::None {
                return true;
            }
            let tag = &node.element_data().expect("an element").name.local;
            display.outside() == DisplayOutside::Inline
                && display.inside() == DisplayInside::Flow
                && !is_inline_box_element(tag)
                && *tag != local_name!("br")
                && *tag != local_name!("wbr")
                && node.before().is_none()
                && node.after().is_none()
                && node.children.iter().all(|&child| makes_no_line(doc, child))
        }
        _ => false,
    }
}
