//! A sanitized mail body laid out natively, with the WebView reader's sizing rules.
//!
//! `SandboxedEmailFrame.tsx` shows each body in an iframe that is as wide as the reading column
//! and exactly as tall as the body, so the whole mail scrolls as one surface in the reader and
//! nothing is cut off. Bodies wider than the column are first shrunk with CSS `zoom` when the
//! scale stays at least 0.55, otherwise they keep their size and scroll horizontally. This
//! module reproduces those rules (see docs/native-rewrite/04-mail-rendering-spec.md §4.2–4.3):
//!
//! - frame height = `max(40, ceil(max(body rect height, body scrollHeight × scale)) + 16)`;
//! - natural width = `max(body.scrollWidth, documentElement.scrollWidth)`;
//! - overflow tolerance 4 px, minimum column 120 px, minimum zoom 0.55.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyrender::recording::Scene;
use blitz_dom::{DocumentConfig, UserAgentStylesheet};
use blitz_html::HtmlDocument;
use blitz_traits::shell::{ColorScheme, Viewport};
use blitz_traits::time::Timestamp;

use crate::frame::{FrameTheme, PRESENTATIONAL_SUPPLEMENT};
use crate::net::{MailNetProvider, RemoteFetcher, ResourcePolicy};
use crate::selection::{Granularity, Model, Pos, Rect, SelectionState, TextFlavor};

mod find;
pub mod translation;

pub use find::{count_in_text, text_for_find, FindMatch, MAX_MATCHES as MAX_FIND_MATCHES};

/// Light or dark appearance of the reader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

impl From<FrameTheme> for Appearance {
    fn from(theme: FrameTheme) -> Self {
        match theme {
            FrameTheme::DarkDimmed => Appearance::Dark,
            _ => Appearance::Light,
        }
    }
}

pub struct MailDocumentOptions {
    pub appearance: Appearance,
    pub policy: ResourcePolicy,
    pub fetcher: Option<RemoteFetcher>,
    /// Called from any thread when a resource finished loading and the host should relayout.
    pub on_resource: Arc<dyn Fn() + Send + Sync>,
}

/// Size of laid out content.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ContentSize {
    pub width: f32,
    pub height: f32,
}

/// A link under the pointer: its target and the label the link checks use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkHit {
    pub href: String,
    pub label: String,
}

/// The selected text the reader's text menu acts on, and where the menu anchors (display px
/// from the body's top-left): a one-pixel-wide anchor at `x` from `top` to `bottom`.
#[derive(Clone, Debug, PartialEq)]
pub struct TextActionSelection {
    pub text: String,
    pub x: f32,
    pub top: f32,
    pub bottom: f32,
}

/// An element's box, for layout comparisons.
#[derive(Clone, Debug)]
pub struct ElementBox {
    pub tag: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The result of laying a body out for a reading column, in display pixels.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ReaderLayout {
    /// The column width the body was laid out for.
    pub column_width: f32,
    /// CSS `zoom` applied to fit a slightly wide body (1 when not zoomed).
    pub scale: f32,
    /// Height of the body frame (the iframe height in the WebView reader).
    pub frame_height: f32,
    /// Width of the painted content (at least the column width).
    pub content_width: f32,
    /// Height of the painted content.
    pub content_height: f32,
    /// Horizontal scroll range; 0 when the body fits.
    pub max_scroll_x: f32,
    /// The body's natural width before zooming, in CSS px.
    pub natural_width: f32,
}

impl ReaderLayout {
    pub fn overflows(&self) -> bool {
        self.max_scroll_x > 0.0
    }
}

pub struct MailDocument {
    doc: HtmlDocument,
    net: Arc<MailNetProvider>,
    created: Instant,
    appearance: Appearance,
    layout: ReaderLayout,
    viewport: (f32, f32, f32),
    scene: Option<Arc<Scene>>,
    layout_dirty: bool,
    /// Dark layer 2 still to apply at the first layout: whether the mail declares a dark scheme.
    dark_layer2: Option<bool>,
    /// The selection axis of the current layout, built when first needed.
    model: RefCell<Option<Arc<Model>>>,
    selection: Option<SelectionState>,
    /// `::selection { background-color }` of the reader frame.
    selection_color: [f32; 4],
    /// Device pixels per display px, which the highlight snaps to.
    device_scale: f32,
    /// Whether quoted history is shown (`html.waftmail-quotes-open`).
    quotes_open: bool,
    /// Resources answered when they were last applied (see [`Self::poll_resources`]).
    answered_seen: usize,
    /// The translation in the body, if any (see [`translation`]).
    translation: translation::State,
    /// What the find bar looks for, and where it is (see `find.rs`).
    find: find::State,
}

impl Drop for MailDocument {
    /// The body is gone (a card folded, another mail opened): its remote images still waiting
    /// or downloading are abandoned, and a late answer is dropped before it is decoded.
    fn drop(&mut self) {
        self.net.cancel();
    }
}

const OVERFLOW_TOLERANCE: f32 = 4.0;
const MIN_ZOOM: f32 = 0.55;
const MIN_COLUMN: f32 = 120.0;
const MAX_AUTOSIZE_PASSES: usize = 3;

impl MailDocument {
    /// `html` is the complete reader document (see [`crate::frame_document`]).
    pub fn new(html: &str, options: MailDocumentOptions) -> Self {
        let on_resource = options.on_resource.clone();
        // Pictures are chosen among `srcset` candidates as they are parsed: for the display's
        // density, and against a viewport as wide as the column, as in the app's frame.
        let density = options.policy.display_density;
        let column = match options.policy.column_width {
            w if w > 0.0 => w,
            _ => crate::net::DEFAULT_COLUMN_WIDTH,
        };
        let net = Arc::new(MailNetProvider::new(options.policy, options.fetcher, on_resource));
        let config = DocumentConfig {
            viewport: Some(viewport(column, 1.0, 1.0, options.appearance)),
            image_pixel_density: (density > 0.0).then_some(density),
            base_url: Some("about:blank".to_owned()),
            ua_stylesheets: vec![
                UserAgentStylesheet::default_sheet(),
                UserAgentStylesheet::parse(PRESENTATIONAL_SUPPLEMENT),
            ],
            net_provider: Some(net.clone()),
            ..Default::default()
        };
        let mut doc = HtmlDocument::from_html(html, config);
        crate::parity::apply(&mut doc);
        // Box edges snap to the device pixels of the display the body is expected on (the one
        // its pictures are chosen for), so a body laid out ahead of time needn't be laid out
        // again when it is shown (see `set_device_scale`).
        let device_scale = if density.is_finite() && density > 1.0 { density } else { 1.0 };
        doc.set_layout_device_scale(device_scale);
        Self {
            doc,
            net,
            created: Instant::now(),
            appearance: options.appearance,
            layout: ReaderLayout::default(),
            viewport: (0.0, 0.0, 1.0),
            scene: None,
            layout_dirty: true,
            dark_layer2: None,
            model: RefCell::new(None),
            selection: None,
            selection_color: selection_color(options.appearance),
            device_scale,
            quotes_open: false,
            answered_seen: 0,
            translation: Default::default(),
            find: Default::default(),
        }
    }

    /// Applies layer 2 of the dark-dimmed reader (`applyDarkLuminanceInversion`, see
    /// [`crate::dark`]) to this document: for a document built from
    /// [`crate::mail_frame_document`] with [`FrameTheme::DarkDimmed`], with
    /// `declares_dark_scheme` from the sanitizer. Call it once, before the first
    /// [`layout`](Self::layout): it runs there, when styles are resolved for the reading
    /// column at zoom 1, as the WebView reader runs it once the frame has loaded and before it
    /// fits the body to the column. Like the reader, it does nothing for an empty body.
    pub fn apply_dark_luminance_inversion(&mut self, declares_dark_scheme: bool) {
        self.dark_layer2 = Some(declares_dark_scheme);
        self.layout_dirty = true;
        self.scene = None;
    }

    fn now(&self) -> Timestamp {
        Timestamp::ZERO + self.created.elapsed()
    }

    /// Applies resources that arrived since the last call (images, fonts) and returns whether
    /// there were any: the body is then laid out again at the next [`layout`](Self::layout), so
    /// its height follows the pictures as they come in. A body none of whose resources answered
    /// is left as it is.
    pub fn poll_resources(&mut self) -> bool {
        let answered = self.net.answered();
        if answered == self.answered_seen {
            return false;
        }
        self.answered_seen = answered;
        self.doc.handle_messages();
        self.layout_dirty = true;
        self.scene = None;
        self.model.replace(None);
        true
    }

    /// Whether something changed (a resource arrived, the appearance) since the last layout, so
    /// the next [`layout`](Self::layout) lays the body out again.
    pub fn needs_layout(&self) -> bool {
        self.layout_dirty
    }

    /// How many remote images this body handed to the fetcher.
    pub fn remote_image_requests(&self) -> usize {
        self.net.remote_requests()
    }

    /// How many of those were answered (loaded, or failed).
    pub fn remote_image_answers(&self) -> usize {
        self.net.remote_answers()
    }

    pub fn set_appearance(&mut self, appearance: Appearance) {
        if appearance != self.appearance {
            self.appearance = appearance;
            self.selection_color = selection_color(appearance);
            self.layout_dirty = true;
            self.scene = None;
        }
    }

    /// Lays the body out for a reading column `column_width` display px wide.
    pub fn layout(&mut self, column_width: f32) -> ReaderLayout {
        let column = column_width.max(1.0).round();
        self.doc.handle_messages();
        if !self.layout_dirty && (column - self.layout.column_width).abs() < 0.5 {
            return self.layout;
        }
        let started = Instant::now();

        // 1. Natural width at zoom 1.
        self.resolve_autosized(column, 1.0);
        if let Some(declares_dark_scheme) = self.dark_layer2.take() {
            let has_content = self.doc.find_body_node().is_some_and(|body| !body.children.is_empty());
            if has_content {
                crate::dark::apply_dark_luminance_inversion(&mut self.doc, declares_dark_scheme, false);
                self.resolve_autosized(column, 1.0);
            }
        }
        let natural = self.natural_width();
        // 2. Shrink to fit when the scale stays readable, otherwise scroll sideways.
        let fit = if column > MIN_COLUMN && natural > column + OVERFLOW_TOLERANCE {
            column / natural
        } else {
            1.0
        };
        let scale = if fit >= MIN_ZOOM { fit } else { 1.0 };
        if scale != 1.0 {
            self.resolve_autosized(column, scale);
        }

        let (body_height, body_scroll_height) = self.body_heights();
        let frame_height =
            (40.0f32).max((body_height * scale).max(body_scroll_height * scale).ceil() + 16.0);
        let natural_now = self.natural_width();
        let painted_width = (natural_now * scale).max(column);
        let overflow = painted_width - column;
        let max_scroll_x = if overflow > OVERFLOW_TOLERANCE { overflow } else { 0.0 };
        self.layout = ReaderLayout {
            column_width: column,
            scale,
            frame_height,
            content_width: painted_width.ceil(),
            content_height: frame_height,
            max_scroll_x,
            natural_width: natural,
        };
        self.layout_dirty = false;
        self.scene = None;
        self.model.replace(None);
        log_slow("layout", started);
        self.layout
    }

    /// Resolves style and layout for a column width and zoom, growing the viewport to the
    /// document height like the auto-sized iframe (so `vh` and `height:100%` behave the same).
    fn resolve_autosized(&mut self, column: f32, zoom: f32) {
        let mut height = if (column - self.viewport.0).abs() < 0.5 && zoom == self.viewport.2 && self.viewport.1 > 1.0 {
            self.viewport.1
        } else {
            1.0
        };
        for _ in 0..MAX_AUTOSIZE_PASSES {
            self.doc.set_viewport(viewport(column, height, zoom, self.appearance));
            let now = self.now();
            self.doc.resolve_frame(now);
            let (body, scroll) = self.body_heights();
            let next = ((body.max(scroll)) * zoom).ceil().max(1.0) + 16.0;
            if (next - height).abs() < 0.5 {
                break;
            }
            height = next;
        }
        self.viewport = (column, height, zoom);
    }

    /// `body.getBoundingClientRect().height` and `body.scrollHeight`, in CSS px.
    fn body_heights(&self) -> (f32, f32) {
        let Some(body) = self.doc.find_body_node() else {
            let l = self.doc.root_element().final_layout();
            return (l.size.height, l.size.height);
        };
        let l = body.final_layout();
        // The bounding rect is in 1/64px layout units as in WebKit, not the whole-pixel box
        // drawn: a 995.125px body makes a 996px frame there, which rounding first made 995.
        let rect = self
            .doc
            .get_client_bounding_rect(body.id)
            .map_or(l.size.height, |r| r.height as f32);
        // `scrollHeight` is a whole number of pixels.
        let scroll = l.size.height.max(l.scrollable_overflow_rect.bottom());
        (rect, scroll)
    }

    /// `max(body.scrollWidth, documentElement.scrollWidth)` in CSS px.
    fn natural_width(&self) -> f32 {
        let root = self.doc.root_element().final_layout();
        let mut width = root.size.width.max(root.scrollable_overflow_rect.right());
        if let Some(body) = self.doc.find_body_node() {
            let l = body.final_layout();
            width = width.max(l.location.x + l.size.width.max(l.scrollable_overflow_rect.right()));
        }
        width
    }

    pub fn reader_layout(&self) -> ReaderLayout {
        self.layout
    }

    /// The paint commands for the whole body in display px (zoom applied), recorded once per
    /// layout or selection change and replayed with culling by the host on every frame.
    pub fn scene(&mut self) -> Arc<Scene> {
        if let Some(scene) = &self.scene {
            return scene.clone();
        }
        let started = Instant::now();
        let mut scene = Scene::new();
        let paint = self.selection_paint();
        self.doc.selection_paint = paint.map(Arc::new);
        let w = self.layout.content_width.ceil().max(1.0) as u32;
        let h = self.layout.content_height.ceil().max(1.0) as u32;
        blitz_paint::paint_scene(&mut scene, &mut self.doc, self.layout.scale as f64, w, h, 0, 0);
        let scene = Arc::new(scene);
        self.scene = Some(scene.clone());
        log_slow("paint", started);
        scene
    }

    /// Remote URLs the body tried to load while remote content was blocked.
    /// Every element from `<body>` down, in document order, with its bounding client rect
    /// in CSS px (`getBoundingClientRect`). Used to compare layout box by box with WebKit.
    pub fn element_boxes(&self) -> Vec<ElementBox> {
        fn walk(doc: &blitz_dom::BaseDocument, id: blitz_dom::NodeId, inside_body: bool, out: &mut Vec<ElementBox>) {
            let Some(node) = doc.get_node(id) else { return };
            let mut inside = inside_body;
            if let Some(element) = node.element_data() {
                let tag = element.name.local.to_string();
                if tag == "body" {
                    inside = true;
                }
                if inside {
                    let rect = doc.get_client_bounding_rect(id);
                    out.push(ElementBox {
                        tag,
                        x: rect.map_or(0.0, |r| r.x),
                        y: rect.map_or(0.0, |r| r.y),
                        width: rect.map_or(0.0, |r| r.width),
                        height: rect.map_or(0.0, |r| r.height),
                    });
                }
            }
            for &child in node.children.iter() {
                walk(doc, child, inside, out);
            }
        }
        let mut out = Vec::new();
        walk(&self.doc, self.doc.root_node().id, false, &mut out);
        out
    }

    /// `<body>` and every element in it, in document order, with its computed `color`,
    /// `background-color` and border colours (top, right, bottom, left) written as WebKit's
    /// `getComputedStyle` writes them. Used to compare the dark reader with WebKit.
    #[doc(hidden)]
    pub fn element_colors(&self) -> Vec<(String, [String; 6])> {
        let Some(body) = self.doc.find_body_node().map(|b| b.id) else { return Vec::new() };
        let props = ["color", "background-color", "border-top-color", "border-right-color", "border-bottom-color", "border-left-color"];
        std::iter::once(body)
            .chain(crate::dark::descendant_elements(&self.doc, body))
            .map(|id| {
                let tag = self.doc.get_node(id).and_then(|n| n.element_data()).map(|e| e.name.local.to_string()).unwrap_or_default();
                let values = props.map(|p| crate::dark::webkit_color_string(&self.doc.resolved_style_value(id, p)));
                (tag, values)
            })
            .collect()
    }

    pub fn blocked_remote_urls(&self) -> Vec<String> {
        self.net.blocked_urls()
    }

    // ----- interaction (points are display px relative to the body's top-left) -----------

    fn css(&self, x: f32, y: f32) -> (f32, f32) {
        let s = self.layout.scale.max(1e-3);
        (x / s, y / s)
    }

    /// The link target under a point, if any. Sanitized mail keeps link targets in
    /// `data-waftmail-link` (the `href` itself is removed), so both are checked.
    pub fn link_at(&self, x: f32, y: f32) -> Option<String> {
        let (x, y) = self.css(x, y);
        let mut node_id = self.doc.element_from_point(x, y)?;
        loop {
            let node = self.doc.get_node(node_id)?;
            if let Some(element) = node.element_data() {
                let local = &*element.name.local;
                if local == "a" || local == "area" {
                    for attr in element.attrs() {
                        let name = &*attr.name.local;
                        if name == "data-waftmail-link" || name == "href" {
                            return Some(attr.value.to_string());
                        }
                    }
                }
            }
            node_id = node.parent?;
        }
    }

    /// The link under a point with the label the WebView reader gave it (`renderedLinks` in
    /// `SandboxedEmailFrame.tsx`): its visible text, else its `alt`, else the `alt` of a
    /// picture inside, else the target. The label is what the link checks compare the target
    /// with ("text naming one site, link to another").
    pub fn link_hit_at(&self, x: f32, y: f32) -> Option<LinkHit> {
        let (cx, cy) = self.css(x, y);
        let mut node_id = self.doc.element_from_point(cx, cy)?;
        loop {
            let node = self.doc.get_node(node_id)?;
            if let Some(element) = node.element_data() {
                let local = &*element.name.local;
                if local == "a" || local == "area" {
                    let href = element
                        .attrs()
                        .iter()
                        .find(|a| &*a.name.local == "data-waftmail-link")
                        .or_else(|| element.attrs().iter().find(|a| &*a.name.local == "href"))?
                        .value
                        .to_string();
                    let text = node.text_content();
                    // innerText collapses the spacing between an element's children.
                    let visible = if node.children.iter().any(|c| self.doc.get_node(*c).is_some_and(|n| n.is_element())) {
                        text.split_whitespace().collect::<Vec<_>>().join(" ")
                    } else {
                        text.trim().to_owned()
                    };
                    let label = if !visible.is_empty() {
                        visible
                    } else if let Some(alt) = element.attr(blitz_dom::local_name!("alt")).filter(|a| !a.is_empty()) {
                        alt.to_owned()
                    } else if let Some(alt) = self.first_image_alt(node_id).filter(|a| !a.is_empty()) {
                        alt
                    } else {
                        href.clone()
                    };
                    return Some(LinkHit { href, label });
                }
            }
            node_id = node.parent?;
        }
    }

    fn first_image_alt(&self, id: blitz_dom::NodeId) -> Option<String> {
        let node = self.doc.get_node(id)?;
        for &child in node.children.iter() {
            let Some(c) = self.doc.get_node(child) else { continue };
            if let Some(element) = c.element_data() {
                if &*element.name.local == "img" {
                    return Some(element.attr(blitz_dom::local_name!("alt")).unwrap_or_default().to_owned());
                }
            }
            if let Some(alt) = self.first_image_alt(child) {
                return Some(alt);
            }
        }
        None
    }

    /// Whether the point is over selectable text.
    pub fn text_at(&self, x: f32, y: f32) -> bool {
        let (x, y) = self.css(x, y);
        self.doc.find_text_position(x, y).is_some()
    }

    // ----- selection (see crate::selection) ------------------------------------------------

    fn model(&self) -> Arc<Model> {
        if let Some(model) = self.model.borrow().as_ref() {
            return model.clone();
        }
        let model = Arc::new(Model::build(&self.doc));
        self.model.replace(Some(model.clone()));
        model
    }

    fn set_selection(&mut self, selection: Option<SelectionState>) -> bool {
        let before = self.selection.map(|s| (s.start, s.end));
        self.selection = selection;
        let changed = before != self.selection.map(|s| (s.start, s.end));
        if changed {
            self.scene = None;
        }
        changed
    }

    /// The selected range, when something is selected.
    fn range(&self) -> Option<(Pos, Pos)> {
        let selection = self.selection.as_ref()?;
        let (start, end) = self.model().range(&self.doc, selection)?;
        (start != end).then_some((start, end))
    }

    /// A mouse press at a point (display px from the body's top-left): a caret with one click
    /// (which clears the selection), the word with two, the paragraph with three or more.
    /// Returns whether the selection changed.
    pub fn select_at(&mut self, x: f32, y: f32, granularity: Granularity) -> bool {
        let (x, y) = self.css(x, y);
        let model = self.model();
        let Some(pos) = model.pos_for_point(&self.doc, x, y) else {
            return self.set_selection(None);
        };
        let state = model.state_for(&self.doc, pos, pos, granularity);
        self.set_selection(Some(state))
    }

    /// Kept for hosts that select from the first click: a caret at the point.
    pub fn begin_selection(&mut self, x: f32, y: f32) -> bool {
        self.select_at(x, y, Granularity::Character)
    }

    /// Moves the selection's extent to a point (a drag), at the selection's granularity.
    pub fn extend_selection(&mut self, x: f32, y: f32) -> bool {
        let Some(current) = self.selection else { return false };
        let (x, y) = self.css(x, y);
        let model = self.model();
        let (Some(base), Some(extent)) = (model.base_pos(&self.doc, &current), model.pos_for_point(&self.doc, x, y)) else {
            return false;
        };
        let state = model.state_for(&self.doc, base, extent, current.granularity);
        self.set_selection(Some(state))
    }

    /// A shift-click: as on macOS, the end of the selection farther from the point stays and
    /// the selection extends to the point, at the selection's granularity. Without a selection
    /// it selects from the start of the body. Returns whether the selection changed.
    pub fn shift_select_to(&mut self, x: f32, y: f32) -> bool {
        let (x, y) = self.css(x, y);
        let model = self.model();
        let Some(pos) = model.pos_for_point(&self.doc, x, y) else { return false };
        let (base, granularity) = match (self.selection, self.range()) {
            (Some(state), Some((start, end))) => {
                let base = if model.distance(start, pos) <= model.distance(pos, end) { end } else { start };
                (base, state.granularity)
            }
            (Some(state), None) => (model.base_pos(&self.doc, &state).unwrap_or(pos), state.granularity),
            (None, _) => (pos, Granularity::Character),
        };
        let state = model.state_for(&self.doc, base, pos, granularity);
        self.set_selection(Some(state))
    }

    /// Select All in the body (WebKit's `selectAll:` in the frame).
    pub fn select_all(&mut self) -> bool {
        let model = self.model();
        let Some((start, end)) = model.all() else { return false };
        let state = SelectionState { whole: true, ..model.state_for(&self.doc, start, end, Granularity::Character) };
        self.set_selection(Some(state))
    }

    pub fn clear_selection(&mut self) {
        self.set_selection(None);
    }

    /// Whether some text (or an image) is selected.
    pub fn has_selection(&self) -> bool {
        self.range().is_some()
    }

    /// The selection's granularity (word after a double click, paragraph after a triple click).
    pub fn selection_granularity(&self) -> Option<Granularity> {
        self.selection.map(|s| s.granularity)
    }

    /// What a copy writes to the pasteboard (image alt text, no-break spaces as spaces).
    pub fn selected_text(&self) -> Option<String> {
        self.selection_text(TextFlavor::Pasteboard)
    }

    /// `getSelection().toString()`.
    pub fn selection_string(&self) -> Option<String> {
        self.selection_text(TextFlavor::SelectionString)
    }

    pub fn selection_text(&self, flavor: TextFlavor) -> Option<String> {
        let (start, end) = self.range()?;
        Some(self.model().text(&self.doc, start, end, flavor))
    }

    /// The selected range as the number of UTF-16 code units of text under `<body>` before
    /// its start and end (as `Range.cloneContents()` counts them), for comparisons with WebKit.
    #[doc(hidden)]
    pub fn selection_text_offsets(&self) -> Option<(usize, usize)> {
        let selection = self.selection.as_ref()?;
        let model = self.model();
        let (start, end) = model.range(&self.doc, selection)?;
        let start = model.dom_point_pub(&self.doc, start, true);
        let end = model.dom_point_pub(&self.doc, end, false);
        Some((crate::selection::body_text_offset(&self.doc, start)?, crate::selection::body_text_offset(&self.doc, end)?))
    }

    /// The selection's client rects (`Range.getClientRects()`) in display px from the body's
    /// top-left, in the order WebKit lists them.
    pub fn selection_rects(&self) -> Vec<Rect> {
        let Some((start, end)) = self.range() else { return Vec::new() };
        let s = self.layout.scale.max(1e-3);
        let whole = self.selection.is_some_and(|sel| sel.whole);
        self.model()
            .client_rects(&self.doc, start, end, whole)
            .into_iter()
            .map(|r| Rect::new(r.x0 * s, r.y0 * s, r.x1 * s, r.y1 * s))
            .collect()
    }

    /// Whether a point (display px) is inside one of the selection's client rects, as the
    /// reader checks before it opens the text menu (`readMailTextSelection` keeps only the rects
    /// with a width and a height).
    pub fn selection_contains(&self, x: f32, y: f32) -> bool {
        self.selection_rects().iter().any(|r| r.width() > 0.0 && r.height() > 0.0 && r.contains(x, y))
    }

    /// Whether the position under a point is inside the selection, ends included
    /// (`FrameSelection::contains`): WebKit keeps the selection when a single click lands there,
    /// until the button is released without a drag.
    pub fn selection_contains_position(&self, x: f32, y: f32) -> bool {
        let Some((start, end)) = self.range() else { return false };
        let (x, y) = self.css(x, y);
        let model = self.model();
        let Some(pos) = model.pos_for_point(&self.doc, x, y) else { return false };
        model.cmp(start, pos).is_le() && model.cmp(pos, end).is_le()
    }

    /// The selection as the reader's text actions read it (`readMailTextSelection`): its
    /// `toString()` text and where the menu anchors, in display px from the body's top-left.
    /// With a point, the anchor is the point and one of the selection's rects must contain
    /// it; without one (the keyboard), it is the left edge of the last rect, from its top to its
    /// bottom. `None` without a selection, or when the text is only white space.
    pub fn text_action_selection(&self, point: Option<(f32, f32)>) -> Option<TextActionSelection> {
        let rects: Vec<Rect> = self.selection_rects().into_iter().filter(|r| r.width() > 0.0 && r.height() > 0.0).collect();
        let rect = match point {
            Some((x, y)) => rects.into_iter().find(|r| r.contains(x, y))?,
            None => rects.last().copied()?,
        };
        let text = self.selection_string()?;
        if text.trim().is_empty() {
            return None;
        }
        Some(match point {
            Some((x, y)) => TextActionSelection { text, x, top: y, bottom: y },
            None => TextActionSelection { text, x: rect.x0, top: rect.y0, bottom: rect.y1 },
        })
    }

    /// The selection highlight's colour (sRGB and alpha, 0 to 1).
    pub fn set_selection_color(&mut self, color: [f32; 4]) {
        if color != self.selection_color {
            self.selection_color = color;
            self.scene = None;
        }
    }

    /// Device pixels per display px, which box edges and the highlight's edges snap to, as
    /// WebKit snaps its layout to device pixels: at 2x an edge can fall on a half CSS px. A
    /// change lays the body out again at the next [`layout`](Self::layout) (see
    /// [`needs_layout`](Self::needs_layout)); set it before laying out, as the window's scale
    /// factor is known then.
    pub fn set_device_scale(&mut self, scale: f32) {
        let scale = scale.max(1.0);
        if (scale - self.device_scale).abs() > 1e-3 {
            self.device_scale = scale;
            self.doc.set_layout_device_scale(scale);
            self.layout_dirty = true;
            self.scene = None;
            self.model.replace(None);
        }
    }

    fn selection_paint(&self) -> Option<blitz_dom::selection_paint::SelectionPaint> {
        let (start, end) = self.range()?;
        let device = self.device_scale * self.layout.scale.max(1e-3);
        Some(self.model().paint(&self.doc, start, end, self.selection_color, device))
    }

    // ----- quoted history -------------------------------------------------------------------

    /// Whether the body has quoted history the reader collapses (`hasQuoteMarker`).
    pub fn has_quote_marker(&self) -> bool {
        fn walk(doc: &blitz_dom::BaseDocument, id: blitz_dom::NodeId) -> bool {
            let Some(node) = doc.get_node(id) else { return false };
            if node.element_data().is_some_and(|e| e.attr(blitz_dom::local_name!("class")).is_some_and(|c| c.split_ascii_whitespace().any(|c| c == "waftmail-quote-block"))) {
                return true;
            }
            node.children.iter().any(|&c| walk(doc, c))
        }
        walk(&self.doc, self.doc.root_node().id)
    }

    pub fn quotes_open(&self) -> bool {
        self.quotes_open
    }

    /// Shows or hides quoted history: toggles `waftmail-quotes-open` on `<html>`, as the reader
    /// does, and relayouts at the next [`layout`](Self::layout). The selection is kept where
    /// its content is still shown.
    pub fn set_quotes_open(&mut self, open: bool) {
        if open == self.quotes_open {
            return;
        }
        self.quotes_open = open;
        let html = self.doc.root_element().id;
        let name = blitz_dom::QualName::new(None, blitz_dom::ns!(), blitz_dom::local_name!("class"));
        let current = self.doc.root_element().attr(blitz_dom::local_name!("class")).unwrap_or_default().to_owned();
        let mut classes: Vec<&str> = current.split_ascii_whitespace().filter(|c| *c != "waftmail-quotes-open").collect();
        if open {
            classes.push("waftmail-quotes-open");
        }
        let value = classes.join(" ");
        {
            let mut mutator = self.doc.mutate();
            if value.is_empty() {
                mutator.clear_attribute(html, name);
            } else {
                mutator.set_attribute(html, name, &value);
            }
        }
        self.layout_dirty = true;
        self.scene = None;
        self.model.replace(None);
    }
}

/// `::selection { background-color }` of the reader frame (`frame.rs`): light and paper
/// `rgba(59,130,246,0.25)`, dark `rgba(89,143,255,0.40)`.
fn selection_color(appearance: Appearance) -> [f32; 4] {
    let theme = match appearance {
        Appearance::Light => FrameTheme::Light,
        Appearance::Dark => FrameTheme::DarkDimmed,
    };
    let (r, g, b, a) = theme.selection_rgba();
    [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a]
}

fn viewport(width: f32, height: f32, zoom: f32, appearance: Appearance) -> Viewport {
    let mut v = Viewport::new(
        width.max(1.0).round() as u32,
        height.max(1.0).ceil() as u32,
        1.0,
        match appearance {
            Appearance::Light => ColorScheme::Light,
            Appearance::Dark => ColorScheme::Dark,
        },
    );
    v.zoom = zoom;
    v
}

fn log_slow(what: &str, started: Instant) {
    let elapsed = started.elapsed();
    if elapsed > Duration::from_millis(16) || std::env::var_os("WAFT_NATIVE_TIMING").is_some() {
        eprintln!("[mail-html] {what} took {:.1}ms", elapsed.as_secs_f64() * 1000.0);
    }
}
