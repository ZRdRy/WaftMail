//! Fractional sizes for the compose window. Even with CSS text boxes on, GPUI rounds every
//! length it is given (padding, margins, widths, heights) to a device pixel before layout, and
//! a text element's width up to a whole pixel; only measured sizes keep WebKit's 1/64px layout
//! units. The WebKit window has 18.75px inputs, a 1.625px baseline offset and chips as wide as
//! their text, so these helpers measure those sizes instead of stating them.

use gpui::{
    div, prelude::*, px, size, App, Bounds, ElementId, FontWeight, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    SharedString, Style, Window,
};

/// An empty box of an exact size.
pub(crate) struct ExactBox {
    width: f32,
    height: f32,
}

pub(crate) fn exact_box(width: f32, height: f32) -> ExactBox {
    ExactBox { width, height }
}

impl Element for ExactBox {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, _: &mut App) -> (LayoutId, ()) {
        let (w, h) = (self.width, self.height);
        let mut style = Style::default();
        style.flex_shrink = 0.;
        (window.request_measured_layout(style, move |_, _, _, _| size(px(w), px(h))), ())
    }

    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut Window, _: &mut App) {}

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), _: &mut (), _: &mut Window, _: &mut App) {}
}

/// The shaped width of one line of interface text.
pub(crate) fn text_width(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    let mut font = gpui::font(".SystemUIFont");
    font.weight = weight;
    let run = gpui::TextRun {
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
        letter_spacing: Default::default(),
    };
    f32::from(window.text_system().shape_line(text.to_owned().into(), px(size), &[run], None).width)
}

/// A line of text in a box of its exact width: the text sits in a zero-width box (drawn past
/// it) above an [`ExactBox`] that gives the column its width.
pub(super) fn exact_text(window: &Window, text: impl Into<SharedString>, size: f32, weight: FontWeight) -> gpui::Div {
    let text = text.into();
    let width = text_width(window, &text, size, weight);
    div()
        .flex_none()
        .flex()
        .flex_col()
        .child(div().w(px(0.)).whitespace_nowrap().child(text))
        .child(exact_box(width, 0.))
}

/// Text that is as wide as it measures but shrinks with an ellipsis when its row is narrower
/// (a recipient chip's address, `truncate`).
pub(super) fn exact_truncated(window: &Window, text: impl Into<SharedString>, size: f32, line_height: f32) -> gpui::Div {
    let text = text.into();
    let width = text_width(window, &text, size, FontWeight::NORMAL);
    div()
        .relative()
        .min_w_0()
        .overflow_hidden()
        .child(exact_box(width, line_height))
        .child(div().absolute().top_0().left_0().right_0().truncate().child(text))
}

/// A vertical gap of an exact height.
pub(super) fn exact_gap(height: f32) -> ExactBox {
    exact_box(0., height)
}
