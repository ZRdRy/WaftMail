//! `NotificationPermissionRow` under 新邮件通知 in 通用: what the system allows Waft, a button
//! that asks for it the first time, and one that opens the system's notification settings.
//! The state is read when the window comes to the front (src/system/notify.rs). Nothing is
//! drawn while it is unknown to the app (`null`) or unsupported, as in the app, or for the
//! sample mailbox (the reference fixture has no notification API either) unless a demo pins a
//! state (`--demo system-settings-notify-<state>`, as `settings-notify-<state>` in the reference).

use gpui::prelude::*;
use gpui::{canvas, div, px, AnyElement, App, Bounds, Context, Global, Pixels, Window};

use super::view::Press;
use super::WaftApp;
use crate::system::notify::{self, Permission};

/// The row's own state: a request in flight (`pending`), and whether opening the system
/// settings failed (`failed`).
#[derive(Default)]
struct RowState {
    pending: bool,
    failed: bool,
    /// Where each button was drawn last, by id (tests click there).
    drawn: Vec<(&'static str, Bounds<Pixels>)>,
}

impl Global for RowState {}

impl WaftApp {
    pub(super) fn notification_permission_row(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let system = cx.try_global::<crate::system::System>()?;
        if self.mailbox.core.is_none() && !system.permission_pinned {
            return None;
        }
        let state = system.permission?;
        if state == Permission::Unsupported {
            return None;
        }
        let (pending, failed) = cx.try_global::<RowState>().map_or((false, false), |s| (s.pending, s.failed));
        cx.default_global::<RowState>().drawn.clear();
        let t = self.theme();
        let lang = self.lang;
        let request = state == Permission::NotDetermined;
        let status = if failed { lang.t("无法打开系统通知设置，请在系统设置中查看 Waft 的通知。") } else { lang.t(state.label()) };
        let mut buttons = div().flex().flex_wrap().gap(px(4.));
        if request {
            buttons = buttons.child(self.press_button_as("allow-notifications", lang.t("允许通知"), Press::Subtle, pending, window).child(drawn_at("allow-notifications")).when(!pending, |b| {
                b.on_click(cx.listener(|_, _, _, cx| {
                    let row = cx.default_global::<RowState>();
                    row.pending = true;
                    row.failed = false;
                    notify::request_permission(cx);
                    cx.notify();
                }))
            }));
        }
        let variant = if request { Press::Ghost } else { Press::Subtle };
        buttons = buttons.child(self.press_button_as("open-notification-settings", lang.t("打开系统通知设置"), variant, false, window).child(drawn_at("open-notification-settings")).on_click(
            cx.listener(|_, _, _, cx| {
                let failed = notify::open_settings(cx).is_err();
                cx.default_global::<RowState>().failed = failed;
                cx.notify();
            }),
        ));
        Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .px(px(16.))
                .py(px(8.))
                .child(div().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink_2).child(status))
                .child(buttons)
                .into_any_element(),
        )
    }
}

/// Notes where button `id` is drawn, for [`button_bounds`]: an empty layer over the button.
fn drawn_at(id: &'static str) -> impl IntoElement {
    canvas(move |bounds, _, cx: &mut App| cx.default_global::<RowState>().drawn.push((id, bounds)), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// Where button `id` (`allow-notifications`, `open-notification-settings`) was drawn in the
/// last frame, if it was.
pub fn button_bounds(cx: &App, id: &str) -> Option<Bounds<Pixels>> {
    cx.try_global::<RowState>()?.drawn.iter().find(|(drawn, _)| *drawn == id).map(|(_, bounds)| *bounds)
}

/// Whether a request is in flight, and whether opening the system settings failed.
pub fn row_state(cx: &App) -> (bool, bool) {
    cx.try_global::<RowState>().map_or((false, false), |s| (s.pending, s.failed))
}

/// The permission was read again: a request has been answered.
pub fn permission_read(cx: &mut gpui::App) {
    if cx.has_global::<RowState>() {
        cx.global_mut::<RowState>().pending = false;
    }
}
