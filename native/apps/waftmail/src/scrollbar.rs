//! `.waftmail-scroll` scrollbars (index.css L349-376): a 10px gutter that is always shown while
//! the pane overflows, with a 4px rounded thumb (6px and darker on hover), at least 32px tall.

use gpui::{div, prelude::*, px, Div, ListState, Pixels, ScrollHandle};

use crate::theme::Theme;

pub const GUTTER: f32 = 10.;

pub enum Source<'a> {
    List(&'a ListState),
    Div(&'a ScrollHandle),
    /// A pane whose content height is known before layout (rows of fixed heights), so the
    /// gutter and thumb are right in the first frame: the viewport, the content height, and
    /// how far it is scrolled.
    Known { viewport: f32, content: f32, offset: f32 },
}

struct Metrics {
    viewport: f32,
    content: f32,
    offset: f32,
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
        Source::Known { viewport, content, offset } => (*viewport, content - viewport, *offset),
    };
    (viewport > 0. && max > 0.5).then_some(Metrics { viewport, content: viewport + max, offset: offset.clamp(0., max) })
}

/// Whether the pane currently overflows (and so reserves the gutter).
pub fn overflows(source: &Source) -> bool {
    metrics(source).is_some()
}

/// The thumb, absolutely positioned in the gutter at the right edge of its relative parent.
/// `inset_top` is where the scrolling viewport starts inside that parent.
pub fn scrollbar(t: &Theme, source: Source, inset_top: f32) -> Option<Div> {
    let m = metrics(&source)?;
    let thumb_h = (m.viewport * m.viewport / m.content).max(32.).min(m.viewport);
    let travel = m.viewport - thumb_h;
    let top = if m.content > m.viewport { m.offset / (m.content - m.viewport) * travel } else { 0. };
    let (thumb, thumb_hover) = (t.scroll_thumb, t.scroll_thumb_hover);
    Some(
        div()
            .absolute()
            .top(px(inset_top))
            .right_0()
            .w(px(GUTTER))
            .h(px(m.viewport))
            // `border: 3px solid transparent` with `background-clip: padding-box` (2px on
            // hover): the thumb's box is `thumb_h` tall, its colour inset on every side.
            .child(
                div()
                    .id("thumb")
                    .absolute()
                    .top(px(top + 3.))
                    .left(px(3.))
                    .w(px(4.))
                    .h(px(thumb_h - 6.))
                    .rounded(px(999.))
                    .bg(thumb)
                    .hover(move |s| s.top(px(top + 2.)).left(px(2.)).w(px(6.)).h(px(thumb_h - 4.)).bg(thumb_hover)),
            ),
    )
}

pub fn gutter_px(source: &Source) -> Pixels {
    px(if overflows(source) { GUTTER } else { 0. })
}
