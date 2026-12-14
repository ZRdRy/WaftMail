//! The compose window's toasts: its own sonner `<Toaster>` (ComposeWindowRoot), with the
//! options and look of the main window's (bottom-right, rich colours, a close button, 12px
//! corners, 12.5px text; see `app/toast.rs`). Compose toasts carry no actions. Simplified:
//! the newest toast in front and up to two behind it, shrunk 5% each and raised 14px, without
//! the hover spread or the enter and leave animations.

use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, Context, FontWeight, MouseButton, Rgba, Window};

use super::window::ComposeWindow;
use crate::theme::{shadows, Shadow};
use crate::widgets::icon;

const WIDTH: f32 = 356.;
const OFFSET: f32 = 24.;
const GAP: f32 = 14.;
const PADDING: f32 = 16.;
const LIFETIME: Duration = Duration::from_millis(4000);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastKind {
    Error,
    Info,
    Success,
}

pub struct Toast {
    id: u64,
    kind: ToastKind,
    title: String,
    deadline: Instant,
}

#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
    next_id: u64,
}

impl Toasts {
    /// What the toasts shown say, oldest first.
    pub(super) fn titles(&self) -> Vec<String> {
        self.list.iter().map(|t| t.title.clone()).collect()
    }
}

/// CSS `hsl()`.
fn hsl(h: f32, s: f32, l: f32) -> Rgba {
    let (s, l) = (s / 100., l / 100.);
    let a = s * l.min(1. - l);
    let f = |n: f32| {
        let k = (n + h / 30.) % 12.;
        l - a * (k - 3.).min(9. - k).clamp(-1., 1.)
    };
    Rgba { r: f(0.), g: f(8.), b: f(4.), a: 1. }
}

/// Background, border and text (sonner's light rich colours).
fn colors(kind: ToastKind) -> (Rgba, Rgba, Rgba) {
    match kind {
        ToastKind::Info => (hsl(208., 100., 97.), hsl(221., 91., 93.), hsl(210., 92., 45.)),
        ToastKind::Error => (hsl(359., 100., 97.), hsl(359., 100., 94.), hsl(360., 100., 45.)),
        ToastKind::Success => (hsl(143., 85., 96.), hsl(145., 92., 87.), hsl(140., 100., 27.)),
    }
}

fn icon_name(kind: ToastKind) -> &'static str {
    match kind {
        ToastKind::Error => "toast-error",
        ToastKind::Info => "toast-info",
        ToastKind::Success => "toast-success",
    }
}

impl ComposeWindow {
    pub(super) fn toast(&mut self, kind: ToastKind, title: String, cx: &mut Context<Self>) {
        let id = self.toasts.next_id;
        self.toasts.next_id += 1;
        self.toasts.list.push(Toast { id, kind, title, deadline: Instant::now() + LIFETIME });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LIFETIME).await;
            let _ = this.update(cx, |view, cx| {
                let now = Instant::now();
                view.toasts.list.retain(|t| t.deadline > now);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn close_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.list.retain(|t| t.id != id);
        cx.notify();
    }

    pub(super) fn render_toasts(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.toasts.list.is_empty() {
            return None;
        }
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let height = 2. * PADDING + 2. + 18.75;
        let mut layers = Vec::new();
        for (rank, toast) in self.toasts.list.iter().rev().take(3).enumerate() {
            let scale = 1. - 0.05 * rank as f32;
            let (w, h) = (WIDTH * scale, height * scale);
            let x = vw - OFFSET - WIDTH + (WIDTH - w) / 2.;
            let center = vh - OFFSET - height / 2. - GAP * rank as f32;
            let y = center - h / 2.;
            let (bg, border, text) = colors(toast.kind);
            let id = toast.id;
            let shadow = [Shadow(0., 4. * scale, 12. * scale, 0., Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false)];
            let mut card = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).child(
                div()
                    .size_full()
                    .rounded(px(12. * scale))
                    .border(px(scale))
                    .border_color(border)
                    .bg(bg)
                    .shadow(shadows(&shadow))
                    .when(rank == 0, |d| {
                        d.child(
                            div()
                                .size_full()
                                .px(px(PADDING))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_color(text)
                                .child(
                                    div().w(px(16.)).h(px(16.)).ml(px(-3.)).mr(px(4.)).flex_none().relative().child(
                                        div().absolute().left(px(-1.)).top(px(-2.)).child(icon(icon_name(toast.kind), 20., text)),
                                    ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .text_size(px(12.5))
                                        .line_height(px(18.75))
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(toast.title.clone()),
                                ),
                        )
                    }),
            );
            if rank == 0 {
                card = card.child(
                    div()
                        .id(gpui::SharedString::from(format!("compose-toast-close-{id}")))
                        .absolute()
                        .left(px(-6.))
                        .top(px(-6.))
                        .w(px(20.))
                        .h(px(20.))
                        .rounded_full()
                        .border(px(1.))
                        .border_color(border)
                        .bg(bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("toast-close", 12., text))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |view, _, _, cx| view.close_toast(id, cx))),
                );
            }
            layers.push(card);
        }
        layers.reverse();
        Some(gpui::deferred(div().absolute().size_full().children(layers)).with_priority(3))
    }
}
