//! DOMPurify 3.5.0, ported for the one way WaftMail calls it (`cleanMailBody` in
//! `src/lib/emailSanitizer.ts`): `DOMPurify.sanitize(body, { FORBID_TAGS, FORBID_ATTR, ADD_ATTR,
//! IN_PLACE: true })` on the `<body>` of a document `DOMParser` parsed. Everything else in the
//! configuration is DOMPurify's default: KEEP_CONTENT, SAFE_FOR_XML, SANITIZE_DOM, data and aria
//! attributes allowed, no hooks, no custom elements, no Trusted Types, `text/html` parsing.
//!
//! Function names follow DOMPurify's (`_sanitizeElements` is [`Purifier::sanitize_elements`]...)
//! so the two can be read side by side. The walk reproduces DOM `NodeIterator` semantics,
//! including how the iterator's reference moves when the current node is removed, because
//! which nodes DOMPurify visits after it unwraps or removes an element depends on them.

use html5ever::ns;

use super::dom::{Data, Dom, NodeId};
use super::js;
use super::lists::*;

const HTML_NS: &str = "http://www.w3.org/1999/xhtml";
const SVG_NS: &str = "http://www.w3.org/2000/svg";
const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

/// Why DOMPurify throws instead of returning the tree (the TypeError's message).
pub(crate) const ROOT_REMOVED: &str =
    "a node selected for removal could not be safely returned; refusing to sanitize in place";

/// A DOM `NodeIterator` showing elements, text, comments and processing instructions.
struct NodeIter {
    root: NodeId,
    reference: NodeId,
    pointer_before_reference: bool,
}

impl NodeIter {
    fn new(root: NodeId) -> Self {
        NodeIter { root, reference: root, pointer_before_reference: true }
    }

    fn shown(dom: &Dom, node: NodeId) -> bool {
        matches!(
            dom.nodes[node].data,
            Data::Element(_) | Data::Text(_) | Data::Comment(_) | Data::ProcessingInstruction { .. }
        )
    }

    fn next_node(&mut self, dom: &Dom) -> Option<NodeId> {
        let mut node = self.reference;
        let mut before = self.pointer_before_reference;
        loop {
            if before {
                before = false;
            } else {
                node = dom.following(node, self.root)?;
            }
            if Self::shown(dom, node) {
                self.reference = node;
                self.pointer_before_reference = false;
                return Some(node);
            }
        }
    }

    /// The NodeIterator pre-removing steps, run before `removed` leaves the tree.
    fn pre_remove(&mut self, dom: &Dom, removed: NodeId) {
        if removed == self.root || !dom.is_inclusive_ancestor(removed, self.reference) {
            return;
        }
        if self.pointer_before_reference {
            if let Some(next) = dom.following_skipping_children(removed, self.root) {
                self.reference = next;
                return;
            }
            self.pointer_before_reference = false;
        }
        self.reference = match dom.prev_sibling(removed) {
            Some(prev) => dom.last_inclusive_descendant(prev),
            None => dom.parent(removed).expect("removed node has a parent"),
        };
    }
}

pub(crate) struct Purifier<'a> {
    dom: &'a mut Dom,
    /// The iterators of the walks in progress (the body, then template contents).
    iterators: Vec<NodeIter>,
    root_removed: bool,
}

/// `DOMPurify.sanitize(body, { ...rules, IN_PLACE: true })`. On `Err`, DOMPurify threw and the
/// mail is not shown.
pub(crate) fn sanitize_in_place(dom: &mut Dom, body: NodeId) -> Result<(), &'static str> {
    let mut purifier = Purifier { dom, iterators: Vec::new(), root_removed: false };
    purifier.neutralize_patch_linkage(body);
    // The root (always <body> here) is allowed and not a form, so it can be sanitized in place.
    purifier.walk(body);
    if purifier.root_removed {
        return Err(ROOT_REMOVED);
    }
    Ok(())
}

impl Purifier<'_> {
    /// `_neutralizePatchLinkage`: before the walk, drops comments with markup in them and
    /// `patchsrc` / `for` (except on `<label>` and `<output>`) attributes. Template contents
    /// are not entered.
    fn neutralize_patch_linkage(&mut self, root: NodeId) {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            match &self.dom.nodes[node].data {
                Data::ProcessingInstruction { .. } => {
                    self.dom.detach(node);
                    continue;
                }
                Data::Comment(data) => {
                    if comment_markup_probe(data) {
                        self.dom.detach(node);
                    }
                    continue;
                }
                Data::Element(_) => {
                    let lc_tag = js::to_lower(&self.dom.node_name(node));
                    if self.dom.has_attribute(node, "patchsrc") {
                        self.dom.remove_attribute(node, "patchsrc");
                    }
                    if self.dom.has_attribute(node, "for") && is_patch_linkage_attribute("for", &lc_tag) {
                        self.dom.remove_attribute(node, "for");
                    }
                }
                _ => {}
            }
            let children = self.dom.child_vec(node);
            stack.extend(children.into_iter().rev());
        }
    }

    /// The main loop of `_sanitize` (and of `_sanitizeShadowDOM` for a template's content).
    fn walk(&mut self, root: NodeId) {
        self.iterators.push(NodeIter::new(root));
        loop {
            let next = self.iterators.last_mut().unwrap().next_node(self.dom);
            let Some(node) = next else { break };
            self.sanitize_node(node, root);
        }
        self.iterators.pop();
    }

    /// `_sanitizeNode`.
    fn sanitize_node(&mut self, node: NodeId, root: NodeId) {
        let removed = self.sanitize_elements(node, root);
        if !removed && self.dom.is_element(node) {
            self.sanitize_attributes(node);
        }
        if let Some(content) = self.dom.element(node).and_then(|e| e.template_contents) {
            if !removed {
                self.walk(content);
            }
        }
    }

    /// `_forceRemove`.
    fn force_remove(&mut self, node: NodeId, root: NodeId) {
        if node == root {
            self.root_removed = true;
        }
        self.remove_child(node);
    }

    /// Removes `node` from its parent, keeping the live iterators where the DOM keeps them.
    fn remove_child(&mut self, node: NodeId) {
        if let Some(iter) = self.iterators.last_mut() {
            iter.pre_remove(self.dom, node);
        }
        self.dom.detach(node);
    }

    /// `parent.insertBefore(child, reference)` for a node already in the tree.
    fn move_before(&mut self, parent: NodeId, child: NodeId, reference: Option<NodeId>) {
        if let Some(iter) = self.iterators.last_mut() {
            iter.pre_remove(self.dom, child);
        }
        self.dom.move_before(parent, child, reference);
    }

    /// `_sanitizeElements`: returns true when the node was removed.
    fn sanitize_elements(&mut self, node: NodeId, root: NodeId) -> bool {
        if self.is_clobbered(node) {
            self.force_remove(node, root);
            return true;
        }
        let tag = js::to_lower(&self.dom.node_name(node));
        if self.is_unsafe_node(node, &tag) {
            self.force_remove(node, root);
            return true;
        }
        if contains(FORBID_TAGS, &tag) || !contains(ALLOWED_TAGS, &tag) {
            self.sanitize_disallowed_node(node, &tag, root);
            return true;
        }
        if self.dom.is_element(node) && !self.check_valid_namespace(node) {
            self.force_remove(node, root);
            return true;
        }
        if matches!(tag.as_str(), "noscript" | "noembed" | "noframes") && fallback_tag_close(&self.dom.inner_html(node)) {
            self.force_remove(node, root);
            return true;
        }
        false
    }

    /// `_sanitizeDisallowedNode`: unwraps the element (KEEP_CONTENT) unless its content is
    /// forbidden too, then removes it.
    fn sanitize_disallowed_node(&mut self, node: NodeId, tag: &str, root: NodeId) {
        if !contains(FORBID_CONTENTS, tag) {
            if let Some(parent) = self.dom.parent(node) {
                debug_assert!(node != root, "the root is always an allowed <body>");
                let children = self.dom.child_vec(node);
                for &child in children.iter().rev() {
                    let reference = self.dom.next_sibling(node);
                    self.move_before(parent, child, reference);
                }
            }
        }
        self.force_remove(node, root);
    }

    /// `_isUnsafeNode`.
    fn is_unsafe_node(&self, node: NodeId, tag: &str) -> bool {
        match &self.dom.nodes[node].data {
            Data::Element(_) => {
                if self.dom.first_child(node).is_some()
                    && self.dom.first_element_child(node).is_none()
                    && element_markup_probe(&self.dom.text_content(node))
                    && element_markup_probe(&self.dom.inner_html(node))
                {
                    return true;
                }
                self.is_malformed_element(node, tag)
            }
            Data::ProcessingInstruction { .. } => true,
            Data::Comment(data) => comment_unsafe(data),
            _ => false,
        }
    }

    /// `_isMalformedElement`.
    fn is_malformed_element(&self, node: NodeId, tag: &str) -> bool {
        let is_void = contains(VOID_ELEMENTS, tag);
        let literal = contains(LITERAL_TEXT_ELEMENTS, tag);
        if !is_void && !literal && !contains(ESCAPABLE_TEXT_ELEMENTS, tag) {
            return false;
        }
        if self.dom.element(node).is_none_or(|e| e.name.ns != ns!(html)) {
            return false;
        }
        if is_void {
            return self.dom.first_child(node).is_some();
        }
        if self.dom.first_element_child(node).is_some() {
            return true;
        }
        literal && element_markup_probe(&self.dom.text_content(node))
    }

    /// `_checkValidNamespace`.
    fn check_valid_namespace(&self, node: NodeId) -> bool {
        let element = self.dom.element(node).expect("element");
        let ns: &str = &element.name.ns;
        let tag = js::to_lower(&self.dom.node_name(node));
        let (parent_ns, parent_tag) = match self.dom.parent(node).and_then(|p| self.dom.element(p).map(|e| (p, e))) {
            Some((p, e)) => (e.name.ns.to_string(), js::to_lower(&self.dom.node_name(p))),
            None => (HTML_NS.to_owned(), "template".to_owned()),
        };
        match ns {
            SVG_NS => match parent_ns.as_str() {
                HTML_NS => tag == "svg",
                MATHML_NS => {
                    tag == "svg" && (parent_tag == "annotation-xml" || contains(MATHML_TEXT_INTEGRATION_POINTS, &parent_tag))
                }
                _ => contains(ALL_SVG_TAGS, &tag),
            },
            MATHML_NS => match parent_ns.as_str() {
                HTML_NS => tag == "math",
                SVG_NS => tag == "math" && contains(HTML_INTEGRATION_POINTS, &parent_tag),
                _ => contains(ALL_MATHML_TAGS, &tag),
            },
            HTML_NS => {
                if parent_ns == SVG_NS && !contains(HTML_INTEGRATION_POINTS, &parent_tag) {
                    return false;
                }
                if parent_ns == MATHML_NS && !contains(MATHML_TEXT_INTEGRATION_POINTS, &parent_tag) {
                    return false;
                }
                !contains(ALL_MATHML_TAGS, &tag)
                    && (contains(COMMON_SVG_AND_HTML_ELEMENTS, &tag) || !contains(ALL_SVG_TAGS, &tag))
            }
            // Not an allowed namespace (the HTML parser creates no others).
            _ => false,
        }
    }

    /// `_sanitizeAttributes`.
    fn sanitize_attributes(&mut self, node: NodeId) {
        let lc_tag = js::to_lower(&self.dom.node_name(node));
        let mut l = self.dom.element(node).map_or(0, |e| e.attrs.len());
        while l > 0 {
            l -= 1;
            let Some(attr) = self.dom.element(node).and_then(|e| e.attrs.get(l)).cloned() else { continue };
            let name = attr.qualified_name();
            let lc_name = js::to_lower(&name);
            let init_value = attr.value;
            let value = if name == "value" { init_value.clone() } else { js::trim(&init_value).to_owned() };
            if is_unsafe_attribute_value(&name, &value) || !self.is_valid_attribute(&lc_tag, &lc_name, &value) {
                self.remove_attribute_at(node, l, &name);
                continue;
            }
            if value != init_value {
                // setAttribute / setAttributeNS with the attribute's own name changes it in place.
                if let Some(a) = self.dom.element_mut(node).and_then(|e| e.attrs.get_mut(l)) {
                    a.value = value;
                }
            }
        }
    }

    /// `_removeAttribute`: removes the attribute node; a removed `is` comes back empty.
    fn remove_attribute_at(&mut self, node: NodeId, index: usize, name: &str) {
        if let Some(e) = self.dom.element_mut(node) {
            e.attrs.remove(index);
        }
        if name == "is" {
            self.dom.set_attribute(node, "is", "");
        }
    }

    /// `_isValidAttribute`.
    fn is_valid_attribute(&self, lc_tag: &str, lc_name: &str, value: &str) -> bool {
        if contains(FORBID_ATTR, lc_name) {
            return false;
        }
        if is_patch_linkage_attribute(lc_name, lc_tag) {
            return false;
        }
        // SANITIZE_DOM: no id or name that shadows a document or form property.
        if (lc_name == "id" || lc_name == "name") && contains(CLOBBER_NAMES, value) {
            return false;
        }
        if is_data_attribute(lc_name) || is_aria_attribute(lc_name) {
            return true;
        }
        if !contains(ALLOWED_ATTR, lc_name) {
            return false;
        }
        if contains(URI_SAFE_ATTRIBUTES, lc_name) {
            return true;
        }
        let compact: String = value.chars().filter(|&c| !is_attr_whitespace(c)).collect();
        if is_allowed_uri(&compact) {
            return true;
        }
        if matches!(lc_name, "src" | "xlink:href" | "href")
            && lc_tag != "script"
            && value.starts_with("data:")
            && contains(DATA_URI_TAGS, lc_tag)
        {
            return true;
        }
        value.is_empty()
    }

    /// `_isClobbered`: a form whose named elements shadow the DOM properties DOMPurify uses.
    fn is_clobbered(&self, node: NodeId) -> bool {
        if !self.dom.is_html(node, "form") {
            return false;
        }
        let tree = self.dom.root_of(node);
        let connected = matches!(self.dom.nodes[tree].data, Data::Document);
        for candidate in self.dom.descendant_elements(tree) {
            let Some(element) = self.dom.element(candidate) else { continue };
            if element.name.ns != ns!(html) {
                continue;
            }
            let local: &str = &element.name.local;
            let listed = matches!(local, "button" | "fieldset" | "input" | "object" | "output" | "select" | "textarea");
            if !listed && local != "img" {
                continue;
            }
            if local == "input"
                && self.dom.attr_no_ns(candidate, "type").is_some_and(|t| t.eq_ignore_ascii_case("image"))
            {
                continue;
            }
            if self.form_owner(candidate, listed, connected) != Some(node) {
                continue;
            }
            for attr in ["id", "name"] {
                if let Some(v) = self.dom.attr_no_ns(candidate, attr) {
                    if !v.is_empty() && FORM_CLOBBER_PROBES.contains(&v) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// The form owner of a listed element or image, as it stands at this point of the walk.
    fn form_owner(&self, element: NodeId, listed: bool, connected: bool) -> Option<NodeId> {
        if listed && connected {
            if let Some(id) = self.dom.attr_no_ns(element, "form") {
                let tree = self.dom.root_of(element);
                let first = self.dom.descendant_elements(tree).into_iter().find(|&e| self.dom.attr_no_ns(e, "id") == Some(id));
                return first.filter(|&f| self.dom.is_html(f, "form"));
            }
        }
        if let Some(form) = self.dom.element(element).and_then(|e| e.parser_form) {
            let mut moved = false;
            let mut current = Some(element);
            while let Some(n) = current {
                moved |= self.dom.nodes[n].moved;
                current = self.dom.parent(n);
            }
            if !moved {
                return Some(form);
            }
        }
        let mut current = self.dom.parent(element);
        while let Some(n) = current {
            if self.dom.is_html(n, "form") {
                return Some(n);
            }
            current = self.dom.parent(n);
        }
        None
    }
}

/// `_isPatchLinkageAttribute` (SAFE_FOR_XML is on).
fn is_patch_linkage_attribute(lc_name: &str, lc_tag: &str) -> bool {
    lc_name == "patchsrc" || (lc_name == "for" && lc_tag != "label" && lc_tag != "output")
}

/// `_isUnsafeAttributeValue`: `ATTR_VALUE_BREAKOUT`, and `attributeName` values naming `href`.
fn is_unsafe_attribute_value(name: &str, value: &str) -> bool {
    attr_value_breakout(value) || (js::to_lower(name) == "attributename" && value.contains("href"))
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// `ELEMENT_MARKUP_PROBE`: `/<[/\w!]/`.
fn element_markup_probe(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(2).any(|w| w[0] == b'<' && (w[1] == b'/' || w[1] == b'!' || is_word(w[1])))
}

/// `COMMENT_MARKUP_PROBE`: `/<[/\w]/`.
fn comment_markup_probe(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(2).any(|w| w[0] == b'<' && (w[1] == b'/' || is_word(w[1])))
}

/// `COMMENT_UNSAFE`: `/<[/\w]|^-?>|--!?>|<!-$/`.
fn comment_unsafe(s: &str) -> bool {
    comment_markup_probe(s)
        || s.starts_with('>')
        || s.starts_with("->")
        || s.contains("-->")
        || s.contains("--!>")
        || s.ends_with("<!-")
}

/// `FALLBACK_TAG_CLOSE`: `/<\/no(script|embed|frames)/i`.
fn fallback_tag_close(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("</noscript") || lower.contains("</noembed") || lower.contains("</noframes")
}

/// `ATTR_VALUE_BREAKOUT`:
/// `/((--!?|])>)|<\/(style|script|title|xmp|textarea|noscript|iframe|noembed|noframes)/i`.
fn attr_value_breakout(s: &str) -> bool {
    if s.contains("-->") || s.contains("--!>") || s.contains("]>") {
        return true;
    }
    let lower = s.to_ascii_lowercase();
    ["style", "script", "title", "xmp", "textarea", "noscript", "iframe", "noembed", "noframes"]
        .iter()
        .any(|t| lower.contains(&format!("</{t}")))
}

/// `DATA_ATTR`: `/^data-[\-\w.·-￿]+$/` (UTF-16 surrogates fall in the range too).
fn is_data_attribute(name: &str) -> bool {
    name.strip_prefix("data-").is_some_and(|rest| {
        !rest.is_empty() && rest.chars().all(|c| c == '-' || c == '.' || c.is_ascii_alphanumeric() || c == '_' || c >= '\u{b7}')
    })
}

/// `ARIA_ATTR`: `/^aria-[\-\w]+$/`.
fn is_aria_attribute(name: &str) -> bool {
    name.strip_prefix("aria-").is_some_and(|rest| {
        !rest.is_empty() && rest.bytes().all(|b| b == b'-' || is_word(b))
    })
}

/// `ATTR_WHITESPACE`: `/[\u0000-   ᠎ -  　]/`.
fn is_attr_whitespace(c: char) -> bool {
    matches!(c, '\u{0}'..='\u{20}' | '\u{a0}' | '\u{1680}' | '\u{180e}' | '\u{2000}'..='\u{2029}' | '\u{205f}' | '\u{3000}')
}

/// `IS_ALLOWED_URI` with its `i` flag (ASCII letters only, as a non-Unicode JS RegExp):
/// `/^(?:(?:(?:f|ht)tps?|mailto|tel|callto|sms|cid|xmpp|matrix):|[^a-z]|[a-z+.\-]+(?:[^a-z+.\-:]|$))/i`.
fn is_allowed_uri(value: &str) -> bool {
    const SCHEMES: &[&str] =
        &["ftp:", "ftps:", "http:", "https:", "mailto:", "tel:", "callto:", "sms:", "cid:", "xmpp:", "matrix:"];
    let bytes = value.as_bytes();
    if SCHEMES.iter().any(|s| bytes.len() >= s.len() && bytes[..s.len()].eq_ignore_ascii_case(s.as_bytes())) {
        return true;
    }
    let Some(first) = value.chars().next() else { return false };
    if !first.is_ascii_alphabetic() {
        return true;
    }
    let scheme_char = |c: char| c.is_ascii_alphabetic() || c == '+' || c == '.' || c == '-';
    let run = value.chars().take_while(|&c| scheme_char(c)).count();
    value.chars().nth(run) != Some(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_check_matches_dompurify_regex() {
        for (value, allowed) in [
            ("https://example.test", true),
            ("HTTPS://x", true),
            ("javascript:alert(1)", false),
            ("JAVASCRIPT:x", false),
            ("data:image/png", false),
            ("#top", true),
            ("/x", true),
            ("center", true),
            ("text/css", true),
            ("a:b", false),
            ("+javascript:x", true),
            ("feed:javascript:x", false),
            ("", false),
            ("\u{17f}cript:x", true),
            ("mailto:x", true),
            ("x-y.z+w", true),
        ] {
            assert_eq!(is_allowed_uri(value), allowed, "{value}");
        }
    }

    #[test]
    fn probes() {
        assert!(element_markup_probe("a<b"));
        assert!(element_markup_probe("<!x"));
        assert!(!element_markup_probe("a < b"));
        assert!(comment_unsafe("->x"));
        assert!(comment_unsafe("x--!>"));
        assert!(comment_unsafe("x<!-"));
        assert!(!comment_unsafe(" comment "));
        assert!(attr_value_breakout("</STYLE"));
        assert!(!attr_value_breakout("</\u{17f}tyle"));
        assert!(is_data_attribute("data-a.b"));
        assert!(!is_data_attribute("data-"));
        assert!(!is_data_attribute("data-a:b"));
        assert!(is_aria_attribute("aria-hidden"));
        assert!(!is_aria_attribute("aria-x.y"));
    }
}
