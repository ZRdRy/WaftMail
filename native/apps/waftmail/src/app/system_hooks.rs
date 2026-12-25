//! What src/system asks of the main window: a click on a new-mail notification opens that
//! conversation in the unified Inbox, and 写新邮件 in the menu bar item's menu opens the
//! compose window (the main window may stay hidden).

use gpui::{Context, Window};

use super::composing::ComposeAction;
use super::WaftApp;
use crate::compose::ComposePartial;
use crate::system::send_files::SendFiles;

impl WaftApp {
    /// The unified Inbox, with conversation `id` open once the list has read it.
    pub(crate) fn show_conversation(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Locked: it opens (and is marked read) once the password is given (app/lock.rs).
        if super::lock::locked(cx) {
            self.lock.pending_conversation = Some(id.to_owned());
            return;
        }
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
        if super::lock::locked(cx) {
            return;
        }
        self.run_compose_action(ComposeAction::New, window, cx);
    }

    /// 用 Waft 发送 in Explorer's menu: a new letter with the files in it.
    pub(crate) fn send_files(&mut self, files: SendFiles, window: &mut Window, cx: &mut Context<Self>) {
        self.open_compose_then(
            ComposePartial::default(),
            None,
            move |compose, _, cx| compose.attach_as(files.format, files.paths, cx),
            window,
            cx,
        );
    }

    /// 继续编辑草稿 (the demo of the files another start brings).
    pub(crate) fn edit_stored_draft(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.run_compose_action(ComposeAction::EditDraft(id.to_owned()), window, cx);
    }

    /// The open conversation (the notification demo checks it).
    pub(crate) fn selected_conversation(&self) -> Option<String> {
        self.selected.clone()
    }

    /// Settings at 通用 (the permission row's demo).
    pub(crate) fn open_general_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some("general"), window, cx);
    }

    /// The first `n` conversations of the list (demos open them in turn).
    pub(crate) fn listed_conversations(&self, n: usize) -> Vec<String> {
        self.mailbox.threads.iter().take(n).map(|t| t.id.clone()).collect()
    }

    /// Whether text is selected outside the fields: in a mail body or the translation panel's
    /// answer (the Edit menu enables Copy by it, as WebKit does for a page's selection).
    pub(crate) fn has_plain_selection(&self, window: &Window, cx: &gpui::App) -> bool {
        self.selected_window_text(window, cx).is_some() || self.selected_body_text(window).is_some()
    }

    /// Whether the open conversation's first body has been laid out and painted (it is read
    /// and laid out after the conversation is chosen, so a run must wait for it).
    pub(crate) fn first_body_painted(&self) -> bool {
        self.reader_bodies().next().is_some_and(|body| body.borrow().first_painted().is_some())
    }

    /// Selects all of the open mail's first body, as ⌘A in it does (the Edit menu's test).
    pub(crate) fn select_all_in_first_body(&mut self, cx: &mut Context<Self>) -> bool {
        let selected = self.reader_bodies().next().is_some_and(|body| body.borrow_mut().doc.select_all());
        cx.notify();
        selected
    }
}
