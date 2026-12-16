//! WAFTMAIL: a text selection highlight computed by the embedder and painted by blitz-paint.
//!
//! WaftMail's reader selects text as WebKit does (its own selection engine in
//! `crates/mail-html`), and paints the highlight as WebKit does: the selected part of each
//! text box over its line's selection height, the gaps between selected blocks and lines
//! filled up to the selection root, and a tint over selected images. The embedder computes
//! those rectangles and hands them to the document here; blitz-paint draws each group at the
//! point of the paint order where WebKit draws it: the text's highlight behind the text, a
//! selection root's gaps and an image's tint after the node's content.

use std::collections::HashMap;

use crate::NodeId;

/// The rectangles of one node's part of the selection highlight, in CSS px relative to the
/// node's border box.
#[derive(Clone, Debug, Default)]
pub struct NodeSelectionPaint {
    /// Drawn after the inline box backgrounds of an inline root, before its text.
    pub under_text: Vec<kurbo::Rect>,
    /// Drawn after the node's content: a selection root's gaps (WebKit paints them in the
    /// foreground phase, over the backgrounds of the blocks inside) and the tint over a
    /// selected image.
    pub over_content: Vec<kurbo::Rect>,
}

/// A selection highlight to paint.
#[derive(Clone, Debug, Default)]
pub struct SelectionPaint {
    /// The highlight colour: sRGB components and alpha, each 0 to 1 (not premultiplied).
    pub color: [f32; 4],
    pub nodes: HashMap<NodeId, NodeSelectionPaint>,
}
