//! The main window's part in letting it go in the background (src/system/release.rs), as
//! the desktop's page does it (src/lib/releasedView.ts, App.tsx's release request,
//! useWaftmailStore.ts `captureView` / `restoreView`, MessageList.tsx and ThreadReader.tsx):
//!
//! - what holds the window (`whatHoldsPage`): only a window at rest goes;
//! - what it shows (`ReleasedView`), handed to the window built again, which starts from it
//!   as a cold start does, then puts the list's scroll, the flow and the open letter's place
//!   and translation back once its parts are there.
//!
//! What the desktop's page loses with it (an open menu would hold it; a toast, a hover, the
//! find bar's matches) is lost here too.

use std::cell::Cell;
use std::time::{Duration, Instant};

use gpui::{point, px, App, Context, ListOffset, Window};

use super::list::Status;
use super::WaftApp;

/// releasedView.ts `viewMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Inbox,
    Flow,
    Todos,
}

/// releasedView.ts `ReleasedView` (version 1).
#[derive(Clone, Debug, PartialEq)]
pub struct ReleasedView {
    pub view_mode: ViewMode,
    pub active_account_id: Option<String>,
    pub active_folder_role: &'static str,
    pub active_folder_id: Option<String>,
    pub only_unread: bool,
    pub has_attachment: bool,
    pub triage_filter: Option<String>,
    /// How many conversations the list had loaded, so its scroll position still exists.
    pub list_limit: usize,
    pub selected_thread_id: Option<String>,
    /// `todoSelection`: the to-do and its message.
    pub todo_selection: Option<(String, String)>,
    pub search_message_id: Option<String>,
    /// The open letter was not part of the list (opened from search, or just read).
    pub detached_selection: bool,
    pub flow_index: usize,
    pub flow_handled_today: usize,
    pub show_completed_todos: bool,
    /// `listScrollTop`: the list's first row shown and how far into it.
    pub list_scroll: (usize, f32),
    pub reader_scroll_top: f32,
    /// The language the open letter was shown in, if it was translated.
    pub translation_target: Option<String>,
}

impl ReleasedView {
    /// One line for the logs and the end-to-end run.
    pub fn describe(&self) -> String {
        format!(
            "mode {:?} account {:?} folder {} label {:?} unread {} attachment {} limit {} selected {:?} detached {} list {}+{:.0} reader {:.0} translation {:?}",
            self.view_mode,
            self.active_account_id,
            self.active_folder_role,
            self.active_folder_id,
            self.only_unread,
            self.has_attachment,
            self.list_limit,
            self.selected_thread_id,
            self.detached_selection,
            self.list_scroll.0,
            self.list_scroll.1,
            self.reader_scroll_top,
            self.translation_target,
        )
    }
}

thread_local! {
    /// Whether the last frame drew a menu, dialog, picker or full-window layer
    /// (`pageHasOverlay`), as [`note_layers`] heard it.
    static LAYERS: Cell<bool> = const { Cell::new(false) };
}

/// The root view says what it drew over the window, each frame.
pub(super) fn note_layers(any: bool) {
    LAYERS.with(|layers| layers.set(any));
}

/// The folder roles there are, as `&'static str` (`WaftApp::folder`).
fn folder_role(role: &str) -> Option<&'static str> {
    super::SYSTEM_FOLDERS.iter().map(|(r, _, _)| *r).chain(["label", "todos"]).find(|r| *r == role)
}

impl WaftApp {
    /// `whatHoldsPage`: what keeps the window from being let go now, by the desktop's names.
    /// Empty at rest.
    pub(crate) fn release_holds(&self, window: &Window, cx: &App) -> Vec<&'static str> {
        let mut holds = Vec::new();
        if self.list.status == Status::Loading {
            holds.push("listLoading");
        }
        let overlay = self.settings.open
            || self.palette.is_some()
            || self.moves.picker.is_some()
            || self.mail.add_account.is_some()
            || self.menu.is_some()
            || self.confirm.is_some()
            || self.custom_snooze.is_some()
            || LAYERS.with(Cell::get);
        if overlay {
            holds.push("overlayOpen");
        }
        if self.tour.phase != super::tour::Phase::Done || self.intro.is_some() {
            holds.push("tourActive");
        }
        if self.mail.reauthorizing_id().is_some() {
            holds.push("signingIn");
        }
        if !self.multi.selection.is_empty() {
            holds.push("selectionCount");
        }
        if self.toast_working() {
            holds.push("working");
        }
        let update = &self.updater;
        if update.checking || update.installing || update.notice.as_ref().is_some_and(|n| n.phase != super::updater::Phase::DownloadFailed) {
            holds.push("updatePending");
        }
        if crate::compose::input::typed_in(window.window_handle().window_id(), cx) {
            holds.push("typedText");
        }
        holds
    }

    pub(super) fn view_mode(&self) -> ViewMode {
        if self.flow.active {
            ViewMode::Flow
        } else if self.folder == "todos" {
            ViewMode::Todos
        } else {
            ViewMode::Inbox
        }
    }

    /// `captureView`: what the window shows, for the one built after it.
    pub(crate) fn capture_view(&self) -> ReleasedView {
        let view_mode = self.view_mode();
        let selected = self.selected.clone();
        let (flow_index, flow_handled_today) = self.flow_place();
        let top = self.list_state.logical_scroll_top();
        ReleasedView {
            view_mode,
            active_account_id: self.sidebar.active_account.clone(),
            active_folder_role: self.folder,
            active_folder_id: (self.folder == "label").then(|| self.sidebar.label.clone()).flatten(),
            only_unread: self.list.only_unread,
            has_attachment: self.list.has_attachment,
            triage_filter: self.triage.chosen.clone(),
            list_limit: self.list.limit,
            detached_selection: selected.is_some() && self.list.detached.as_ref().is_some_and(|(id, _)| Some(id) == selected.as_ref()),
            selected_thread_id: selected,
            todo_selection: self.todos.selection.clone(),
            // Only while the open letter is the one the search opened.
            search_message_id: self.reader.open_at.clone().filter(|_| self.reader.thread.as_ref().map(|v| &v.thread_id) == self.selected.as_ref()),
            flow_index,
            flow_handled_today,
            show_completed_todos: self.todos.show_completed,
            list_scroll: (top.item_ix, f32::from(top.offset_in_item)),
            reader_scroll_top: (-f32::from(self.reader_scroll.offset().y)).max(0.),
            translation_target: self.translation_target().map(str::to_owned),
        }
    }

    /// `restoreView`, then `bootstrap`'s first read: the window as the one let go left it.
    pub(crate) fn restore_view(&mut self, view: ReleasedView, window: &mut Window, cx: &mut Context<Self>) {
        let role = folder_role(view.active_folder_role).unwrap_or("inbox");
        let label = view.active_folder_id.clone().filter(|_| role == "label");
        self.sidebar.active_account = view.active_account_id.clone().filter(|id| self.mailbox.accounts.iter().any(|a| &a.id == id));
        self.folder = if role == "label" && label.is_none() { "inbox" } else { role };
        self.sidebar.label = label;
        self.list.only_unread = view.only_unread;
        self.list.has_attachment = view.has_attachment;
        self.triage.chosen = view.triage_filter.clone();
        self.list.new_scope(true);
        self.list.limit = view.list_limit.max(crate::model::PAGE_SIZE);
        self.todos.selection = view.todo_selection.clone();
        self.todos.show_completed = view.show_completed_todos;
        self.set_flow_place(view.flow_index, view.flow_handled_today);
        // `detachedSelection = { id }`: kept open across refreshes, whatever the list holds.
        self.list.detached = view.selected_thread_id.clone().filter(|_| view.detached_selection).map(|id| (id, None));
        self.mailbox.detached = None;
        self.selected = view.selected_thread_id.clone();
        self.reader.open_at = view.search_message_id.clone();
        // Not `select_thread`: the letter was opened (and marked read) before; restoring it
        // marks nothing, as `restoreView` sets `selectedThreadId` without `selectThread`.
        self.load_thread();
        self.refresh_threads(None, cx);
        let scope = self.list.scope_version();
        let (mode, list_scroll, flow) = (view.view_mode, view.list_scroll, (view.flow_index, view.flow_handled_today));
        self.when_list_settled(window, cx, move |app, _, cx| {
            if app.list.scope_version() != scope {
                return;
            }
            match mode {
                ViewMode::Flow => {
                    app.enter_flow(false, cx);
                    app.set_flow_place(flow.0, flow.1);
                }
                // MessageList's `takeRestoredListScroll`, once the list is read.
                ViewMode::Inbox if list_scroll != (0, 0.) => {
                    app.list_state.scroll_to(ListOffset { item_ix: list_scroll.0, offset_in_item: px(list_scroll.1) });
                }
                _ => {}
            }
            cx.notify();
        });
        self.restore_reader_place(view.selected_thread_id, view.reader_scroll_top, view.translation_target, window, cx);
        cx.notify();
    }

    /// ThreadReader.tsx's `takeRestoredReader`: the open letter's translation started again
    /// and its scroll put back once the letter is long enough (or, after 5 s, as far as it
    /// goes), unless the user scrolled first or opened another letter.
    fn restore_reader_place(&mut self, thread: Option<String>, top: f32, target: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = thread else { return };
        if top <= 0. && target.is_none() {
            return;
        }
        let mut target = target;
        cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let done = this.update(cx, |app, cx| {
                    if app.selected.as_deref() != Some(thread.as_str()) {
                        return true;
                    }
                    let shown = app.reader.thread.as_ref().is_some_and(|v| v.thread_id == thread);
                    if !shown {
                        return started.elapsed() > Duration::from_secs(20);
                    }
                    if let Some(target) = target.take() {
                        app.start_translate(target, false, cx);
                    }
                    if top <= 0. {
                        return true;
                    }
                    if !app.first_body_painted() {
                        return started.elapsed() > Duration::from_secs(20);
                    }
                    // Scrolled by the user first: their place stands.
                    if f32::from(app.reader_scroll.offset().y) < -0.5 {
                        return true;
                    }
                    let reachable = f32::from(app.reader_scroll.max_offset().y);
                    let late = started.elapsed() > Duration::from_secs(5);
                    if reachable >= top || late {
                        app.reader_scroll.set_offset(point(px(0.), px(-top.min(reachable))));
                        cx.notify();
                        return true;
                    }
                    false
                });
                if !matches!(done, Ok(false)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// New compose windows take the window built next as the one they report to.
    pub(crate) fn forget_compose_host(cx: &mut App) {
        Self::forget_compose_accounts(cx);
    }

    /// `draft open` that came while there was no main window (src/system/release.rs).
    #[cfg(target_os = "macos")]
    pub(crate) fn open_agent_draft_later(&mut self, request: waftmail_core::AgentDraftOpen, window: &mut Window, cx: &mut Context<Self>) {
        self.open_agent_draft(request, window, cx);
    }

    /// The toasts shown, for the end-to-end run.
    pub(crate) fn shown_toasts(&self) -> Vec<String> {
        self.toast_titles()
    }

    /// How many toasts say how a send ended with `detail` (App.tsx `showDelivery`).
    pub(crate) fn toasts_saying(&self, detail: &str) -> usize {
        let text = self.lang.diagnostic(detail);
        self.toast_titles().iter().filter(|t| **t == text).count()
    }

    /// Position of the selected body in the last paint, plus the measured
    /// column, height, scroll position and extent. Keep the diagnostic numeric.
    #[cfg(target_os = "macos")]
    pub(crate) fn release_reader_geometry(&self) -> Option<[i32; 6]> {
        let view = self.reader.thread.as_ref()?;
        if self.selected.as_deref() != Some(view.thread_id.as_str()) {
            return None;
        }
        let body = self.reader_bodies().next()?.borrow();
        let origin = body.to_window(0., 0.)?;
        let layout = body.doc.reader_layout();
        Some([
            f32::from(origin.x),
            f32::from(origin.y),
            layout.column_width,
            layout.frame_height,
            -f32::from(self.reader_scroll.offset().y),
            f32::from(self.reader_scroll.max_offset().y),
        ].map(|v| v.round() as i32))
    }

    /// A first paint stays recorded even while a different conversation or layout is
    /// pending. Identify this particular painted body and the view it belongs to.
    #[cfg(target_os = "macos")]
    pub(crate) fn release_shot_state(&self) -> Option<(Instant, ReleasedView, [i32; 6])> {
        let thread = self.reader.thread.as_ref()?;
        if !self.list_settled() || self.reader_waits() || self.selected_thread()?.id != thread.thread_id
            || thread.cards.iter().any(|c| c.building)
        {
            return None;
        }
        let body = self.reader_bodies().next()?.borrow();
        if body.doc.needs_layout() || body.doc.remote_image_requests() != body.doc.remote_image_answers() {
            return None;
        }
        Some((body.first_painted()?, self.capture_view(), self.release_reader_geometry()?))
    }

    /// `--demo system-release`: somewhere other than where the window opens, for the window
    /// built again to come back to: a mailbox's Inbox (step 0), its third conversation (1),
    /// the list and the letter scrolled (2).
    pub(crate) fn place_for_release_demo(&mut self, step: u8, cx: &mut Context<Self>) {
        match step {
            0 => {
                let account = self.mailbox.accounts.first().map(|a| a.id.clone());
                self.show_account(account, cx);
            }
            1 => {
                if let Some(id) = self.mailbox.threads.get(2).map(|t| t.id.clone()) {
                    self.select_thread(&id);
                }
            }
            _ => {
                self.list_state.scroll_to(ListOffset { item_ix: 1, offset_in_item: px(12.) });
                let reachable = f32::from(self.reader_scroll.max_offset().y);
                self.reader_scroll.set_offset(point(px(0.), px(-reachable.min(60.))));
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_folder_role_reads_back() {
        for (role, _, _) in super::super::SYSTEM_FOLDERS {
            assert_eq!(folder_role(role), Some(role));
        }
        assert_eq!(folder_role("label"), Some("label"));
        assert_eq!(folder_role("todos"), Some("todos"));
        assert_eq!(folder_role("elsewhere"), None);
    }
}
