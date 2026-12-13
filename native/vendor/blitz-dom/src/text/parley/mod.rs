//! The Parley text backend.

pub(crate) mod document;
pub(crate) mod inline;
pub(crate) mod stylo_to_parley;

use blitz_traits::node_id::NodeId;

pub use inline::{
    HangingWhitespace, INLINE_BOX_CHAR, InlineBlockEdges, InlineEdge, InlineEdgeParts,
    InlineFragment, TextLayout, TextOffsetMap, inline_block_edges, inline_edge, inline_edge_id,
    inline_edge_parts, inline_fragments,
};
pub(crate) use inline::{InlineLayoutBox, InlineLayoutBoxKind};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
/// Parley Brush type for Blitz which contains the Blitz node id
pub struct TextBrush {
    /// The node id for the span
    pub id: NodeId,
}

impl TextBrush {
    pub(crate) fn from_id(id: NodeId) -> Self {
        Self { id }
    }
}
