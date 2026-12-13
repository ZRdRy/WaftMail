//! What src/system asks of the main window: a click on a new-mail notification opens that
//! conversation in the unified Inbox, and 写新邮件 in the menu bar item's menu opens the
//! compose window (the main window may stay hidden).

use gpui::{Context, Window};

use super::composing::ComposeAction;
use super::WaftApp;

impl WaftApp {
    /// The unified Inbox, with conversation `id` open once the list has read it.
    pub(crate) fn show_conversation(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = id.to_owned();
        if self.folder != "inbox" || self.sidebar.label.is_some() {
            self.select_folder("inbox", None, cx);
        }
        self.when_list_settled(window, cx, move |app, _, cx| {
            app.open_thread_at(&id, None);
            cx.notify();
        });
    }

    /// 写新邮件 (menu_bar.rs's `request_compose`).
    pub(crate) fn compose_from_system(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_compose_action(ComposeAction::New, window, cx);
    }
}
