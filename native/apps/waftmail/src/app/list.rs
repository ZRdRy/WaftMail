//! The list's data, as the app's store keeps it (src/store/useWaftmailStore.ts): `threads`,
//! read a page at a time with `list_threads` for what the list shows (`threadListQuery`: one
//! mailbox or all, a folder role or a label, 未读, 有附件), with `listLimit`,
//! `hasMoreThreads`, `listStatus` and the scope and version checks that drop a read the list
//! no longer wants.
//!
//! - `refreshThreads`: the first `listLimit` again (and one more, to know whether there are
//!   more); with precise changes on a deep page, only the rows that changed (`canPatch`). The
//!   open conversation stays while the list holds it, or while it was opened from outside the
//!   list (`detachedSelection`); otherwise the first one opens, without being marked read.
//! - `loadMoreThreads`: the next 150 before the last one shown, as the end of the list comes
//!   into view (MessageList `nearEnd`), as J reaches it, or from 加载更早的邮件. It waits for
//!   a refresh under way, and reads again when one replaced the list meanwhile.
//! - `refreshAll`: accounts, folders and the list, as much as a change asks for.
//!
//! With the database every read runs on another thread and comes back to the window, which
//! drops it when a newer read or another scope made it stale. The sample mailbox is read the
//! same way, at once.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, AnyElement, AsyncWindowContext, Context, FontWeight, ListOffset, Pixels, WeakEntity, Window};
use waftmail_core::models::SearchResultItem;
use waftmail_core::{DataChange, PageCursor};

use super::toast::ToastKind;

mod row_hover;
pub(crate) use row_hover::{RowHover, RowHovers};
use super::{Row, WaftApp};
use crate::i18n::Lang;
use crate::model::{cursor_after, date_group, read_accounts, read_folders, read_page, Account, Folder, ListScope, Thread, ThreadAction, PAGE_SIZE};

/// At most this many frames to bring a row into view (a few are enough).
const REVEAL_FRAMES: u8 = 30;
/// The list's top padding (`py(px(6.))` in `render_list`, the scroller's `py-1.5`).
const LIST_PAD_TOP: f32 = 6.;
/// What a read made to fail says (`ListData::fail`).
const FAILED_READ: &str = "list_threads failed (a test made it fail)";

/// `listStatus`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Loading,
    Ready,
    Error,
}

/// What one read asks of `list_threads`.
#[derive(Clone, Debug)]
pub(crate) enum Kind {
    /// The first `limit` conversations, and one more.
    Full { limit: usize },
    /// Only these, already listed (`canPatch`), while the list is as it was then.
    Rows { ids: Vec<String>, generation: u64 },
    /// The next page after `before`, and one more.
    More { before: PageCursor },
}

/// One read of the list, with what it was asked under.
#[derive(Clone, Debug)]
pub(crate) struct Read {
    /// `listVersion` when it started.
    pub version: u64,
    /// `listScopeVersion` when it started.
    pub scope_version: u64,
    pub scope: ListScope,
    pub kind: Kind,
}

impl Read {
    fn limit(&self) -> usize {
        match &self.kind {
            Kind::Full { limit } => limit + 1,
            Kind::Rows { ids, .. } => ids.len(),
            Kind::More { .. } => PAGE_SIZE + 1,
        }
    }

    fn before(&self) -> Option<&PageCursor> {
        match &self.kind {
            Kind::More { before } => Some(before),
            _ => None,
        }
    }

    fn ids(&self) -> Option<&[String]> {
        match &self.kind {
            Kind::Rows { ids, .. } => Some(ids),
            _ => None,
        }
    }
}

/// What a read that came back does to the list.
#[derive(Debug)]
pub(crate) enum Done {
    /// Stale: a newer read, or another scope, replaced it.
    Dropped,
    /// The rows read no longer fit the list: the whole list is read instead.
    Full(Read),
    /// The list is now these; `first` when it is the first read of this scope.
    Replaced { threads: Vec<Thread>, first: bool },
    /// The read failed; `clear` when the list had nothing of this scope yet.
    Failed { message: String, clear: bool },
    /// Older conversations, after the ones listed (maybe none: the end was reached).
    Appended(Vec<Thread>),
    /// The next page is read (a refresh replaced the list, or the page was all known).
    MoreAgain,
    /// Loading more stopped: the list moved on.
    MoreStopped,
    MoreFailed(String),
}

/// The next step of loading more.
#[derive(Debug)]
pub(crate) enum MoreStep {
    /// Already loading more.
    Busy,
    /// After the refresh under way.
    Wait,
    Stop,
    Read(Read),
}

/// The store's list state (`threads` itself is `Mailbox::threads`).
pub(crate) struct ListData {
    /// `listLimit`: how many a refresh reads again.
    pub limit: usize,
    /// `hasMoreThreads`.
    pub has_more: bool,
    pub status: Status,
    /// `onlyUnread`, `hasAttachment`: kept across folders and mailboxes, as in the app.
    pub only_unread: bool,
    pub has_attachment: bool,
    /// `listScopeVersion`.
    scope_version: u64,
    /// `listVersion`.
    version: u64,
    /// `loadedListScope`.
    loaded_scope: Option<u64>,
    /// `pageCursor`: the last conversation listed.
    cursor: Option<PageCursor>,
    /// `listRead`: the refresh under way.
    reading: Option<u64>,
    /// Loading more (MessageList's `loadingMoreRef`), for this scope.
    more: Option<u64>,
    /// Loading more waits for the refresh under way.
    more_waiting: bool,
    /// A frame asked for more and it hasn't started yet.
    more_scheduled: bool,
    /// `detachedSelection`: the open conversation stays open across refreshes even if the
    /// list doesn't hold it; with a scope, only while the list shows that scope.
    pub detached: Option<(String, Option<u64>)>,
    /// Bumped whenever what the list holds changes (the store's `threads` identity).
    generation: u64,
    /// `accountsVersion`, `foldersVersion`.
    accounts_version: u64,
    folders_version: u64,
    /// Reads dropped as stale, and refreshes that read only the rows that changed, for the
    /// end-to-end check.
    pub dropped: usize,
    pub patched: usize,
    /// Each read waits this long first (the end-to-end check of stale reads, and the
    /// skeleton's demo).
    pub delay: Option<Duration>,
    /// Every read fails (the error's demo and end-to-end check).
    pub fail: bool,
    /// The skeleton is drawn without pulsing (its demo, compared with a still capture).
    pub still: bool,
    /// When the skeleton showing now appeared (its rows pulse from then).
    pub skeleton_since: std::cell::Cell<Option<Instant>>,
    /// Frames left to bring the open conversation's row wholly into view (`reveal_selected`).
    pub reveal: std::cell::Cell<u8>,
    /// The scroll the last of those frames asked for (a list at its end asks the same again).
    reveal_last: std::cell::Cell<Option<f32>>,
    /// Where the last of those frames left the list: scrolled from there by anything else
    /// (the user, a page loaded at the end), it stops, as `scrollToIndex` runs only once.
    reveal_at: std::cell::Cell<Option<ListOffset>>,
    /// The window's scale factor at the last frame (`reveal_shift` lands rows on its pixels).
    scale: std::cell::Cell<f32>,
    /// Where the last reveal scrolled the list to (pixels from its top), where WebKit's whole
    /// pixel `scrollTop` would be, and where the row's top was there (`rescale_list`).
    revealed: std::cell::Cell<Option<(f32, f32, f32)>>,
    /// The filter chips' width with their gaps and 全部已读's with its words, measured each
    /// frame (`note_filter_widths`) for `useTooNarrow`.
    pub filter_widths: std::cell::Cell<(f32, f32)>,
    /// How far below the title's line box the count's starts, so their baselines meet,
    /// measured each frame (`note_title_baseline`).
    pub count_drop: std::cell::Cell<f32>,
    /// `otpCopied`: the list's code card says 已复制 for 600 ms after 复制.
    pub otp_copied: bool,
    /// The pointer over the rows, eased as the app's CSS eases it (list/row_hover.rs).
    pub row_hover: RowHovers,
}

impl ListData {
    /// The first page, read before the window opened (`Mailbox::open`).
    pub fn new(threads: &[Thread], has_more: bool) -> ListData {
        ListData {
            limit: PAGE_SIZE,
            has_more,
            status: Status::Ready,
            only_unread: false,
            has_attachment: false,
            scope_version: 0,
            version: 0,
            loaded_scope: Some(0),
            cursor: threads.last().map(cursor_after),
            reading: None,
            more: None,
            more_waiting: false,
            more_scheduled: false,
            detached: None,
            generation: 0,
            accounts_version: 0,
            folders_version: 0,
            dropped: 0,
            patched: 0,
            delay: None,
            fail: false,
            still: false,
            skeleton_since: std::cell::Cell::new(None),
            reveal: std::cell::Cell::new(0),
            reveal_last: std::cell::Cell::new(None),
            reveal_at: std::cell::Cell::new(None),
            scale: std::cell::Cell::new(1.),
            revealed: std::cell::Cell::new(None),
            filter_widths: std::cell::Cell::new((0., 0.)),
            count_drop: std::cell::Cell::new(0.),
            otp_copied: false,
            row_hover: RowHovers::default(),
        }
    }

    pub fn scope_version(&self) -> u64 {
        self.scope_version
    }

    /// `++listScopeVersion`, with `listLimit` back to one page where the app resets it
    /// (another folder or mailbox; not 未读 or 有附件). What was loading more stops.
    pub fn new_scope(&mut self, reset_limit: bool) {
        self.scope_version += 1;
        if reset_limit {
            self.limit = PAGE_SIZE;
        }
        self.more = None;
        self.more_waiting = false;
        self.more_scheduled = false;
    }

    /// The list changed in place (a conversation taken out at once).
    pub fn touch(&mut self) {
        self.generation += 1;
    }

    /// `loadingMore`: 正在加载….
    pub fn loading_more(&self) -> bool {
        self.more == Some(self.scope_version)
    }

    /// The list shows what was last asked of it: no read under way.
    pub fn settled(&self) -> bool {
        self.status != Status::Loading && self.reading.is_none() && !self.loading_more() && !self.more_scheduled
    }

    /// A refresh is under way (`listRead`).
    pub fn refreshing(&self) -> bool {
        self.reading.is_some()
    }

    /// The paging state, for an end-to-end check that timed out.
    pub fn paging_state(&self) -> String {
        format!(
            "scope {} loaded {:?} version {} reading {:?} more {:?} waiting {} scheduled {} has_more {} status {:?} limit {}",
            self.scope_version,
            self.loaded_scope,
            self.version,
            self.reading,
            self.more,
            self.more_waiting,
            self.more_scheduled,
            self.has_more,
            self.status,
            self.limit
        )
    }

    /// Whether the end of the list coming into view may load more.
    fn wants_more(&self) -> bool {
        self.has_more
            && !self.loading_more()
            && !self.more_scheduled
            && self.status == Status::Ready
            && self.reading.is_none()
            && self.loaded_scope == Some(self.scope_version)
    }

    /// `refreshThreads(changes)`: the read to make. `threads` is what the list holds.
    pub fn begin_refresh(&mut self, scope: ListScope, changes: Option<&[DataChange]>, threads: &[Thread]) -> Read {
        self.version += 1;
        if self.loaded_scope != Some(self.scope_version) || self.status == Status::Error {
            self.status = Status::Loading;
        }
        // A precise change to rows already on a deep page can only change the loaded prefix
        // if a row leaves the filter or its sort key changes.
        let can_patch = changes.is_some_and(|changes| {
            self.reading.is_none()
                && self.loaded_scope == Some(self.scope_version)
                && self.status == Status::Ready
                && threads.len() == self.limit
                && self.limit > PAGE_SIZE
                && scope.triage.is_none()
                && scope.folder_role == "inbox"
                && scope.folder_id.is_none()
                && !scope.only_unread
                && !scope.has_attachment
                && changes.iter().all(|c| c.thread_ids.is_some() && !c.folders_changed && !c.account_changed)
        });
        let mut ids: Vec<String> = Vec::new();
        if can_patch {
            for id in changes.into_iter().flatten().flat_map(|c| c.thread_ids.iter().flatten()) {
                if !ids.contains(id) {
                    ids.push(id.clone());
                }
            }
        }
        let listed = |id: &String| threads.iter().any(|t| &t.id == id);
        let kind = if !ids.is_empty() && ids.len() <= 50 && ids.iter().all(listed) {
            Kind::Rows { ids, generation: self.generation }
        } else {
            Kind::Full { limit: self.limit }
        };
        self.reading = Some(self.version);
        Read { version: self.version, scope_version: self.scope_version, scope, kind }
    }

    /// 待办事项 lists no conversations here: the list is empty at once.
    pub fn show_nothing(&mut self) {
        self.version += 1;
        self.reading = None;
        self.loaded_scope = Some(self.scope_version);
        self.cursor = None;
        self.has_more = false;
        self.status = Status::Ready;
        self.generation += 1;
    }

    fn end_read(&mut self, version: u64) {
        if self.reading == Some(version) {
            self.reading = None;
        }
    }

    /// What a read that came back does. `threads` is what the list holds now.
    pub fn finish(&mut self, read: &Read, result: Result<Vec<Thread>, String>, threads: &[Thread]) -> Done {
        let done = match &read.kind {
            Kind::More { before } => self.finish_more(read, before, result, threads),
            _ => self.finish_refresh(read, result, threads),
        };
        if matches!(done, Done::Dropped) {
            self.dropped += 1;
        }
        done
    }

    fn finish_refresh(&mut self, read: &Read, result: Result<Vec<Thread>, String>, threads: &[Thread]) -> Done {
        let current = read.version == self.version && read.scope_version == self.scope_version;
        let rows = match result {
            Err(message) => {
                self.end_read(read.version);
                if !current {
                    return Done::Dropped;
                }
                let clear = self.loaded_scope != Some(read.scope_version);
                if clear {
                    self.cursor = None;
                    self.has_more = false;
                    self.generation += 1;
                }
                self.status = Status::Error;
                return Done::Failed { message, clear };
            }
            Ok(rows) => rows,
        };
        if !current {
            self.end_read(read.version);
            return Done::Dropped;
        }
        let (mut rows, patched) = match &read.kind {
            Kind::Rows { ids, generation } => {
                let same = *generation == self.generation
                    && rows.len() == ids.len()
                    && ids.iter().all(|id| {
                        let old = threads.iter().find(|t| &t.id == id);
                        let new = rows.iter().find(|t| &t.id == id);
                        matches!((old, new), (Some(o), Some(n)) if o.date_ms == n.date_ms && o.account_id == n.account_id)
                    });
                if !same {
                    // Still the same read (`return full()`): `listRead` stays under way.
                    return Done::Full(Read { kind: Kind::Full { limit: self.limit }, ..read.clone() });
                }
                let patched: Vec<Thread> =
                    threads.iter().map(|t| rows.iter().find(|r| r.id == t.id).cloned().unwrap_or_else(|| t.clone())).collect();
                self.patched += 1;
                (patched, true)
            }
            _ => (rows, false),
        };
        self.end_read(read.version);
        let limit = match &read.kind {
            Kind::Full { limit } => *limit,
            _ => self.limit,
        };
        let has_more = if patched { self.has_more } else { rows.len() > limit };
        rows.truncate(limit);
        let first = self.loaded_scope != Some(self.scope_version);
        self.loaded_scope = Some(self.scope_version);
        self.cursor = rows.last().map(cursor_after);
        self.has_more = has_more;
        self.status = Status::Ready;
        self.generation += 1;
        Done::Replaced { threads: rows, first }
    }

    /// `loadMoreThreads`, from the start: false when it is already loading more.
    pub fn begin_more(&mut self, scope: Option<ListScope>) -> MoreStep {
        self.more_scheduled = false;
        if self.loading_more() {
            return MoreStep::Busy;
        }
        self.more = Some(self.scope_version);
        self.next_more(scope)
    }

    /// The loop of `loadMoreThreads`: wait for a refresh, or read the next page.
    pub fn next_more(&mut self, scope: Option<ListScope>) -> MoreStep {
        if self.more != Some(self.scope_version) {
            return MoreStep::Stop;
        }
        if self.reading.is_some() {
            self.more_waiting = true;
            return MoreStep::Wait;
        }
        match (scope, self.cursor.clone()) {
            (Some(scope), Some(before)) if self.has_more && self.loaded_scope == Some(self.scope_version) => {
                MoreStep::Read(Read { version: self.version, scope_version: self.scope_version, scope, kind: Kind::More { before } })
            }
            _ => {
                self.more = None;
                MoreStep::Stop
            }
        }
    }

    /// Whether loading more waited for a refresh that has now ended.
    pub fn take_more_waiting(&mut self) -> bool {
        self.reading.is_none() && std::mem::take(&mut self.more_waiting)
    }

    fn finish_more(&mut self, read: &Read, before: &PageCursor, result: Result<Vec<Thread>, String>, threads: &[Thread]) -> Done {
        if read.scope_version != self.scope_version || self.more != Some(self.scope_version) {
            return Done::Dropped;
        }
        let rows = match result {
            Ok(rows) => rows,
            Err(e) => {
                self.more = None;
                return Done::MoreFailed(e);
            }
        };
        // A sync may have replaced the prefix while this page was being read.
        if read.version != self.version {
            return Done::MoreAgain;
        }
        if self.cursor.as_ref() != Some(before) {
            self.more = None;
            return Done::MoreStopped;
        }
        let has_more = rows.len() > PAGE_SIZE;
        let mut page = rows;
        page.truncate(PAGE_SIZE);
        self.cursor = page.last().map(cursor_after);
        let loaded: HashSet<&str> = threads.iter().map(|t| t.id.as_str()).collect();
        let older: Vec<Thread> = page.into_iter().filter(|t| !loaded.contains(t.id.as_str())).collect();
        self.has_more = has_more;
        if !older.is_empty() {
            self.limit += PAGE_SIZE;
            self.generation += 1;
        } else if has_more {
            return Done::MoreAgain;
        }
        self.more = None;
        Done::Appended(older)
    }
}

/// `changedThread`: whether the changes touch the conversation `id` (of `account`).
fn changed(changes: &[DataChange], id: &str, account: Option<&str>) -> bool {
    changes.iter().any(|c| match &c.thread_ids {
        None => account.is_none_or(|a| a == c.account_id),
        Some(ids) => ids.iter().any(|t| t == id),
    })
}

/// [`WaftApp::removes_from_list`] for the folder open (`label` with a label open). Taking out
/// at once what un-archiving, un-snoozing, 不是垃圾邮件 and unstarring in 星标邮件 move away
/// is the window's own (React waits for the refresh); the user chose to keep it (2026-12-13).
fn leaves_list(action: ThreadAction, folder: &str, label_open: bool) -> bool {
    if folder == "todos" {
        return false;
    }
    let home = match action {
        ThreadAction::Archive => Some("archive"),
        ThreadAction::Trash => Some("trash"),
        ThreadAction::Spam => Some("spam"),
        ThreadAction::Snooze(_) => Some("snoozed"),
        ThreadAction::Restore => None,
        ThreadAction::Unarchive | ThreadAction::Unsnooze | ThreadAction::NotSpam => {
            return action.removes_from(folder) && folder != "starred";
        }
        ThreadAction::Unstar => return folder == "starred",
        ThreadAction::Read | ThreadAction::Unread | ThreadAction::Star => return false,
    };
    !(!label_open && home == Some(folder))
}

/// `hasChangedThreads`.
fn has_changed_threads(c: &DataChange) -> bool {
    c.thread_ids.as_ref().is_none_or(|ids| !ids.is_empty())
}

/// `y` on the display's pixels, a half pixel rounded down the screen, as WebKit paints a box.
fn snap_to_device(y: f32, scale: f32) -> f32 {
    let scale = scale.max(1.);
    (y * scale + 0.5).floor() / scale
}

impl WaftApp {
    /// `threadListQuery`: what the list shows (mailbox, folder or label, the 未读 / 有附件
    /// filters), as every read of the list asks `list_threads` for it. None in 待办事项, which
    /// lists no conversations. For other views that take the list's scope (逐封处理).
    pub(super) fn list_scope(&self) -> Option<ListScope> {
        if self.folder == "todos" {
            return None;
        }
        Some(ListScope {
            account_id: self.sidebar.active_account.clone(),
            folder_role: self.folder.to_owned(),
            folder_id: self.open_label().map(str::to_owned),
            only_unread: self.list.only_unread,
            has_attachment: self.list.has_attachment,
            // `effectiveTriageFilter`: 待回复 or a category while the inbox offers it (app/triage.rs).
            triage: self.effective_triage(),
        })
    }

    /// The list shows what was last asked of it.
    pub(super) fn list_settled(&self) -> bool {
        self.list.settled()
    }

    // ------------------------------------------------------------------ rows

    /// The list's rows: a date heading where the date group changes, each conversation, and
    /// 加载更早的邮件 while there are more.
    fn build_rows(&self) -> Vec<Row> {
        let mut rows = Vec::with_capacity(self.mailbox.threads.len() + 8);
        let mut last_group: Option<String> = None;
        self.push_rows(0, &mut last_group, &mut rows);
        if self.list.has_more {
            rows.push(Row::More);
        }
        rows
    }

    fn push_rows(&self, from: usize, last_group: &mut Option<String>, rows: &mut Vec<Row>) {
        push_day_rows(&self.mailbox.threads, from, self.mailbox.now_ms, self.lang, last_group, rows);
    }

    /// MessageList's `useMinuteClock`: the list's `now` moves on once a minute, for the times
    /// on its rows and, when the day changed, its day headings. The sample mailbox keeps the
    /// fixture's `now`, as ui-reference fixes `Date` to it.
    pub(super) fn start_list_clock(&mut self, cx: &mut Context<Self>) {
        if self.mailbox.core.is_none() {
            return;
        }
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(CLOCK_TICK).await;
            let now = chrono::Utc::now().timestamp_millis();
            if this.update(cx, |app, cx| app.list_clock_ticked(now, cx)).is_err() {
                break;
            }
        })
        .detach();
    }

    /// The list's clock at `now_ms`: the rows' times drawn again, and the rows built again
    /// when the day changed (`rows` depends on `dayStart`, not on the minute).
    pub(super) fn list_clock_ticked(&mut self, now_ms: i64, cx: &mut Context<Self>) {
        let tick = clock_tick(self.mailbox.now_ms, now_ms);
        if tick == ClockTick::Same {
            return;
        }
        self.mailbox.now_ms = now_ms;
        if tick == ClockTick::Day {
            self.rebuild_rows();
        }
        cx.notify();
    }

    /// MessageList's `estimateSize`: what a row not drawn yet counts for in the list's height
    /// (and its scrollbar) until it is drawn; 加载更早的邮件 is always laid out there, at its
    /// own height (`py-3` around a `py-1.5` button of 18px lines).
    pub(super) fn row_hints(&self, rows: &[Row]) -> Vec<Pixels> {
        let compact = self.settings.values.list_density == "list";
        rows.iter()
            .map(|row| match row {
                Row::Group(_) => px(26.),
                Row::Thread(_) => px(if compact { 54. } else { 84. }),
                Row::More => px(54.),
            })
            .collect()
    }

    /// The rows built again where the list is scrolled to (the scroller keeps its
    /// `scrollTop` as React re-renders).
    pub(super) fn rebuild_rows(&mut self) {
        let top = self.list_state.logical_scroll_top();
        self.rows = self.build_rows();
        self.list_state.reset_with_size_hints(self.row_hints(&self.rows));
        if top.item_ix > 0 || top.offset_in_item > px(0.) {
            self.list_state.scroll_to(top);
        }
    }

    /// The rows of a list just opened, from its top.
    pub(super) fn rebuild_rows_at_top(&mut self) {
        self.rows = self.build_rows();
        self.list_state.reset_with_size_hints(self.row_hints(&self.rows));
    }

    /// 加载更早的邮件 shown while there are more, and only then.
    fn sync_footer(&mut self) {
        let shown = matches!(self.rows.last(), Some(Row::More));
        let n = self.rows.len();
        if shown && !self.list.has_more {
            self.rows.pop();
            self.list_state.splice(n - 1..n, 0);
        } else if !shown && self.list.has_more {
            self.rows.push(Row::More);
            self.list_state.splice_with_size_hints(n..n, self.row_hints(&[Row::More]));
        }
    }

    /// Older conversations after the ones listed: their rows added at the end, the list
    /// staying where it is.
    fn append_threads(&mut self, older: Vec<Thread>) {
        let footer = matches!(self.rows.last(), Some(Row::More)) as usize;
        let keep = self.rows.len() - footer;
        let mut last_group = self.rows[..keep].iter().rev().find_map(|r| match r {
            Row::Group(g) => Some(g.clone()),
            _ => None,
        });
        let from = self.mailbox.threads.len();
        self.mailbox.threads.extend(older);
        let mut tail = Vec::new();
        self.push_rows(from, &mut last_group, &mut tail);
        if self.list.has_more {
            tail.push(Row::More);
        }
        let old_len = self.rows.len();
        let hints = self.row_hints(&tail);
        self.rows.truncate(keep);
        self.rows.extend(tail);
        self.list_state.splice_with_size_hints(keep..old_len, hints);
    }

    /// The open conversation's row scrolled into view (MessageList's `scrollToIndex(idx,
    /// { align: "auto" })` whenever `selectedThreadId` changes).
    pub(super) fn reveal_selected(&mut self) {
        match self.selected_row() {
            Some(row) => {
                self.list.reveal_last.set(None);
                self.reveal_step(row);
                self.list.reveal_at.set(Some(self.list_state.logical_scroll_top()));
                self.list.reveal.set(REVEAL_FRAMES);
            }
            None => self.list.reveal.set(0),
        }
    }

    fn selected_row(&self) -> Option<usize> {
        let id = self.selected.as_deref()?;
        self.rows.iter().position(|r| matches!(r, Row::Thread(i) if self.mailbox.threads.get(*i).is_some_and(|t| t.id == id)))
    }

    /// How far the list scrolls for `row` as the virtualizer scrolls (`align: "auto"`, with
    /// `scrollPaddingStart: 6` and `scrollPaddingEnd: 14` inside the scroller's `py-1.5`): a
    /// row reaching into the last 8px ends 8px above the bottom, one in the first 12px starts
    /// 12px below the top, any other stays. None while the row isn't drawn.
    ///
    /// As in WebKit: the scroller's size is its snapped height (`offsetHeight`, whole CSS
    /// pixels from its rounded edges), so with the list starting at y 141.5 the 678.5px list
    /// counts as 678; and the rows land on device pixels, a half pixel rounded down the
    /// screen as WebKit paints them. At 1x that is where the list stopped before; at 2x the
    /// rows of a revealed row's list now sit where WebKit's do (they were a device pixel
    /// lower, t16).
    ///
    /// Returns the scroll, the scroll before landing on device pixels, and where the row's top
    /// is after that one.
    fn reveal_shift(&self, row: usize) -> Option<(f32, f32, f32)> {
        let view = self.list_state.viewport_bounds();
        let item = self.list_state.bounds_for_item(row)?;
        if view.size.height <= px(0.) || item.size.height <= px(0.) {
            return None;
        }
        let size = f32::from(view.bottom()).round() - f32::from(view.top()).round();
        // `bounds_for_item` leaves out the list's top padding, which the rows are drawn below.
        let top = f32::from(item.top() - view.top()) + LIST_PAD_TOP;
        let bottom = top + f32::from(item.size.height);
        let shift = if bottom >= size - 8. {
            bottom - (size - 8.)
        } else if top <= 12. {
            top - 12.
        } else {
            return Some((0., 0., 0.));
        };
        let landed = f32::from(view.top()) + top - shift;
        Some((shift + landed - snap_to_device(landed, self.list.scale.get()), shift, landed))
    }

    /// The window moved to a display of another scale factor (`render_window`): a list a reveal
    /// left alone since lands its rows on the new display's pixels, as WebKit paints its whole
    /// pixel `scrollTop` there.
    pub(super) fn rescale_list(&self, scale: f32) {
        if self.list.scale.replace(scale) == scale {
            return;
        }
        let Some((left_at, webkit, landed)) = self.list.revealed.get() else { return };
        let now = -f32::from(self.list_state.scroll_px_offset_for_scrollbar().y);
        if (now - left_at).abs() > 0.01 {
            return;
        }
        let target = webkit - (snap_to_device(landed, scale) - landed);
        self.list.revealed.set(Some((target, webkit, landed)));
        self.list_state.scroll_by(px(target - now));
    }

    /// One step toward the row: exactly when it is drawn, else toward where it would be.
    /// Returns whether it is done: where it should be, or as near as the list goes.
    fn reveal_step(&self, row: usize) -> bool {
        // Before the list's first layout its height is unknown: wait for it rather than scroll
        // as if the list were empty.
        if self.list_state.viewport_bounds().size.height <= px(0.) {
            return false;
        }
        match self.reveal_shift(row) {
            Some((shift, ..)) if shift.abs() < 0.5 => true,
            Some((shift, ..)) if self.list.reveal_last.get().is_some_and(|last| (last - shift).abs() < 0.5) => true,
            Some((shift, raw, landed)) => {
                self.list.reveal_last.set(Some(shift));
                let now = -f32::from(self.list_state.scroll_px_offset_for_scrollbar().y);
                self.list_state.scroll_by(px(shift));
                let left_at = -f32::from(self.list_state.scroll_px_offset_for_scrollbar().y);
                self.list.revealed.set(Some((left_at, now + raw, landed)));
                false
            }
            None => {
                self.list_state.scroll_to_reveal_item(row);
                false
            }
        }
    }

    /// Each frame until the open conversation's row is where `reveal_selected` puts it. Rows
    /// not drawn yet count at their estimate (`row_hints`), so a row far down (one opened as
    /// the window opens) is reached in a frame or two, each scrolling again with what was
    /// measured. At the list's top or end it stays where the list stops.
    pub(super) fn keep_revealing(&self, cx: &mut Context<Self>) {
        let left = self.list.reveal.get();
        if left == 0 {
            return;
        }
        let Some(row) = self.selected_row() else { return self.list.reveal.set(0) };
        // Scrolled meanwhile by something else: that scroll wins.
        if self.list.reveal_at.get().is_some_and(|at| at != self.list_state.logical_scroll_top()) {
            return self.list.reveal.set(0);
        }
        if self.reveal_step(row) {
            return self.list.reveal.set(0);
        }
        self.list.reveal_at.set(Some(self.list_state.logical_scroll_top()));
        self.list.reveal.set(left - 1);
        cx.notify();
    }

    /// From a row being drawn: the end of the list in view loads more (MessageList: the last
    /// row drawn, overscan included, within six of the end).
    pub(super) fn row_drawn(&mut self, ix: usize, cx: &mut Context<Self>) {
        let threads_end = self.rows.len() - matches!(self.rows.last(), Some(Row::More)) as usize;
        if ix + 6 < threads_end || !self.list.wants_more() {
            return;
        }
        self.list.more_scheduled = true;
        let me = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = me.update(cx, |app, cx| app.load_more(cx));
        });
    }

    /// The row under the list: 加载更早的邮件, or 正在加载… while it loads (MessageList:
    /// `py-3`, a `rounded-full` button `px-4 py-1.5 text-[12px] font-medium`).
    pub(super) fn render_more_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let loading = self.list.loading_more();
        let label = if loading { self.lang.t("正在加载…") } else { self.lang.t("加载更早的邮件") };
        div()
            .py(px(12.))
            .flex()
            .justify_center()
            .child(
                div()
                    .id("load-more")
                    .rounded(px(9999.))
                    .bg(t.wash)
                    .px(px(16.))
                    .py(px(6.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink_2)
                    .when(loading, |d| d.opacity(0.5))
                    .when(!loading, |d| {
                        d.hover(|s| s.bg(t.wash_strong).text_color(t.ink)).on_click(cx.listener(|app, _, _, cx| app.load_more(cx)))
                    })
                    .child(label),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------------ reads

    /// Runs a read: on another thread with the database, at once in sample mode. What it
    /// found comes back to [`WaftApp::read_done`].
    fn run_read(&mut self, read: Read, changes: Option<Vec<DataChange>>, cx: &mut Context<Self>) {
        let (delay, fail) = (self.list.delay, self.list.fail);
        let Some(core) = self.mailbox.core.clone() else {
            let rows = if fail {
                Err(FAILED_READ.to_owned())
            } else {
                Ok(self.mailbox.sample_page(&read.scope, read.limit(), read.before(), read.ids()))
            };
            let Some(delay) = delay else { return self.read_done(read, rows, changes, cx) };
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |app, cx| app.read_done(read, rows, changes, cx));
            })
            .detach();
            return;
        };
        let query = read.clone();
        let task = cx.background_spawn(async move {
            if let Some(delay) = delay {
                std::thread::sleep(delay);
            }
            if fail {
                return Err(FAILED_READ.to_owned());
            }
            read_page(&core, &query.scope, query.limit(), query.before(), query.ids())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| app.read_done(read, result, changes, cx));
        })
        .detach();
    }

    fn read_done(&mut self, read: Read, result: Result<Vec<Thread>, String>, changes: Option<Vec<DataChange>>, cx: &mut Context<Self>) {
        match self.list.finish(&read, result, &self.mailbox.threads) {
            Done::Dropped => {}
            Done::Full(read) => return self.run_read(read, changes, cx),
            Done::Replaced { threads, first } => self.list_replaced(threads, first, changes.as_deref()),
            Done::Failed { message, clear } => {
                // MailListError isn't drawn yet.
                eprintln!("[waftmail-native] could not read the list: {message}");
                if clear {
                    self.mailbox.threads.clear();
                    self.rebuild_rows_at_top();
                }
            }
            Done::Appended(older) => {
                if older.is_empty() {
                    self.sync_footer();
                } else {
                    self.append_threads(older);
                }
            }
            Done::MoreAgain => self.continue_more(cx),
            Done::MoreStopped => self.sync_footer(),
            Done::MoreFailed(e) => {
                self.sync_footer();
                let text = self.lang.diagnostic(&e);
                self.toast(ToastKind::Error, text, None, cx);
            }
        }
        if self.list.take_more_waiting() {
            self.continue_more(cx);
        }
        cx.notify();
    }

    /// `refreshThreads(changes)`.
    pub(super) fn refresh_threads(&mut self, changes: Option<&[DataChange]>, cx: &mut Context<Self>) {
        let Some(scope) = self.list_scope() else {
            self.list.show_nothing();
            self.list_replaced(Vec::new(), true, changes);
            cx.notify();
            return;
        };
        let read = self.list.begin_refresh(scope, changes, &self.mailbox.threads);
        self.run_read(read, changes.map(<[DataChange]>::to_vec), cx);
    }

    /// A refresh came back: the list replaced, the open conversation kept or the first one
    /// opened, and read again when it changed.
    fn list_replaced(&mut self, threads: Vec<Thread>, first: bool, changes: Option<&[DataChange]>) {
        let selected = self.selected.clone();
        let in_todos = self.folder == "todos";
        // Its summary, for while the list no longer holds it.
        let open = selected.as_ref().and_then(|id| self.mailbox.thread(id).cloned());
        self.mailbox.threads = threads;
        let scope = self.list.scope_version();
        let listed = |app: &Self, id: &str| app.mailbox.threads.iter().any(|t| t.id == id);
        let keep = selected.as_ref().is_some_and(|id| {
            in_todos
                || listed(self, id)
                || self.list.detached.as_ref().is_some_and(|(d, s)| d == id && s.is_none_or(|s| s == scope))
        });
        let id = if keep {
            selected.clone()
        } else if in_todos || self.narrow() {
            // Narrow, the list shows until a conversation is picked (app/layout.rs).
            None
        } else {
            self.mailbox.threads.first().map(|t| t.id.clone())
        };
        if !keep {
            self.list.detached = None;
        }
        self.mailbox.detached = match &id {
            Some(id) if !listed(self, id) => open.filter(|t| &t.id == id),
            _ => None,
        };
        if first {
            self.rebuild_rows_at_top();
        } else {
            self.rebuild_rows();
        }
        let account = id.as_deref().and_then(|id| self.mailbox.thread(id)).map(|t| t.account_id.clone());
        let read_again = id != selected || id.as_deref().is_some_and(|id| changes.is_none_or(|c| changed(c, id, account.as_deref())));
        let moved = id != selected;
        self.selected = id;
        if read_again {
            if !moved {
                self.keep_open_at();
            }
            self.load_thread();
        }
        if moved {
            self.reveal_selected();
        }
    }

    /// `loadMoreThreads`, as MessageList's `loadMore` calls it.
    pub(super) fn load_more(&mut self, cx: &mut Context<Self>) {
        let step = self.list.begin_more(self.list_scope());
        self.more_step(step, cx);
        cx.notify();
    }

    fn continue_more(&mut self, cx: &mut Context<Self>) {
        let step = self.list.next_more(self.list_scope());
        self.more_step(step, cx);
    }

    fn more_step(&mut self, step: MoreStep, cx: &mut Context<Self>) {
        match step {
            MoreStep::Read(read) => self.run_read(read, None, cx),
            MoreStep::Stop => self.sync_footer(),
            MoreStep::Busy | MoreStep::Wait => {}
        }
    }

    // ------------------------------------------------------------------ scope

    /// The pointer came onto a row or left it (its `on_hover`, which ignores key presses as
    /// CSS `:hover` does); the hover look eases in or out from here (list/row_hover.rs).
    pub(super) fn note_row_hover(&mut self, id: &str, hovered: bool, cx: &mut Context<Self>) {
        if self.list.row_hover.set(id, hovered, Instant::now()) {
            cx.notify();
        }
    }

    /// How far a row is into its hover look now.
    pub(super) fn row_hover(&self, id: &str, now: Instant) -> RowHover {
        self.list.row_hover.at(id, now)
    }

    /// The first page, read before the window opened, as `refreshThreads` takes its result
    /// (`list_replaced`): wide, the first conversation opens, not marked read; narrow or in
    /// the to-dos nothing does, and the list shows until one is picked.
    pub(super) fn open_first_at_start(&mut self) {
        if self.selected.is_some() || self.folder == "todos" || self.narrow() {
            return;
        }
        self.selected = self.mailbox.threads.first().map(|t| t.id.clone());
        if self.selected.is_some() {
            self.load_thread();
        }
    }

    /// `selectFolder` / `selectAccount` after the scope was set: nothing is open until the
    /// list is read, then its first conversation opens, without being marked read.
    pub(super) fn show_new_scope(&mut self, cx: &mut Context<Self>) {
        self.list.new_scope(true);
        // `selectedIds: [], selectionCursor: null` (app/multiselect.rs).
        self.drop_selection();
        self.selected = None;
        self.mailbox.detached = None;
        self.load_thread();
        self.refresh_threads(None, cx);
    }

    /// The sidebar's 待办事项: the to-dos take the list's place (app/todos.rs).
    pub(super) fn show_todos(&mut self, cx: &mut Context<Self>) {
        self.folder = "todos";
        self.drop_selection();
        self.list.new_scope(true);
        self.refresh_threads(None, cx);
    }

    /// `toggleFilterUnread` / `toggleFilterAttachment` (`None` leaves one as it is); 全部
    /// clears both (`clearFilters`).
    pub(super) fn set_filters(&mut self, only_unread: bool, has_attachment: bool, cx: &mut Context<Self>) {
        if (only_unread, has_attachment) == (self.list.only_unread, self.list.has_attachment) {
            return;
        }
        self.list.only_unread = only_unread;
        self.list.has_attachment = has_attachment;
        self.list.new_scope(false);
        self.refresh_threads(None, cx);
        cx.notify();
    }

    /// `selectThread(id)`'s list side: a conversation the list doesn't hold stays open across
    /// refreshes (`detachedSelection`), and its summary is kept for the reader.
    pub(super) fn note_selected(&mut self, id: &str) {
        let listed = self.mailbox.threads.iter().any(|t| t.id == id);
        self.list.detached = (!listed).then(|| (id.to_owned(), None));
        if listed || self.mailbox.detached.as_ref().is_some_and(|t| t.id == id) {
            if listed {
                self.mailbox.detached = None;
            }
            return;
        }
        // With the mail database the reader's read brings its summary (app/detail.rs).
        self.mailbox.detached = match &self.mailbox.core {
            None => self.mailbox.sample.iter().find(|t| t.id == id).cloned(),
            Some(_) => None,
        };
    }

    /// Opening an unread conversation while 未读 is on: it stays open in this scope after it
    /// leaves the list (`detachedSelection = { id, scope }`).
    pub(super) fn note_marked_read(&mut self, id: &str) {
        if self.list.only_unread && self.list.detached.as_ref().is_none_or(|(d, _)| d != id) {
            self.list.detached = Some((id.to_owned(), Some(self.list.scope_version())));
        }
    }

    /// `selectThread(id, undefined, hit)` from ⌘K, once the conversation was read and checked
    /// against the hit (app/detail.rs `open_search_hit`): opened at the message. When it
    /// belongs to another mailbox than the one shown, or is junk while the list isn't (or the
    /// other way round), the list moves to that mailbox's Inbox or Junk.
    pub(super) fn search_hit_found(&mut self, item: &SearchResultItem, found: Result<Option<Thread>, String>, cx: &mut Context<Self>) {
        let spam = item.is_spam;
        let thread = match found {
            Ok(Some(thread)) => thread,
            Ok(None) => return self.toast(ToastKind::Error, self.lang.t("找不到原邮件"), None, cx),
            Err(e) => {
                let text = self.lang.diagnostic(&e);
                return self.toast(ToastKind::Error, text, None, cx);
            }
        };
        // A search hit clears the ticked conversations (app/multiselect.rs).
        self.drop_selection();
        let account_changed = self.sidebar.active_account.as_ref().is_some_and(|a| a != &item.account_id);
        // From 待办事项 too: `setViewMode("inbox")` puts the list back (the palette's `openResult`).
        let scope_changed = account_changed || spam != (self.folder == "spam") || self.folder == "todos";
        if scope_changed {
            if account_changed {
                self.sidebar.active_account = Some(item.account_id.clone());
            }
            self.folder = if spam { "spam" } else { "inbox" };
            self.sidebar.label = None;
            self.list.new_scope(true);
            self.mailbox.threads.clear();
            self.list.touch();
            self.rebuild_rows_at_top();
        }
        if !self.mailbox.threads.iter().any(|t| t.id == thread.id) {
            self.mailbox.detached = Some(thread);
        }
        self.reader.open_at = Some(item.message_id.clone());
        self.select_thread(&item.thread_id);
        // Opened from a search: it stays open across refreshes, whatever the list holds.
        self.list.detached = Some((item.thread_id.clone(), None));
        if scope_changed {
            self.refresh_threads(None, cx);
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ changes

    /// Whether `action` takes conversations out of the list at once (`mutateThreads`:
    /// archive, trash, restore, spam and snooze, unless the folder open is where it puts
    /// them). The window also takes out at once what un-archiving, un-snoozing and 不是垃圾邮件
    /// move away, and what is unstarred in 星标邮件; the refresh that follows settles the rest.
    pub(super) fn removes_from_list(&self, action: ThreadAction) -> bool {
        leaves_list(action, self.folder, self.open_label().is_some())
    }

    /// After a change made at once (`mutateThreads`): the conversations `ids` leave the list
    /// when `removing`, the open one among them gives way to the next, then accounts,
    /// folders and the list are read again (`refreshAfterCommit`).
    pub(super) fn list_changed(&mut self, ids: &[String], removing: bool, before: &[String], current: Option<String>, cx: &mut Context<Self>) {
        if removing {
            self.mailbox.threads.retain(|t| !ids.contains(&t.id));
            self.list.touch();
        }
        self.rebuild_rows();
        if removing {
            self.reselect_after_removal(before, current, ids);
            self.reveal_selected();
        }
        self.refresh_all(None, cx);
    }

    /// `refreshAll(changes)` for the mail code's changes (gathered for 70 ms) and after the
    /// window's own changes. The window isn't needed: kept for the callers.
    pub(super) fn refresh_mailbox(&mut self, changes: Option<&[DataChange]>, _window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_all(changes, cx);
    }

    /// `refreshAll(changes)`: the accounts when one changed (or a conversation did), the
    /// folders and counts of the mailbox shown, and the list when what it shows may have
    /// changed; otherwise the open conversation if it changed.
    pub(super) fn refresh_all(&mut self, changes: Option<&[DataChange]>, cx: &mut Context<Self>) {
        let account = self.sidebar.active_account.clone();
        let visible: Option<Vec<&DataChange>> =
            changes.map(|c| c.iter().filter(|c| account.as_ref().is_none_or(|a| a == &c.account_id)).collect());
        let accounts = changes.is_none_or(|c| c.iter().any(|c| c.account_changed || has_changed_threads(c)));
        let folders = visible.as_ref().is_none_or(|v| v.iter().any(|c| c.folders_changed || has_changed_threads(c)));
        let threads = visible
            .as_ref()
            .is_none_or(|v| v.iter().any(|c| has_changed_threads(c) || (c.folders_changed && self.open_label().is_some())));
        if let (Some(core), true) = (self.mailbox.core.clone(), accounts || folders) {
            if accounts {
                self.list.accounts_version += 1;
            }
            if folders {
                self.list.folders_version += 1;
            }
            let versions = (accounts.then_some(self.list.accounts_version), folders.then_some(self.list.folders_version));
            let task = cx.background_spawn(async move {
                let accounts = versions.0.map(|v| (v, read_accounts(&core)));
                let folders = versions.1.map(|v| (v, read_folders(&core)));
                (accounts, folders)
            });
            cx.spawn(async move |this, cx| {
                let (accounts, folders) = task.await;
                let _ = this.update(cx, |app, cx| app.mailbox_lists_read(accounts, folders, cx));
            })
            .detach();
        }
        if threads {
            self.refresh_threads(changes, cx);
        } else if let (Some(changes), Some(id)) = (changes, self.selected.clone()) {
            let account = self.mailbox.thread(&id).map(|t| t.account_id.clone()).or(account);
            if changed(changes, &id, account.as_deref()) {
                self.keep_open_at();
                self.load_thread();
                cx.notify();
            }
        }
    }

    /// MessageList's `copyOtp`: the code copied, 验证码 … 已复制, and after 600 ms the card
    /// says 复制 again and the conversation is marked read without a toast of its own.
    pub(super) fn copy_list_otp(&mut self, id: String, code: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(code.clone()));
        self.list.otp_copied = true;
        let title = self.lang.tf("验证码 {0} 已复制", &[&code]);
        self.toast(ToastKind::Success, title, None, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let _ = this.update(cx, |app, cx| {
                app.list.otp_copied = false;
                app.apply_quietly(vec![id], ThreadAction::Read, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// `bootstrap`'s `refreshFolders`: the folders and their counts, read off the UI thread
    /// once the window shows the list (Mailbox::open leaves them out). The sidebar shows its
    /// counts and labels when they arrive, as the app's do after its list.
    pub(super) fn read_folders_at_start(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else { return };
        self.list.folders_version += 1;
        let version = self.list.folders_version;
        let task = cx.background_spawn(async move { read_folders(&core) });
        cx.spawn(async move |this, cx| {
            let folders = task.await;
            super::list_perf::phase("folders and counts read");
            let _ = this.update(cx, |app, cx| app.mailbox_lists_read(None, Some((version, folders)), cx));
        })
        .detach();
    }

    /// `refreshAccounts` / `refreshFolders` came back.
    fn mailbox_lists_read(
        &mut self,
        accounts: Option<(u64, Result<Vec<Account>, String>)>,
        folders: Option<(u64, Result<Vec<Folder>, String>)>,
        cx: &mut Context<Self>,
    ) {
        if let Some((version, accounts)) = accounts.filter(|(v, _)| *v == self.list.accounts_version) {
            match accounts {
                Ok(accounts) => self.accounts_read(accounts, version, cx),
                Err(e) => eprintln!("[waftmail-native] could not read the accounts: {e}"),
            }
        }
        if let Some((_, folders)) = folders.filter(|(v, _)| *v == self.list.folders_version) {
            match folders {
                Ok(folders) => {
                    self.mailbox.folders = folders;
                    // An open label that is gone or hidden gives way to the Inbox.
                    self.reload_open_label(cx);
                }
                Err(e) => eprintln!("[waftmail-native] could not read the folders: {e}"),
            }
        }
        cx.notify();
    }

    /// `refreshAccounts`, with `forgetAccounts` for those removed meanwhile.
    fn accounts_read(&mut self, accounts: Vec<Account>, _version: u64, cx: &mut Context<Self>) {
        let key = |a: &Account| (a.id.clone(), a.email.clone(), a.display_name.clone(), a.color.clone());
        let before: Vec<_> = self.mailbox.accounts.iter().map(key).collect();
        let after: Vec<_> = accounts.iter().map(key).collect();
        let gone: Vec<String> =
            self.mailbox.accounts.iter().filter(|a| !accounts.iter().any(|b| b.id == a.id)).map(|a| a.id.clone()).collect();
        // The samples leave as soon as the first real mailbox arrives (`forgetAccounts`).
        let samples_left = self.mailbox.accounts.iter().any(|a| gone.contains(&a.id) && a.provider == "demo")
            && accounts.iter().any(|a| a.provider != "demo");
        self.mailbox.accounts = accounts;
        // Website icons for a mailbox on its own domain that was added (src/domain_icon.rs).
        self.load_domain_icons(cx);
        // The account page and the strip read more of each account (app/mail.rs).
        self.reload_account_details(cx);
        if after != before {
            // New compose windows start from the mailboxes as they are now.
            Self::forget_compose_accounts(cx);
            self.mail.statuses.retain(|s| after.iter().any(|a| a.0 == s.account_id));
        }
        if !gone.is_empty() {
            // Their sender checks and cached conversations (`senderChecks`, `detailCache`).
            self.security.forget_accounts(&gone);
            self.detail.cache.forget_accounts(&gone);
            let open_gone = self.selected.as_deref().and_then(|id| self.mailbox.thread(id)).is_some_and(|t| gone.contains(&t.account_id));
            let n = self.mailbox.threads.len();
            self.mailbox.threads.retain(|t| !gone.contains(&t.account_id));
            if self.mailbox.threads.len() != n {
                self.list.touch();
                self.rebuild_rows();
            }
            // The ticked conversations still listed (`selectedIds`).
            let listed: std::collections::HashSet<String> = self.mailbox.threads.iter().map(|t| t.id.clone()).collect();
            self.multi.selection.retain(|id| listed.contains(id));
            if open_gone {
                self.list.detached = None;
                self.mailbox.detached = None;
                self.selected = None;
                self.load_thread();
            }
        }
        // A mailbox shown that was removed meanwhile.
        if self.sidebar.active_account.as_ref().is_some_and(|id| !self.mailbox.accounts.iter().any(|a| &a.id == id)) {
            self.show_account(None, cx);
        }
        if samples_left {
            let title = self.lang.t("示例邮件已移除");
            self.toast(super::toast::ToastKind::Success, title, None, cx);
        }
    }

    /// Runs `f` once the list shows what was last asked of it (at once if it does).
    pub(super) fn when_list_settled(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.list.settled() {
            return f(self, window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            if list_settles(&this, cx, Duration::from_secs(20)).await {
                let _ = this.update_in(cx, |app, window, cx| f(app, window, cx));
            }
        })
        .detach();
    }
}

/// `useMinuteClock`'s `setInterval(…, 60_000)`.
const CLOCK_TICK: Duration = Duration::from_secs(60);

/// What a tick of the list's clock changes: nothing, the times on the rows, or the day
/// headings too (`sectionBucket` against `dayStart`, which moves with the calendar day).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClockTick {
    Same,
    Times,
    Day,
}

pub(super) fn clock_tick(before_ms: i64, now_ms: i64) -> ClockTick {
    use chrono::TimeZone as _;
    let day = |ms: i64| chrono::Local.timestamp_millis_opt(ms).single().map(|d| d.date_naive());
    if now_ms == before_ms {
        ClockTick::Same
    } else if day(before_ms) != day(now_ms) {
        ClockTick::Day
    } else {
        ClockTick::Times
    }
}

/// MessageList's `rows`, from `from` on: a heading where the day group (`sectionBucket` at
/// `now_ms`) changes, then each conversation.
fn push_day_rows(threads: &[Thread], from: usize, now_ms: i64, lang: Lang, last_group: &mut Option<String>, rows: &mut Vec<Row>) {
    for (i, t) in threads.iter().enumerate().skip(from) {
        let group = date_group(t.date_ms, now_ms, lang);
        if last_group.as_ref() != Some(&group) {
            rows.push(Row::Group(group.clone()));
            *last_group = Some(group);
        }
        rows.push(Row::Thread(i));
    }
}

/// Waits (up to `limit`) until the list shows what was last asked of it.
pub(super) async fn list_settles(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, limit: Duration) -> bool {
    let started = Instant::now();
    loop {
        match this.update(cx, |app, _| app.list.settled()) {
            Ok(true) => return true,
            Ok(false) if started.elapsed() < limit => {}
            _ => return false,
        }
        cx.background_executor().timer(Duration::from_millis(5)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::BodySource;

    fn thread(id: &str, date_ms: i64) -> Thread {
        Thread {
            id: id.into(),
            account_id: "a".into(),
            sender_name: String::new(),
            sender_email: String::new(),
            subject: String::new(),
            snippet: String::new(),
            date_ms,
            unread: false,
            starred: false,
            attachments: false,
            message_count: 1,
            labels: Vec::new(),
            otp: None,
            body: BodySource::Stored,
            folder: "inbox".into(),
            snooze_until: None,
            previous_folder: None,
            is_draft: false,
            folder_id: "a:inbox".into(),
            archived: false,
            needs_reply: false,
            triage_category: None,
            security_risk: None,
            answered: false,
        }
    }

    /// `n` conversations, newest first, from `start`.
    fn page(start: usize, n: usize) -> Vec<Thread> {
        (start..start + n).map(|i| thread(&format!("t{i:05}"), 1_000_000 - i as i64)).collect()
    }

    fn replaced(done: Done) -> (Vec<Thread>, bool) {
        match done {
            Done::Replaced { threads, first } => (threads, first),
            other => panic!("expected Replaced, got {other:?}"),
        }
    }

    fn read(step: MoreStep) -> Read {
        match step {
            MoreStep::Read(read) => read,
            other => panic!("expected a read, got {other:?}"),
        }
    }

    /// The list as Mailbox::open leaves it: one page of the unified Inbox, more after it.
    fn opened() -> (ListData, Vec<Thread>) {
        let threads = page(0, PAGE_SIZE);
        (ListData::new(&threads, true), threads)
    }

    /// t16: the list starts at y 141.5, so WebKit's whole pixel `scrollTop` leaves the rows
    /// at half pixels, drawn a half pixel lower at 1x and where they are at 2x.
    #[test]
    fn revealed_rows_land_on_device_pixels_as_webkit_paints_them() {
        assert_eq!(snap_to_device(727.5, 1.), 728.);
        assert_eq!(snap_to_device(727.5, 2.), 727.5);
        assert_eq!(snap_to_device(727.25, 2.), 727.5);
        assert_eq!(snap_to_device(727.2, 1.), 727.);
        assert_eq!(snap_to_device(727.5, 0.), 728.);
    }

    #[test]
    fn the_day_headings_move_on_when_the_minute_clock_crosses_midnight() {
        use chrono::TimeZone as _;
        let at = |day: u32, h: u32, m: u32| chrono::Local.with_ymd_and_hms(2026, 12, day, h, m, 0).single().unwrap().timestamp_millis();
        // Monday 14 December 2026, local time, newest first.
        let threads = [thread("late", at(14, 23, 50)), thread("morning", at(14, 8, 0)), thread("sunday", at(13, 12, 0)), thread("thursday", at(10, 9, 0))];
        let rows = |now_ms: i64| {
            let mut rows = Vec::new();
            push_day_rows(&threads, 0, now_ms, Lang::ZhCn, &mut None, &mut rows);
            rows.iter()
                .map(|row| match row {
                    Row::Group(label) => label.clone(),
                    Row::Thread(i) => threads[*i].id.clone(),
                    Row::More => "more".into(),
                })
                .collect::<Vec<_>>()
        };
        // A fake clock at 23:58, then a tick a minute (`setInterval(…, 60_000)`) to 00:02.
        let mut now = at(14, 23, 58);
        let mut shown = rows(now);
        assert_eq!(shown, ["今天", "late", "morning", "昨天", "sunday", "本周", "thursday"]);
        let mut ticks = Vec::new();
        for _ in 0..4 {
            let next = now + 60_000;
            let tick = clock_tick(now, next);
            // What `list_clock_ticked` does: the rows are built again only when the day moved.
            if tick == ClockTick::Day {
                shown = rows(next);
            }
            ticks.push(tick);
            now = next;
        }
        assert_eq!(ticks, [ClockTick::Times, ClockTick::Day, ClockTick::Times, ClockTick::Times]);
        assert_eq!(shown, ["昨天", "late", "morning", "本周", "sunday", "thursday"]);
        assert_eq!(rows(now), shown, "nothing else moves after midnight");
        // The sample mailbox's clock doesn't move.
        assert_eq!(clock_tick(now, now), ClockTick::Same);
        // English headings come from the same groups.
        let mut english = Vec::new();
        push_day_rows(&threads[..1], 0, now, Lang::En, &mut None, &mut english);
        assert!(matches!(&english[0], Row::Group(label) if label == "Yesterday"));
    }

    #[test]
    fn un_archiving_unsnoozing_not_spam_and_unstarring_leave_their_folder_at_once() {
        use ThreadAction::*;
        // The window's own: they leave the folder they no longer belong in at once.
        assert!(leaves_list(Unarchive, "archive", false));
        assert!(leaves_list(Unsnooze, "snoozed", false));
        assert!(leaves_list(NotSpam, "spam", false));
        assert!(leaves_list(Unstar, "starred", false));
        // Elsewhere they stay until the refresh says otherwise.
        assert!(!leaves_list(Unarchive, "inbox", false));
        assert!(!leaves_list(Unsnooze, "inbox", false));
        assert!(!leaves_list(NotSpam, "inbox", false));
        assert!(!leaves_list(Unstar, "inbox", false));
        assert!(!leaves_list(Unarchive, "starred", false));
        // As `mutateThreads`: archive and the rest leave unless the folder is where they go.
        assert!(leaves_list(Archive, "inbox", false));
        assert!(!leaves_list(Archive, "archive", false));
        assert!(leaves_list(Archive, "label", true));
        assert!(!leaves_list(Read, "inbox", false));
        assert!(!leaves_list(Archive, "todos", false));
    }

    #[test]
    fn a_refresh_reads_one_more_than_the_limit_and_keeps_the_limit() {
        let (mut list, threads) = opened();
        let r = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(matches!(r.kind, Kind::Full { limit: PAGE_SIZE }));
        assert_eq!(r.limit(), PAGE_SIZE + 1);
        assert!(!list.settled());
        let (rows, first) = replaced(list.finish(&r, Ok(page(0, PAGE_SIZE + 1)), &threads));
        assert_eq!(rows.len(), PAGE_SIZE);
        assert!(!first, "the scope was already loaded");
        assert!(list.has_more);
        assert!(list.settled());
        // Exactly the limit: nothing more.
        let r = list.begin_refresh(ListScope::inbox(), None, &rows);
        let (rows, _) = replaced(list.finish(&r, Ok(page(0, PAGE_SIZE)), &rows));
        assert_eq!(rows.len(), PAGE_SIZE);
        assert!(!list.has_more);
    }

    #[test]
    fn loading_more_appends_the_next_page_and_raises_the_limit() {
        let (mut list, mut threads) = opened();
        let r = read(list.begin_more(Some(ListScope::inbox())));
        assert_eq!(r.before().map(|c| c.id.as_str()), Some("t00149"));
        assert_eq!(r.limit(), PAGE_SIZE + 1);
        assert!(list.loading_more());
        assert!(matches!(list.begin_more(Some(ListScope::inbox())), MoreStep::Busy), "one at a time");
        let Done::Appended(older) = list.finish(&r, Ok(page(PAGE_SIZE, PAGE_SIZE + 1)), &threads) else { panic!() };
        assert_eq!(older.len(), PAGE_SIZE);
        threads.extend(older);
        assert_eq!(list.limit, 2 * PAGE_SIZE);
        assert!(list.has_more);
        assert!(!list.loading_more());
        // The last page: fewer than a page, nothing after it.
        let r = read(list.begin_more(Some(ListScope::inbox())));
        let Done::Appended(older) = list.finish(&r, Ok(page(2 * PAGE_SIZE, 20)), &threads) else { panic!() };
        threads.extend(older);
        assert_eq!(threads.len(), 2 * PAGE_SIZE + 20);
        assert!(!list.has_more);
        assert!(matches!(list.begin_more(Some(ListScope::inbox())), MoreStep::Stop));
        // A refresh now reads everything loaded again.
        let r = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(matches!(r.kind, Kind::Full { limit } if limit == 3 * PAGE_SIZE));
    }

    #[test]
    fn a_page_of_known_conversations_reads_the_next_one() {
        let (mut list, threads) = opened();
        let r = read(list.begin_more(Some(ListScope::inbox())));
        // Every one of them is listed already (they moved up meanwhile).
        assert!(matches!(list.finish(&r, Ok(page(0, PAGE_SIZE + 1)), &threads), Done::MoreAgain));
        let r = read(list.next_more(Some(ListScope::inbox())));
        assert_eq!(r.before().map(|c| c.id.as_str()), Some("t00149"), "the cursor moved to the page's end");
    }

    #[test]
    fn loading_more_waits_for_a_refresh_and_reads_again_after_one() {
        let (mut list, threads) = opened();
        let refresh = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(matches!(list.begin_more(Some(ListScope::inbox())), MoreStep::Wait));
        let (threads, _) = replaced(list.finish(&refresh, Ok(page(0, PAGE_SIZE + 1)), &threads));
        assert!(list.take_more_waiting());
        let more = read(list.next_more(Some(ListScope::inbox())));
        // A sync replaced the list while the page was being read: read the page again.
        let refresh = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(matches!(list.finish(&more, Ok(page(PAGE_SIZE, PAGE_SIZE + 1)), &threads), Done::MoreAgain));
        assert!(matches!(list.next_more(Some(ListScope::inbox())), MoreStep::Wait));
        let (threads, _) = replaced(list.finish(&refresh, Ok(page(0, PAGE_SIZE + 1)), &threads));
        assert!(list.take_more_waiting());
        let more = read(list.next_more(Some(ListScope::inbox())));
        assert!(matches!(list.finish(&more, Ok(page(PAGE_SIZE, PAGE_SIZE + 1)), &threads), Done::Appended(ref o) if o.len() == PAGE_SIZE));
    }

    #[test]
    fn a_refresh_arriving_mid_page_never_stalls_or_drops_the_page() {
        // The refresh (a change from the mail code) starts while the page is being read and
        // comes back first: the page, read against the old list, is read again after it.
        let (mut list, threads) = opened();
        let more = read(list.begin_more(Some(ListScope::inbox())));
        let refresh = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(!list.wants_more() && list.loading_more());
        let (threads, _) = replaced(list.finish(&refresh, Ok(page(0, PAGE_SIZE + 1)), &threads));
        assert!(!list.take_more_waiting(), "the page didn't wait: it is under way");
        assert!(list.loading_more() && !list.settled(), "the page is still under way");
        assert!(matches!(list.finish(&more, Ok(page(PAGE_SIZE, PAGE_SIZE + 1)), &threads), Done::MoreAgain));
        let again = read(list.next_more(Some(ListScope::inbox())));
        assert_eq!(again.before().map(|c| c.id.as_str()), Some("t00149"));
        let Done::Appended(older) = list.finish(&again, Ok(page(PAGE_SIZE, PAGE_SIZE + 1)), &threads) else { panic!() };
        assert_eq!(older.len(), PAGE_SIZE);
        assert_eq!(list.limit, 2 * PAGE_SIZE);
        assert!(list.settled() && list.has_more);

        // A precise change on a deep page (only its rows read) arriving mid-page, the page
        // back first: the page waits for the rows, then is read.
        let (mut list, threads) = deep();
        let more = read(list.begin_more(Some(ListScope::inbox())));
        let changes = [change(Some(&["t00200"]))];
        let refresh = list.begin_refresh(ListScope::inbox(), Some(&changes), &threads);
        assert!(matches!(refresh.kind, Kind::Rows { .. }), "{:?}", refresh.kind);
        assert!(matches!(list.finish(&more, Ok(page(3 * PAGE_SIZE, PAGE_SIZE + 1)), &threads), Done::MoreAgain));
        assert!(matches!(list.next_more(Some(ListScope::inbox())), MoreStep::Wait));
        let (threads, _) = replaced(list.finish(&refresh, Ok(vec![thread("t00200", 1_000_000 - 200)]), &threads));
        assert_eq!(threads.len(), 3 * PAGE_SIZE);
        assert!(list.take_more_waiting());
        let again = read(list.next_more(Some(ListScope::inbox())));
        let Done::Appended(older) = list.finish(&again, Ok(page(3 * PAGE_SIZE, PAGE_SIZE + 1)), &threads) else { panic!() };
        assert_eq!(older.len(), PAGE_SIZE);
        assert_eq!(list.limit, 4 * PAGE_SIZE);
        assert!(list.settled());

        // Two refreshes overlapping the page, the older one back last: still one page, read
        // once the newest refresh is back.
        let (mut list, threads) = opened();
        let more = read(list.begin_more(Some(ListScope::inbox())));
        let older_refresh = list.begin_refresh(ListScope::inbox(), None, &threads);
        let newer_refresh = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(matches!(list.finish(&more, Ok(page(PAGE_SIZE, PAGE_SIZE + 1)), &threads), Done::MoreAgain));
        assert!(matches!(list.next_more(Some(ListScope::inbox())), MoreStep::Wait));
        let (threads, _) = replaced(list.finish(&newer_refresh, Ok(page(0, PAGE_SIZE + 1)), &threads));
        assert!(list.take_more_waiting());
        let again = read(list.next_more(Some(ListScope::inbox())));
        assert!(matches!(list.finish(&older_refresh, Ok(page(0, PAGE_SIZE + 1)), &threads), Done::Dropped));
        assert!(matches!(list.finish(&again, Ok(page(PAGE_SIZE, PAGE_SIZE + 1)), &threads), Done::Appended(ref o) if o.len() == PAGE_SIZE));
        assert!(list.settled());
    }

    #[test]
    fn a_read_for_another_scope_is_dropped() {
        let (mut list, threads) = opened();
        let unified = list.begin_refresh(ListScope::inbox(), None, &threads);
        // The user picks a mailbox, then a folder, before the first read came back.
        list.new_scope(true);
        let account = ListScope { account_id: Some("b".into()), ..ListScope::inbox() };
        let first = list.begin_refresh(account.clone(), None, &threads);
        list.new_scope(true);
        let archive = ListScope { folder_role: "archive".into(), ..account };
        let last = list.begin_refresh(archive, None, &threads);
        assert_eq!(list.status, Status::Loading);
        assert!(matches!(list.finish(&unified, Ok(page(0, 3)), &threads), Done::Dropped));
        assert!(matches!(list.finish(&first, Ok(page(0, 3)), &threads), Done::Dropped));
        assert!(!list.settled(), "the last read is still under way");
        let (rows, first_of_scope) = replaced(list.finish(&last, Ok(page(500, 2)), &threads));
        assert_eq!(rows.len(), 2);
        assert!(first_of_scope);
        assert!(!list.has_more);
        assert_eq!(list.dropped, 2);
        assert!(list.settled());
        // A page asked for before a filter changed is dropped too.
        let (mut list, threads) = opened();
        let more = read(list.begin_more(Some(ListScope::inbox())));
        list.only_unread = true;
        list.new_scope(false);
        assert!(!list.loading_more());
        let refresh = list.begin_refresh(ListScope { only_unread: true, ..ListScope::inbox() }, None, &threads);
        assert!(matches!(list.finish(&more, Ok(page(PAGE_SIZE, 10)), &threads), Done::Dropped));
        assert_eq!(list.limit, PAGE_SIZE, "a filter keeps the limit, and nothing was appended");
        let _ = replaced(list.finish(&refresh, Ok(page(0, 5)), &threads));
    }

    #[test]
    fn a_failed_first_read_of_a_scope_empties_the_list() {
        let (mut list, threads) = opened();
        list.new_scope(true);
        let r = list.begin_refresh(ListScope { folder_role: "sent".into(), ..ListScope::inbox() }, None, &threads);
        assert!(matches!(list.finish(&r, Err("disk".into()), &threads), Done::Failed { clear: true, .. }));
        assert_eq!(list.status, Status::Error);
        assert!(!list.has_more);
        // Once loaded, a failed refresh keeps what is shown.
        let (mut list, threads) = opened();
        let r = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(matches!(list.finish(&r, Err("disk".into()), &threads), Done::Failed { clear: false, .. }));
        assert!(list.has_more);
    }

    fn change(ids: Option<&[&str]>) -> DataChange {
        DataChange {
            account_id: "a".into(),
            account_changed: false,
            folders_changed: false,
            thread_ids: ids.map(|ids| ids.iter().map(|s| s.to_string()).collect()),
        }
    }

    /// Three pages loaded, as after scrolling.
    fn deep() -> (ListData, Vec<Thread>) {
        let (mut list, mut threads) = opened();
        for _ in 0..2 {
            let r = read(list.begin_more(Some(ListScope::inbox())));
            let Done::Appended(older) = list.finish(&r, Ok(page(threads.len(), PAGE_SIZE + 1)), &threads) else { panic!() };
            threads.extend(older);
        }
        (list, threads)
    }

    #[test]
    fn precise_changes_on_a_deep_page_read_only_those_rows() {
        let (mut list, threads) = deep();
        let changes = [change(Some(&["t00200", "t00010"]))];
        let r = list.begin_refresh(ListScope::inbox(), Some(&changes), &threads);
        let Kind::Rows { ids, .. } = &r.kind else { panic!("{:?}", r.kind) };
        assert_eq!(ids, &["t00200", "t00010"]);
        let mut read_back = vec![thread("t00200", 1_000_000 - 200), thread("t00010", 1_000_000 - 10)];
        read_back[0].unread = true;
        let (rows, _) = replaced(list.finish(&r, Ok(read_back), &threads));
        assert_eq!(rows.len(), 3 * PAGE_SIZE);
        assert!(rows[200].unread);
        assert!(list.has_more, "kept from before");
        // A row whose date moved: the whole list is read instead, in the same read.
        let changes = [change(Some(&["t00300"]))];
        let r = list.begin_refresh(ListScope::inbox(), Some(&changes), &rows);
        assert!(matches!(r.kind, Kind::Rows { .. }));
        let Done::Full(full) = list.finish(&r, Ok(vec![thread("t00300", 2_000_000)]), &rows) else { panic!() };
        assert!(matches!(full.kind, Kind::Full { limit } if limit == 3 * PAGE_SIZE));
        assert!(!list.settled(), "still the same refresh");
        let _ = replaced(list.finish(&full, Ok(page(0, 3 * PAGE_SIZE + 1)), &rows));
        assert!(list.settled());
    }

    #[test]
    fn other_changes_read_the_whole_list() {
        let (mut list, threads) = deep();
        // Not all listed, more than 50, or the whole account.
        let unknown = [change(Some(&["t09999"]))];
        let many: Vec<String> = (0..51).map(|i| format!("t{i:05}")).collect();
        let many_refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let many = [change(Some(&many_refs))];
        let whole = [change(None)];
        for changes in [&unknown[..], &many[..], &whole[..]] {
            let r = list.begin_refresh(ListScope::inbox(), Some(changes), &threads);
            assert!(matches!(r.kind, Kind::Full { .. }), "{changes:?}");
            let _ = list.finish(&r, Ok(threads.clone()), &threads);
        }
        // Only the unfiltered Inbox is patched.
        let (mut list, threads) = deep();
        let one = [change(Some(&["t00001"]))];
        let r = list.begin_refresh(ListScope { only_unread: true, ..ListScope::inbox() }, Some(&one), &threads);
        assert!(matches!(r.kind, Kind::Full { .. }));
        // Nor on the first page.
        let (mut list, threads) = opened();
        let r = list.begin_refresh(ListScope::inbox(), Some(&one), &threads);
        assert!(matches!(r.kind, Kind::Full { .. }));
    }

    #[test]
    fn a_new_folder_or_mailbox_starts_from_one_page() {
        let (mut list, threads) = deep();
        assert_eq!(list.limit, 3 * PAGE_SIZE);
        list.only_unread = true;
        list.new_scope(false);
        assert_eq!(list.limit, 3 * PAGE_SIZE, "a filter keeps listLimit");
        list.new_scope(true);
        assert_eq!(list.limit, PAGE_SIZE);
        let r = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(matches!(r.kind, Kind::Full { limit: PAGE_SIZE }));
        assert_eq!(list.status, Status::Loading);
    }

    #[test]
    fn the_end_of_the_list_loads_more_only_when_the_list_is_ready() {
        let (mut list, threads) = opened();
        assert!(list.wants_more());
        let r = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(!list.wants_more(), "a refresh is under way");
        let _ = list.finish(&r, Ok(page(0, PAGE_SIZE + 1)), &threads);
        assert!(list.wants_more());
        list.new_scope(true);
        let _ = list.begin_refresh(ListScope::inbox(), None, &threads);
        assert!(!list.wants_more(), "the rows drawn are the last scope's");
    }
}
