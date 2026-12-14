//! The columns' moving parts (App.tsx, Sidebar.tsx):
//!
//! - The divider between the list and the reader (`role="separator"`): an 8px strip over the
//!   seam (`w-2 -mx-1 z-20 cursor-ew-resize`) holding a 2×32px line, border-strong, shown under
//!   the pointer; while dragged 56px tall in the accent colour (`transition-all duration-150`).
//!   A drag sets the list's width 1:1 with the pointer, between 304px and the room the reader's
//!   440px leave, rounded to a pixel; letting go keeps it (`setListWidth`, saved in
//!   `waftmail.layout.v1`). A double click puts it back to 368px, its width easing there in
//!   200ms (`animatingReset`). Its `title` is drawn as the app's other titles are.
//! - The sidebar's width between 220px and its folded width on `SPRING_GENTLE`
//!   (`motion.aside animate={{ width }}`), from wherever it is; Reduce Motion jumps it.
//! - The 52px headers that move the window (`data-tauri-drag-region`): a press moves it, two
//!   zoom it as the title bar does; the buttons in them keep their presses.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui::{canvas, div, prelude::*, px, AnyElement, Context, CursorStyle, DispatchPhase, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Window};

use super::{WaftApp, COLLAPSED_SIDEBAR_WIDTH, DEFAULT_LIST_WIDTH, MIN_DETAIL_WIDTH, MIN_LIST_WIDTH, SIDEBAR_WIDTH};
use crate::motion::{mix_colors, Spring, Transition, Tween, EASE_APPLE, EASE_TAILWIND, SPRING_GENTLE};

/// The divider's `transition-all duration-150` (Tailwind's ease).
const DIVIDER_TWEEN: Tween = Tween { duration: Duration::from_millis(150), ease: EASE_TAILWIND };
/// `transition-[width] duration-200 ease-[cubic-bezier(0.22,1,0.36,1)]` while the width resets.
const RESET_TWEEN: Tween = Tween { duration: Duration::from_millis(200), ease: EASE_APPLE };

/// Presses that moved (or zoomed) the window from a header, for the e2e.
pub(crate) static WINDOW_DRAGS: AtomicUsize = AtomicUsize::new(0);
/// Set by the e2e, whose presses are synthetic: they are counted but don't move the window.
pub(crate) static SYNTHETIC_PRESSES: AtomicBool = AtomicBool::new(false);

/// A header's `data-tauri-drag-region`: what a press on it does where no button took it.
pub(crate) fn drag_window(e: &MouseDownEvent, window: &mut Window, _: &mut gpui::App) {
    WINDOW_DRAGS.fetch_add(1, Ordering::SeqCst);
    if SYNTHETIC_PRESSES.load(Ordering::SeqCst) {
        return;
    }
    if e.click_count >= 2 { window.titlebar_double_click() } else { window.start_window_move() }
}

/// What a press on a button in a drag region does first: it stays the button's.
pub(crate) fn keep_press(_: &MouseDownEvent, _: &mut Window, cx: &mut gpui::App) {
    cx.stop_propagation();
}

/// The divider being dragged.
#[derive(Clone, Copy, Debug)]
struct DividerDrag {
    /// `pending`: the width the list follows while dragged.
    width: f32,
    /// The press was the second of a double click.
    double: bool,
}

/// The parts of the layout that move (see the module comment).
pub(crate) struct Columns {
    hovered: Cell<bool>,
    /// The line's opacity under the pointer (0 → 1).
    shown: Cell<Transition>,
    /// From the resting line to the dragged one (0 → 1): its height and colour.
    grown: Cell<Transition>,
    drag: Cell<Option<DividerDrag>>,
    /// The list's width easing back to 368px: from, and how far along (0 → 1).
    reset: Cell<Option<(f32, Transition)>>,
    /// The sidebar's width; made at rest on the first frame.
    sidebar: Cell<Option<Spring>>,
    /// The sidebar's width this frame.
    sidebar_now: Cell<f32>,
    /// For the e2e, which can't count on drawing a frame at a given moment on a slow machine:
    /// when the sidebar last set off for another width, and when the list last began easing
    /// back (with where from, and how).
    sidebar_set_off: Cell<Option<Instant>>,
    reset_set_off: Cell<Option<(Instant, f32, Transition)>>,
}

impl Default for Columns {
    fn default() -> Self {
        Columns {
            hovered: Cell::new(false),
            shown: Cell::new(Transition::at_rest(DIVIDER_TWEEN, 0.)),
            grown: Cell::new(Transition::at_rest(DIVIDER_TWEEN, 0.)),
            drag: Cell::new(None),
            reset: Cell::new(None),
            sidebar: Cell::new(None),
            sidebar_now: Cell::new(SIDEBAR_WIDTH),
            sidebar_set_off: Cell::new(None),
            reset_set_off: Cell::new(None),
        }
    }
}

/// The list's width a drag to `x` (from the window's left) gives: `clientX - rect.left` in
/// the main area right of the sidebar, kept between 304px and the room the reader leaves.
pub(crate) fn dragged_width(x: f32, sidebar: f32, window: f32) -> f32 {
    let main = window - sidebar;
    let max = MIN_LIST_WIDTH.max(main - MIN_DETAIL_WIDTH);
    (x - sidebar).max(MIN_LIST_WIDTH).min(max).round()
}

impl Columns {
    /// The sidebar's width to draw this frame, heading for `target`; true while it moves.
    fn sample_sidebar(&self, target: f32, now: Instant) -> (f32, bool) {
        let mut spring = self.sidebar.get().unwrap_or_else(|| Spring::at_rest(SPRING_GENTLE, target));
        if spring.target() != target {
            self.sidebar_set_off.set(Some(now));
        }
        spring.retarget(target, now);
        self.sidebar.set(Some(spring));
        let (width, _, rest) = spring.sample(now);
        self.sidebar_now.set(width);
        (width, !rest)
    }

    /// When the sidebar last set off, and its width `after` that by the clock (for the e2e).
    pub(crate) fn sidebar_set_off(&self, after: std::time::Duration) -> Option<(Instant, f32)> {
        let at = self.sidebar_set_off.get()?;
        Some((at, self.sidebar.get()?.sample(at + after).0))
    }

    /// When the list last began easing back to 368px, and its width `after` that by the clock
    /// (for the e2e).
    pub(crate) fn reset_set_off(&self, after: std::time::Duration) -> Option<(Instant, f32)> {
        let (at, from, progress) = self.reset_set_off.get()?;
        Some((at, from + (DEFAULT_LIST_WIDTH - from) * progress.sample(at + after).0))
    }

    /// The last drawn width must also have reached the target. A slow frame can
    /// leave the layout on the penultimate spring sample after the clock settles.
    pub(crate) fn sidebar_still(&self) -> bool {
        self.sidebar.get().is_some_and(|s| self.sidebar_now.get() == s.target() && s.sample(Instant::now()).2)
    }

    /// The line's opacity and how far it has grown, now (for the e2e).
    pub(crate) fn line_state(&self) -> (f32, f32) {
        let now = Instant::now();
        (self.shown.get().sample(now).0, self.grown.get().sample(now).0)
    }

    /// The divider is being dragged.
    pub(crate) fn dragging(&self) -> bool {
        self.drag.get().is_some()
    }

    fn hover(&self, on: bool, now: Instant) {
        self.hovered.set(on);
        self.retarget_line(now);
    }

    /// `opacity-100` while hovered or dragged, `h-14 bg-accent` while dragged.
    fn retarget_line(&self, now: Instant) {
        let dragging = self.dragging();
        let mut shown = self.shown.get();
        shown.retarget(if dragging || self.hovered.get() { 1. } else { 0. }, now);
        self.shown.set(shown);
        let mut grown = self.grown.get();
        grown.retarget(if dragging { 1. } else { 0. }, now);
        self.grown.set(grown);
    }
}

impl WaftApp {
    /// The sidebar's width for this frame, sampled once as the frame starts (app/layout.rs
    /// `note_viewport`), with frames asked for while it moves.
    pub(super) fn note_sidebar_width(&self, window: &mut Window) {
        let target = if self.sidebar_collapsed { COLLAPSED_SIDEBAR_WIDTH } else { SIDEBAR_WIDTH };
        if self.layout.columns.sample_sidebar(target, Instant::now()).1 {
            window.request_animation_frame();
        }
    }

    /// The sidebar's width as drawn this frame.
    pub(super) fn drawn_sidebar_width(&self) -> f32 {
        self.layout.columns.sidebar_now.get()
    }

    /// The list's `width` this frame: the dragged width, the reset easing to 368px, or the
    /// stored one (`listWidth`).
    pub(super) fn list_width_now(&self) -> f32 {
        if let Some(drag) = self.layout.columns.drag.get() {
            return drag.width;
        }
        match self.layout.columns.reset.get() {
            Some((from, progress)) => {
                let (p, done) = progress.sample(Instant::now());
                if done {
                    self.layout.columns.reset.set(None);
                }
                from + (self.list_width - from) * p
            }
            None => self.list_width,
        }
    }

    /// `setListWidth`: kept, and saved when it changed.
    pub(super) fn set_list_width(&mut self, width: f32) {
        if width == self.list_width {
            return;
        }
        self.list_width = width;
        self.save_list_width();
    }

    /// `handleResetListWidth`: back to 368px, easing there.
    pub(super) fn reset_list_width(&mut self, cx: &mut Context<Self>) {
        let from = self.list_width_now();
        let mut progress = Transition::at_rest(RESET_TWEEN, 0.);
        let now = Instant::now();
        progress.animate(1., now);
        self.layout.columns.reset.set(Some((from, progress)));
        self.layout.columns.reset_set_off.set(Some((now, from, progress)));
        self.set_list_width(DEFAULT_LIST_WIDTH);
        cx.notify();
    }

    fn divider_down(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let width = self.list_width;
        self.layout.columns.drag.set(Some(DividerDrag { width, double: e.click_count >= 2 }));
        self.layout.columns.retarget_line(Instant::now());
        cx.notify();
    }

    fn divider_moved(&mut self, e: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(mut drag) = self.layout.columns.drag.get() else { return };
        // The button let go where no release reached the divider: the drag is over.
        if e.pressed_button != Some(MouseButton::Left) {
            self.divider_up(cx);
            return;
        }
        let width = dragged_width(f32::from(e.position.x), self.drawn_sidebar_width(), f32::from(window.viewport_size().width));
        if width != drag.width {
            drag.width = width;
            self.layout.columns.drag.set(Some(drag));
            cx.notify();
        }
    }

    fn divider_up(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.layout.columns.drag.take() else { return };
        self.layout.columns.retarget_line(Instant::now());
        self.set_list_width(drag.width);
        // `onDoubleClick` after the second press's release.
        if drag.double {
            self.reset_list_width(cx);
        }
        cx.notify();
    }

    /// The divider over the seam between the list (`list` wide) and the reader, drawn over
    /// both (`z-20`).
    pub(super) fn render_divider(&self, list: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let now = Instant::now();
        let columns = &self.layout.columns;
        let (shown, shown_done) = columns.shown.get().sample(now);
        let (grown, grown_done) = columns.grown.get().sample(now);
        if !shown_done || !grown_done || columns.reset.get().is_some() {
            window.request_animation_frame();
        }
        let dragging = columns.dragging();
        let me = self.me.clone();
        let line = div()
            .w(px(2.))
            .h(px(32. + 24. * grown))
            .rounded_full()
            .bg(mix_colors(t.border_strong, t.accent, grown))
            .opacity(shown);
        div()
            .id("list-divider")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(list - 4.))
            .w(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .cursor(CursorStyle::ResizeLeftRight)
            .child(line)
            .children(super::mail::probe::probe("list-divider"))
            .on_hover(cx.listener(|app, on: &bool, _, cx| {
                app.layout.columns.hover(*on, Instant::now());
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|app, e: &MouseDownEvent, _, cx| app.divider_down(e, cx)))
            // A release before the next frame (whose listeners follow the drag) ends it here.
            .on_mouse_up(MouseButton::Left, cx.listener(|app, _: &MouseUpEvent, _, cx| app.divider_up(cx)))
            // `title=…` (App.tsx): the system's tool tip.
            .map(|d| crate::app::title_tip::title(d, self.lang.t("拖拽调整列宽，双击恢复默认宽度").into(), t))
            // While dragged, the pointer anywhere in the window moves it (`window` listeners).
            .when(dragging, |d| {
                d.child(
                    canvas(
                        |_, _, _| {},
                        move |_, _, window, _| {
                            window.set_window_cursor_style(CursorStyle::ResizeLeftRight);
                            let moved = me.clone();
                            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                                if phase == DispatchPhase::Capture {
                                    let _ = moved.update(cx, |app, cx| app.divider_moved(e, window, cx));
                                }
                            });
                            let released = me.clone();
                            window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                                    let _ = released.update(cx, |app, cx| app.divider_up(cx));
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_0(),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_keeps_the_list_between_its_minimum_and_the_readers_room() {
        // 1280 wide, the sidebar 220: the list may be 304 to 620.
        assert_eq!(dragged_width(220. + 400.4, 220., 1280.), 400.);
        assert_eq!(dragged_width(220. + 100., 220., 1280.), 304.);
        assert_eq!(dragged_width(1200., 220., 1280.), 620.);
        // Too narrow for both: the list keeps its 304.
        assert_eq!(dragged_width(800., 220., 900.), 304.);
        // Folded (92 on the Mac, 64 elsewhere), the main area is wider.
        assert_eq!(dragged_width(1200., COLLAPSED_SIDEBAR_WIDTH, 1280.), 1280. - COLLAPSED_SIDEBAR_WIDTH - 440.);
    }

    #[test]
    fn a_delayed_final_frame_keeps_the_sidebar_unsettled() {
        crate::motion::with_reduced_motion(false, || {
            let columns = Columns::default();
            let now = Instant::now();
            let start = now - Duration::from_secs(2);
            columns.sample_sidebar(SIDEBAR_WIDTH, start);
            columns.sample_sidebar(COLLAPSED_SIDEBAR_WIDTH, start);
            let (_, moving) = columns.sample_sidebar(COLLAPSED_SIDEBAR_WIDTH, start + Duration::from_millis(80));
            assert!(moving && columns.sidebar.get().unwrap().sample(now).2);
            assert!(!columns.sidebar_still());
            assert_eq!(columns.sample_sidebar(COLLAPSED_SIDEBAR_WIDTH, now), (COLLAPSED_SIDEBAR_WIDTH, false));
            assert!(columns.sidebar_still());
        });
    }

    #[test]
    fn the_sidebar_springs_between_its_widths() {
        let columns = Columns::default();
        let start = Instant::now();
        // The first frame starts at rest where it is.
        assert_eq!(columns.sample_sidebar(SIDEBAR_WIDTH, start), (SIDEBAR_WIDTH, false));
        let (w, moving) = crate::motion::with_reduced_motion(false, || columns.sample_sidebar(COLLAPSED_SIDEBAR_WIDTH, start));
        assert_eq!((w, moving), (SIDEBAR_WIDTH, true));
        let mid = crate::motion::with_reduced_motion(false, || columns.sample_sidebar(COLLAPSED_SIDEBAR_WIDTH, start + Duration::from_millis(80)));
        assert!(mid.1 && mid.0 < SIDEBAR_WIDTH && mid.0 > COLLAPSED_SIDEBAR_WIDTH, "{mid:?}");
        let end = crate::motion::with_reduced_motion(false, || columns.sample_sidebar(COLLAPSED_SIDEBAR_WIDTH, start + Duration::from_secs(2)));
        assert_eq!(end, (COLLAPSED_SIDEBAR_WIDTH, false));
        // Reduce Motion: at once.
        let jumped = crate::motion::with_reduced_motion(true, || columns.sample_sidebar(SIDEBAR_WIDTH, start + Duration::from_secs(3)));
        assert_eq!(jumped, (SIDEBAR_WIDTH, false));
    }
}
