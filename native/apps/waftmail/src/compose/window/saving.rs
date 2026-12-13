//! The draft as ComposeWindow.tsx keeps it: the autosave after a pause in typing, 存草稿,
//! 舍弃, and closing the window (or quitting) without losing what was written. The saves run
//! on the compose windows' database thread, in order (store.rs), so the window never waits on
//! the database.

use std::time::Duration;

use futures::future::{FutureExt, Shared};
use gpui::{App, Context, Task, Window};

use super::super::toast::ToastKind;
use super::super::Finished;
use super::{fingerprint, ComposeWindow};

/// A save on its way: every caller that needs its outcome awaits the same one.
pub(super) type SaveTask = Shared<Task<Result<String, String>>>;

/// How long quitting waits for the last save.
const QUIT_WAIT: Duration = Duration::from_secs(5);

impl ComposeWindow {
    /// Something in the draft changed: save it after a pause in typing (the autosave effect).
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(initial) = &self.initial else { return };
        if self.submitting {
            return;
        }
        if !self.dirty && self.revision == 0 && fingerprint(&self.build_request(cx)) == *initial {
            return;
        }
        self.dirty = true;
        // Each save ships the attachments along; give large ones a longer quiet period.
        let inline: usize = self.attachments.iter().map(|a| a.data_base64.len()).sum();
        let delay = Duration::from_millis(if inline > 1_000_000 { 1500 } else { 350 });
        // Replacing the timer cancels the one before (`clearTimeout`); a save already started
        // goes on.
        self.autosave = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let Ok(save) = this.update(cx, |view, cx| view.persist(false, cx)) else { return };
            if let Err(e) = save.await {
                let _ = this.update(cx, |view, cx| {
                    let message = view.lang().diagnostic(&e);
                    view.toast(ToastKind::Error, message, cx);
                });
            }
        }));
    }

    /// `persist(notify)`: `save_draft` with what the window holds now. With `notify` the main
    /// window reads its lists again once it is stored (`data-changed`).
    pub(super) fn persist(&mut self, notify: bool, cx: &mut Context<Self>) -> SaveTask {
        let save = self.env.store.save(self.build_request(cx));
        let finished = self.env.on_finished.clone();
        cx.spawn(async move |_, cx| {
            let saved = save.await;
            if notify && saved.is_ok() {
                cx.update(|cx| finished(Finished::Changed, cx));
            }
            saved
        })
        .shared()
    }

    /// `changed()`: anything typed since the window opened.
    pub(super) fn has_changes(&self, cx: &App) -> bool {
        self.dirty || self.initial.as_ref().is_some_and(|i| fingerprint(&self.build_request(cx)) != *i)
    }

    /// Closing the window (its close button, ⌘W, an update) keeps what was written: the
    /// window stays until the draft is stored, then closes; if storing fails it says so and
    /// stays open.
    pub(super) fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.closing {
            return true;
        }
        if self.reading_files > 0 {
            let text = self.lang().t("附件正在读取，请稍后关闭窗口");
            self.toast(ToastKind::Info, text, cx);
            return false;
        }
        if self.submitting {
            return false;
        }
        if !self.has_changes(cx) {
            return true;
        }
        self.submitting = true;
        self.autosave = None;
        let save = self.persist(true, cx);
        cx.spawn_in(window, async move |this, cx| {
            let saved = save.await;
            let _ = this.update_in(cx, |view, window, cx| match saved {
                Ok(_) => {
                    view.closing = true;
                    window.remove_window();
                }
                Err(e) => {
                    let message = view.lang().diagnostic(&e);
                    view.toast(ToastKind::Error, message, cx);
                    view.submitting = false;
                }
            });
        })
        .detach();
        false
    }

    /// Before the app quits: what was written is stored (after any save still on its way),
    /// waiting for it as the app does for its compose windows before an update restart.
    pub fn save_if_changed(&mut self, cx: &mut Context<Self>) {
        if self.submitting || !self.has_changes(cx) {
            return;
        }
        self.submitting = true;
        self.autosave = None;
        if let Err(e) = self.env.store.save_now(self.build_request(cx), QUIT_WAIT) {
            eprintln!("[waftmail-native] 草稿未能保存: {e}");
        }
    }

    pub(crate) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.should_close(window, cx) {
            window.remove_window();
        }
    }

    /// 舍弃: closing keeps what was written; this is the way to throw it away. The main
    /// window deletes the draft (the mail it answers stays) and offers the undo; its discard
    /// runs after this window's saves.
    pub(super) fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || self.reading_files > 0 {
            return;
        }
        self.submitting = true;
        self.saving = true;
        self.autosave = None;
        (self.env.on_finished)(Finished::Discarded(self.compose.draft_id.clone()), cx);
        self.closing = true;
        window.remove_window();
    }

    /// 存草稿: stored, then the window closes and the main window says 已保存至草稿箱.
    pub(super) fn save_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting || self.reading_files > 0 {
            return;
        }
        self.submitting = true;
        self.saving = true;
        self.autosave = None;
        cx.notify();
        let save = self.persist(true, cx);
        cx.spawn_in(window, async move |this, cx| {
            let saved = save.await;
            let _ = this.update_in(cx, |view, window, cx| match saved {
                Ok(_) => {
                    (view.env.on_finished)(Finished::Saved, cx);
                    view.closing = true;
                    window.remove_window();
                }
                Err(e) => {
                    let message = view.lang().diagnostic(&e);
                    view.toast(ToastKind::Error, message, cx);
                    view.submitting = false;
                    view.saving = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
