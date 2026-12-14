//! The body's links as keyboard stops, as the WebView reader makes them (`renderedLinks` in
//! SandboxedEmailFrame.tsx): the links the sanitizer kept (`a` and `area` with
//! `data-waftmail-link`) in document order, less those hidden (`visibility: hidden`), see-through
//! (`opacity: 0`) or not clickable (`pointer-events: none`), and those with no box at all
//! (`display: none`, a folded quote). A button over each box of a link takes clicks there, and
//! only the one over its first box (`tabIndex={0}` on part 0) is a Tab stop, so a link's ring
//! is drawn around its first box.
//!
//! A link's boxes are its `getClientRects()`: the line boxes of its text, plus those of the
//! pictures in it when it holds no text (WebKit gives an inline link around only a picture no
//! box of its own).

use blitz_dom::{BaseDocument, NodeId};

use super::MailDocument;
use crate::selection::{DomPoint, Rect};

/// A link that Tab stops at.
#[derive(Clone, Debug, PartialEq)]
pub struct FocusLink {
    /// Its element, for [`MailDocument::link_rect`] after the body is laid out again.
    pub node: NodeId,
    pub href: String,
    /// What the link checks compare the target with (`link.label`).
    pub label: String,
    /// Its first box, in display px from the body's top-left (zoom applied).
    pub rect: Rect,
}

fn is_link(doc: &BaseDocument, id: NodeId) -> Option<String> {
    let element = doc.get_node(id)?.element_data()?;
    let local = &*element.name.local;
    if local != "a" && local != "area" {
        return None;
    }
    element.attrs().iter().find(|a| &*a.name.local == "data-waftmail-link").map(|a| a.value.to_string())
}

/// `getComputedStyle`: shown, seen and clickable.
fn reachable(doc: &BaseDocument, id: NodeId) -> bool {
    use style::computed_values::pointer_events::T as PointerEvents;
    use style::computed_values::visibility::T as Visibility;
    let Some(styles) = doc.get_node(id).and_then(|n| n.primary_styles()) else { return false };
    matches!(styles.get_inherited_box().visibility, Visibility::Visible)
        && styles.get_effects().opacity > 0.0
        && !matches!(styles.get_inherited_ui().pointer_events, PointerEvents::None)
}

/// The descendants of `id` in document order.
fn descendants(doc: &BaseDocument, id: NodeId, out: &mut Vec<NodeId>) {
    let Some(node) = doc.get_node(id) else { return };
    for &child in node.children.iter() {
        out.push(child);
        descendants(doc, child, out);
    }
}

impl MailDocument {
    /// The links Tab stops at, in document order, each with its first box.
    pub fn focusable_links(&self) -> Vec<FocusLink> {
        let doc = &self.doc;
        let mut nodes = Vec::new();
        descendants(doc, doc.root_element().id, &mut nodes);
        nodes
            .into_iter()
            .filter_map(|id| {
                let href = is_link(doc, id)?;
                if !reachable(doc, id) {
                    return None;
                }
                let rect = self.link_rect(id)?;
                let label = self.link_label(id, &href);
                Some(FocusLink { node: id, href, label, rect })
            })
            .collect()
    }

    /// The first box of the link `node`, in display px; none when it has none (any more).
    pub fn link_rect(&self, node: NodeId) -> Option<Rect> {
        let doc = &self.doc;
        is_link(doc, node)?;
        let mut inside = Vec::new();
        descendants(doc, node, &mut inside);
        let texts: Vec<NodeId> = inside
            .iter()
            .copied()
            .filter(|&id| doc.get_node(id).and_then(|n| n.text_data()).is_some_and(|t| !t.content.is_empty()))
            .collect();
        let rects: Vec<Rect> = match (texts.first(), texts.last()) {
            (Some(&first), Some(&last)) => {
                let model = self.model();
                let end = doc.get_node(last).and_then(|n| n.text_data()).map_or(0, |t| t.content.len());
                let start = model.pos_pub(doc, DomPoint { node: first, offset: 0 });
                let end = model.pos_pub(doc, DomPoint { node: last, offset: end });
                match (start, end) {
                    (Some(start), Some(end)) => model.client_rects(doc, start, end, false),
                    _ => Vec::new(),
                }
            }
            // Only pictures: theirs.
            _ => inside
                .iter()
                .filter_map(|&id| doc.get_node(id))
                .filter(|n| n.element_data().is_some_and(|e| &*e.name.local == "img"))
                .map(|n| {
                    let p = n.absolute_position(0.0, 0.0);
                    let size = n.final_layout().size;
                    Rect::new(p.x, p.y, p.x + size.width, p.y + size.height)
                })
                .collect(),
        };
        let scale = self.layout.scale.max(1e-3);
        rects
            .into_iter()
            .find(|r| r.width() > 0.0 && r.height() > 0.0)
            .map(|r| Rect::new(r.x0 * scale, r.y0 * scale, r.x1 * scale, r.y1 * scale))
    }

    /// The label the WebView reader gave a link (`renderedLinks`): its visible text, else its
    /// `alt`, else the `alt` of a picture inside, else the target.
    pub(crate) fn link_label(&self, id: NodeId, href: &str) -> String {
        let Some(node) = self.doc.get_node(id) else { return href.to_owned() };
        let text = node.text_content();
        // innerText collapses the spacing between an element's children.
        let visible = if node.children.iter().any(|c| self.doc.get_node(*c).is_some_and(|n| n.is_element())) {
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        } else {
            text.trim().to_owned()
        };
        if !visible.is_empty() {
            return visible;
        }
        if let Some(alt) = node.element_data().and_then(|e| e.attr(blitz_dom::local_name!("alt"))).filter(|a| !a.is_empty()) {
            return alt.to_owned();
        }
        if let Some(alt) = self.first_image_alt(id).filter(|a| !a.is_empty()) {
            return alt;
        }
        href.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::frame::{frame_document, FrameTheme};
    use crate::net::ResourcePolicy;
    use crate::{Appearance, MailDocument, MailDocumentOptions};

    /// `body` in the reader's frame, laid out 400px wide.
    fn laid_out(body: &str) -> MailDocument {
        let html = frame_document(body, FrameTheme::Light, 1.0, false);
        let options = MailDocumentOptions {
            appearance: Appearance::Light,
            policy: ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        };
        let mut doc = MailDocument::new(&html, options);
        doc.layout(400.0);
        doc
    }

    #[test]
    fn links_are_stops_in_document_order_with_their_first_box() {
        let doc = laid_out(concat!(
            "<p><a data-waftmail-link=\"https://a.example.test/\">first link</a> text ",
            "<a data-waftmail-link=\"mailto:b@example.test\">second</a></p>",
            "<p style=\"visibility:hidden\"><a data-waftmail-link=\"https://hidden.example.test/\">hidden</a></p>",
            "<p style=\"display:none\"><a data-waftmail-link=\"https://none.example.test/\">none</a></p>",
            "<p><a data-waftmail-link=\"https://c.example.test/\" style=\"pointer-events:none\">inert</a>",
            "<a href=\"javascript:void(0)\">not kept</a>",
            "<a data-waftmail-link=\"https://d.example.test/\"><b>bold</b> <i>label</i></a></p>",
        ));
        let links = doc.focusable_links();
        let hrefs: Vec<&str> = links.iter().map(|l| l.href.as_str()).collect();
        assert_eq!(hrefs, ["https://a.example.test/", "mailto:b@example.test", "https://d.example.test/"]);
        assert_eq!(links[2].label, "bold label");
        // The first link starts the first line; the second is to its right on the same line.
        let (a, b) = (links[0].rect, links[1].rect);
        assert!(a.x0 < 1.0 && a.width() > 20.0 && a.height() > 10.0, "{a:?}");
        assert!(b.x0 > a.x1 && (b.y0 - a.y0).abs() < 1.0, "{a:?} {b:?}");
        assert_eq!(doc.link_rect(links[1].node), Some(b));
    }

    #[test]
    fn a_link_over_lines_has_its_first_line_box() {
        let doc = laid_out(concat!(
            "<p style=\"width:120px\">Go <a data-waftmail-link=\"https://a.example.test/\">",
            "here to read the whole long announcement</a></p>",
        ));
        let links = doc.focusable_links();
        assert_eq!(links.len(), 1);
        let r = links[0].rect;
        // Only the part on the first line: it starts after "Go " and ends within the 120px.
        assert!(r.x0 > 10.0 && r.x1 <= 121.0 && r.height() < 30.0, "{r:?}");
    }

    #[test]
    fn a_picture_link_has_the_pictures_box() {
        let doc = laid_out(
            "<p><a data-waftmail-link=\"https://a.example.test/\"><img alt=\"Logo\" width=\"40\" height=\"30\" style=\"display:block\"></a></p>",
        );
        let links = doc.focusable_links();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].label, "Logo");
        let r = links[0].rect;
        assert!((r.width() - 40.0).abs() < 0.5 && (r.height() - 30.0).abs() < 0.5, "{r:?}");
    }
}
