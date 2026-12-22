//! Toasts, as the app shows them: sonner 2.0.8 with App.tsx's options (bottom-right, rich
//! colours, a close button, 12px corners, 12.5px text). Sonner's own theme is its default,
//! light, in both app themes, so toasts stay light in dark mode as they do in the app.
//!
//! Geometry and colours are sonner's stylesheet (`node_modules/sonner/dist/styles.css`),
//! checked against the app rendered by WebKit (`ui-reference` demos "toast" and "toasts"):
//! 356px wide, 24px from the window's right and bottom edges, 16px padding and a 1px border;
//! the newest toast in front, up to two behind it shrunk by 5% each and raised 14px, with
//! their content hidden; hovering the stack spreads it out 14px apart. Each toast leaves
//! after 4 s, paused while the pointer is over the stack or down on it, or the window is hidden
//! (sonner's `expanded`, `interacting` and `visibilitychange`; the time left is kept, `crate::deadline::Countdown`).

use std::time::{Duration, Instant};

use crate::deadline::Countdown;

use gpui::{div, prelude::*, px, Context, FontWeight, MouseButton, Rgba, Window};

use super::{MenuAction, WaftApp};
use crate::theme::{shadows, Shadow};
use crate::widgets::icon;

const WIDTH: f32 = 356.;
/// Sonner's `[data-sonner-toast] { overflow-wrap: anywhere }`.
const SONNER_WRAP: gpui::WrapOptions = gpui::WrapOptions {
    word_break: gpui::WordBreak::Normal,
    overflow_wrap: gpui::OverflowWrap::Anywhere,
    break_spaces: false,
};
const OFFSET: f32 = 24.;
const GAP: f32 = 14.;
const VISIBLE: usize = 3;
const LIFETIME: Duration = Duration::from_millis(4000);
pub(crate) const TRANSITION: Duration = Duration::from_millis(400);
const UNMOUNT: Duration = Duration::from_millis(200);
const TITLE_SIZE: f32 = 12.5;
const TITLE_LINE: f32 = 18.75;
const PADDING: f32 = 16.;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastKind {
    Normal,
    Success,
    Error,
    Info,
    Warning,
    /// `toast.loading(title)`: the normal colours with sonner's spinner in the icon's place.
    Loading,
}

pub struct Toast {
    id: u64,
    kind: ToastKind,
    title: String,
    /// `description`: a second line under the title (regular weight, line height 1.4).
    description: Option<String>,
    action: Option<(String, MenuAction)>,
    born: Instant,
    timer: Countdown,
    closing: Option<Instant>,
    /// Sonner's `id`: a toast given one is updated in place (the 撤销发送 countdown).
    key: Option<String>,
}

#[derive(Default)]
pub struct Toaster {
    /// Oldest first; the last one is in front.
    toasts: Vec<Toast>,
    next_id: u64,
    hovered: bool,
    /// The window is not shown (minimised, hidden, or on macOS fully covered): the page's
    /// `document.hidden`, which pauses sonner's timers.
    pub(super) hidden: bool,
    /// The pointer went down on the stack and hasn't come up on it again (sonner's
    /// `interacting`, set by `pointerdown` on the list and cleared only by a `pointerup` on it).
    pressed: bool,
    /// When `hovered` last changed, for the spread-out transition.
    hover_changed: Option<Instant>,
    /// The spinner held at this many seconds into its animation (the "toast-loading" demo,
    /// as the reference is captured), instead of running.
    pub(super) spinner_at: Option<f32>,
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

/// Background, border and text of a toast (`--{type}-bg/-border/-text`, light theme).
fn colors(kind: ToastKind) -> (Rgba, Rgba, Rgba) {
    match kind {
        ToastKind::Normal | ToastKind::Loading => (hsl(0., 0., 100.), hsl(0., 0., 93.), hsl(0., 0., 9.)),
        ToastKind::Success => (hsl(143., 85., 96.), hsl(145., 92., 87.), hsl(140., 100., 27.)),
        ToastKind::Info => (hsl(208., 100., 97.), hsl(221., 91., 93.), hsl(210., 92., 45.)),
        ToastKind::Warning => (hsl(49., 100., 97.), hsl(49., 91., 84.), hsl(31., 92., 45.)),
        ToastKind::Error => (hsl(359., 100., 97.), hsl(359., 100., 94.), hsl(360., 100., 45.)),
    }
}

fn icon_name(kind: ToastKind) -> Option<&'static str> {
    match kind {
        ToastKind::Normal | ToastKind::Loading => None,
        ToastKind::Success => Some("toast-success"),
        ToastKind::Error => Some("toast-error"),
        ToastKind::Info => Some("toast-info"),
        ToastKind::Warning => Some("toast-warning"),
    }
}

/// Sonner's loading spinner (`.sonner-loading-wrapper`, `.sonner-spinner`, `.sonner-loading-bar`)
/// in the 16px icon box, `t` seconds into its animation: twelve bars 24% × 8% of 16px with
/// round ends, the n-th turned 30°·(n − 1) and moved out 146% of its width from a centre 0.32px
/// right of and 0.016px below the box's (the spinner sits at 50% 50%, each bar at −10% −3.9%);
/// `--gray11`, fading from 1 to 0.15 over 1.2 s (`sonner-spin`), the n-th starting
/// (1.3 − 0.1n) s in.
fn spinner(t: f32) -> gpui::AnyElement {
    spinner_canvas(t)
}

/// The n-th bar's opacity (1 to 12) `t` seconds into `sonner-spin`: bar n is delayed
/// −1.3 + 0.1n s and fades from 1 to 0.15 over each 1.2 s turn.
fn spinner_opacity(n: usize, t: f32) -> f32 {
    // In whole microseconds, so a bar exactly at the start of its turn (bar 4 at 0.3 s) is at
    // the start (opaque), not 1.2 s along it as floating-point seconds would round it.
    let us = (f64::from(t) * 1e6).round() as i64 + 1_300_000 - 100_000 * n as i64;
    let phase = us.rem_euclid(1_200_000) as f32 / 1_200_000.;
    1. - 0.85 * phase
}

fn spinner_canvas(t: f32) -> gpui::AnyElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let gray = hsl(0., 0., 43.5);
            let (len, thick) = (0.24 * 16., 0.08 * 16.);
            let centre = bounds.origin + gpui::point(px(8. + 0.32), px(8. + 0.016));
            for n in 1..=12 {
                // sonner's reduced-motion rule stops `sonner-spin`: every bar opaque.
                let opacity = if crate::motion::reduced_motion() { 1. } else { spinner_opacity(n, t) };
                let angle = (30. * (n - 1) as f32).to_radians();
                let (cos, sin) = (angle.cos(), angle.sin());
                let along = 1.46 * len;
                // The bar's outline: two half circles joined, along its own direction.
                let r = thick / 2.;
                let half = len / 2. - r;
                let mut points = Vec::with_capacity(20);
                for (end, from) in [(half, -90f32), (-half, 90.)] {
                    for k in 0..=8 {
                        let a = (from + 22.5 * k as f32).to_radians();
                        let (x, y) = (along + end + r * a.cos(), r * a.sin());
                        points.push(centre + gpui::point(px(x * cos - y * sin), px(x * sin + y * cos)));
                    }
                }
                let mut path = gpui::PathBuilder::fill();
                path.add_polygon(&points, true);
                if let Ok(path) = path.build() {
                    window.paint_path(path, Rgba { a: opacity, ..gray });
                }
            }
        },
    )
    .size_full()
    .into_any_element()
}

/// CSS `ease`: cubic-bezier(0.25, 0.1, 0.25, 1).
pub(crate) fn ease(t: f32) -> f32 {
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    // Solve x(u) = t for the curve's parameter, then return y(u).
    let (x1, y1, x2, y2) = (0.25f32, 0.1f32, 0.25f32, 1.0f32);
    let bez = |u: f32, a: f32, b: f32| 3. * a * u * (1. - u).powi(2) + 3. * b * u.powi(2) * (1. - u) + u.powi(3);
    let (mut lo, mut hi) = (0f32, 1f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.;
        if bez(mid, x1, x2) < t { lo = mid } else { hi = mid }
    }
    bez((lo + hi) / 2., y1, y2)
}

pub(crate) fn progress(since: Instant, now: Instant, length: Duration) -> f32 {
    // sonner's `prefers-reduced-motion` rule: `transition: none` on the toasts.
    if crate::motion::reduced_motion() {
        return 1.;
    }
    (now.saturating_duration_since(since).as_secs_f32() / length.as_secs_f32()).min(1.)
}

impl Toaster {
    /// Sonner's `expanded || interacting || isDocumentHidden`.
    fn paused(&self) -> bool {
        self.hovered || self.hidden || self.pressed
    }
}

impl WaftApp {
    /// `toast.success(title, { action })` and the like.
    pub(super) fn toast(&mut self, kind: ToastKind, title: String, action: Option<(String, MenuAction)>, cx: &mut Context<Self>) {
        let now = Instant::now();
        let id = self.toaster.next_id;
        self.toaster.next_id += 1;
        let timer = Countdown::new(LIFETIME, now, self.toaster.paused());
        self.toaster.toasts.push(Toast { id, kind, title, description: None, action, born: now, timer, closing: None, key: None });
        self.schedule_toast_check(LIFETIME, cx);
        cx.notify();
    }

    /// A toast with its own `duration` (已舍弃草稿 stays 8 seconds).
    pub(super) fn toast_for(&mut self, kind: ToastKind, title: String, action: Option<(String, MenuAction)>, lifetime: Duration, cx: &mut Context<Self>) {
        let now = Instant::now();
        let id = self.toaster.next_id;
        self.toaster.next_id += 1;
        self.toaster.toasts.push(Toast { id, kind, title, description: None, action, born: now, timer: Countdown::new(lifetime, now, self.toaster.paused()), closing: None, key: None });
        self.schedule_toast_check(lifetime, cx);
        cx.notify();
    }

    /// `toast(title, { id: key, duration: Infinity, action })`: stays until closed or
    /// dismissed; while one is shown under `key`, it takes the new title and button in place.
    pub(super) fn toast_keyed(&mut self, key: &str, kind: ToastKind, title: String, action: Option<(String, MenuAction)>, cx: &mut Context<Self>) {
        if let Some(t) = self.toaster.toasts.iter_mut().find(|t| t.key.as_deref() == Some(key) && t.closing.is_none()) {
            t.kind = kind;
            t.title = title;
            t.action = action;
            cx.notify();
            return;
        }
        let now = Instant::now();
        let id = self.toaster.next_id;
        self.toaster.next_id += 1;
        // `Infinity`: far enough away never to come.
        let timer = Countdown::new(Duration::from_secs(60 * 60 * 24 * 365), now, self.toaster.paused());
        self.toaster.toasts.push(Toast { id, kind, title, description: None, action, born: now, timer, closing: None, key: Some(key.to_owned()) });
        cx.notify();
    }

    /// `toast.success(title, { id: key })` after `toast.loading(…, { id: key })`: the toast shown
    /// under `key` takes the new kind and title in place and leaves after the usual time (a new
    /// toast when none is shown).
    pub(super) fn settle_toast(&mut self, key: &str, kind: ToastKind, title: String, cx: &mut Context<Self>) {
        let paused = self.toaster.paused();
        let Some(t) = self.toaster.toasts.iter_mut().find(|t| t.key.as_deref() == Some(key) && t.closing.is_none()) else {
            return self.toast(kind, title, None, cx);
        };
        t.kind = kind;
        t.title = title;
        t.action = None;
        t.key = None;
        t.timer = Countdown::new(LIFETIME, Instant::now(), paused);
        self.schedule_toast_check(LIFETIME, cx);
        cx.notify();
    }

    /// `toast.success(title, { id: key, description, action })` and the like: the toast shown
    /// under `key` (a `toast.loading`) takes the new kind, title, description and button in place
    /// and leaves after the usual time; a new toast when none is shown or `key` is `None`.
    pub(super) fn settle_toast_with(
        &mut self,
        key: Option<&str>,
        kind: ToastKind,
        title: String,
        description: Option<String>,
        action: Option<(String, MenuAction)>,
        cx: &mut Context<Self>,
    ) {
        let shown = key.and_then(|key| self.toaster.toasts.iter().position(|t| t.key.as_deref() == Some(key) && t.closing.is_none()));
        let at = match shown {
            Some(at) => at,
            None => {
                self.toast(kind, String::new(), None, cx);
                self.toaster.toasts.len() - 1
            }
        };
        let paused = self.toaster.paused();
        let t = &mut self.toaster.toasts[at];
        t.kind = kind;
        t.title = title;
        t.description = description.filter(|d| !d.is_empty());
        t.action = action;
        t.key = None;
        t.timer = Countdown::new(LIFETIME, Instant::now(), paused);
        self.schedule_toast_check(LIFETIME, cx);
        cx.notify();
    }

    /// `toast.dismiss(key)`.
    pub(super) fn dismiss_toast(&mut self, key: &str, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.toaster.toasts.iter().filter(|t| t.key.as_deref() == Some(key)).map(|t| t.id).collect();
        for id in ids {
            self.close_toast(id, cx);
        }
    }

    /// Whether a toast is shown under `key` (not closed or closing).
    pub(super) fn toast_shown(&self, key: &str) -> bool {
        self.toaster.toasts.iter().any(|t| t.key.as_deref() == Some(key) && t.closing.is_none())
    }

    /// Whether a toast shows a task in progress (`toast.loading`), which keeps the hidden
    /// main window from being let go (releasedView.ts `pageIsWorking`).
    pub(super) fn toast_working(&self) -> bool {
        self.toaster.toasts.iter().any(|t| t.kind == ToastKind::Loading && t.closing.is_none())
    }

    /// The titles of the toasts shown, oldest first (for the end-to-end runs).
    pub(super) fn toast_titles(&self) -> Vec<String> {
        self.toaster.toasts.iter().filter(|t| t.closing.is_none()).map(|t| t.title.clone()).collect()
    }

    /// Observe the actual creation and dismissal of one success toast in a window test.
    pub(super) fn success_toast_times(&self, title: &str) -> Option<(u64, Instant, Option<Instant>)> {
        self.toaster
            .toasts
            .iter()
            .rev()
            .find(|t| t.kind == ToastKind::Success && t.title == title)
            .map(|t| (t.id, t.born, t.closing))
    }

    /// For the end-to-end runs' failure messages: whether the pointer holds the stack, and how
    /// far each toast titled `title` is from its deadline.
    pub(super) fn toast_timing(&self, title: &str) -> String {
        let now = Instant::now();
        let toasts: Vec<String> = self
            .toaster
            .toasts
            .iter()
            .filter(|t| t.title == title)
            .map(|t| match (t.closing, t.timer.due()) {
                (Some(c), _) => format!("closing for {:?}", now.duration_since(c)),
                (None, None) => format!("paused with {:?} left", t.timer.left(now)),
                (None, Some(due)) => match crate::deadline::left(due, now) {
                    Some(left) => format!("due in {left:?}"),
                    None => format!("overdue by {:?}", now.duration_since(due)),
                },
            })
            .collect();
        format!("hovered {}, hidden {}, {}", self.toaster.hovered, self.toaster.hidden, toasts.join("; "))
    }

    fn schedule_toast_check(&mut self, after: Duration, cx: &mut Context<Self>) {
        // Set after the deadline the check is for, so never before it.
        let due = Instant::now() + after;
        cx.spawn(async move |this, cx| {
            // Not before `due`: a check that came early (a timer can, on Windows) would find
            // its toast not yet due and nothing would look again, so the toast would stay
            // (sonner's setTimeout just closes it).
            crate::deadline::until(cx.background_executor(), due).await;
            let _ = this.update(cx, |app, cx| app.check_toasts(cx));
        })
        .detach();
    }

    /// Starts closing the toasts whose time is up and drops the ones that have left.
    fn check_toasts(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut changed = false;
        for t in &mut self.toaster.toasts {
            if t.closing.is_none() && t.timer.is_up(now) {
                t.closing = Some(now);
                changed = true;
            }
        }
        let before = self.toaster.toasts.len();
        self.toaster.toasts.retain(|t| t.closing.is_none_or(|c| now.duration_since(c) < UNMOUNT));
        changed |= self.toaster.toasts.len() != before;
        if self.toaster.toasts.is_empty() {
            // The stack's area is gone, and with it any word of the pointer leaving: the next
            // toast starts counting (sonner resets `expanded` when one toast or none is left).
            self.toaster.hovered = false;
            self.toaster.pressed = false;
        }
        if self.toaster.toasts.iter().any(|t| t.closing.is_some()) {
            self.schedule_toast_check(UNMOUNT, cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn close_toast(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.toaster.toasts.iter_mut().find(|t| t.id == id && t.closing.is_none()) {
            t.closing = Some(Instant::now());
            self.schedule_toast_check(UNMOUNT, cx);
            cx.notify();
        }
    }

    /// What a click on the newest toast's button (撤销) does, for the end-to-end demos: its
    /// action runs and the toast closes. Returns the button's label, or `None` without one.
    pub(super) fn press_newest_toast_action(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        let toast = self.toaster.toasts.iter().rev().find(|t| t.closing.is_none())?;
        let (id, (label, action)) = (toast.id, toast.action.clone()?);
        self.run_menu_action(action, window, cx);
        self.close_toast(id, cx);
        Some(label)
    }

    pub(super) fn set_toasts_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        // Sonner's `onMouseLeave` keeps the stack expanded while the pointer is down on it.
        if self.toaster.hovered == hovered || (!hovered && self.toaster.pressed) {
            return;
        }
        let was = self.toaster.paused();
        self.toaster.hovered = hovered;
        self.toaster.hover_changed = Some(Instant::now());
        self.toasts_paused_or_not(was, cx);
        cx.notify();
    }

    /// The pointer down on the stack (`pointerdown`) or up on it again (`pointerup`).
    fn set_toasts_pressed(&mut self, pressed: bool, cx: &mut Context<Self>) {
        if self.toaster.pressed == pressed {
            return;
        }
        let was = self.toaster.paused();
        self.toaster.pressed = pressed;
        self.toasts_paused_or_not(was, cx);
        cx.notify();
    }

    /// The window shown or hidden (`visibilitychange`): the timers stop while it is hidden.
    pub(super) fn set_toasts_hidden(&mut self, hidden: bool, cx: &mut Context<Self>) {
        if self.toaster.hidden == hidden {
            return;
        }
        let was = self.toaster.paused();
        self.toaster.hidden = hidden;
        self.toasts_paused_or_not(was, cx);
    }

    /// The timers stopped as a pause begins, and started for what they had left as it ends.
    fn toasts_paused_or_not(&mut self, was: bool, cx: &mut Context<Self>) {
        let (now, paused) = (Instant::now(), self.toaster.paused());
        if paused == was {
            return;
        }
        for t in &mut self.toaster.toasts {
            if paused {
                t.timer.pause(now);
            } else {
                t.timer.resume(now);
            }
        }
        if let Some(next) = self.toaster.toasts.iter().filter(|t| t.closing.is_none()).filter_map(|t| t.timer.due()).min() {
            self.schedule_toast_check(next.saturating_duration_since(now), cx);
        }
    }

    /// The height a toast takes: its title (wrapped to the space the icon and button leave)
    /// or its button, whichever is taller, plus padding and border.
    fn toast_height(&self, toast: &Toast, window: &Window) -> f32 {
        let mut room = WIDTH - 2. - 2. * PADDING;
        if icon_name(toast.kind).is_some() || toast.kind == ToastKind::Loading {
            room -= 16. - 3. + 4. + 6.;
        }
        if let Some((label, _)) = &toast.action {
            room -= text_width(window, label, 12., FontWeight::MEDIUM) + 16. + 6.;
        }
        let mut font = gpui::font(".SystemUIFont");
        font.weight = FontWeight::MEDIUM;
        let run = gpui::TextRun {
            len: toast.title.len(),
            font,
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
            letter_spacing: Default::default(),
        };
        let lines = window
            .text_system()
            .shape_text_with_options(toast.title.clone().into(), px(TITLE_SIZE), &[run], Some(px(room)), None, SONNER_WRAP)
            .map(|lines| lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum::<usize>())
            .unwrap_or(1)
            .max(1);
        // `[data-content]`: the description 2px under the title, at line height 1.4.
        let description = toast.description.as_ref().map_or(0., |d| {
            let mut font = gpui::font(".SystemUIFont");
            font.weight = FontWeight::NORMAL;
            let run = gpui::TextRun {
                len: d.len(),
                font,
                color: gpui::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
                letter_spacing: Default::default(),
            };
            let lines = window
                .text_system()
                .shape_text_with_options(d.clone().into(), px(TITLE_SIZE), &[run], Some(px(room)), None, SONNER_WRAP)
                .map(|lines| lines.iter().map(|l| l.wrap_boundaries().len() + 1).sum::<usize>())
                .unwrap_or(1)
                .max(1);
            2. + lines as f32 * TITLE_SIZE * 1.4
        });
        let content = (lines as f32 * TITLE_LINE + description).max(if toast.action.is_some() { 24. } else { 0. }).max(16.);
        content + 2. * PADDING + 2.
    }

    pub(super) fn render_toasts(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.toaster.toasts.is_empty() {
            return None;
        }
        let now = Instant::now();
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let left = vw - OFFSET - WIDTH;
        let bottom = vh - OFFSET;
        let heights: Vec<f32> = self.toaster.toasts.iter().map(|t| self.toast_height(t, window)).collect();
        let front_height = *heights.last().unwrap();
        // How spread out the stack is: 0 collapsed, 1 hovered.
        let spread = {
            let p = self.toaster.hover_changed.map_or(1., |c| ease(progress(c, now, TRANSITION)));
            if self.toaster.hovered { p } else { 1. - p }
        };
        let mut animating = spread > 0. && spread < 1.;
        // A loading toast's spinner turns while it is shown.
        animating |= self.toaster.spinner_at.is_none() && !crate::motion::reduced_motion() && self.toaster.toasts.iter().any(|t| t.kind == ToastKind::Loading);

        let count = self.toaster.toasts.len();
        let mut layers = Vec::new();
        let mut height_before = 0.;
        for (rank, (toast, &own)) in self.toaster.toasts.iter().zip(&heights).rev().enumerate() {
            // `rank` 0 is the newest, in front. It moved back from rank - 1 as newer ones came.
            let newer_age = self.toaster.toasts.get(count - rank).map(|n| n.born);
            let before = match newer_age {
                Some(born) if rank > 0 => {
                    let p = ease(progress(born, now, TRANSITION));
                    animating |= p < 1.;
                    rank as f32 - 1. + p
                }
                _ => rank as f32,
            };
            let enter = ease(progress(toast.born, now, TRANSITION));
            animating |= enter < 1.;
            let leave = toast.closing.map(|c| progress(c, now, UNMOUNT)).unwrap_or(0.);
            animating |= toast.closing.is_some();

            // Collapsed: the front height for everyone behind, shrunk and raised.
            let collapsed_h = if before < 1. { own + (front_height - own) * before } else { front_height };
            let scale = 1. - 0.05 * before * (1. - spread);
            let height = collapsed_h + (own - collapsed_h) * spread;
            let lift = GAP * before * (1. - spread) + (height_before + GAP * rank as f32) * spread;
            // Entering from below its own height; leaving downwards.
            let slide = (1. - enter) * own + leave * own;
            let center_y = bottom - height / 2. - lift + slide;
            let (w, h) = (WIDTH * scale, height * scale);
            let x = left + (WIDTH - w) / 2.;
            let y = center_y - h / 2.;
            let opacity = if rank < VISIBLE { enter * (1. - leave) } else { 0. };
            let content_opacity = if rank == 0 { 1. } else { spread };
            height_before += own;
            layers.push(self.render_toast(toast, x, y, w, h, scale, opacity, content_opacity, cx));
        }
        if animating {
            window.request_animation_frame();
        }
        layers.reverse();
        // The area the stack covers, for hovering: from the top of the furthest visible
        // toast down to the bottom edge.
        let shown = heights.len().min(VISIBLE);
        let span = if self.toaster.hovered {
            heights.iter().rev().take(shown).sum::<f32>() + GAP * (shown as f32 - 1.)
        } else {
            front_height + GAP * (shown as f32 - 1.)
        };
        Some(
            gpui::deferred(
                div()
                    .absolute()
                    .size_full()
                    .children(layers)
                    .child(
                        div()
                            .id("toaster-hover")
                            .absolute()
                            .left(px(left))
                            .top(px(bottom - span))
                            .w(px(WIDTH))
                            .h(px(span))
                            .on_hover(cx.listener(|app, hovered: &bool, _, cx| app.set_toasts_hovered(*hovered, cx)))
                            // Not occluding: the toasts under it still take their clicks.
                            .on_mouse_down(MouseButton::Left, cx.listener(|app, _, _, cx| app.set_toasts_pressed(true, cx)))
                            .on_mouse_up(MouseButton::Left, cx.listener(|app, _, _, cx| app.set_toasts_pressed(false, cx))),
                    ),
            )
            // Above menus (2), below the confirmation dialog (4), which the app shows in the
            // browser's top layer.
            .with_priority(3),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_toast(
        &self,
        toast: &Toast,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        scale: f32,
        opacity: f32,
        content_opacity: f32,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let (bg, border, text) = colors(toast.kind);
        let id = toast.id;
        let shadow = [Shadow(0., 4. * scale, 12. * scale, 0., Rgba { r: 0., g: 0., b: 0., a: 0.1 }, false)];
        // GPUI draws a box's border over its children, CSS under them: the close button,
        // which overlaps the corner, is a sibling of the toast's box rather than its child.
        let mut card = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).opacity(opacity);
        let mut surface = div()
            .size_full()
            .rounded(px(12. * scale))
            .border(px(scale))
            .border_color(border)
            .bg(bg)
            .shadow(shadows(&shadow));
        if content_opacity > 0. {
            let normal = colors(ToastKind::Normal);
            let row = div()
                .size_full()
                .px(px(PADDING))
                .flex()
                .items_center()
                .gap(px(6.))
                .opacity(content_opacity)
                .overflow_wrap(SONNER_WRAP.overflow_wrap)
                .font_family(".SystemUIFont")
                .text_color(text)
                .children(icon_name(toast.kind).map(|name| {
                    // `[data-icon]`: a 16px box, 3px into the padding, 4px before the gap;
                    // the 20px glyph overhangs it by 1px on the left.
                    div().w(px(16.)).h(px(16.)).ml(px(-3.)).mr(px(4.)).flex_none().relative().child(
                        div().absolute().left(px(-1.)).top(px(-2.)).child(icon(name, 20., text)),
                    )
                }))
                .when(toast.kind == ToastKind::Loading, |row| {
                    // The spinner starts when the toast appears.
                    let t = self.toaster.spinner_at.unwrap_or_else(|| Instant::now().duration_since(toast.born).as_secs_f32());
                    row.child(div().w(px(16.)).h(px(16.)).ml(px(-3.)).mr(px(4.)).flex_none().child(spinner(t)))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .text_size(px(TITLE_SIZE))
                        .child(div().line_height(px(TITLE_LINE)).font_weight(FontWeight::MEDIUM).child(toast.title.clone()))
                        .children(toast.description.clone().map(|d| {
                            div().line_height(px(TITLE_SIZE * 1.4)).font_weight(FontWeight::NORMAL).child(d)
                        })),
                )
                .children(toast.action.as_ref().map(|(label, action)| {
                    let action = action.clone();
                    div()
                        .id(gpui::SharedString::from(format!("toast-action-{id}")))
                        .ml_auto()
                        .flex_none()
                        .h(px(24.))
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .rounded(px(4.))
                        .bg(normal.2)
                        .text_color(normal.0)
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label.clone())
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |app, _, window, cx| {
                            app.run_menu_action(action.clone(), window, cx);
                            app.close_toast(id, cx);
                        }))
                }));
            // `[data-close-button]`: a 20px circle at the top-left of the padding box, moved
            // back 35% of its size.
            let close = div()
                .id(gpui::SharedString::from(format!("toast-close-{id}")))
                .absolute()
                .left(px(1. - 7.))
                .top(px(1. - 7.))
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
                .hover(|d| d.bg(hsl(0., 0., 97.3)).border_color(hsl(0., 0., 90.9)))
                .child(icon("toast-close", 12., text))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |app, _, _, cx| app.close_toast(id, cx)));
            surface = surface.child(row);
            card = card.child(surface).child(close);
        } else {
            card = card.child(surface);
        }
        card.into_any_element()
    }
}

fn text_width(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_sonners() {
        // hsl(143, 85%, 96%) and hsl(140, 100%, 27%) as browsers compute them.
        let (bg, _, text) = colors(ToastKind::Success);
        let byte = |c: f32| (c * 255.).round() as u8;
        assert_eq!((byte(bg.r), byte(bg.g), byte(bg.b)), (236, 253, 243));
        assert_eq!((byte(text.r), byte(text.g), byte(text.b)), (0, 138, 46));
        let (bg, border, _) = colors(ToastKind::Normal);
        assert_eq!((byte(bg.r), byte(border.r)), (255, 237));
    }

    #[test]
    fn spinner_fades_as_sonner_spin() {
        // 0.3 s in (as ui-reference captures it): the fourth bar, pointing down, has just lit;
        // the one before it has faded for a tenth of a second, the one after for 1.1 s.
        assert!((spinner_opacity(4, 0.3) - 1.).abs() < 1e-4);
        assert!((spinner_opacity(3, 0.3) - (1. - 0.85 / 12.)).abs() < 1e-4);
        assert!((spinner_opacity(5, 0.3) - (1. - 0.85 * 11. / 12.)).abs() < 1e-4);
        // At the start the first bar has been fading for 1.2 s, i.e. has just lit again.
        assert!((spinner_opacity(1, 0.) - 1.).abs() < 1e-4);
        // A full turn later it is the same.
        for n in 1..=12 {
            assert!((spinner_opacity(n, 0.7) - spinner_opacity(n, 1.9)).abs() < 1e-4);
        }
    }

    #[test]
    fn a_check_that_comes_early_waits_for_the_rest() {
        let due = Instant::now() + Duration::from_millis(7000);
        // A Windows thread-pool timer one clock tick early: 15.6 ms still to wait.
        assert_eq!(crate::deadline::left(due, due - Duration::from_micros(15_600)), Some(Duration::from_micros(15_600)));
        assert_eq!(crate::deadline::left(due, due), None);
        assert_eq!(crate::deadline::left(due, due + Duration::from_millis(3)), None);
    }

    #[test]
    fn ease_is_css_ease() {
        assert!((ease(0.5) - 0.8024).abs() < 0.002);
        assert_eq!(ease(0.), 0.);
        assert!((ease(1.) - 1.).abs() < 1e-4);
    }
}
