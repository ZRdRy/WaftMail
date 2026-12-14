//! WAFTMAIL: an `<img>` with no picture to show, sized and drawn as WebKit does
//! (`RenderImage::setImageSizeForAltText`, `RenderImage::paintReplaced`).
//!
//! WebKit tells two cases apart:
//! - [`BrokenKind::Refused`]: there was nothing to load: no usable `src`, or a URL refused
//!   before any request (the reader frame's CSP refuses a `cid:` part the mail doesn't have,
//!   an `http:` picture, any remote picture while remote content is blocked). There is no
//!   image, so the box holds only the alt text.
//! - [`BrokenKind::Failed`]: the load started and failed (a network or HTTP error, a refused
//!   redirect, a body that is not a picture). WebKit keeps the errored image and draws its
//!   16×16 broken-image icon, centred.
//!
//! While a picture is still loading nothing is drawn and it takes no room, as in WebKit.
//!
//! The box is the alt text's width (rounded up, at most 1024px) by the primary font's height
//! (at most 256px), each plus 4px. A failed picture is at least 20×20 (the icon and the same
//! padding) and keeps the icon's 1:1 ratio when only one side is given; a refused one keeps
//! the alt box's ratio, and takes no room without alt text. The alt text is the `alt`
//! attribute, or, with no `alt` attribute at all, the `title` attribute
//! (`HTMLImageElement::altText`). Measured in a WKWebView against each case
//! (`crates/mail-html/tests/webkit-boxes/broken-images.html`, `WAFTMAIL-PATCHES.md`).

use blitz_traits::node_id::NodeId;
use markup5ever::local_name;
use parley::PositionedLayoutItem;
use parley_web::{CaseTransform, InlineBuilder};

use crate::BaseDocument;
use crate::layout::replaced::IntrinsicSizes;
use crate::node::TextBrush;
use crate::text::parley::stylo_to_parley;

/// The space WebKit adds around the alt text (or the icon), across each axis.
pub const PADDING: f32 = 4.0;
/// The widest alt text WebKit sizes the box to.
pub const MAX_ALT_WIDTH: f32 = 1024.0;
/// The tallest alt text WebKit sizes the box to.
pub const MAX_ALT_HEIGHT: f32 = 256.0;
/// The side of WebKit's broken-image icon, in CSS px.
pub const ICON_SIZE: f32 = 16.0;

/// How a net provider's error for a URL it refused without requesting it begins (see
/// [`refusal`]); any other error is a load that failed.
const REFUSED: &str = "refused: ";

/// The error a net provider reports for a URL its policy refuses before any request is made
/// (WebKit's CSP or blocked-port checks): the `<img>` shows [`BrokenKind::Refused`].
pub fn refusal(reason: impl std::fmt::Display) -> String {
    format!("{REFUSED}{reason}")
}

/// Why an `<img>` whose load ended in `error` shows no picture.
pub(crate) fn kind_of_error(error: &str) -> BrokenKind {
    if error.starts_with(REFUSED) {
        BrokenKind::Refused
    } else {
        BrokenKind::Failed
    }
}

/// Why an `<img>` shows no picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrokenKind {
    /// Nothing was loaded: no usable source, or one refused before any request. Only the alt
    /// text is shown.
    Refused,
    /// The load started and failed, or the bytes are not a picture: WebKit's broken-image icon
    /// is shown too.
    Failed,
}

/// An `<img>` with no picture to show.
pub struct BrokenImage {
    pub kind: BrokenKind,
    /// Its alt text laid out, if it has any; rebuilt when its style changes.
    pub alt: Option<AltText>,
}

/// The alt text of a [`BrokenImage`], laid out on one line in its own font.
pub struct AltText {
    /// Laid out in device pixels, as the document's other text.
    pub layout: parley::Layout<TextBrush>,
    /// Its advance, rounded up, in CSS px.
    pub width: f32,
    /// The height of the element's primary font: its ascent and descent, each rounded, in
    /// CSS px.
    pub height: f32,
    /// The ascent of the element's primary font, rounded up to a 64th of a CSS px (WebKit's
    /// `LayoutUnit::fromFloatCeil`, not to a whole px: 14.02 at 14.5px in the system font
    /// stays 14.03): how far below the top of the alt text the baseline goes.
    pub ascent: f32,
}

impl std::fmt::Debug for BrokenImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrokenImage")
            .field("kind", &self.kind)
            .field("alt", &self.alt.as_ref().map(|alt| (alt.width, alt.height)))
            .finish()
    }
}

impl BrokenImage {
    pub fn new(kind: BrokenKind) -> Self {
        Self { kind, alt: None }
    }

    /// The same state, its alt text to be laid out again.
    pub fn cloned_state(&self) -> Self {
        Self::new(self.kind)
    }

    /// The box's natural size and ratio (`RenderImage::setImageSizeForAltText`).
    pub(crate) fn intrinsic_sizes(&self) -> IntrinsicSizes {
        let alt = self.alt.as_ref().map(|alt| {
            (
                PADDING + alt.width.min(MAX_ALT_WIDTH),
                PADDING + alt.height.min(MAX_ALT_HEIGHT),
            )
        });
        match (self.kind, alt) {
            (BrokenKind::Refused, None) => IntrinsicSizes::default(),
            (BrokenKind::Refused, Some((width, height))) => IntrinsicSizes {
                width: Some(width),
                height: Some(height),
                ratio: (height > 0.0).then(|| width / height),
            },
            (BrokenKind::Failed, alt) => {
                let icon = PADDING + ICON_SIZE;
                let (width, height) = alt.map_or((icon, icon), |(w, h)| (w.max(icon), h.max(icon)));
                IntrinsicSizes {
                    width: Some(width),
                    height: Some(height),
                    ratio: Some(1.0),
                }
            }
        }
    }
}

/// Marks `node_id` (an HTML `<img>`) as showing no picture for `kind`'s reason, or, with
/// `None`, as showing one or waiting for one. Lays it out again if that changed.
pub(crate) fn set(doc: &mut BaseDocument, node_id: NodeId, kind: Option<BrokenKind>) {
    let Some(node) = doc.nodes.get_mut(node_id) else {
        return;
    };
    let Some(element) = node.element_data_mut() else {
        return;
    };
    if element.name.local != local_name!("img") || element.name.ns != markup5ever::ns!(html) {
        return;
    }
    if element.broken_image.as_ref().map(|broken| broken.kind) == kind {
        return;
    }
    element.broken_image = kind.map(|kind| Box::new(BrokenImage::new(kind)));
    node.clear_layout_cache();
    node.insert_damage(crate::layout::damage::ALL_DAMAGE);
}

/// The text WebKit shows for an `<img>`: its `alt`, or with no `alt` attribute its `title`,
/// on one line.
fn alt_text(element: &crate::node::ElementData) -> Option<String> {
    let text = element
        .attr(local_name!("alt"))
        .or_else(|| element.attr(local_name!("title")))?;
    if text.is_empty() {
        return None;
    }
    // A text run is drawn on one line: a line break or tab is drawn as a space.
    Some(text.chars().map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c }).collect())
}

/// Lays out the alt text of a broken `<img>` in its current style.
pub(crate) fn lay_out_alt(doc: &mut BaseDocument, node_id: NodeId) {
    let Some(node) = doc.nodes.get(node_id) else {
        return;
    };
    let Some(element) = node.element_data() else {
        return;
    };
    if element.broken_image.is_none() {
        return;
    }
    let text = alt_text(element);
    let alt = match (text, node.primary_styles()) {
        (Some(text), Some(styles)) => {
            let mut style = stylo_to_parley::style(node_id, &styles);
            style.white_space_collapse = parley::WhiteSpaceCollapse::Preserve;
            let scale = doc.viewport.scale();
            let mut font_ctx = doc.font_ctx.lock().unwrap();
            let lay_out = |doc_layout_ctx: &mut parley::LayoutContext<TextBrush>,
                           scratch: &mut parley_web::InlineBuilderScratch,
                           font_ctx: &mut parley::FontContext,
                           text: &str| {
                let runs = doc_layout_ctx.style_run_builder(font_ctx, scale, true);
                let mut builder = InlineBuilder::new(
                    runs,
                    scratch,
                    style.clone(),
                    CaseTransform::NONE,
                    String::new(),
                );
                builder.push_generated_text(node_id, text);
                let mut layout = parley::Layout::new();
                builder.build_into(&mut layout);
                layout.break_all_lines(None);
                layout
            };
            let layout = lay_out(&mut doc.layout_ctx, &mut doc.inline_scratch, &mut font_ctx, &text);
            // The primary font's metrics, from a run in it alone (a fallback font for some
            // of the alt text has its own).
            let strut = lay_out(&mut doc.layout_ctx, &mut doc.inline_scratch, &mut font_ctx, "x");
            drop(font_ctx);
            let (ascent, descent) = strut
                .lines()
                .next()
                .and_then(|line| {
                    line.items().find_map(|item| match item {
                        PositionedLayoutItem::GlyphRun(run) => {
                            let metrics = run.run().font_metrics();
                            Some((metrics.ascent, metrics.descent))
                        }
                        PositionedLayoutItem::InlineBox(_) => None,
                    })
                })
                .unwrap_or((0.0, 0.0));
            let scale = scale as f32;
            let (ascent, descent) = (ascent / scale, descent / scale);
            let width = (layout.full_width() / scale).ceil();
            Some(AltText {
                layout,
                width,
                height: ascent.round() + descent.round(),
                ascent: (ascent * 64.0).ceil() / 64.0,
            })
        }
        _ => None,
    };
    if let Some(broken) = doc.nodes[node_id]
        .element_data_mut()
        .and_then(|element| element.broken_image.as_mut())
    {
        broken.alt = alt;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alt(width: f32, height: f32) -> Option<AltText> {
        Some(AltText {
            layout: parley::Layout::new(),
            width,
            height,
            ascent: 14.0,
        })
    }

    /// The natural sizes WebKit gives each case (measured in a WKWebView, 14.5px system font:
    /// "Missing" is 51 wide and the font 17 high).
    #[test]
    fn a_broken_image_is_sized_as_webkit_sizes_it() {
        let size = |kind, alt| {
            let sizes = BrokenImage { kind, alt }.intrinsic_sizes();
            (sizes.width, sizes.height, sizes.ratio)
        };
        // Refused, with alt text: the alt box, and its ratio.
        assert_eq!(
            size(BrokenKind::Refused, alt(51.0, 17.0)),
            (Some(55.0), Some(21.0), Some(55.0 / 21.0))
        );
        // No alt text: no room at all.
        assert_eq!(size(BrokenKind::Refused, None), (None, None, None));
        // Capped at 1024 by 256 (plus the padding).
        assert_eq!(
            size(BrokenKind::Refused, alt(3000.0, 400.0)).0,
            Some(1028.0)
        );
        assert_eq!(size(BrokenKind::Refused, alt(30.0, 400.0)).1, Some(260.0));
        // Failed: the icon's 20×20 at least, a square ratio.
        assert_eq!(
            size(BrokenKind::Failed, None),
            (Some(20.0), Some(20.0), Some(1.0))
        );
        assert_eq!(
            size(BrokenKind::Failed, alt(51.0, 17.0)),
            (Some(55.0), Some(21.0), Some(1.0))
        );
    }
}
