//! WebKit behaviour the reader document needs that Blitz (`vendor/`) does not have, applied to
//! the parsed document before its first style pass ([`crate::MailDocument::new`]). The static
//! part of the same kind is [`crate::frame::PRESENTATIONAL_SUPPLEMENT`].

use std::collections::HashSet;
use std::fmt::Write as _;

use blitz_dom::{local_name, ns, BaseDocument, LocalName, NodeId, QualName, UserAgentStylesheet};

use crate::dark::descendant_elements;

/// Takes the place of an `<hr>`'s `color` attribute (see [`map_hr_colors`]); the value is the
/// rule's index in the document's generated user-agent sheet.
pub(crate) const HR_COLOR_ATTR: &str = "data-waftmail-hr-color";

/// Inspect the tree once, before layout. Opening history changes only the class on
/// the root, so the reader can keep the result for the lifetime of the document.
pub(crate) fn apply(doc: &mut BaseDocument) -> bool {
    let elements = descendant_elements(doc, doc.root_node().id);
    unload_inert_style_sheets(doc, &elements);
    let has_quotes = elements.iter().any(|&id| {
        doc.get_node(id)
            .and_then(|node| node.element_data())
            .and_then(|element| element.attr(local_name!("class")))
            .is_some_and(|classes| classes.split_ascii_whitespace().any(|c| c == "waftmail-quote-block"))
    });
    map_hr_colors(doc, &elements);
    has_quotes
}

/// A `<style>` inside a `<template>` is inert in a browser (template contents are not in the
/// document); Blitz loads every `<style>` it parses. Unloads the style sheets whose element is
/// not in the document tree by removing the element from its template contents.
fn unload_inert_style_sheets(doc: &mut BaseDocument, elements: &[NodeId]) {
    let mut inert: HashSet<NodeId> = doc.stylesheet_owner_nodes().collect();
    for id in elements {
        if inert.is_empty() {
            return;
        }
        inert.remove(id);
    }
    if inert.is_empty() {
        return;
    }
    let mut mutator = doc.mutate();
    for id in inert {
        mutator.remove_node(id);
    }
}

/// WebKit's `HTMLHRElement` maps an `<hr>`'s `color` attribute (a legacy colour value) to a
/// solid border and to the border and background colours, and leaves `color` alone; Blitz maps
/// it to `color` (as the HTML rendering section says), which the border and background then
/// follow through `currentcolor`. The two only look alike until something sets the rule's
/// `color`: the dark reader does, on every `<hr color>` (layer 1 copies the attribute into an
/// inline `color`, layer 2 lifts it).
///
/// Each such `<hr>` trades the attribute for [`HR_COLOR_ATTR`] (so Blitz's hint goes) and gets
/// a rule in a generated user-agent sheet, below every author rule as WebKit's presentational
/// hints are. A value that is not a legacy colour (empty, `transparent`) still makes the border
/// solid, as in WebKit. The other half, `noshade` without `color`, is static and lives in
/// [`crate::frame::PRESENTATIONAL_SUPPLEMENT`]. Mail CSS selecting `hr[color]` no longer matches.
fn map_hr_colors(doc: &mut BaseDocument, elements: &[NodeId]) {
    let hrs: Vec<(NodeId, String)> = elements
        .iter()
        .filter_map(|&id| {
            let element = doc.get_node(id)?.element_data()?;
            if element.name.ns != ns!(html) || element.name.local != local_name!("hr") {
                return None;
            }
            Some((id, element.attr(local_name!("color"))?.to_owned()))
        })
        .collect();
    if hrs.is_empty() {
        return;
    }
    let mut css = String::new();
    let mut mutator = doc.mutate();
    for (index, (id, value)) in hrs.into_iter().enumerate() {
        let _ = write!(css, "hr[{HR_COLOR_ATTR}=\"{index}\"] {{ border-style: solid;");
        if let Some([r, g, b]) = legacy_color(&value) {
            let rgb = format!("rgb({r}, {g}, {b})");
            let _ = write!(css, " border-color: {rgb}; background-color: {rgb};");
        }
        css.push_str(" }\n");
        mutator.clear_attribute(id, QualName::new(None, ns!(), local_name!("color")));
        mutator.set_attribute(id, QualName::new(None, ns!(), LocalName::from(HR_COLOR_ATTR)), &index.to_string());
    }
    drop(mutator);
    doc.add_user_agent_stylesheet(UserAgentStylesheet::parse(&css));
}

/// The HTML "rules for parsing a legacy colour value" (Stylo's), which WebKit follows too.
fn legacy_color(value: &str) -> Option<[u8; 3]> {
    if !value.is_empty() && is_html_whitespace(value) {
        // Stylo's parser indexes the stripped value and panics when nothing is left; the
        // rules give black.
        return Some([0, 0, 0]);
    }
    let color = style::servo::attr::parse_legacy_color(value).ok()?;
    let [r, g, b, _] = *color.into_srgb_legacy().raw_components();
    let byte = |c: f32| (c * 255.0).round().clamp(0.0, 255.0) as u8;
    Some([byte(r), byte(g), byte(b)])
}

fn is_html_whitespace(value: &str) -> bool {
    value.chars().all(|c| matches!(c, ' ' | '\t' | '\n' | '\x0C' | '\r'))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::{frame_document, Appearance, FrameTheme, MailDocument, MailDocumentOptions, ResourcePolicy};

    /// `[color, background-color, border-top-color]` of the body's first element.
    fn first_element_colours(body: &str) -> [String; 3] {
        let html = frame_document(body, FrameTheme::Light, 1.0, false);
        let options = MailDocumentOptions {
            appearance: Appearance::Light,
            policy: ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        };
        let mut doc = MailDocument::new(&html, options);
        doc.layout(716.0);
        let colours = doc.element_colors();
        let [color, background, top, ..] = colours[1].1.clone();
        [color, background, top]
    }

    // Measured in WebKit (getComputedStyle).
    #[test]
    fn hr_colours_follow_webkit() {
        let rgb = |s: &str| s.to_owned();
        assert_eq!(first_element_colours(r#"<hr color="red" style="color: blue">"#), [rgb("rgb(0, 0, 255)"), rgb("rgb(255, 0, 0)"), rgb("rgb(255, 0, 0)")]);
        assert_eq!(
            first_element_colours(r##"<hr color="#b5c4df">"##),
            [rgb("rgb(128, 128, 128)"), rgb("rgb(181, 196, 223)"), rgb("rgb(181, 196, 223)")]
        );
        // Not a colour #rrggbb or name: the legacy parse.
        assert_eq!(
            first_element_colours(r#"<hr color="rgb(169, 169, 169)">"#),
            [rgb("rgb(128, 128, 128)"), rgb("rgb(0, 144, 0)"), rgb("rgb(0, 144, 0)")]
        );
        assert_eq!(first_element_colours(r#"<hr color="" style="color: red">"#), [rgb("rgb(255, 0, 0)"), rgb("rgba(0, 0, 0, 0)"), rgb("rgb(255, 0, 0)")]);
        assert_eq!(first_element_colours(r#"<hr color="   " style="color: red">"#), [rgb("rgb(255, 0, 0)"), rgb("rgb(0, 0, 0)"), rgb("rgb(0, 0, 0)")]);
        assert_eq!(
            first_element_colours(r#"<hr noshade style="color: red">"#),
            [rgb("rgb(255, 0, 0)"), rgb("rgb(128, 128, 128)"), rgb("rgb(128, 128, 128)")]
        );
        assert_eq!(
            first_element_colours(r##"<hr noshade color="#336699" style="color: red">"##),
            [rgb("rgb(255, 0, 0)"), rgb("rgb(51, 102, 153)"), rgb("rgb(51, 102, 153)")]
        );
        assert_eq!(first_element_colours(r#"<hr style="color: red">"#), [rgb("rgb(255, 0, 0)"), rgb("rgba(0, 0, 0, 0)"), rgb("rgb(255, 0, 0)")]);
    }

    // Each of these used to panic in Stylo at the first style pass (fixed in vendor/blitz-dom's
    // presentational hints).
    #[test]
    fn whitespace_legacy_colours_are_black() {
        assert_eq!(first_element_colours(r#"<font color=" ">x</font>"#)[0], "rgb(0, 0, 0)");
        assert_eq!(first_element_colours("<table bgcolor=\"\t\"><tr><td>x</td></tr></table>")[1], "rgb(0, 0, 0)");
        assert_eq!(first_element_colours(r#"<table border="1" bordercolor="  "><tr><td>x</td></tr></table>"#)[2], "rgb(0, 0, 0)");
        assert_eq!(first_element_colours(r#"<hr color="   " style="color: red">"#)[1], "rgb(0, 0, 0)");
    }

    #[test]
    fn template_style_sheets_stay_inert() {
        let [color, ..] = first_element_colours(r#"<p>x</p><template><style>p { color: rgb(1, 2, 3) }</style></template>"#);
        assert_ne!(color, "rgb(1, 2, 3)");
        let [color, ..] = first_element_colours(r#"<p>x</p><style>p { color: rgb(1, 2, 3) }</style>"#);
        assert_eq!(color, "rgb(1, 2, 3)");
    }
}
