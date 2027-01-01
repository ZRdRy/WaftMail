//! The open conversation's messages, read off the UI thread as `selectThread` reads them
//! (src/store/useWaftmailStore.ts): `getThreadDetail` in the background, a result kept only
//! while it is still the newest read (`detailVersion`) for the conversation still open,
//! `detailCache` (12 conversations, 500 messages) so one opened again paints from memory at
//! once while the fresh copy is read, and `prefetchNeighbours` 160ms after an open.
//!
//! While nothing can be shown the reader shows `ReaderSkeleton` (ThreadReader.tsx) under the
//! toolbar React shows without a detail: 写邮件 and 搜索.
//!
//! Sample mode reads its one message in place, as does the window before its first frame (as
//! the list's first page is read before the window opens, app/list.rs), so what the window
//! opens with is there in its first frame.

use std::cell::Cell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use futures::channel::mpsc::{unbounded, UnboundedSender};
use futures::channel::oneshot;
use futures::StreamExt;
use gpui::{div, prelude::*, px, relative, Animation, AnimationExt, AnyElement, Context, MouseButton, Task};
use waftmail_core::models::SearchResultItem;
use waftmail_core::{MessageDetail, ThreadDetail};

use super::list_view::pulse_opacity;
use super::toast::ToastKind;
use super::WaftApp;
use crate::model::{Thread, ThreadAction};
use crate::widgets::icon_pill;

/// `DETAIL_CACHE_MAX` / `DETAIL_MESSAGE_BUDGET`.
const CACHE_MAX: usize = 12;
const MESSAGE_BUDGET: usize = 500;
/// `prefetchNeighbours`' timer.
const PREFETCH_DELAY: Duration = Duration::from_millis(160);

/// `detailKey`: junk and the rest are read apart.
type Key = (bool, String);

/// `detailCache`: the details read last, oldest first.
#[derive(Default)]
pub(crate) struct DetailCache(VecDeque<ThreadDetail>);

impl DetailCache {
    pub fn get(&self, id: &str, spam: bool) -> Option<&ThreadDetail> {
        self.0.iter().find(|d| d.summary.id == id && d.summary.is_spam == spam)
    }

    /// `cacheDetail`: the newest last; one over the budget isn't kept, and the oldest go while
    /// there are more than 12 or more than 500 messages.
    pub fn put(&mut self, detail: ThreadDetail) {
        self.forget(&detail.summary.id, detail.summary.is_spam);
        if detail.messages.len() > MESSAGE_BUDGET {
            return;
        }
        self.0.push_back(detail);
        while self.0.len() > CACHE_MAX || self.0.iter().map(|d| d.messages.len()).sum::<usize>() > MESSAGE_BUDGET {
            self.0.pop_front();
        }
    }

    pub fn forget(&mut self, id: &str, spam: bool) {
        self.0.retain(|d| !(d.summary.id == id && d.summary.is_spam == spam));
    }

    fn trim(&mut self, selected: Option<&str>) {
        self.0.retain(|d| Some(d.summary.id.as_str()) == selected);
    }

    /// `forgetAccounts`: the details of removed mailboxes go.
    pub fn forget_accounts(&mut self, ids: &[String]) {
        self.0.retain(|d| !ids.contains(&d.summary.account_id));
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.len()
    }
}

/// A read asked for.
struct Read {
    version: u64,
    thread_id: String,
    spam: bool,
    open_at: Option<String>,
}

/// The demo waits for a real read of this conversation. A refresh can replace
/// the queued request with a newer one before the worker starts it.
struct DelayedReply {
    first_version: u64,
    key: Key,
    wait: oneshot::Receiver<()>,
}

impl DelayedReply {
    fn matches(&self, read: &Read, current: u64) -> bool {
        read.version >= self.first_version && read.version == current
            && read.spam == self.key.0 && read.thread_id == self.key.1
    }
}

pub(crate) struct DetailState {
    /// `detailVersion`.
    version: u64,
    /// Reads through this version may still finish opening the selected conversation,
    /// but must not repopulate the cache or schedule a new neighbour read after a trim.
    trimmed_through: u64,
    /// The conversation the reader waits for with nothing to show (ReaderSkeleton).
    waiting: Option<String>,
    pub cache: DetailCache,
    reads: UnboundedSender<Read>,
    prefetch: Option<Task<()>>,
    idle_trim: Option<Task<()>>,
    /// The detail a search hit was just checked with: shown without reading it again
    /// (`matched`).
    fresh: Option<Key>,
    /// The window has drawn its first frame; before that reads are made in place.
    pub painted: bool,
    skeleton_since: Cell<Option<Instant>>,
    /// Reads asked for and how long the UI thread spent on each open (for the measurements).
    pub stats: Cell<(u64, Duration)>,
    /// A slow disk, for app/list_e2e.rs: each read waits this long before it comes back.
    pub delay: Option<Duration>,
    /// Used only while exercising slow reads in the list demo.
    delayed_reply: Option<DelayedReply>,
    /// The conversation just opened by the user, to mark read once it is read
    /// (`markReadOnOpen`; not one opened by a refresh or in place of one moved away).
    pub mark_on_open: Option<String>,
    /// It was marked read, and the unread counts haven't been read since.
    marked: bool,
    /// For `--demo list-reader-loading`: no read ever comes back (the fixture's
    /// `get_thread_detail` that never resolves), whatever asks again.
    hold: bool,
}

impl DetailState {
    pub(super) fn hold_delayed_reply(&mut self, id: &str, spam: bool) -> oneshot::Sender<()> {
        let (release, wait) = oneshot::channel();
        self.delayed_reply = Some(DelayedReply { first_version: self.version, key: (spam, id.to_owned()), wait });
        release
    }

    pub(super) fn delayed_reply_superseded(&self) -> bool {
        self.delayed_reply.as_ref().is_some_and(|reply| self.version > reply.first_version)
    }

    pub(super) fn delayed_reply_ready(&self) -> bool {
        self.delayed_reply.is_none()
    }

    pub(super) fn trim(&mut self, selected: Option<&str>) {
        self.trimmed_through = self.version;
        self.prefetch = None;
        self.idle_trim = None;
        self.cache.trim(selected);
    }

    pub fn new(cx: &mut Context<WaftApp>) -> Self {
        let (reads, mut asked) = unbounded::<Read>();
        cx.spawn(async move |this, cx| {
            while let Some(mut read) = asked.next().await {
                // Only the newest is wanted: one asked for meanwhile replaces it.
                while let Ok(newer) = asked.try_recv() {
                    read = newer;
                }
                let Ok((Some(core), delay)) = this.read_with(cx, |app, _| (app.mailbox.core.clone(), app.detail.delay)) else { break };
                let (id, spam) = (read.thread_id.clone(), read.spam);
                let result = cx
                    .background_spawn(async move { core.get_thread_detail(&id, spam).map_err(|e| e.message().to_owned()) })
                    .await;
                if let Some(delay) = delay {
                    cx.background_executor().timer(delay).await;
                    let Ok(gate) = this.update(cx, |app, _| {
                        let current = app.detail.version;
                        app.detail.delayed_reply.take_if(|gate| gate.matches(&read, current))
                    }) else { break };
                    if let Some(gate) = gate {
                        // Dropping the demo's sender on an early exit also releases the worker.
                        let _ = gate.wait.await;
                    }
                }
                if this.update(cx, |app, cx| app.detail_read(read, result, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        DetailState {
            version: 0,
            trimmed_through: 0,
            waiting: None,
            cache: DetailCache::default(),
            reads,
            prefetch: None,
            idle_trim: None,
            fresh: None,
            painted: false,
            skeleton_since: Cell::new(None),
            stats: Cell::new((0, Duration::ZERO)),
            delay: None,
            delayed_reply: None,
            mark_on_open: None,
            marked: false,
            hold: false,
        }
    }
}

impl WaftApp {
    /// The messages of the conversation open, for `load_thread`: `Some` to show now (sample
    /// mode, before the first frame, a copy from memory or a search hit's), `None` while they
    /// are read in the background (`detail_read` shows them). With nothing open the reader is
    /// emptied.
    pub(super) fn read_detail(&mut self, open_at: &Option<String>) -> Option<Vec<MessageDetail>> {
        self.detail.version += 1;
        let Some(id) = self.selected.clone() else {
            self.detail.waiting = None;
            self.reader.thread = None;
            return None;
        };
        if self.detail.hold {
            self.detail.waiting = Some(id);
            self.reader.thread = None;
            return None;
        }
        let known = self.selected_thread().cloned();
        let spam = known.as_ref().map_or(self.folder == "spam", |t| t.folder == "spam");
        let Some(core) = self.mailbox.core.clone() else {
            self.detail.waiting = None;
            self.mark_opened(&id, None);
            let known = self.selected_thread().cloned();
            return Some(known.and_then(|t| self.mailbox.sample_message(&t)).into_iter().collect());
        };
        if !self.detail.painted {
            self.detail.waiting = None;
            return match core.get_thread_detail(&id, spam) {
                Ok(Some(detail)) => {
                    self.opened(&detail);
                    self.mark_opened(&id, Some(detail.summary.is_unread));
                    self.detail.cache.put(detail.clone());
                    Some(detail.messages)
                }
                Ok(None) => {
                    self.detail.mark_on_open = None;
                    Some(Vec::new())
                }
                Err(e) => {
                    eprintln!("[reader] {id} could not be read: {}", e.message());
                    self.detail.mark_on_open = None;
                    Some(Vec::new())
                }
            };
        }
        let key = (spam, id.clone());
        if self.detail.fresh.take().as_ref() == Some(&key) {
            if let Some(detail) = self.detail.cache.get(&id, spam).cloned() {
                self.detail.waiting = None;
                self.opened(&detail);
                self.mark_opened(&id, Some(detail.summary.is_unread));
                return Some(detail.messages);
            }
        }
        let read = Read { version: self.detail.version, thread_id: id.clone(), spam, open_at: open_at.clone() };
        let (asked, _) = self.detail.stats.get();
        self.detail.stats.set((asked + 1, self.detail.stats.get().1));
        if self.detail.reads.unbounded_send(read).is_err() {
            return Some(Vec::new());
        }
        // Meanwhile: the conversation shown already stays, a copy from memory paints at once,
        // or else the skeleton.
        if self.reader.thread.as_ref().is_some_and(|v| v.thread_id == id) {
            self.detail.waiting = None;
            return None;
        }
        if let Some(detail) = self.detail.cache.get(&id, spam).cloned() {
            self.detail.waiting = None;
            self.opened(&detail);
            return Some(detail.messages);
        }
        self.detail.waiting = Some(id);
        self.reader.thread = None;
        None
    }

    /// A conversation the list doesn't hold, read for the reader: its summary is kept
    /// (`mailbox.detached`).
    fn opened(&mut self, detail: &ThreadDetail) {
        if self.mailbox.thread(&detail.summary.id).is_some() {
            return;
        }
        let role = if detail.summary.is_spam { "spam" } else { "inbox" };
        self.mailbox.detached = Some(Thread::from_summary(detail.summary.clone(), role));
    }

    /// `selectThread` after its read: the conversation the user opened, if it is unread
    /// (`detail.summary.isUnread`, or the list's flag in sample mode), is marked read, in the
    /// database too, without a toast; under 未读 it stays open in this scope. A failed write
    /// leaves it unread, as in the app. A read for anything else marks nothing.
    fn mark_opened(&mut self, id: &str, unread: Option<bool>) {
        if self.detail.mark_on_open.as_deref() != Some(id) {
            return;
        }
        self.detail.mark_on_open = None;
        if !unread.unwrap_or_else(|| self.mailbox.thread(id).is_some_and(|t| t.unread)) {
            return;
        }
        self.note_marked_read(id);
        match self.mailbox.apply(&[id.to_owned()], ThreadAction::Read, self.folder) {
            Ok(()) => self.detail.marked = true,
            Err(e) => eprintln!("[waftmail-native] could not mark {id} read: {e}"),
        }
    }

    /// Opening a mail that was unread changes the numbers of every label it is under, and only
    /// the database knows which those are.
    pub(super) fn recount_marked(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.detail.marked) {
            self.read_mailbox_lists(true, true, cx);
        }
    }

    /// A background read came back. The selected mail must still open even if the cache was
    /// trimmed while the database was busy.
    fn detail_read(&mut self, read: Read, result: Result<Option<ThreadDetail>, String>, cx: &mut Context<Self>) {
        let current = read.version == self.detail.version && self.selected.as_deref() == Some(read.thread_id.as_str());
        let cacheable = read.version > self.detail.trimmed_through;
        if !current {
            if cacheable {
                match result {
                    Ok(Some(detail)) => self.detail.cache.put(detail),
                    Ok(None) => self.detail.cache.forget(&read.thread_id, read.spam),
                    Err(_) => {}
                }
            }
            return;
        }
        let started = Instant::now();
        let messages = match result {
            Ok(Some(detail)) => {
                self.opened(&detail);
                self.mark_opened(&read.thread_id, Some(detail.summary.is_unread));
                self.recount_marked(cx);
                if cacheable {
                    self.detail.cache.put(detail.clone());
                    self.prefetch_neighbours(&read.thread_id, read.spam, cx);
                }
                detail.messages
            }
            Ok(None) => {
                self.detail.cache.forget(&read.thread_id, read.spam);
                eprintln!("[reader] conversation {} is gone", read.thread_id);
                self.detail.mark_on_open = None;
                Vec::new()
            }
            Err(e) => {
                eprintln!("[reader] {} could not be read: {e}", read.thread_id);
                self.detail.mark_on_open = None;
                let text = self.lang.diagnostic(&e);
                self.toast(ToastKind::Error, text, None, cx);
                Vec::new()
            }
        };
        self.detail.waiting = None;
        match self.selected_thread().cloned() {
            Some(thread) => self.show_messages(thread, read.open_at, messages),
            None => self.reader.thread = None,
        }
        let (asked, spent) = self.detail.stats.get();
        self.detail.stats.set((asked, spent + started.elapsed()));
        cx.notify();
    }

    /// `prefetchNeighbours`: 160ms after an open, the conversations above and below it in the
    /// list are read into memory, unless they are there or too long. A newer open cancels it.
    fn prefetch_neighbours(&mut self, id: &str, spam: bool, cx: &mut Context<Self>) {
        self.detail.prefetch = None;
        let Some(core) = self.mailbox.core.clone() else { return };
        // One cancellable deadline per navigation burst, including a search hit with
        // no neighbours. Do not scan either cache in the frame or scrolling paths.
        self.detail.idle_trim = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(15)).await;
            let _ = this.update(cx, |app, cx| {
                if app.trim_reader_history() {
                    app.with_main_window(cx, |_, window, cx| window.trim_idle_glyphs(cx));
                    // Reading many distinct bodies also warms the database page caches.
                    // Only shrink after actually evicting history, never per message.
                    // A busy connection can delay this work, so keep it off the UI thread.
                    let core = app.mailbox.core.clone();
                    cx.background_spawn(async move {
                        if let Some(core) = core {
                            core.trim_memory();
                        }
                        crate::system::memory::give_back_free_pages();
                    }).detach();
                }
            });
        }));
        let Some(ix) = self.mailbox.threads.iter().position(|t| t.id == id) else { return };
        let ids: Vec<String> = [ix + 1, ix.wrapping_sub(1)]
            .into_iter()
            .filter_map(|i| self.mailbox.threads.get(i))
            .filter(|t| (t.message_count as usize) <= MESSAGE_BUDGET && self.detail.cache.get(&t.id, spam).is_none())
            .map(|t| t.id.clone())
            .collect();
        if ids.is_empty() {
            return;
        }
        self.detail.prefetch = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREFETCH_DELAY).await;
            let details = cx
                .background_spawn(async move { ids.iter().filter_map(|id| core.get_thread_detail(id, spam).ok().flatten()).collect::<Vec<_>>() })
                .await;
            let _ = this.update(cx, |app, _| {
                for detail in details {
                    app.detail.cache.put(detail);
                }
            });
        }));
    }

    /// ⌘K's `selectThread(id, undefined, hit)`: the conversation is read first, in the
    /// background, and checked against the hit; then `found` opens it.
    pub(super) fn open_search_hit(&mut self, item: &SearchResultItem, cx: &mut Context<Self>) {
        self.detail.version += 1;
        let (request, scope) = (self.detail.version, self.list.scope_version());
        let Some(core) = self.mailbox.core.clone() else {
            let found = self.mailbox.sample.iter().find(|t| t.id == item.thread_id).cloned();
            return self.search_hit_found(item, Ok(found), cx);
        };
        let (item, id, spam) = (item.clone(), item.thread_id.clone(), item.is_spam);
        cx.spawn(async move |this, cx| {
            let read = cx.background_spawn(async move { core.get_thread_detail(&id, spam).map_err(|e| e.message().to_owned()) }).await;
            let _ = this.update(cx, |app, cx| {
                // A newer open, or the list moved meanwhile: this one is dropped.
                if request != app.detail.version || (read.is_ok() && scope != app.list.scope_version()) {
                    return;
                }
                let found = read.map(|detail| {
                    let detail = detail.filter(|d| {
                        d.summary.account_id == item.account_id
                            && d.messages.iter().any(|m| {
                                m.id == item.message_id && m.thread_id == item.thread_id && m.account_id == item.account_id && m.is_spam == spam
                            })
                    })?;
                    let thread = Thread::from_summary(detail.summary.clone(), if spam { "spam" } else { "inbox" });
                    app.detail.fresh = Some((detail.summary.is_spam, detail.summary.id.clone()));
                    app.detail.cache.put(detail);
                    Some(thread)
                });
                app.search_hit_found(&item, found, cx);
                if request > app.detail.trimmed_through && app.selected.as_deref() == Some(item.thread_id.as_str()) {
                    app.prefetch_neighbours(&item.thread_id, spam, cx);
                }
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ the reader

    /// Whether the reader waits for the open conversation with nothing to show.
    pub(super) fn reader_waits(&self) -> bool {
        self.selected.is_some()
            && (self.detail.waiting == self.selected
                // Read, and kept back until its bodies are laid out (app/thread_reader.rs).
                || self.reader.pending.as_ref().is_some_and(|p| self.selected.as_deref() == Some(p.thread_id())))
    }

    /// The toolbar without a detail (ThreadReader.tsx, `!activeDetail`): 写邮件 on the left,
    /// the search pill on the right.
    pub(super) fn bare_reader_toolbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme();
        div()
            .h(px(52.))
            .flex_none()
            .px(px(16.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            // No `border-b` here, unlike the open conversation's toolbar (its transparent one
            // leaves 51px to centre in, which puts 写邮件's icon 1px higher than WebKit draws it
            // in this 52px bar).
            .on_mouse_down(MouseButton::Left, |e, window, _| {
                if e.click_count >= 2 { window.titlebar_double_click() } else { window.start_window_move() }
            })
            .child(
                // 返回列表 in the narrow layout (app/layout.rs).
                div().flex().items_center().gap(px(8.)).children(self.back_button(t, cx)).child(
                    icon_pill(t, t.paper, "compose", "square-pen")
                        .tooltip(super::batch_bar::key_tip(self.lang.t("写邮件"), Some("C"), t))
                        .tooltip_show_delay(crate::compose::tooltip::DELAY)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|app, _, window, cx| app.run_compose_action(super::composing::ComposeAction::New, window, cx))),
                ),
            )
            // 搜索 and ⌘K as the reader's width allows (app/layout.rs).
            .child(self.search_pill(t, cx))
    }

    /// The reader with nothing open (ThreadReader.tsx): `flex-1 flex flex-col items-center
    /// justify-center p-8 text-center`, the mail icon in a `w-11 h-11 rounded-2xl bg-wash mb-3`
    /// box, 选择一封邮件开始阅读 (`text-[13.5px] font-medium ink-2`), and under it the keys
    /// (`text-[11.5px] ink-3 mt-1`), each line 1.5 times its size as the page's are.
    pub(super) fn reader_empty_state(&self) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let modifier = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(32.))
            .text_center()
            .child(
                div()
                    .size(px(44.))
                    .mb(px(12.))
                    .rounded(px(16.))
                    .bg(t.wash)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(crate::widgets::icon("mail", 20., t.ink_3)),
            )
            .child(
                div()
                    .text_size(px(13.5))
                    .line_height(px(13.5 * 1.5))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.ink_2)
                    // 待办事项 (`isTodoView`) asks for a to-do instead, without the keys.
                    .child(lang.t(if self.folder == "todos" { "选择一项待办查看原邮件" } else { "选择一封邮件开始阅读" })),
            )
            .when(self.folder != "todos", |d| {
                d.child(
                    div()
                        .mt(px(4.))
                        .text_size(px(12.))
                        .line_height(px(11.5 * 1.5))
                        .text_color(t.ink_3)
                        .child(lang.tf("↑ / ↓ 切换 · E 归档 · L 稍后 · {0} 搜索", &[&format!("{modifier}K")])),
                )
            })
            .into_any_element()
    }

    /// `ReaderSkeleton`: `max-w-[780px] mx-auto px-8 pt-6 space-y-3.5 animate-pulse`.
    pub(super) fn reader_skeleton(&self) -> AnyElement {
        let t = self.theme();
        let started = self.detail.skeleton_since.get().unwrap_or_else(|| {
            let now = Instant::now();
            self.detail.skeleton_since.set(Some(now));
            now
        });
        let bar = |h: f32, w: f32, strong: bool| div().h(px(h)).w(relative(w)).rounded_full().bg(if strong { t.wash_strong } else { t.wash });
        let column = div()
            .w_full()
            .max_w(px(780.))
            .mx_auto()
            .px(px(32.))
            .pt(px(24.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(div().size(px(36.)).flex_none().rounded_full().bg(t.wash_strong))
                    .child(div().flex_1().flex().flex_col().gap(px(8.)).child(bar(12., 1. / 3., true)).child(bar(10., 0.5, false))),
            )
            .child(div().h(px(1.)).bg(t.border))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .pt(px(4.))
                    .child(bar(10., 11. / 12., false))
                    .child(bar(10., 0.8, false))
                    .child(bar(10., 0.6, false)),
            );
        // `animate-pulse` ends at once under Reduce Motion (index.css): each bar at its base.
        let still = self.list.still || crate::motion::reduced_motion();
        div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(column.with_animation("reader-skeleton", Animation::new(Duration::from_secs(2)).repeat(), move |column, _| {
                column.opacity(if still { 1. } else { pulse_opacity(1., Duration::ZERO, started.elapsed()) })
            }))
            .into_any_element()
    }

    /// `--demo list-reader-loading`: the open conversation as it is while its read hasn't
    /// come back (sample mode reads it at once): nothing shown yet, and so not marked read.
    pub(super) fn reader_loading_demo(&mut self) {
        let Some(id) = self.selected.clone() else { return };
        self.detail.version += 1;
        if let Err(e) = self.mailbox.apply(&[id.clone()], ThreadAction::Unread, self.folder) {
            eprintln!("[waftmail-native] {e}");
        }
        self.list.touch();
        self.detail.hold = true;
        self.detail.waiting = Some(id);
        self.reader.thread = None;
    }

    /// Called when the reader shows something else than the skeleton.
    pub(super) fn reader_shown(&self) {
        self.detail.skeleton_since.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use waftmail_core::ThreadSummary;

    #[test]
    fn delayed_reply_follows_only_the_current_read_of_the_requested_conversation() {
        let (_, wait) = oneshot::channel();
        let gate = DelayedReply { first_version: 2, key: (false, "a".into()), wait };
        let read = |version, id: &str, spam| Read { version, thread_id: id.into(), spam, open_at: None };
        assert!(gate.matches(&read(2, "a", false), 2));
        assert!(gate.matches(&read(3, "a", false), 3));
        assert!(!gate.matches(&read(1, "a", false), 1));
        assert!(!gate.matches(&read(2, "a", false), 3));
        assert!(!gate.matches(&read(3, "b", false), 3));
        assert!(!gate.matches(&read(3, "a", true), 3));
    }

    fn detail(id: &str, spam: bool, messages: usize) -> ThreadDetail {
        let summary: ThreadSummary = serde_json::from_value(serde_json::json!({
            "id": id, "accountId": "a", "accountColor": "", "accountEmail": "", "subject": "", "snippet": "",
            "participants": [], "lastDate": 0, "messageCount": messages, "isUnread": false, "isStarred": false,
            "isImportant": false, "inInbox": true, "isArchived": false, "isTrash": false, "isSpam": spam,
            "isSent": false, "isDraft": false, "hasAttachments": false, "trackerCount": 0, "labels": [], "folderId": ""
        }))
        .unwrap_or_else(|e| panic!("summary: {e}"));
        let message: MessageDetail = serde_json::from_value(serde_json::json!({
            "id": "m", "threadId": id, "accountId": "a", "rfcMessageId": "", "subject": "", "snippet": "",
            "from": {"name": "", "email": ""}, "to": [], "cc": [], "bcc": [], "date": 0, "isUnread": false,
            "isStarred": false, "isDraft": false, "isSpam": spam, "htmlBody": "", "textBody": "",
            "trackerCount": 0, "trackerVendors": [], "attachments": []
        }))
        .unwrap_or_else(|e| panic!("message: {e}"));
        ThreadDetail { summary, messages: vec![message; messages] }
    }

    #[test]
    fn hidden_only_keeps_the_open_conversation_and_release_keeps_none() {
        let mut cache = DetailCache::default();
        cache.put(detail("before", false, 2));
        cache.put(detail("open", true, 3));
        cache.put(detail("after", false, 1));
        cache.trim(Some("open"));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get("open", true).unwrap().messages.len(), 3);
        cache.trim(None);
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn the_cache_keeps_twelve_conversations_and_five_hundred_messages() {
        let mut cache = DetailCache::default();
        for i in 0..14 {
            cache.put(detail(&format!("t{i}"), false, 1));
        }
        assert_eq!(cache.len(), 12);
        assert!(cache.get("t0", false).is_none() && cache.get("t1", false).is_none());
        assert!(cache.get("t13", false).is_some());
        // Junk and the rest apart.
        assert!(cache.get("t13", true).is_none());
        // Putting one again makes it the newest.
        cache.put(detail("t2", false, 1));
        cache.put(detail("big", false, 495));
        assert!(cache.get("t2", false).is_some() && cache.get("big", false).is_some());
        assert!(cache.0.iter().map(|d| d.messages.len()).sum::<usize>() <= MESSAGE_BUDGET);
        // One longer than the budget isn't kept, and takes its older copy with it.
        cache.put(detail("huge", false, 501));
        assert!(cache.get("huge", false).is_none());
        cache.forget("t2", false);
        assert!(cache.get("t2", false).is_none());
    }
}
