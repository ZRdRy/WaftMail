//! `.waftmail-scroll` scrollbars (index.css L349-376): a 10px gutter that is always shown while
//! the pane overflows, with a 4px rounded thumb (6px and darker on hover), at least 32px tall.
//! The thumb is dragged with the pointer, and a press in the gutter beside it pages, as a
//! browser's scrollbar does (#126).

use std::cell::RefCell;
use std::panic::Location;

use gpui::{
    canvas, deferred, div, point, prelude::*, px, App, CursorStyle, DispatchPhase, Div, Hitbox, HitboxBehavior, ListState, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle, Window, WindowId,
};

use crate::theme::Theme;

pub const GUTTER: f32 = 10.;

/// How far left of the gutter a press still counts for the list's bar: the divider beside the
/// reader lies over the gutter's last 4px (app/columns.rs `render_divider`).
const LIST_REACH: f32 = 4.;

/// How much of the pane a press beside the thumb moves (WebKit's `kFractionToStepWhenPaging`).
const PAGE: f32 = 0.875;

pub enum Source<'a> {
    List(&'a ListState),
    Div(&'a ScrollHandle),
    /// A pane whose content height is known before layout (rows of fixed heights), so the
    /// gutter and thumb are right in the first frame: the viewport, the content height, how
    /// far it is scrolled, and what scrolls it.
    Known { viewport: f32, content: f32, offset: f32, scroll: &'a ScrollHandle },
}

/// What a thumb scrolls, kept by its listeners and while it is dragged.
#[derive(Clone)]
enum Pane {
    List(ListState),
    Div(ScrollHandle),
}

impl Pane {
    fn metrics(&self) -> Option<Metrics> {
        match self {
            Pane::List(state) => metrics(&Source::List(state)),
            Pane::Div(handle) => metrics(&Source::Div(handle)),
        }
    }

    fn scroll_to(&self, offset: f32) {
        match self {
            Pane::List(state) => state.set_offset_from_scrollbar(point(px(0.), px(-offset))),
            Pane::Div(handle) => handle.set_offset(point(handle.offset().x, px(-offset))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Metrics {
    viewport: f32,
    content: f32,
    offset: f32,
}

impl Metrics {
    fn thumb(&self) -> f32 {
        (self.viewport * self.viewport / self.content).max(32.).min(self.viewport)
    }

    fn travel(&self) -> f32 {
        self.viewport - self.thumb()
    }

    /// Where the thumb begins in its track.
    fn top(&self) -> f32 {
        self.offset.clamp(0., self.content - self.viewport) / (self.content - self.viewport) * self.travel()
    }

    /// How far the pane is scrolled with the thumb beginning at `top`.
    fn offset_at(&self, top: f32) -> f32 {
        let travel = self.travel();
        if travel <= 0. {
            return self.offset;
        }
        top.clamp(0., travel) / travel * (self.content - self.viewport)
    }

    /// Where a press beside the thumb scrolls to: most of a pane towards it.
    fn paged(&self, towards: f32) -> f32 {
        let step = if towards < self.top() { -PAGE } else { PAGE } * self.viewport;
        (self.offset + step).clamp(0., self.content - self.viewport)
    }
}

fn metrics(source: &Source) -> Option<Metrics> {
    let (viewport, max, offset) = match source {
        Source::List(state) => {
            let bounds = state.viewport_bounds();
            (
                f32::from(bounds.size.height),
                f32::from(state.max_offset_for_scrollbar().y),
                -f32::from(state.scroll_px_offset_for_scrollbar().y),
            )
        }
        Source::Div(handle) => {
            let bounds = handle.bounds();
            (f32::from(bounds.size.height), f32::from(handle.max_offset().y), -f32::from(handle.offset().y))
        }
        Source::Known { viewport, content, offset, .. } => (*viewport, content - viewport, *offset),
    };
    (viewport > 0. && max > 0.5).then_some(Metrics { viewport, content: viewport + max, offset: offset.clamp(0., max) })
}

/// Whether the pane currently overflows (and so reserves the gutter).
pub fn overflows(source: &Source) -> bool {
    metrics(source).is_some()
}

/// Which bar: its window, and where in the code it is drawn (each pane has its own call).
type Bar = (WindowId, &'static Location<'static>);

/// The thumb being dragged: there is one pointer.
struct Drag {
    bar: Bar,
    pane: Pane,
    /// Where in the thumb it was taken hold of, from its top.
    grab: f32,
}

impl Drop for Drag {
    fn drop(&mut self) {
        if let Pane::List(state) = &self.pane {
            state.scrollbar_drag_ended();
        }
    }
}

thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
}

fn dragging(bar: Bar) -> bool {
    DRAG.with_borrow(|drag| drag.as_ref().is_some_and(|drag| drag.bar == bar))
}

/// Lets go of the thumb if it is `bar`'s; whether it was.
fn let_go(bar: Bar) -> bool {
    dragging(bar) && DRAG.take().is_some()
}

/// The thumb, absolutely positioned in the gutter at the right edge of its relative parent.
/// `inset_top` is where the scrolling viewport starts inside that parent.
#[track_caller]
pub fn scrollbar(t: &Theme, source: Source, inset_top: f32) -> Option<Div> {
    let m = metrics(&source)?;
    let (pane, reach) = match source {
        Source::List(state) => (Pane::List(state.clone()), LIST_REACH),
        Source::Div(handle) | Source::Known { scroll: handle, .. } => (Pane::Div(handle.clone()), 0.),
    };
    // `border: 3px solid transparent` with `background-clip: padding-box` (2px on hover): the
    // thumb's box is `thumb` tall, its colour inset on every side.
    Some(bar(t, m, pane, Location::caller(), reach, 3.).top(px(inset_top)))
}

/// The thumb of a page `content` tall in a `viewport` scrolled by `scroll`, from this frame's
/// measurements, its colour as tall as its box (Waft 设置).
#[track_caller]
pub fn page_scrollbar(t: &Theme, viewport: f32, content: f32, scroll: &ScrollHandle) -> Div {
    let offset = (-f32::from(scroll.offset().y)).clamp(0., content - viewport);
    bar(t, Metrics { viewport, content, offset }, Pane::Div(scroll.clone()), Location::caller(), 0., 0.).top_0()
}

/// `reach`: how far left of the gutter presses count. `inset`: the thumb's transparent border
/// above and below (its sides always have 3px, 2px on hover).
fn bar(t: &Theme, m: Metrics, pane: Pane, place: &'static Location<'static>, reach: f32, inset: f32) -> Div {
    let (color, hover) = (t.scroll_thumb, t.scroll_thumb_hover);
    let (thumb, top) = (m.thumb(), m.top());
    let hover_inset = (inset - 1.).max(0.);
    let held = DRAG.with_borrow(|drag| drag.as_ref().is_some_and(|drag| drag.bar.1 == place));
    let wide = move |s: gpui::StyleRefinement| {
        s.top(px(hover_inset)).left(px(2.)).w(px(6.)).h(px(thumb - 2. * hover_inset)).bg(hover)
    };
    let color_box = div()
        .absolute()
        .top(px(inset))
        .left(px(3.))
        .w(px(4.))
        .h(px(thumb - 2. * inset))
        .rounded(px(999.))
        .bg(color)
        .group_hover("scroll-thumb", wide)
        .when(held, |d| d.top(px(hover_inset)).left(px(2.)).w(px(6.)).h(px(thumb - 2. * hover_inset)).bg(hover));
    div()
        .absolute()
        .right_0()
        .w(px(GUTTER))
        .h(px(m.viewport))
        // Under the thumb, so the thumb still knows the pointer is over it.
        .child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::BlockMouseExceptScroll),
                move |bounds, hitbox, window, _| follow_pointer((window.window_handle().window_id(), place), pane, f32::from(bounds.top()), hitbox, window),
            )
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(-reach))
            .right_0(),
        )
        .child(div().id("thumb").group("scroll-thumb").absolute().top(px(top)).left_0().w(px(GUTTER)).h(px(thumb)).child(color_box))
        // While it is held, nothing else in the window lights up under the pointer.
        .when(held, |d| {
            d.child(deferred(
                canvas(
                    |_, window, _| {
                        let all = gpui::Bounds::new(point(px(0.), px(0.)), window.viewport_size());
                        window.insert_hitbox(all, HitboxBehavior::BlockMouseExceptScroll)
                    },
                    |_, _, window, _| window.set_window_cursor_style(CursorStyle::Arrow),
                )
                .absolute()
                .size_0(),
            ))
        })
}

/// This frame's listeners of the bar whose track begins at `track_top`: a press on the thumb
/// takes hold of it, one beside it pages, and the pointer then moves it from anywhere in the
/// window until the button is let go.
fn follow_pointer(bar: Bar, pane: Pane, track_top: f32, hitbox: Hitbox, window: &mut Window) {
    let view = window.current_view();
    window.on_mouse_event(move |e: &MouseDownEvent, phase, window: &mut Window, cx: &mut App| {
        if phase != DispatchPhase::Bubble || e.button != MouseButton::Left || !hitbox.is_hovered(window) {
            return;
        }
        let Some(m) = pane.metrics() else { return };
        // Neither the focus nor what lies under the bar hears of it.
        window.prevent_default();
        cx.stop_propagation();
        let (at, top) = (f32::from(e.position.y) - track_top, m.top());
        if (top..=top + m.thumb()).contains(&at) {
            // The last drag ends before the list's height is held for this one.
            drop(DRAG.take());
            if let Pane::List(state) = &pane {
                state.scrollbar_drag_started();
            }
            DRAG.set(Some(Drag { bar, pane: pane.clone(), grab: at - top }));
        } else {
            pane.scroll_to(m.paged(at));
        }
        cx.notify(view);
    });
    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _: &mut Window, cx: &mut App| {
        if phase != DispatchPhase::Capture || !dragging(bar) {
            return;
        }
        // The button let go where no release reached the window: the drag is over.
        if e.pressed_button != Some(MouseButton::Left) {
            let_go(bar);
            cx.notify(view);
            return;
        }
        cx.stop_propagation();
        DRAG.with_borrow(|drag| {
            let Some(drag) = drag else { return };
            if let Some(m) = drag.pane.metrics() {
                drag.pane.scroll_to(m.offset_at(f32::from(e.position.y) - track_top - drag.grab));
            }
        });
        cx.notify(view);
    });
    window.on_mouse_event(move |e: &MouseUpEvent, phase, _: &mut Window, cx: &mut App| {
        if phase == DispatchPhase::Capture && e.button == MouseButton::Left && let_go(bar) {
            cx.notify(view);
        }
    });
}

pub fn gutter_px(source: &Source) -> Pixels {
    px(if overflows(source) { GUTTER } else { 0. })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thumb_and_the_pane_move_together() {
        let m = Metrics { viewport: 400., content: 2000., offset: 0. };
        assert_eq!((m.thumb(), m.travel(), m.top()), (80., 320., 0.));
        // Halfway down its track is halfway through the content, and back again.
        assert_eq!(m.offset_at(160.), 800.);
        assert_eq!(Metrics { offset: 800., ..m }.top(), 160.);
        // Dragged past either end it stays there.
        assert_eq!((m.offset_at(-50.), m.offset_at(900.)), (0., 1600.));
    }

    #[test]
    fn a_very_long_pane_keeps_a_thumb_to_hold_and_reaches_its_end() {
        let m = Metrics { viewport: 400., content: 400_000., offset: 0. };
        assert_eq!(m.thumb(), 32.);
        assert_eq!(m.offset_at(m.travel()), 399_600.);
        assert_eq!(Metrics { offset: 399_600., ..m }.top(), m.travel());
        // A pane as low as the smallest thumb has nowhere to drag it.
        let low = Metrics { viewport: 30., content: 60., offset: 12. };
        assert_eq!((low.travel(), low.offset_at(5.)), (0., 12.));
    }

    #[test]
    fn a_press_beside_the_thumb_pages_towards_it() {
        let m = Metrics { viewport: 400., content: 2000., offset: 800. };
        assert_eq!((m.paged(10.), m.paged(390.)), (450., 1150.));
        assert_eq!(Metrics { offset: 100., ..m }.paged(0.), 0.);
        assert_eq!(Metrics { offset: 1500., ..m }.paged(399.), 1600.);
    }
}
