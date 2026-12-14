//! The GPUI element that shows one mail body.
//!
//! Behaviour carried over from the WebView reader:
//! - the element is as wide as the reader and exactly as tall as the body, so the reader scrolls
//!   the mail as one continuous surface (no inner vertical scroll bar, nothing cut off);
//! - when images load or the width changes the body is laid out again and the height follows,
//!   over 150 ms once the body has settled (as the frame's `transition-[height]`);
//! - content wider than the reader keeps its width and scrolls horizontally inside the element;
//! - text is selected with the mouse as WebKit selects it in the frame: a click places the caret
//!   and a drag extends it, a double click selects a word and a triple click a paragraph (and a
//!   drag after them extends by words or paragraphs), Shift-click extends the selection, and a
//!   click inside the selection keeps it until the button is released without a drag;
//! - links behave as the reader's link buttons over the frame: pressing one doesn't touch the
//!   selection, a click (or a middle click) on it and the link under the pointer go to the
//!   application's [`LinkHandler`], which checks a link before opening it and shows where it
//!   leads; without one, `https`, `http` and `mailto` links open directly;
//! - a secondary click (a right click, or a Control-click on macOS) leaves the selection and the
//!   focus alone, as the app's host routes it, and goes to the [`TextHandler`], which opens the
//!   text menu or the link menu (without one, a right click on a link goes to the link handler).

use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    point, px, relative, size, App, AvailableSpace, Bounds, ContentMask, CursorStyle, Element,
    ElementId, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId,
    FocusHandle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollEvent, Style, Window,
};
use waftmail_mail_html::Granularity;
use waftmail_mail_html::{LinkHit, MailDocument, Scene};

use crate::scene_painter::{FontMap, ImageMap, Painter, PreparedScene};

/// Height of the horizontal scroll row shown above a body wider than the column: the
/// `h-5` range input and its row's `mb-2`.
const SLIDER_ROW: f32 = 28.0;
/// The range input's height, its left edge (after the 16px icon and `gap-2`) and its thumb.
const SLIDER_HEIGHT: f32 = 20.0;
const SLIDER_X: f32 = 24.0;
const THUMB_WIDTH: f32 = 32.0;

/// The colours of the horizontal scroll row: its track (`--waftmail-wash-strong`), its thumb
/// (`--waftmail-scroll-thumb-hover`) and the arrows before it (`--waftmail-ink-3`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderColors {
    pub track: gpui::Rgba,
    pub thumb: gpui::Rgba,
    pub icon: gpui::Rgba,
}

impl Default for SliderColors {
    /// The light theme's.
    fn default() -> Self {
        let rgba = |r: u8, g: u8, b: u8, a: f32| gpui::Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a };
        SliderColors { track: rgba(15, 18, 28, 0.072), thumb: rgba(15, 18, 28, 0.36), icon: rgba(0x8c, 0x8d, 0x96, 1.) }
    }
}

/// Where the thumb of the scroll row is, for a body scrolled `scroll` of `max` sideways in a
/// row `width` wide: its left edge from the track's.
/// The range runs `min..max`: `0..overflow`, or `-overflow..0` for a right-to-left body, whose
/// thumb starts at the right end as the range input's does.
fn thumb_x(width: f32, scroll: f32, min: f32, max: f32) -> f32 {
    let track = (width - SLIDER_X).max(40.0);
    let fraction = if max > min { ((scroll - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
    (track - THUMB_WIDTH) * fraction
}

/// The sideways scroll for the thumb's left edge at `thumb` from the track's (a drag, or a
/// press on the track that centres the thumb there, as a range input moves): whole pixels, as
/// the input's value steps by 1.
fn scroll_for_thumb(width: f32, thumb: f32, min: f32, max: f32) -> f32 {
    let track = (width - SLIDER_X).max(40.0);
    let span = (track - THUMB_WIDTH).max(1.0);
    (min + (thumb / span).clamp(0.0, 1.0) * (max - min)).round().clamp(min, max.max(min))
}

pub struct MailBodyState {
    pub doc: MailDocument,
    prepared: Option<PreparedScene>,
    prepared_for: Option<Arc<Scene>>,
    scroll_x: f32,
    selecting: bool,
    press: Option<Press>,
    hover: Hover,
    hovered_href: Option<String>,
    /// Where the body's top-left corner (scrolled sideways) was painted in the window.
    frame_origin: Option<Point<Pixels>>,
    /// Where link clicks, link menus and the hovered link go.
    pub on_link: Option<LinkHandler>,
    /// Where secondary clicks go (the text menu).
    pub on_text: Option<TextHandler>,
    /// What takes the focus when a link is pressed (the link buttons over the frame are
    /// outside it); without one the focus stays where it was.
    pub link_focus: Option<FocusHandle>,
    /// Whether to show the horizontal scroll row above bodies wider than the column.
    /// Snapshot comparisons against the WebKit frame turn it off.
    pub show_slider: bool,
    /// When the body was made, for when it has settled.
    created: Instant,
    /// The frame's height, moving to the body's.
    height: Option<HeightMotion>,
    /// When it was first painted.
    first_painted: Option<Instant>,
    /// Find in the body: how its matches are highlighted, while the find bar is open.
    pub find_marks: Option<FindMarks>,
    /// The focus ring of the link Tab is on, drawn around its first box (`LinkRing`).
    pub link_ring: Option<LinkRing>,
    /// The colours of the horizontal scroll row.
    pub slider: SliderColors,
    /// The scroll row's thumb being dragged: the pointer's distance from the thumb's left edge.
    slider_drag: Option<f32>,
}

/// The ring around the link the keyboard focus is on: the WebView reader's link button over
/// the link's first box, `focus-visible:outline-2 focus-visible:outline-[var(--waftmail-accent)]`
/// (a 2px solid outline just outside the box, square), clipped to the frame as the buttons'
/// `overflow-hidden` layer clips it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkRing {
    /// The link's first box, in display px from the body's top-left.
    pub rect: waftmail_mail_html::SelectionRect,
    pub color: gpui::Rgba,
}

/// The highlights of find's matches (`MailDocument::find_matches`): every match, and the
/// current one, as rounded boxes over the text 2px wider on each side (the palette's `mark`,
/// `px-0.5 rounded`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FindMarks {
    pub current: Option<usize>,
    pub mark: gpui::Rgba,
    pub current_mark: gpui::Rgba,
}

/// SandboxedEmailFrame's height: set at once until the frame has settled (350 ms after it was
/// given the body), then `transition-[height] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)]`,
/// so a picture arriving late opens its space over 150 ms. A change during one starts the next
/// from where it is. As there, a height less than 2px from the one it has is not taken
/// (`Math.abs(prev - next) >= 2 ? next : prev`).
#[derive(Clone, Copy, Debug)]
struct HeightMotion {
    from: f32,
    to: f32,
    start: Instant,
}

const SETTLED_AFTER: Duration = Duration::from_millis(350);

thread_local! {
    static LAST_DISPLAY: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
    static BODY_TIME: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) };
}

/// Counts `spent` as time this thread spent making, laying out or preparing bodies.
pub fn add_body_time(spent: Duration) {
    BODY_TIME.set(BODY_TIME.get() + spent);
}

/// The time this thread spent making, laying out and preparing bodies since the last call:
/// on the UI thread, time no frame could be drawn in (for measuring how a mail opens).
pub fn take_body_time() -> Duration {
    BODY_TIME.replace(Duration::ZERO)
}

/// The reading column's width (CSS px) and the display's scale factor where a body was last
/// painted on this thread, if one was: what the next body's pictures are chosen for (`srcset`
/// is evaluated as the body is parsed, before it is laid out, as in the app's frame).
pub fn last_painted_display() -> Option<(f32, f32)> {
    LAST_DISPLAY.get()
}

/// Gives [`last_painted_display`] the window's scale factor before any body is painted (the
/// column then stays unknown, 0).
pub fn note_display_scale(scale: f32) {
    if LAST_DISPLAY.get().is_none() {
        LAST_DISPLAY.set(Some((0.0, scale)));
    }
}
const HEIGHT_TRANSITION: Duration = Duration::from_millis(150);

impl HeightMotion {
    /// The next motion for a body `target` tall at `now`.
    fn towards(current: Option<HeightMotion>, target: f32, settled: bool, now: Instant) -> HeightMotion {
        match current {
            Some(m) if (m.to - target).abs() < 2. => m,
            Some(m) if settled => HeightMotion { from: m.at(now).0, to: target, start: now },
            _ => HeightMotion { from: target, to: target, start: now },
        }
    }

    fn at(&self, now: Instant) -> (f32, bool) {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / HEIGHT_TRANSITION.as_secs_f32();
        if t >= 1. || self.from == self.to {
            return (self.to, false);
        }
        (self.from + (self.to - self.from) * ease_apple(t), true)
    }
}

/// `cubic-bezier(0.22, 1, 0.36, 1)` at `x`, solved for the curve parameter by bisection.
fn ease_apple(x: f32) -> f32 {
    let (x1, y1, x2, y2) = (0.22f64, 1.0f64, 0.36f64, 1.0f64);
    let bezier = |a: f64, b: f64, t: f64| 3. * a * (1. - t) * (1. - t) * t + 3. * b * (1. - t) * t * t + t * t * t;
    let (mut lo, mut hi) = (0f64, 1f64);
    let target = x.clamp(0., 1.) as f64;
    for _ in 0..40 {
        let mid = (lo + hi) / 2.;
        if bezier(x1, x2, mid) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    bezier(y1, y2, (lo + hi) / 2.) as f32
}

/// What happened to a link in the body.
#[derive(Clone, Debug)]
pub enum LinkEvent {
    /// Clicked or middle-clicked, without selecting text.
    Activate(LinkHit),
    /// Right-clicked, at this window position.
    Menu(LinkHit, Point<Pixels>),
    /// The pointer moved onto a link (its target) or off links.
    Hover(Option<String>),
}

pub type LinkHandler = Rc<dyn Fn(LinkEvent, &mut Window, &mut App)>;

/// A secondary click in the body.
#[derive(Clone, Debug)]
pub enum TextEvent {
    /// A right click (or a Control-click on macOS) at this window position, and the link under
    /// it. The selection is left as it is.
    SecondaryClick { position: Point<Pixels>, link: Option<LinkHit> },
}

pub type TextHandler = Rc<dyn Fn(TextEvent, &mut Window, &mut App)>;

/// A left-button press in the body.
struct Press {
    /// Window position.
    position: Point<Pixels>,
    /// Display px from the body's top-left.
    at: (f32, f32),
    /// The link pressed: the selection is left alone and a click activates it.
    link: Option<LinkHit>,
    /// A plain single click: when the drag starts, its base is hit-tested again at the press
    /// point truncated to whole pixels, as WebKit's `m_mouseDownPos` is.
    rebase: bool,
    /// A single click inside the selection, which WebKit keeps (it may start a drag of the
    /// text) until the button is released where it was pressed.
    in_selection: bool,
    dragged: bool,
}

#[derive(Clone, PartialEq, Eq)]
enum Hover {
    None,
    Text,
    Link,
}

/// A body made ready away from the UI thread: laid out for the width it is expected to be
/// shown at, its scene recorded and prepared for painting, so showing it costs the UI thread
/// nothing when the width is right (and a layout when it isn't).
pub struct ReadyBody {
    doc: MailDocument,
    prepared: Option<(Arc<Scene>, PreparedScene)>,
}

impl ReadyBody {
    /// Lays `doc` out for `width` (none: left to the first frame) and prepares its scene.
    /// Takes as long as the body needs; call it on a background thread.
    pub fn new(mut doc: MailDocument, width: Option<f32>) -> Self {
        let prepared = width.filter(|w| *w > 0.0).map(|width| {
            doc.layout(width);
            let scene = doc.scene();
            (scene.clone(), PreparedScene::new(scene))
        });
        ReadyBody { doc, prepared }
    }

    /// As [`new`](Self::new), and a body found wide (`MailDocument::mail_wide`) is laid out
    /// again for `wide_width`, the width of the column widened for it, when that is known.
    pub fn in_column(mut doc: MailDocument, width: Option<f32>, wide_width: Option<f32>) -> Self {
        let width = width.filter(|w| *w > 0.0);
        if let Some(width) = width {
            doc.layout(width);
            if let Some(wide) = wide_width.filter(|w| *w > 0.0 && doc.mail_wide()) {
                return Self::new(doc, Some(wide));
            }
        }
        Self::new(doc, width)
    }

    pub fn doc(&self) -> &MailDocument {
        &self.doc
    }

    pub fn doc_mut(&mut self) -> &mut MailDocument {
        &mut self.doc
    }
}

impl MailBodyState {
    /// The state of a body made ready elsewhere ([`ReadyBody`]).
    pub fn from_ready(ready: ReadyBody) -> Self {
        let mut state = Self::new(ready.doc);
        if let Some((scene, prepared)) = ready.prepared {
            state.prepared = Some(prepared);
            state.prepared_for = Some(scene);
        }
        state
    }

    pub fn new(doc: MailDocument) -> Self {
        Self {
            doc,
            prepared: None,
            prepared_for: None,
            scroll_x: 0.0,
            selecting: false,
            press: None,
            hover: Hover::None,
            hovered_href: None,
            frame_origin: None,
            on_link: None,
            on_text: None,
            link_focus: None,
            show_slider: true,
            created: Instant::now(),
            height: None,
            first_painted: None,
            find_marks: None,
            link_ring: None,
            slider: SliderColors::default(),
            slider_drag: None,
        }
    }

    /// A reopened message starts like a fresh frame, even if the previous view disappeared
    /// midway through a press or a horizontal drag. Keep the expensive layout and scene.
    pub fn reset_for_reopen(&mut self) {
        self.doc.clear_selection();
        self.doc.set_find_query("");
        self.find_marks = None;
        self.scroll_x = 0.;
        self.slider_drag = None;
        self.selecting = false;
        self.press = None;
        self.hover = Hover::None;
        self.hovered_href = None;
        self.frame_origin = None;
        self.link_ring = None;
        self.height = None;
    }

    /// Bytes of image pixels in the last prepared scene, including pictures below the fold.
    /// Without a scene we cannot budget this body for reuse yet.
    pub fn prepared_image_bytes(&self) -> Option<usize> {
        self.prepared.as_ref().map(|scene| scene.image_bytes)
    }

    /// Scrolls a body wider than the column sideways so that `x0..x1` (display px from its
    /// left edge) is in view, with a little room around it. Returns whether it moved.
    pub fn reveal_x(&mut self, x0: f32, x1: f32) -> bool {
        const ROOM: f32 = 24.0;
        let layout = self.doc.reader_layout();
        if !layout.overflows() {
            return false;
        }
        let mut scroll = self.scroll_x;
        if x1 > scroll + layout.column_width {
            scroll = x1 - layout.column_width + ROOM;
        }
        if x0 < scroll {
            scroll = x0 - ROOM;
        }
        let scroll = scroll.clamp(layout.min_scroll_x, layout.max_scroll_x);
        let moved = (scroll - self.scroll_x).abs() > 0.5;
        self.scroll_x = scroll;
        moved
    }

    /// The frame's height at `now` for a body `target` tall, and whether it is still moving.
    fn frame_height(&mut self, target: f32, now: Instant) -> (f32, bool) {
        let settled = now.saturating_duration_since(self.created) >= SETTLED_AFTER;
        let motion = HeightMotion::towards(self.height, target, settled, now);
        self.height = Some(motion);
        motion.at(now)
    }

    /// When the body was first painted, if it was.
    pub fn first_painted(&self) -> Option<Instant> {
        self.first_painted
    }

    /// How far the wide body is scrolled sideways.
    pub fn scroll_x(&self) -> f32 {
        self.scroll_x
    }

    /// Where a point of the body (display px from its top-left) was painted in the window.
    pub fn to_window(&self, x: f32, y: f32) -> Option<Point<Pixels>> {
        self.frame_origin.map(|o| point(o.x + px(x), o.y + px(y)))
    }

    /// The body point (display px from its top-left) painted at a window position.
    pub fn from_window(&self, p: Point<Pixels>) -> Option<(f32, f32)> {
        self.frame_origin.map(|o| (f32::from(p.x - o.x), f32::from(p.y - o.y)))
    }
}

pub struct PaintCaches {
    pub fonts: FontMap,
    pub images: ImageMap,
}

pub struct MailBody {
    pub state: Rc<RefCell<MailBodyState>>,
    pub caches: Rc<RefCell<PaintCaches>>,
}

impl Element for MailBody {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        let state = self.state.clone();
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let layout_id = window.request_measured_layout(style, move |known, available, window, _| {
            let mut st = state.borrow_mut();
            // Box edges snap to the display's device pixels, as WebKit's do.
            st.doc.set_device_scale(window.scale_factor());
            let width = known
                .width
                .map(f32::from)
                .or(match available.width {
                    AvailableSpace::Definite(w) => Some(f32::from(w)),
                    _ => None,
                })
                .unwrap_or_else(|| st.doc.reader_layout().column_width.max(320.0));
            let started = Instant::now();
            let layout = st.doc.layout(width);
            add_body_time(started.elapsed());
            st.scroll_x = st.scroll_x.clamp(layout.min_scroll_x, layout.max_scroll_x);
            let slider = if st.show_slider && layout.overflows() { SLIDER_ROW } else { 0.0 };
            let (height, _) = st.frame_height(layout.frame_height, Instant::now());
            size(px(width), px(height + slider))
        });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        _cx: &mut App,
    ) -> Hitbox {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let width = f32::from(bounds.size.width);
        let perf_start = waftmail_mail_html::perf::now();
        let slider_row;
        {
            let mut st = self.state.borrow_mut();
            // Box and highlight edges snap to device pixels, as WebKit's do; the body is laid
            // out for the window's scale factor before it is painted, and again on the next
            // frame if that changed since.
            st.doc.set_device_scale(window.scale_factor());
            if st.doc.needs_layout() {
                window.refresh();
            }
            LAST_DISPLAY.set(Some((st.doc.reader_layout().column_width, window.scale_factor())));
            let started = Instant::now();
            let scene = st.doc.scene();
            if st.prepared_for.as_ref().is_none_or(|p| !Arc::ptr_eq(p, &scene)) {
                st.prepared = Some(PreparedScene::new(scene.clone()));
                st.prepared_for = Some(scene);
            }
            add_body_time(started.elapsed());
            if st.first_painted.is_none() {
                st.first_painted = Some(Instant::now());
                st.doc.note_first_paint();
            }
            let layout = st.doc.reader_layout();
            slider_row = if st.show_slider && layout.overflows() { SLIDER_ROW } else { 0.0 };
            let frame_origin = point(bounds.origin.x, bounds.origin.y + px(slider_row));
            let origin = point(frame_origin.x - px(st.scroll_x), frame_origin.y);
            st.frame_origin = Some(origin);
            let (height, moving) = st.frame_height(layout.frame_height, Instant::now());
            if moving {
                window.request_animation_frame();
            }
            let frame_bounds = Bounds { origin: frame_origin, size: size(bounds.size.width, px(height)) };
            let visible = window.content_mask().bounds.intersect(&frame_bounds);
            let mut caches = self.caches.borrow_mut();
            let caches = &mut *caches;
            let mut painter = Painter { origin, fonts: &mut caches.fonts, images: &mut caches.images };
            if let Some(prepared) = st.prepared.as_ref() {
                window.with_content_mask(Some(ContentMask { bounds: frame_bounds }), |window| {
                    painter.paint(prepared, visible, window, cx);
                });
            }
            if let Some(marks) = st.find_marks {
                let matches = st.doc.find_matches();
                window.with_content_mask(Some(ContentMask { bounds: frame_bounds }), |window| {
                    for (i, m) in matches.iter().enumerate() {
                        let color = if marks.current == Some(i) { marks.current_mark } else { marks.mark };
                        for r in &m.rects {
                            let mark = Bounds {
                                origin: point(origin.x + px(r.x0 - 2.0), origin.y + px(r.y0)),
                                size: size(px(r.width() + 4.0), px(r.height())),
                            };
                            if mark.intersects(&visible) {
                                window.paint_quad(gpui::fill(mark, color).corner_radii(px(4.0)));
                            }
                        }
                    }
                });
            }
            if let Some(ring) = st.link_ring {
                let r = ring.rect;
                let outline = Bounds {
                    origin: point(origin.x + px(r.x0 - 2.0), origin.y + px(r.y0 - 2.0)),
                    size: size(px(r.width() + 4.0), px(r.height() + 4.0)),
                };
                window.with_content_mask(Some(ContentMask { bounds: frame_bounds }), |window| {
                    window.paint_quad(gpui::outline(outline, ring.color, gpui::BorderStyle::Solid).border_widths(px(2.0)));
                });
            }
            // Horizontal scroll row above bodies wider than the column (the WebView reader's
            // `MoveHorizontal` icon and its `waftmail-mail-scroll` range input: a 4px track and
            // a 32x8 thumb, centred in the input's 20px).
            if slider_row > 0.0 {
                let colors = st.slider;
                let row = bounds.origin;
                let track_y = row.y + px(SLIDER_HEIGHT / 2.0 - 2.0);
                let track_x = row.x + px(SLIDER_X);
                let track_w = (width - SLIDER_X).max(40.0);
                let thumb = thumb_x(width, st.scroll_x, layout.min_scroll_x, layout.max_scroll_x);
                window.paint_quad(
                    gpui::fill(Bounds { origin: point(track_x, track_y), size: size(px(track_w), px(4.0)) }, colors.track)
                        .corner_radii(px(999.0)),
                );
                window.paint_quad(
                    gpui::fill(
                        Bounds { origin: point(track_x + px(thumb), track_y - px(2.0)), size: size(px(THUMB_WIDTH), px(8.0)) },
                        colors.thumb,
                    )
                    .corner_radii(px(999.0)),
                );
                paint_move_horizontal(point(row.x, row.y + px((SLIDER_HEIGHT - 16.0) / 2.0)), colors.icon, window);
                // `cursor-ew-resize` over the input.
                let input = Bounds { origin: point(track_x, row.y), size: size(px(track_w), px(SLIDER_HEIGHT)) };
                if input.contains(&window.mouse_position()) || st.slider_drag.is_some() {
                    window.set_cursor_style(CursorStyle::ResizeLeftRight, hitbox);
                }
            }
            match st.hover {
                Hover::Link => window.set_cursor_style(CursorStyle::PointingHand, hitbox),
                Hover::Text => window.set_cursor_style(CursorStyle::IBeam, hitbox),
                Hover::None => {}
            }
        }
        waftmail_mail_html::perf::measure_since("waft:mail-paint", perf_start);

        let local = {
            let state = self.state.clone();
            move |p: Point<Pixels>| -> (f32, f32) {
                let st = state.borrow();
                (f32::from(p.x - bounds.origin.x) + st.scroll_x, f32::from(p.y - bounds.origin.y) - slider_row)
            }
        };

        {
            let state = self.state.clone();
            let hitbox = hitbox.clone();
            let local = local.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if !phase.bubble() || !hitbox.is_hovered(window) {
                    return;
                }
                let (x, y) = local(ev.position);
                let secondary = ev.button == MouseButton::Right
                    || (cfg!(target_os = "macos") && ev.button == MouseButton::Left && ev.modifiers.control);
                if secondary {
                    // The app's host takes a secondary click before WebKit sees it: the
                    // selection and the focus stay as they are.
                    let (link, text_handler, link_handler) = {
                        let st = state.borrow();
                        (st.doc.link_hit_at(x, y), st.on_text.clone(), st.on_link.clone())
                    };
                    window.prevent_default();
                    cx.stop_propagation();
                    match (text_handler, link, link_handler) {
                        (Some(handler), link, _) => handler(TextEvent::SecondaryClick { position: ev.position, link }, window, cx),
                        (None, Some(hit), Some(handler)) => handler(LinkEvent::Menu(hit, ev.position), window, cx),
                        _ => {}
                    }
                    return;
                }
                if ev.button == MouseButton::Middle {
                    // The link buttons' `onAuxClick`.
                    let (hit, handler) = {
                        let st = state.borrow();
                        (st.doc.link_hit_at(x, y), st.on_link.clone())
                    };
                    let Some(hit) = hit else { return };
                    cx.stop_propagation();
                    match handler {
                        Some(handler) => handler(LinkEvent::Activate(hit), window, cx),
                        None => open_link(&hit.href, cx),
                    }
                    return;
                }
                if ev.button != MouseButton::Left {
                    return;
                }
                let mut st = state.borrow_mut();
                if slider_row > 0.0 {
                    // A press on the range input: on the thumb it is dragged from where it was
                    // taken; elsewhere on the track the thumb's centre jumps there.
                    let at = f32::from(ev.position.x - bounds.origin.x) - SLIDER_X;
                    let row_y = f32::from(ev.position.y - bounds.origin.y);
                    let (min, max) = { let l = st.doc.reader_layout(); (l.min_scroll_x, l.max_scroll_x) };
                    if (0.0..SLIDER_HEIGHT).contains(&row_y) && at >= 0.0 && at <= (width - SLIDER_X).max(40.0) {
                        let thumb = thumb_x(width, st.scroll_x, min, max);
                        let grip = if (thumb..thumb + THUMB_WIDTH).contains(&at) { at - thumb } else { THUMB_WIDTH / 2.0 };
                        st.slider_drag = Some(grip);
                        st.scroll_x = scroll_for_thumb(width, at - grip, min, max);
                        cx.stop_propagation();
                        window.prevent_default();
                        window.refresh();
                        return;
                    }
                }
                if let Some(link) = st.doc.link_hit_at(x, y) {
                    // A link button over the frame takes the press (and the focus).
                    st.press = Some(Press { position: ev.position, at: (x, y), link: Some(link), rebase: false, in_selection: false, dragged: false });
                    st.selecting = false;
                    if let Some(focus) = st.link_focus.clone() {
                        window.focus(&focus, cx);
                        window.prevent_default();
                    }
                    return;
                }
                let mut press = Press { position: ev.position, at: (x, y), link: None, rebase: false, in_selection: false, dragged: false };
                let changed = match ev.click_count {
                    0 | 1 if ev.modifiers.shift => st.doc.shift_select_to(x, y),
                    0 | 1 if st.doc.selection_contains_position(x, y) => {
                        press.in_selection = true;
                        false
                    }
                    0 | 1 => {
                        press.rebase = true;
                        st.doc.select_at(x, y, Granularity::Character)
                    }
                    2 => st.doc.select_at(x, y, Granularity::Word),
                    _ => st.doc.select_at(x, y, Granularity::Paragraph),
                };
                st.selecting = !press.in_selection;
                st.press = Some(press);
                if changed {
                    window.refresh();
                }
            });
        }
        {
            let state = self.state.clone();
            let hitbox = hitbox.clone();
            let local = local.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if !phase.bubble() {
                    return;
                }
                let (x, y) = local(ev.position);
                let mut st = state.borrow_mut();
                if let Some(grip) = st.slider_drag {
                    if ev.pressed_button != Some(MouseButton::Left) {
                        st.slider_drag = None;
                    } else {
                        let at = f32::from(ev.position.x - bounds.origin.x) - SLIDER_X;
                        let (min, max) = { let l = st.doc.reader_layout(); (l.min_scroll_x, l.max_scroll_x) };
                        let scroll = scroll_for_thumb(width, at - grip, min, max);
                        if scroll != st.scroll_x {
                            st.scroll_x = scroll;
                            window.refresh();
                        }
                        return;
                    }
                }
                if ev.pressed_button == Some(MouseButton::Left) && st.press.as_ref().is_some_and(|p| p.link.is_none()) {
                    let Some(press) = st.press.as_mut() else { return };
                    if press.position == ev.position {
                        return;
                    }
                    let first = !press.dragged;
                    press.dragged = true;
                    let (rebase, at) = (press.rebase && first, press.at);
                    if !st.selecting {
                        return;
                    }
                    let mut changed = false;
                    if rebase {
                        changed |= st.doc.select_at(at.0.floor(), at.1.floor(), Granularity::Character);
                    }
                    changed |= st.doc.extend_selection(x, y);
                    if changed {
                        window.refresh();
                    }
                    return;
                }
                let href = if hitbox.is_hovered(window) { st.doc.link_at(x, y) } else { None };
                let hover = if !hitbox.is_hovered(window) {
                    Hover::None
                } else if href.is_some() {
                    Hover::Link
                } else if st.doc.text_at(x, y) {
                    Hover::Text
                } else {
                    Hover::None
                };
                if hover != st.hover {
                    st.hover = hover;
                    window.refresh();
                }
                if href != st.hovered_href {
                    st.hovered_href = href.clone();
                    if let Some(handler) = st.on_link.clone() {
                        drop(st);
                        handler(LinkEvent::Hover(href), window, cx);
                    }
                }
            });
        }
        {
            let state = self.state.clone();
            let hitbox = hitbox.clone();
            let local = local.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                if !phase.bubble() || ev.button != MouseButton::Left {
                    return;
                }
                let (x, y) = local(ev.position);
                let mut st = state.borrow_mut();
                if st.slider_drag.take().is_some() {
                    window.refresh();
                    return;
                }
                st.selecting = false;
                let Some(press) = st.press.take() else { return };
                if let Some(hit) = press.link {
                    // A click: pressed and released on the same link.
                    if hitbox.is_hovered(window) && st.doc.link_hit_at(x, y).is_some_and(|h| h.href == hit.href) {
                        let handler = st.on_link.clone();
                        drop(st);
                        match handler {
                            Some(handler) => handler(LinkEvent::Activate(hit), window, cx),
                            None => open_link(&hit.href, cx),
                        }
                    }
                    return;
                }
                // A click inside the selection that didn't drag places the caret.
                let same_point = |a: f32, b: f32| a.floor() == b.floor();
                if press.in_selection
                    && same_point(f32::from(press.position.x), f32::from(ev.position.x))
                    && same_point(f32::from(press.position.y), f32::from(ev.position.y))
                    && st.doc.select_at(x, y, Granularity::Character)
                {
                    window.refresh();
                }
            });
        }
        {
            let state = self.state.clone();
            let hitbox = hitbox.clone();
            window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                if !phase.bubble() || !hitbox.is_hovered(window) {
                    return;
                }
                let mut st = state.borrow_mut();
                let layout = st.doc.reader_layout();
                let (min_scroll, max_scroll) = (layout.min_scroll_x, layout.max_scroll_x);
                if !layout.overflows() {
                    return;
                }
                let delta = ev.delta.pixel_delta(px(20.0));
                let dx = f32::from(delta.x);
                let dy = f32::from(delta.y);
                // Horizontal gestures (or Shift + wheel) move the wide body sideways.
                let horizontal = if dx.abs() > dy.abs() { -dx } else if ev.modifiers.shift { -dy } else { 0.0 };
                if horizontal != 0.0 {
                    st.scroll_x = (st.scroll_x + horizontal).clamp(min_scroll, max_scroll);
                    cx.stop_propagation();
                    window.refresh();
                }
            });
        }
    }
}

/// Lucide's `move-horizontal` (`size-4`, a 2px stroke at 24px): arrowheads at both ends of a
/// line, drawn 16px square at `origin`.
fn paint_move_horizontal(origin: Point<Pixels>, color: gpui::Rgba, window: &mut Window) {
    let scale = 16.0 / 24.0;
    let at = |x: f32, y: f32| point(origin.x + px(x * scale), origin.y + px(y * scale));
    for line in [&[(18.0, 8.0), (22.0, 12.0), (18.0, 16.0)][..], &[(6.0, 8.0), (2.0, 12.0), (6.0, 16.0)], &[(2.0, 12.0), (22.0, 12.0)]] {
        let mut path = gpui::PathBuilder::stroke(px(2.0 * scale));
        path.move_to(at(line[0].0, line[0].1));
        for &(x, y) in &line[1..] {
            path.line_to(at(x, y));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
}

fn open_link(href: &str, cx: &mut App) {
    let lower = href.trim().to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:") {
        cx.open_url(href.trim());
    } else {
        eprintln!("[reader] ignored link with unsupported scheme: {href}");
    }
}

/// A body is made on a background thread and shown on the UI thread.
#[allow(dead_code)]
fn ready_bodies_move_between_threads() {
    fn send<T: Send>() {}
    send::<ReadyBody>();
}

#[cfg(test)]
mod slider_tests {
    use super::*;

    #[test]
    fn reopening_a_wide_mail_discards_the_previous_view_but_keeps_the_pixels() {
        use waftmail_mail_html::{Appearance, MailDocumentOptions, ResourcePolicy};
        // A 6×6 PNG below the fold of a wide message. Its compressed size is immaterial.
        let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAYAAAAGCAYAAADgzO9IAAAAHElEQVR42mNk+M9Qz0AEYBxVSF+FjKMKBqVCAAOgDQkhFzWQAAAAAElFTkSuQmCC";
        let html = format!(r#"<!doctype html><div style="width:1300px;height:1200px">Test</div><img src="{png}">"#);
        let mut doc = MailDocument::new(&html, MailDocumentOptions {
            appearance: Appearance::Light,
            policy: ResourcePolicy::default(),
            fetcher: None,
            on_resource: Arc::new(|| {}),
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            doc.poll_resources();
            doc.layout(500.);
            if doc.element_boxes().iter().any(|b| b.tag == "img" && b.width == 6.) {
                break;
            }
            assert!(Instant::now() < deadline, "inline image did not load");
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut state = MailBodyState::from_ready(ReadyBody::new(doc, Some(500.)));
        assert_eq!(state.prepared_image_bytes(), Some(6 * 6 * 4));
        state.scroll_x = 150.;
        state.selecting = true;
        state.slider_drag = Some(2.);
        state.hovered_href = Some("https://example.test".to_string());
        state.doc.select_all();
        state.reset_for_reopen();
        assert!(!state.doc.has_selection());
        assert_eq!(state.scroll_x(), 0.);
        assert!(!state.selecting && state.slider_drag.is_none() && state.hovered_href.is_none());
        assert_eq!(state.prepared_image_bytes(), Some(6 * 6 * 4));
    }

    #[test]
    fn the_thumb_follows_the_scroll_and_a_drag_scrolls_back() {
        // A 524px row: a 500px track after the icon, 468px for the thumb's left edge to travel.
        let (width, max) = (524.0, 936.0);
        assert_eq!(thumb_x(width, 0.0, 0.0, max), 0.0);
        assert_eq!(thumb_x(width, max, 0.0, max), 468.0);
        assert_eq!(thumb_x(width, max / 2.0, 0.0, max), 234.0);
        // Dragging the thumb to a place scrolls to it, in whole pixels, within the range.
        assert_eq!(scroll_for_thumb(width, 234.0, 0.0, max), 468.0);
        assert_eq!(scroll_for_thumb(width, 100.3, 0.0, max), 201.0);
        assert_eq!(scroll_for_thumb(width, -40.0, 0.0, max), 0.0);
        assert_eq!(scroll_for_thumb(width, 900.0, 0.0, max), max);
        // A body that doesn't scroll keeps the thumb at the start.
        assert_eq!(thumb_x(width, 0.0, 0.0, 0.0), 0.0);
        assert_eq!(scroll_for_thumb(width, 50.0, 0.0, 0.0), 0.0);
    }

    // A right-to-left body scrolls -overflow..0 and starts at 0: the thumb at the right end,
    // and moving it left scrolls towards the left overflow.
    #[test]
    fn a_right_to_left_body_starts_with_the_thumb_at_the_right() {
        let (width, min) = (524.0, -936.0);
        assert_eq!(thumb_x(width, 0.0, min, 0.0), 468.0);
        assert_eq!(thumb_x(width, min, min, 0.0), 0.0);
        assert_eq!(scroll_for_thumb(width, 234.0, min, 0.0), -468.0);
        assert_eq!(scroll_for_thumb(width, 900.0, min, 0.0), 0.0);
        assert_eq!(scroll_for_thumb(width, -40.0, min, 0.0), min);
    }
}

#[cfg(test)]
mod height_tests {
    use super::*;

    #[test]
    fn the_height_moves_only_once_settled() {
        let start = Instant::now();
        let mut motion: Option<HeightMotion> = None;
        let mut frame = |target: f32, at: Duration| {
            let next = HeightMotion::towards(motion, target, at >= SETTLED_AFTER, start + at);
            motion = Some(next);
            next.at(start + at)
        };
        assert_eq!(frame(100., Duration::ZERO), (100., false));
        // Before settling the frame takes the new height at once.
        assert_eq!(frame(140., Duration::from_millis(100)), (140., false));
        // After, a picture's 200px open over 150 ms, fast at first (ease-out).
        assert_eq!(frame(340., Duration::from_millis(500)), (140., true));
        let (mid, moving) = frame(340., Duration::from_millis(550));
        assert!(moving && mid > 140. + 0.7 * 200., "{mid}");
        assert_eq!(frame(340., Duration::from_millis(650)), (340., false));
        // A change half way sets off from where it is.
        frame(100., Duration::from_millis(700));
        let (back, _) = frame(100., Duration::from_millis(700));
        assert_eq!(back, 340.);
        // Less than 2px from the height it has: kept, before settling and after.
        assert_eq!(frame(101.5, Duration::from_millis(1000)), (100., false));
        assert_eq!(frame(98., Duration::from_millis(1000)), (100., true));
        let mut early: Option<HeightMotion> = None;
        early = Some(HeightMotion::towards(early, 300., false, start));
        assert_eq!(HeightMotion::towards(early, 301.9, false, start).at(start), (300., false));
        assert_eq!(HeightMotion::towards(early, 302., false, start).at(start), (302., false));
        assert!((ease_apple(0.5) - 0.94).abs() < 0.03, "{}", ease_apple(0.5));
        assert_eq!(ease_apple(1.), 1.);
    }
}
