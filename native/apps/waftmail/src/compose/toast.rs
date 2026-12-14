//! The compose window's toasts: its own sonner `<Toaster>` (ComposeWindowRoot), with the
//! options and look of the main window's (bottom-right, rich colours, a close button, 12px
//! corners, 12.5px text; see `app/toast.rs`). Compose toasts carry no actions. Simplified:
//! the newest toast in front and up to two behind it, shrunk 5% each and raised 14px; hovering
//! the stack spreads it out 14px apart, with the main window's transition. Without the enter and
//! leave animations. Their timers stop as sonner's do, while
//! the pointer is over the stack or down on it, or the window isn't shown, and go on with the
//! time they had left (`expanded`, `interacting`, `visibilitychange`).

use std::time::{Duration, Instant};

use crate::deadline::Countdown;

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
    timer: Countdown,
}

#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
    next_id: u64,
    /// The window is not shown (`document.hidden`).
    hidden: bool,
    /// The pointer is over the stack (`expanded`).
    hovered: bool,
    /// When `hovered` last changed, for the spread-out transition.
    hover_changed: Option<Instant>,
    /// The pointer went down on the stack and hasn't come up on it again (`interacting`).
    pressed: bool,
}

impl Toasts {
    /// With the last toast gone the stack's area goes too, and with it any word of the
    /// pointer leaving; the next toast starts counting (sonner's `expanded` is reset when one
    /// toast or none is left).
    fn forget_pointer_if_empty(&mut self) {
        if self.list.is_empty() {
            self.hovered = false;
            self.pressed = false;
        }
    }

    /// Whether the timers are stopped.
    fn paused(&self) -> bool {
        self.hidden || self.hovered || self.pressed
    }

    /// None yet, counting down only if `window` is shown.
    pub(super) fn shown_in(window: &Window) -> Toasts {
        Toasts { hidden: !window.is_visible(), ..Toasts::default() }
    }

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
        let timer = Countdown::new(LIFETIME, Instant::now(), self.toasts.paused());
        self.toasts.list.push(Toast { id, kind, title, timer });
        if let Some(due) = timer.due() {
            self.check_toasts_at(due, cx);
        }
        cx.notify();
    }

    /// Drops the toasts whose time is up once `due` has passed.
    fn check_toasts_at(&mut self, due: Instant, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            // Not before the deadline (a timer can go off early on Windows): the toast would
            // be kept, and nothing would look again.
            crate::deadline::until(cx.background_executor(), due).await;
            let _ = this.update(cx, |view, cx| {
                let now = Instant::now();
                view.toasts.list.retain(|t| !t.timer.is_up(now));
                view.toasts.forget_pointer_if_empty();
                cx.notify();
            });
        })
        .detach();
    }

    /// The window shown or hidden (`visibilitychange`).
    pub(super) fn set_toasts_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        self.set_toasts_paused_by(|toasts| toasts.hidden = hidden, cx);
    }

    /// The pointer over the stack or off it; sonner's `onMouseLeave` keeps it expanded while
    /// the pointer is down.
    fn set_toasts_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if (hovered || !self.toasts.pressed) && self.toasts.hovered != hovered {
            self.toasts.hover_changed = Some(Instant::now());
            self.set_toasts_paused_by(|toasts| toasts.hovered = hovered, cx);
            cx.notify();
        }
    }

    /// The pointer down on the stack (`pointerdown`) or up on it again (`pointerup`).
    fn set_toasts_pressed(&mut self, pressed: bool, cx: &mut Context<Self>) {
        self.set_toasts_paused_by(|toasts| toasts.pressed = pressed, cx);
    }

    /// The timers stopped as a pause begins and started for what they had left as it ends.
    fn set_toasts_paused_by(&mut self, change: impl FnOnce(&mut Toasts), cx: &mut Context<Self>) {
        let was = self.toasts.paused();
        change(&mut self.toasts);
        let paused = self.toasts.paused();
        if paused == was {
            return;
        }
        let now = Instant::now();
        for t in &mut self.toasts.list {
            if paused {
                t.timer.pause(now);
            } else {
                t.timer.resume(now);
            }
        }
        if let Some(due) = self.toasts.list.iter().filter_map(|t| t.timer.due()).min() {
            self.check_toasts_at(due, cx);
        }
    }

    fn close_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        self.toasts.list.retain(|t| t.id != id);
        self.toasts.forget_pointer_if_empty();
        cx.notify();
    }

    pub(super) fn render_toasts(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.toasts.list.is_empty() {
            return None;
        }
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let height = 2. * PADDING + 2. + 18.75;
        // How spread out the stack is: 0 collapsed, 1 hovered (app/toast.rs).
        let spread = {
            use crate::app::toast::{ease, progress, TRANSITION};
            let p = self.toasts.hover_changed.map_or(1., |c| ease(progress(c, Instant::now(), TRANSITION)));
            if self.toasts.hovered { p } else { 1. - p }
        };
        if spread > 0. && spread < 1. {
            window.request_animation_frame();
        }
        let mut layers = Vec::new();
        for (rank, toast) in self.toasts.list.iter().rev().take(3).enumerate() {
            let scale = 1. - 0.05 * rank as f32 * (1. - spread);
            let (w, h) = (WIDTH * scale, height * scale);
            let x = vw - OFFSET - WIDTH + (WIDTH - w) / 2.;
            // Collapsed, 14px up per toast in front; spread, a whole toast and 14px.
            let lift = GAP * rank as f32 * (1. - spread) + (height + GAP) * rank as f32 * spread;
            let center = vh - OFFSET - height / 2. - lift;
            let content_opacity = if rank == 0 { 1. } else { spread };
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
                    .when(content_opacity > 0., |d| {
                        d.child(
                            div()
                                .size_full()
                                .opacity(content_opacity)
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
            if content_opacity > 0. {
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
                        .opacity(content_opacity)
                        .child(icon("toast-close", 12., text))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |view, _, _, cx| view.close_toast(id, cx))),
                );
            }
            layers.push(card);
        }
        layers.reverse();
        // The area the stack covers, for the pointer: the front toast and the edges of the two
        // behind it. Not occluding, so the toasts under it still take their clicks.
        let behind = self.toasts.list.len().min(3).saturating_sub(1) as f32;
        let span = if self.toasts.hovered { height + (height + GAP) * behind } else { height + GAP * behind };
        let area = div()
            .id("compose-toaster")
            .absolute()
            .left(px(vw - OFFSET - WIDTH))
            .top(px(vh - OFFSET - span))
            .w(px(WIDTH))
            .h(px(span))
            .on_hover(cx.listener(|view, hovered: &bool, _, cx| view.set_toasts_hovered(*hovered, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|view, _, _, cx| view.set_toasts_pressed(true, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|view, _, _, cx| view.set_toasts_pressed(false, cx)));
        Some(gpui::deferred(div().absolute().size_full().children(layers).child(area)).with_priority(3))
    }
}
