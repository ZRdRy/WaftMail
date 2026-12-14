//! The confirmation dialog (`MailConfirmation.tsx`): a modal card over a 35% black backdrop
//! that asks before an action such as moving conversations to Junk. The first button
//! (cancel) has the focus when it opens; Escape cancels, Enter or Space presses the focused
//! button, Tab moves between the two.

use gpui::{div, prelude::*, px, Context, FocusHandle, FontWeight, KeyDownEvent, MouseButton, Window};

use super::{MenuAction, WaftApp};
use crate::theme::{Shadow, Theme};

pub struct ConfirmState {
    pub title: String,
    pub reason: String,
    pub rows: Vec<(String, String)>,
    pub cancel: String,
    pub accept: String,
    pub on_accept: MenuAction,
    /// 0 = cancel, 1 = accept.
    pub focused: usize,
    /// The focus ring shows once the keyboard moved the focus (`:focus-visible`).
    pub keyboard: bool,
    pub focus: FocusHandle,
}

/// Tailwind `shadow-xl`.
const SHADOW_XL: [Shadow; 2] = [
    Shadow(0., 20., 25., -5., gpui::Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false),
    Shadow(0., 8., 10., -6., gpui::Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false),
];

/// Characters that reorder or hide text are shown as U+FFFD, so a reason or address can't
/// disguise itself (`displayText`).
fn display_text(value: &str) -> String {
    value
        .chars()
        .map(|c| match c as u32 {
            0x200b..=0x200f | 0x202a..=0x202e | 0x2066..=0x2069 | 0xfeff => '\u{fffd}',
            _ => c,
        })
        .collect()
}

impl WaftApp {
    pub(super) fn ask(&mut self, mut state: ConfirmState, window: &mut Window, cx: &mut Context<Self>) {
        state.focused = 0;
        window.focus(&state.focus, cx);
        self.confirm = Some(state);
        cx.notify();
    }

    fn finish_confirm(&mut self, accepted: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.confirm.take() else { return };
        window.focus(&self.focus, cx);
        if accepted {
            self.run_menu_action(state.on_accept, window, cx);
        }
        cx.notify();
    }

    fn confirm_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.confirm.as_mut() else { return };
        cx.stop_propagation();
        match event.keystroke.key.as_str() {
            "escape" => self.finish_confirm(false, window, cx),
            "enter" | "space" => {
                let accepted = state.focused == 1;
                self.finish_confirm(accepted, window, cx);
            }
            "tab" => {
                state.focused = 1 - state.focused;
                state.keyboard = true;
                cx.notify();
            }
            _ => {}
        }
    }

    pub(super) fn render_confirm(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let state = self.confirm.as_ref()?;
        let t = self.theme();
        let width = (f32::from(window.viewport_size().width) * 0.92).min(420.);
        let button = |ix: usize, label: &str, primary: bool| {
            let ring = state.keyboard && state.focused == ix;
            div()
                .id(if primary { "confirm-accept" } else { "confirm-cancel" })
                // A <button> centres its label: the borderless accept is stretched to the
                // bordered cancel's height, and its label sits 1px lower than its padding says.
                .flex()
                .items_center()
                .rounded(px(8.))
                .px(px(12.))
                .py(px(6.))
                .when(!primary, |d| d.border_1().border_color(t.border))
                .when(primary, |d| d.bg(t.wash))
                .when(ring, |d| d.border_2().border_color(t.accent))
                .child(label.to_owned())
                .on_click(cx.listener(move |app, _, window, cx| app.finish_confirm(primary, window, cx)))
        };
        Some(
            gpui::deferred(
                div()
                    .id("confirm-layer")
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::rgba(0x00000059))
                    .occlude()
                    .key_context("Confirm")
                    .track_focus(&state.focus)
                    .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.confirm_key_down(e, window, cx)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .w(px(width))
                            .rounded(px(16.))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface_elevated)
                            .p(px(20.))
                            .text_color(t.ink)
                            .shadow(crate::theme::shadows(&SHADOW_XL))
                            .child(div().text_size(px(16.)).line_height(px(24.)).font_weight(FontWeight::SEMIBOLD).child(state.title.clone()))
                            .child(
                                div()
                                    .mt(px(8.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .text_color(t.ink_2)
                                    .child(display_text(&state.reason)),
                            )
                            .child(
                                div()
                                    .my(px(16.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .rounded(px(8.))
                                    .bg(t.wash)
                                    .p(px(12.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .children(state.rows.iter().map(|(label, value)| {
                                        div()
                                            .child(div().text_size(px(12.)).line_height(px(16.)).text_color(t.ink_3).child(label.clone()))
                                            .child(div().break_all().child(display_text(value)))
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .justify_end()
                                    .gap(px(8.))
                                    .text_size(px(14.))
                                    .line_height(px(20.))
                                    .child(button(0, &state.cancel, false))
                                    .child(button(1, &state.accept, true)),
                            ),
                    ),
            )
            .with_priority(4),
        )
    }
}

#[allow(dead_code)]
fn _theme_is_used(_: &Theme) {}
