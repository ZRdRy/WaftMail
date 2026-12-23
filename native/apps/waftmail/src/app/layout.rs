//! The main window's columns as App.tsx lays them out at each window width, and the motion
//! between what they show:
//!
//! - `setViewportWidth`: at 740px or less the sidebar folds (not saved, and not when the
//!   window *starts* that narrow: the store begins at the starting width, and only a change
//!   folds it).
//! - Below `NARROW_BREAKPOINT` (964 = 220 + 304 + 440) one column at a time: the list, or the
//!   reader over it with a back button (`ThreadReader isOverlay`), swapped by an
//!   `AnimatePresence mode="wait" initial={false}`: the list leaves 12px to the left in 160 ms,
//!   the reader comes 20px from the right in 180 ms, both fading, along `EASE_APPLE`. Back
//!   (`selectThread(null)`) runs it the other way.
//! - Wider, the list keeps its width between 304px and the room the reader's 440px leave.
//! - Container queries: the list header's `px-3.5` from 400px, 逐封处理's words from a
//!   216px tool area, the reader's 搜索 from 560px and its ⌘K from 600px.
//! (Inbox and Flow swap in app/flow.rs `render_panes`, which draws `render_inbox` here.)
//!
//! Positions and sizes jump with Reduce Motion on, as motion's `reducedMotion="user"` makes
//! them; opacity still fades (crate::motion::reduced_motion).

use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, Animation, AnimationExt, AnyElement, Context, MouseButton, SharedString, Window};

use super::{WaftApp, MIN_DETAIL_WIDTH, MIN_LIST_WIDTH, SIDEBAR_WIDTH};
use super::pointer_motion::Pointer;
use crate::motion::{mix_colors, reduced_motion, EASE_APPLE};
use crate::theme::{shadows, Shadow, Theme};
use crate::widgets::{icon, liquid_pill, Hairline};

/// `NARROW_BREAKPOINT`: the sidebar, the narrowest list and the narrowest reader side by side.
pub(crate) const NARROW_BREAKPOINT: f32 = SIDEBAR_WIDTH + MIN_LIST_WIDTH + MIN_DETAIL_WIDTH;
/// `setViewportWidth`: at this width or less the sidebar folds.
pub(crate) const FOLD_SIDEBAR_AT: f32 = 740.;

/// What the store keeps of the window's width (`viewportWidth`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Viewport {
    pub width: f32,
}

impl Viewport {
    /// `viewportWidth: window.innerWidth` when the store is made.
    pub fn starting(width: f32) -> Self {
        Viewport { width }
    }

    /// `setViewportWidth(w)`: nothing when the width is what it was; else the new width, and
    /// true when the sidebar must fold (740px or less). The fold isn't saved and isn't undone
    /// when the window widens again.
    pub fn resized(&mut self, width: f32) -> bool {
        if width == self.width {
            return false;
        }
        self.width = width;
        width <= FOLD_SIDEBAR_AT
    }

    pub fn narrow(&self) -> bool {
        self.width < NARROW_BREAKPOINT
    }
}

/// The list column's width beside the reader: `width: listWidth; min-width: 304px;
/// max-width: max(304px, calc(100% - 440px))` in `main` (the window less the sidebar).
pub(crate) fn wide_list_width(list_width: f32, main: f32) -> f32 {
    list_width.min(MIN_LIST_WIDTH.max(main - MIN_DETAIL_WIDTH)).max(MIN_LIST_WIDTH)
}

/// The list header's `@container/list-tools` width: the header inside its padding, less the
/// title (as wide as its text, shrinking only below that) and the 6px gap; never under
/// `min-w-28`.
pub(crate) fn list_tools_width(header_inner: f32, title: f32) -> f32 {
    (header_inner - title - 6.).max(112.)
}

/// 逐封处理 shows its words from a 216px tool area (`@min-[216px]/list-tools`).
pub(crate) fn flow_button_text(tools: f32) -> bool {
    tools >= 216.
}

/// The list header's padding: `px-3`, `px-3.5` from a 400px list (`@min-[400px]/message-list`,
/// the section's width inside its 1px right border).
pub(crate) fn list_header_padding(list: f32) -> f32 {
    if list - 1. >= 400. { 14. } else { 12. }
}

/// What the reader's search pill shows at the reader's width (`@container/reader`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SearchPill {
    /// Under 560px: the magnifier alone, in a 32px circle.
    Icon,
    /// 560px: 搜索 after it.
    Text,
    /// 600px: and ⌘K.
    TextAndKey,
}

/// The search pill's key and its tooltip's (`PRIMARY_MODIFIER + "K"`).
pub(crate) const SEARCH_KEY: &str = if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl+K" };

pub(crate) fn search_pill(reader: f32) -> SearchPill {
    if reader >= 600. {
        SearchPill::TextAndKey
    } else if reader >= 560. {
        SearchPill::Text
    } else {
        SearchPill::Icon
    }
}

/// Where a pane is in its coming and going: its opacity and how far it is moved (x or y).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pose {
    pub opacity: f32,
    pub offset: f32,
}

impl Pose {
    pub const SHOWN: Pose = Pose { opacity: 1., offset: 0. };
}

/// One pane's motion props: `initial` and `exit` (`{ opacity: 0, x: … }`) and its
/// `transition` (`{ duration, ease: EASE_APPLE }`), which both its entry and exit use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Look {
    pub initial: f32,
    pub exit: f32,
    pub duration: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Still,
    Leaving { start: Instant, from: Pose },
    /// `mounted`: frames drawn since the child was mounted, up to 2 (see `Presence::frame`).
    Coming { start: Instant, from: Pose, mounted: u8 },
}

/// `AnimatePresence mode="wait" initial={false}` around one keyed child: a new key waits for
/// the old child to leave, then comes in. Each move runs from where the pane is for its
/// whole duration (motion's `animate`); with Reduce Motion the offset jumps and only the
/// opacity moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Presence<K: Copy + PartialEq> {
    shown: K,
    wanted: K,
    phase: Phase,
}

impl<K: Copy + PartialEq> Presence<K> {
    /// Showing `key` without motion (`initial={false}`).
    pub fn still(key: K) -> Self {
        Presence { shown: key, wanted: key, phase: Phase::Still }
    }

    pub fn wanted(&self) -> K {
        self.wanted
    }

    /// The child should now be `key`.
    pub fn want(&mut self, key: K, now: Instant, look: impl Fn(K) -> Look, reduce: bool) {
        if key == self.wanted {
            return;
        }
        self.advance(now, &look);
        let (_, pose, _) = self.sample(now, &look, reduce);
        self.wanted = key;
        self.phase = if key == self.shown {
            // Back before it had gone: it comes in again from where it is.
            Phase::Coming { start: now, from: pose, mounted: 2 }
        } else {
            match self.phase {
                // Already leaving: what comes after it is `key`.
                Phase::Leaving { .. } => self.phase,
                _ => Phase::Leaving { start: now, from: pose },
            }
        };
    }

    /// Up to `now`: a finished exit becomes the next child's entry, a finished entry rest.
    fn advance(&mut self, now: Instant, look: &impl Fn(K) -> Look) {
        if let Phase::Leaving { start, .. } = self.phase {
            let duration = look(self.shown).duration;
            if now.saturating_duration_since(start) >= duration {
                self.shown = self.wanted;
                self.phase = Phase::Coming { start: start + duration, from: Pose { opacity: 0., offset: look(self.wanted).initial }, mounted: 0 };
            }
        }
        if let Phase::Coming { start, .. } = self.phase {
            if now.saturating_duration_since(start) >= look(self.shown).duration {
                self.phase = Phase::Still;
            }
        }
    }

    /// A frame is being drawn at `now`. A child that has just been mounted is drawn at its
    /// `initial` pose, and its entry starts with the frame after: motion starts an animation
    /// on the frame after the commit that mounted its element, so a first frame that takes
    /// long to lay out (the reader's) doesn't eat into the entry.
    pub fn frame(&mut self, now: Instant, look: impl Fn(K) -> Look) {
        self.advance(now, &look);
        if let Phase::Coming { start, mounted, .. } = &mut self.phase {
            if *mounted < 2 {
                *start = now;
                *mounted += 1;
            }
        }
    }

    /// The child drawn at `now`, where it is, and whether it is still moving.
    pub fn sample(&self, now: Instant, look: &impl Fn(K) -> Look, reduce: bool) -> (K, Pose, bool) {
        let mut at = *self;
        at.advance(now, look);
        let l = look(at.shown);
        let (start, from, to) = match at.phase {
            Phase::Still => return (at.shown, Pose::SHOWN, false),
            Phase::Leaving { start, from } => (start, from, Pose { opacity: 0., offset: l.exit }),
            Phase::Coming { start, from, .. } => (start, from, Pose::SHOWN),
        };
        let p = EASE_APPLE.at(now.saturating_duration_since(start).as_secs_f32() / l.duration.as_secs_f32());
        let opacity = from.opacity + (to.opacity - from.opacity) * p;
        // `x` / `y` are positional: Reduce Motion puts them at the end at once.
        let offset = if reduce { to.offset } else { from.offset + (to.offset - from.offset) * p };
        (at.shown, Pose { opacity, offset }, true)
    }
}

/// The narrow layout's one column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pane {
    List,
    Reader,
}

/// `narrow-list` and `narrow-detail`.
pub(crate) fn pane_look(pane: Pane) -> Look {
    match pane {
        Pane::List => Look { initial: -12., exit: -12., duration: Duration::from_millis(160) },
        Pane::Reader => Look { initial: 20., exit: 20., duration: Duration::from_millis(180) },
    }
}

/// The window's layout state.
pub(crate) struct LayoutState {
    pub viewport: Viewport,
    pub pane: Presence<Pane>,
    /// The layout the list was drawn in last frame (narrow or not), None while it wasn't:
    /// where React mounts MessageList afresh, it starts from the top.
    list_mounted: Cell<Option<bool>>,
    list_seen: Cell<bool>,
    /// The list title's width with its count and gap (`flex items-baseline gap-1.5`), and
    /// "已选 N"'s, measured each frame for the container queries (`note_viewport`).
    pub title_width: Cell<f32>,
    pub batch_full_width: Cell<f32>,
    /// The toolbar's search pill's hover and press (app/pointer_motion.rs).
    pub search_pill: super::pointer_motion::PressPill,
    /// `WAFT_MOTION_TRACE`: the reader's scroll offset and the window width last printed.
    traced: Cell<Option<(f32, f32)>>,
    /// The reader's font families are being loaded (`warm_reader_fonts`).
    fonts_warmed: Cell<bool>,
    /// The divider, the list's width easing back and the sidebar's spring (app/columns.rs).
    pub columns: super::columns::Columns,
}

impl LayoutState {
    pub fn new(width: f32) -> Self {
        LayoutState {
            viewport: Viewport::starting(width),
            pane: Presence::still(Pane::List),
            list_mounted: Cell::new(None),
            list_seen: Cell::new(false),
            title_width: Cell::new(0.),
            batch_full_width: Cell::new(0.),
            search_pill: Default::default(),
            traced: Cell::new(None),
            fonts_warmed: Cell::new(false),
            columns: Default::default(),
        }
    }
}

/// The families a mail body's first paint asks the platform for by name (mail-view's
/// `FontMap`): those a plain message drew with (`WAFT_NATIVE_FONT_DEBUG` on the fixture's
/// t01: the system font, PingFang SC, Helvetica Neue, Menlo, STIX Two Math) and WebKit's
/// `sans-serif`/`serif` and the web's commonest (Helvetica, Times, Arial).
const READER_FAMILIES: [&str; 8] =
    ["System Font", "PingFang SC", "Helvetica Neue", "Menlo", "STIX Two Math", "Helvetica", "Times", "Arial"];

/// Loads `READER_FAMILIES` on a background thread. The first time a family is asked for, the
/// platform text system loads all its faces from CoreText (a font-daemon round trip, 10–20 ms
/// each) and keeps them; done in the first reader paint this was ~90 ms of its ~110 ms
/// (`sample` of the narrow motion demo), so the reader came in late.
fn warm_reader_fonts(cx: &gpui::App) {
    let text = cx.text_system().clone();
    cx.background_executor()
        .spawn(async move {
            for family in READER_FAMILIES {
                text.resolve_font(&gpui::Font {
                    family: family.into(),
                    features: Default::default(),
                    fallbacks: None,
                    weight: gpui::FontWeight::NORMAL,
                    style: gpui::FontStyle::Normal,
                });
            }
        })
        .detach();
}

/// Measured with the interface font (`window.text_system()`), as `offsetWidth` gives it.
pub(super) fn text_width(window: &Window, text: &str, size: f32, weight: gpui::FontWeight, letter_spacing: f32, features: Option<gpui::FontFeatures>) -> f32 {
    if text.is_empty() {
        return 0.;
    }
    let mut font = gpui::font(".SystemUIFont");
    font.weight = weight;
    if let Some(features) = features {
        font.features = features;
    }
    let run = gpui::TextRun {
        letter_spacing: px(letter_spacing),
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(window.text_system().shape_line(text.to_string().into(), px(size), &[run], None).width)
}

impl WaftApp {
    /// Below 964px: one column.
    pub(super) fn narrow(&self) -> bool {
        self.layout.viewport.narrow()
    }

    /// The sidebar's width as drawn: on its spring between 220px and folded (app/columns.rs).
    pub(super) fn sidebar_width(&self) -> f32 {
        self.drawn_sidebar_width()
    }

    /// The list column's width: the whole middle when narrow.
    pub(super) fn list_pane_width(&self) -> f32 {
        let main = self.layout.viewport.width - self.sidebar_width();
        // The width dragged, easing back to 368px, or kept (app/columns.rs).
        if self.narrow() { main.max(0.) } else { wide_list_width(self.list_width_now(), main) }
    }

    /// The reader's width (`@container/reader`).
    pub(super) fn reader_width(&self) -> f32 {
        let main = self.layout.viewport.width - self.sidebar_width();
        if self.narrow() { main.max(0.) } else { (main - self.list_pane_width()).max(0.) }
    }

    /// `setViewportWidth(window.innerWidth)` (on resize, a frame later in the app; here as
    /// the frame is drawn), and the widths the container queries need.
    pub(super) fn note_viewport(&mut self, window: &mut Window) {
        let width = f32::from(window.viewport_size().width);
        if self.layout.viewport.resized(width) {
            self.sidebar_collapsed = true;
        }
        // The sidebar's width for this frame, after any fold (app/columns.rs).
        self.note_sidebar_width(window);
        let title = self.list_folder_label();
        let count = self.mailbox.threads.len().to_string();
        let title_w = text_width(window, &title, 15., gpui::FontWeight::SEMIBOLD, -0.02 * 15., None)
            + 6.
            + text_width(window, &count, 11., gpui::FontWeight::NORMAL, 0., Some(crate::widgets::tabular_nums()));
        self.layout.title_width.set(title_w);
        let full = format!("{} {}", self.lang.t("已选"), self.multi.bar_count());
        self.layout.batch_full_width.set(text_width(window, &full, 12., gpui::FontWeight::MEDIUM, 0., None));
    }

    /// The list header's title: the open label, else the folder's name.
    pub(super) fn list_folder_label(&self) -> String {
        let lang = self.lang;
        self.list_title().unwrap_or_else(|| {
            super::SYSTEM_FOLDERS
                .iter()
                .find(|(r, _, _)| *r == self.folder)
                .map(|(_, l, _)| lang.t(l))
                .unwrap_or_else(|| lang.t("待办事项"))
        })
    }

    /// 逐封处理 with its words (true) or as an icon.
    pub(super) fn flow_button_text(&self) -> bool {
        let list = self.list_pane_width();
        let inner = list - 1. - 2. * list_header_padding(list);
        flow_button_text(list_tools_width(inner, self.layout.title_width.get()))
    }

    /// `selectThread(null)` from the narrow reader's back button.
    pub(super) fn close_overlay(&mut self, cx: &mut Context<Self>) {
        self.selected = None;
        self.mailbox.detached = None;
        self.load_thread();
        self.reader.thread = None;
        cx.notify();
    }

    /// The reader's search pill, as wide as the reader allows (`searchPillButton`): the
    /// magnifier in ink-3, 搜索 in ink-2 turning ink under the pointer (the ghost button's
    /// `hover:text-ink`; its `hover:bg-liquid-hover` loses to `.waftmail-liquid-pill`'s own
    /// background, which is outside Tailwind's layers), ⌘K (Ctrl+K off the Mac) in ink-3, and
    /// the tooltip 搜索 with the key after 380ms. It opens the command palette. The colour
    /// eases as `.press-scale` transitions it, and the pill shrinks to 97% while it is held
    /// (app/pointer_motion.rs).
    pub(super) fn search_pill(&self, t: &'static Theme, cx: &mut Context<Self>) -> AnyElement {
        let shows = search_pill(self.reader_width());
        let label = self.lang.t("搜索");
        let motion = &self.layout.search_pill;
        let now = Instant::now();
        let frame = motion.frame(now);
        // The pill at `scale` about its centre, as `transform: scale()` draws it.
        let body = move |ink: f32, scale: f32| {
            let s = |v: f32| px(v * scale);
            let shadow: Vec<Shadow> = t.liquid_shadow.iter().map(|l| Shadow(l.0 * scale, l.1 * scale, l.2 * scale, l.3 * scale, l.4, l.5)).collect();
            liquid_pill(t, t.paper)
                .h(s(32.))
                .border_w(0.5 * scale)
                .shadow(shadows(&shadow))
                .map(|d| if shows == SearchPill::Icon { d.w(s(32.)).justify_center() } else { d.px(s(12.)).gap(s(6.)) })
                .text_size(s(12.))
                .line_height(s(18.))
                .text_color(mix_colors(t.ink_2, t.ink, ink))
                .child(icon("search", 14. * scale, t.ink_3))
                .when(shows != SearchPill::Icon, |d| d.child(label.clone()))
                .when(shows == SearchPill::TextAndKey, |d| {
                    // `kbd font-mono text-[10px] … ml-0.5`: 2px on top of the button's `gap-1.5`.
                    d.child(div().ml(s(2.)).text_size(s(10.)).text_color(t.ink_3).font_family(super::MONO).child(SEARCH_KEY))
                })
        };
        let trace = super::mail::controls::motion_trace();
        let draw = move |d: gpui::Stateful<gpui::Div>, (ink, scale): (f32, f32)| {
            if trace {
                let c = mix_colors(t.ink_2, t.ink, ink);
                let clock = super::mail::controls::motion_clock();
                println!("[motion] search-pill {clock:.1} {:.2} {:.2} {:.2} {scale:.6}", c.r * 255., c.g * 255., c.b * 255.);
            }
            if scale >= 1. {
                d.child(body(ink, 1.))
            } else {
                // Drawn scaled over a hidden, unscaled copy that keeps the button's size, as a
                // CSS transform does.
                d.child(body(ink, 1.).invisible()).child(div().absolute().inset_0().flex().items_center().justify_center().child(body(ink, scale)))
            }
        };
        let pill = div()
            .on_children_prepainted({
                let bounds = motion.bounds.clone();
                move |laid_out, _, _| bounds.set(laid_out.first().copied())
            })
            .id("search")
            .relative()
            .flex_none()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    cx.stop_propagation();
                    if app.layout.search_pill.pointer(Pointer::down) {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    if app.layout.search_pill.pointer(|p| p.up(true)) {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    if app.layout.search_pill.pointer(|p| p.up(false)) {
                        cx.notify();
                    }
                }),
            )
            .on_hover(cx.listener(|app, on: &bool, _, cx| {
                let on = *on;
                if app.layout.search_pill.pointer(move |p| p.hover(on)) {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|app, _, window, cx| app.open_palette(window, cx)))
            .tooltip(super::batch_bar::key_tip(self.lang.t("搜索"), Some(SEARCH_KEY), t))
            .tooltip_show_delay(crate::compose::tooltip::DELAY);
        // Keep the click target outside the animation's changing element ID. GPUI keeps
        // the pending mouse-down under that ID, so replacing it during a press loses
        // the click when the mouse is released after a rendered animation frame.
        let visual = div().id("search-visual").relative();
        let visual = match frame.moving(now) {
            None => draw(visual, frame.at(now)).into_any_element(),
            // Frames until it comes to rest, and one more to draw it there (timed from when
            // the run set off, as the animation is, however often it is drawn again).
            Some(_) => visual
                .with_animation(
                    SharedString::from(format!("search-pill-{}", frame.generation)),
                    Animation::new(frame.span() + Duration::from_millis(8)),
                    move |d, _| draw(d, frame.at(Instant::now())),
                )
                .into_any_element(),
        };
        pill.child(visual).into_any_element()
    }

    /// The narrow reader's back button (`isOverlay`): 返回列表, before 写邮件.
    pub(super) fn back_button(&self, t: &'static Theme, cx: &mut Context<Self>) -> Option<gpui::Stateful<gpui::Div>> {
        if !self.narrow() {
            return None;
        }
        let (ink2, ink) = (t.ink_2, t.ink);
        let tip = crate::compose::tooltip::tip(self.lang.t("返回列表"), t, t.dark);
        Some(
            liquid_pill(t, t.paper)
                .id("back-to-list")
                .w(px(32.))
                .justify_center()
                .text_color(ink2)
                .hover(move |s| s.text_color(ink))
                .child(icon("arrow-left", 16., ink2))
                .tooltip(tip)
                .tooltip_show_delay(crate::compose::tooltip::DELAY)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|app, _, _, cx| app.close_overlay(cx))),
        )
    }

    /// The list and the reader: side by side, or one at a time when narrow (`mode-inbox`).
    pub(super) fn render_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        let reduce = reduced_motion();
        let trace = super::mail::controls::motion_trace();
        if !self.layout.fonts_warmed.replace(true) {
            // Once the first frame is drawn, so the first frame's text has the CPU and the font
            // daemon to itself (the faces are made outside the text system's lock, see
            // `prepare_faces` in gpui_platform_apple).
            window.on_next_frame(|_, cx| warm_reader_fonts(cx));
        }
        if trace {
            // `[motion] reader-scroll <ms> <offset y> <width>` whenever either changes.
            let seen = (f32::from(self.reader_scroll.offset().y), self.layout.viewport.width);
            if self.layout.traced.replace(Some(seen)) != Some(seen) {
                let thread = self.selected.clone().unwrap_or_default();
                super::multiselect::trace_frame("reader-scroll", format_args!("{:.1} {:.0} {thread}", seen.0, seen.1));
            }
        }
        let wanted = if self.selected.is_some() { Pane::Reader } else { Pane::List };
        if !self.narrow() {
            // Narrowed, the single column starts as it is, without motion.
            self.layout.pane = Presence::still(wanted);
            self.list_mount(Some(false));
            // The divider over the seam, above both (app/columns.rs).
            let divider = self.render_divider(self.list_pane_width(), window, cx);
            return div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .child(self.render_list_pane(window, cx))
                .child(self.render_reader(cx))
                .child(divider)
                .into_any_element();
        }
        self.layout.pane.want(wanted, now, pane_look, reduce);
        self.layout.pane.frame(now, pane_look);
        let (pane, pose, moving) = self.layout.pane.sample(now, &pane_look, reduce);
        if moving {
            window.request_animation_frame();
            let name = if pane == Pane::List { "list" } else { "reader" };
            super::multiselect::trace_frame("pane", format_args!("{name} {:.2} {:.3}", pose.offset, pose.opacity));
        }
        let content = match pane {
            Pane::List => {
                self.list_mount(Some(true));
                self.render_list_pane(window, cx)
            }
            Pane::Reader => {
                self.list_mount(None);
                let built = Instant::now();
                let reader = self.render_reader(cx).into_any_element();
                if trace && moving {
                    super::multiselect::trace_frame("reader-build", format_args!("{:.1}", built.elapsed().as_secs_f64() * 1000.));
                }
                reader
            }
        };
        let pane = div().relative().flex_1().min_w_0().h_full().flex().left(px(pose.offset)).opacity(pose.opacity).when(trace, |d| {
            // `[motion] wheel <ms> <dy>`: scrolling that reaches the pane (the pointer's own).
            d.on_scroll(|e: &gpui::ScrollWheelEvent, _, _| {
                let dy = match e.delta {
                    gpui::ScrollDelta::Pixels(p) => f32::from(p.y),
                    gpui::ScrollDelta::Lines(l) => l.y * 20.,
                };
                super::multiselect::trace_frame("wheel", format_args!("{dy:.1}"));
            })
        });
        if !(trace && moving) {
            return pane.child(content).into_any_element();
        }
        // `[motion] phase <ms> <name> <ms since this render began>`: when the frame's layout,
        // prepaint and paint reach the pane and leave it, to find a slow frame's time.
        let stamp = move |name: &'static str| {
            gpui::canvas(
                move |_, _, _| super::multiselect::trace_frame("phase", format_args!("{name}-prepaint {:.1}", now.elapsed().as_secs_f64() * 1000.)),
                move |_, _, _, _| super::multiselect::trace_frame("phase", format_args!("{name}-paint {:.1}", now.elapsed().as_secs_f64() * 1000.)),
            )
            .absolute()
            .size_0()
        };
        pane.child(stamp("in")).child(content).child(stamp("out")).into_any_element()
    }

    /// MessageList mounts afresh where React builds it again (the narrow list after the
    /// reader, either layout after the other): it starts from the top.
    fn list_mount(&mut self, now: Option<bool>) {
        let before = self.layout.list_mounted.get();
        if now.is_some() && before != now && self.layout.list_seen.get() {
            self.list_state.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: px(0.) });
        }
        if now.is_some() {
            self.layout.list_seen.set(true);
        }
        self.layout.list_mounted.set(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_breakpoints_are_the_apps() {
        assert_eq!(NARROW_BREAKPOINT, 964.);
        assert!(!Viewport::starting(964.).narrow());
        assert!(Viewport::starting(963.).narrow());
    }

    #[test]
    fn the_sidebar_folds_when_the_window_is_made_740_or_narrower_but_not_when_it_starts_so() {
        // Started at 740: `viewportWidth` is 740 already, so `setViewportWidth(740)` does
        // nothing.
        let mut v = Viewport::starting(740.);
        assert!(!v.resized(740.));
        // Made narrower, or made 740 from wider: folds.
        assert!(v.resized(739.));
        let mut v = Viewport::starting(1280.);
        assert!(!v.resized(963.));
        assert!(!v.resized(741.));
        assert!(v.resized(740.));
        assert!(v.resized(600.));
        // Wider again: nothing unfolds it.
        assert!(!v.resized(1280.));
        assert_eq!(v.width, 1280.);
    }

    #[test]
    fn the_list_keeps_room_for_the_reader() {
        // 1280 - 220: plenty of room, the list keeps its 368px.
        assert_eq!(wide_list_width(368., 1060.), 368.);
        // 1000 - 220 = 780: the reader's 440 leave 340.
        assert_eq!(wide_list_width(368., 780.), 340.);
        // Never under 304.
        assert_eq!(wide_list_width(368., 744.), 304.);
        assert_eq!(wide_list_width(368., 500.), 304.);
        // A wider list stops where the reader's room starts.
        assert_eq!(wide_list_width(600., 1060.), 600.);
        assert_eq!(wide_list_width(700., 1060.), 620.);
    }

    #[test]
    fn container_queries() {
        assert_eq!(list_header_padding(368.), 12.);
        assert_eq!(list_header_padding(400.), 12.);
        assert_eq!(list_header_padding(401.), 14.);
        assert_eq!(list_tools_width(344., 64.), 274.);
        assert_eq!(list_tools_width(150., 64.), 112.);
        assert!(flow_button_text(216.) && !flow_button_text(215.9));
        assert_eq!(search_pill(559.), SearchPill::Icon);
        assert_eq!(search_pill(560.), SearchPill::Text);
        assert_eq!(search_pill(599.), SearchPill::Text);
        assert_eq!(search_pill(600.), SearchPill::TextAndKey);
    }

    #[test]
    fn the_search_key_is_the_platforms_primary_modifier_and_k() {
        // KeyCap.tsx: `PRIMARY_MODIFIER = usesAppleKeys ? "⌘" : "Ctrl+"`.
        assert_eq!(SEARCH_KEY, if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl+K" });
    }

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn the_list_leaves_before_the_reader_comes_in() {
        let start = Instant::now();
        let mut p = Presence::still(Pane::List);
        assert_eq!(p.sample(start, &pane_look, false), (Pane::List, Pose::SHOWN, false));
        p.want(Pane::Reader, start, pane_look, false);
        // Leaving: 160 ms to x -12 and transparent, along EASE_APPLE.
        let (pane, pose, moving) = p.sample(at(start, 80), &pane_look, false);
        assert_eq!(pane, Pane::List);
        assert!(moving);
        let e = EASE_APPLE.at(0.5);
        assert!((pose.offset - -12. * e).abs() < 1e-4 && (pose.opacity - (1. - e)).abs() < 1e-4, "{pose:?}");
        // Then the reader, from x 20 over 180 ms.
        let (pane, pose, _) = p.sample(at(start, 160), &pane_look, false);
        assert_eq!((pane, pose), (Pane::Reader, Pose { opacity: 0., offset: 20. }));
        let (_, pose, _) = p.sample(at(start, 250), &pane_look, false);
        let e = EASE_APPLE.at(90. / 180.);
        assert!((pose.offset - 20. * (1. - e)).abs() < 1e-3 && (pose.opacity - e).abs() < 1e-4, "{pose:?}");
        assert_eq!(p.sample(at(start, 340), &pane_look, false), (Pane::Reader, Pose::SHOWN, false));
    }

    #[test]
    fn the_reader_starts_coming_in_on_the_frame_after_the_one_it_is_mounted_in() {
        let start = Instant::now();
        let mut p = Presence::still(Pane::List);
        p.want(Pane::Reader, start, pane_look, false);
        p.frame(start, pane_look);
        p.frame(at(start, 100), pane_look);
        assert_eq!(p.sample(at(start, 100), &pane_look, false).0, Pane::List);
        // The frame that mounts the reader (at 170 ms) takes 80 ms to draw: it shows the
        // reader at x 20, transparent, and the entry runs from the next frame (250 ms).
        p.frame(at(start, 170), pane_look);
        assert_eq!(p.sample(at(start, 170), &pane_look, false), (Pane::Reader, Pose { opacity: 0., offset: 20. }, true));
        p.frame(at(start, 250), pane_look);
        assert_eq!(p.sample(at(start, 250), &pane_look, false), (Pane::Reader, Pose { opacity: 0., offset: 20. }, true));
        p.frame(at(start, 340), pane_look);
        let (_, pose, _) = p.sample(at(start, 340), &pane_look, false);
        let e = EASE_APPLE.at(90. / 180.);
        assert!((pose.offset - 20. * (1. - e)).abs() < 1e-3 && (pose.opacity - e).abs() < 1e-4, "{pose:?}");
        p.frame(at(start, 430), pane_look);
        assert_eq!(p.sample(at(start, 430), &pane_look, false), (Pane::Reader, Pose::SHOWN, false));
    }

    #[test]
    fn back_runs_it_the_other_way_and_a_change_of_mind_turns_it_round() {
        let start = Instant::now();
        let mut p = Presence::still(Pane::Reader);
        p.want(Pane::List, start, pane_look, false);
        let (pane, pose, _) = p.sample(at(start, 90), &pane_look, false);
        assert_eq!(pane, Pane::Reader);
        assert!(pose.offset > 0. && pose.offset < 20.);
        // The reader is wanted again before it has gone: it comes back from where it is,
        // over its full 180 ms.
        p.want(Pane::Reader, at(start, 90), pane_look, false);
        let (pane, back, moving) = p.sample(at(start, 90), &pane_look, false);
        assert_eq!(pane, Pane::Reader);
        assert!(moving && (back.offset - pose.offset).abs() < 1e-4);
        assert_eq!(p.sample(at(start, 270), &pane_look, false), (Pane::Reader, Pose::SHOWN, false));
        assert!(p.sample(at(start, 269), &pane_look, false).2);
    }

    #[test]
    fn reduce_motion_moves_nothing_and_still_fades() {
        let start = Instant::now();
        let mut p = Presence::still(Pane::List);
        p.want(Pane::Reader, start, pane_look, true);
        let (_, pose, _) = p.sample(at(start, 40), &pane_look, true);
        assert_eq!(pose.offset, -12.);
        assert!(pose.opacity > 0. && pose.opacity < 1.);
        let (pane, pose, _) = p.sample(at(start, 200), &pane_look, true);
        assert_eq!(pane, Pane::Reader);
        assert_eq!(pose.offset, 0.);
        assert!(pose.opacity > 0. && pose.opacity < 1.);
        assert_eq!(p.sample(at(start, 340), &pane_look, true), (Pane::Reader, Pose::SHOWN, false));
    }
}
