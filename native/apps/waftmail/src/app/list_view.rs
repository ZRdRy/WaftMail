//! What the list area shows besides its rows, as MessageList draws it
//! (src/components/MessageList.tsx): the skeleton while the first read of a scope is under way
//! (`ListSkeleton`), the empty state with its copy per folder and 清除筛选 (`EMPTY_COPY`), and
//! the read error, centered when nothing is listed or above the rows (`MailListError`); and
//! 全部已读 (`markFolderRead`), which marks everything unread in the scope read, loaded or not,
//! with 撤销 (`restore_unread`).
//!
//! `--demo list-loading`, `list-error`, `list-error-inline`, `list-empty-<role>`,
//! `list-filter-unread`, `list-filter-attachment` and `list-filter-both` show each state on the
//! sample mailbox, as ui-reference/main-window.tsx shows them in the app.

use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, relative, Animation, AnimationExt, AnyElement, Context, Div, FontWeight, Window};
use waftmail_core::models::{FolderReadResult, SyncStatusPayload};

use super::layout::text_width;
use super::list::Status;
use super::mail::AccountDetails;
use super::toast::ToastKind;
use super::{MenuAction, WaftApp};
use crate::model::{ListScope, ThreadAction};
use crate::motion::CubicBezier;
use crate::widgets::icon;

/// MessageList's `EMPTY_COPY`: what an empty system folder says.
pub(crate) const EMPTY_COPY: &[(&str, &str)] = &[
    ("inbox", "收件箱已清空"),
    ("starred", "还没有星标邮件"),
    ("snoozed", "没有稍后处理的邮件"),
    ("sent", "还没有已发送的邮件"),
    ("drafts", "没有草稿"),
    ("archive", "归档里还没有邮件"),
    ("spam", "没有垃圾邮件"),
    ("trash", "废纸篓是空的"),
];

/// What the list area shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListView {
    /// `firstLoad`: nothing listed while the first read of this scope, or the first mail of a
    /// mailbox, is under way.
    Skeleton,
    /// `emptyList`: read, and nothing in it; `clear` offers 清除筛选.
    Empty { text: &'static str, clear: bool },
    /// The read failed and nothing is listed: `MailListError` centered.
    Error,
    /// The rows, under `MailListError` when the last refresh failed.
    Rows { error: bool },
}

/// Tailwind's `animate-pulse` curve: `cubic-bezier(0.4, 0, 0.6, 1)`, run on each half.
const PULSE: CubicBezier = CubicBezier(0.4, 0., 0.6, 1.);
const PULSE_PERIOD: f32 = 2.;

/// A skeleton row's opacity `elapsed` after the skeleton appeared: `animate-pulse`
/// (`@keyframes pulse { 50% { opacity: .5 } }`, 2 s, infinite) on a row whose own opacity is
/// `base`, starting `delay` later (`animationDelay: i * 70ms`); before that, its own.
pub(crate) fn pulse_opacity(base: f32, delay: Duration, elapsed: Duration) -> f32 {
    let Some(running) = elapsed.checked_sub(delay) else { return base };
    let phase = (running.as_secs_f32() % PULSE_PERIOD) / PULSE_PERIOD;
    if phase < 0.5 {
        base + (0.5 - base) * PULSE.at(phase * 2.)
    } else {
        0.5 + (base - 0.5) * PULSE.at((phase - 0.5) * 2.)
    }
}

/// `useTooNarrow` for 全部已读: the chips, the 6px gap and the button with its words wider
/// than the filter row (the list less its 1px right border and `px-3`) leave the icon alone.
pub(crate) fn mark_read_icon_only(list_width: f32, chips: f32, full: f32) -> bool {
    chips + 6. + full > list_width - 1. - 24.
}

/// Where a line of `text` in the interface font puts its baseline below the top of its line
/// box, as gpui paints it (text_system/line.rs `paint_line`): half the leading, then the
/// shaped line's ascent. For lining up texts by baseline (`items-baseline`), which gpui's
/// layout can't do itself: it aligns flex items by their bottom edges.
pub(super) fn line_baseline(
    window: &Window,
    text: &str,
    size: f32,
    line_height: f32,
    weight: FontWeight,
    letter_spacing: f32,
    features: Option<gpui::FontFeatures>,
) -> f32 {
    let text = if text.is_empty() { " " } else { text };
    let mut font = gpui::font(".SystemUIFont");
    font.weight = weight;
    if let Some(features) = features {
        font.features = features;
    }
    let run = gpui::TextRun {
        letter_spacing: px(letter_spacing),
        len: text.len(),
        font,
        color: gpui::black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window.text_system().shape_line(text.to_string().into(), px(size), &[run], None);
    f32::from((px(line_height) - line.ascent - line.descent) / 2. + line.ascent)
}

/// The first mail of a mailbox is on its way: that nothing is listed does not mean there is none.
fn first_mail_comes<'a>(mut syncs: impl Iterator<Item = &'a SyncStatusPayload>, accounts: &[AccountDetails]) -> bool {
    syncs.any(|s| s.state == "syncing" && accounts.iter().any(|a| a.id == s.account_id && a.last_synced_at.is_none()))
}

/// What the list's toasts and menus ask of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ListAction {
    /// 全部已读's 撤销: these messages unread again (`restore_unread`); in sample mode, the
    /// conversations.
    RestoreUnread(Vec<String>),
}

impl WaftApp {
    /// What the list area shows now (MessageList: `listStatus`, `firstLoad`, `emptyList`).
    pub(super) fn list_view(&self) -> ListView {
        // 待办事项 has a view of its own in the app (not built here): nothing is said.
        if self.folder == "todos" {
            return ListView::Rows { error: false };
        }
        let empty = self.mailbox.threads.is_empty();
        match self.list.status {
            Status::Error if empty => ListView::Error,
            Status::Loading if empty => ListView::Skeleton,
            Status::Ready if empty && !self.filters_active() && first_mail_comes(self.visible_syncs(), &self.mail.details) => ListView::Skeleton,
            Status::Ready if empty => {
                // `filtersActive`, with 待回复 / 分类 (app/triage.rs).
                let filters = self.filters_active();
                let text = if filters {
                    "没有符合筛选条件的邮件"
                } else if self.open_label().is_some() {
                    "这个文件夹还是空的"
                } else {
                    EMPTY_COPY.iter().find(|(role, _)| *role == self.folder).map_or("这里还没有邮件", |(_, text)| text)
                };
                ListView::Empty { text, clear: filters }
            }
            status => ListView::Rows { error: status == Status::Error },
        }
    }

    /// The list area under the filters: `rows` (the list and its scrollbar), or what MessageList
    /// shows instead, with the read error above the rows when a refresh failed.
    pub(super) fn list_area(&self, rows: Div, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.keep_revealing(cx);
        let view = self.list_view();
        if view != ListView::Skeleton {
            self.list.skeleton_since.set(None);
        }
        match view {
            ListView::Error => vec![self.list_error(true, cx)],
            ListView::Rows { error } => {
                let mut out: Vec<AnyElement> = error.then(|| self.list_error(false, cx)).into_iter().collect();
                out.push(rows.into_any_element());
                out
            }
            ListView::Skeleton => vec![self.list_skeleton()],
            ListView::Empty { text, clear } => vec![self.list_empty(text, clear, cx)],
        }
    }

    /// `MailListError`: 邮件列表加载失败 and 重试, centered (`flex-1 flex-col`, `px-4`) or as a
    /// strip above the rows (`mx-3 my-2`, `rounded-lg`, wash, `px-3 py-1.5`).
    pub(super) fn list_error(&self, centered: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        // PressButton variant="subtle", size sm.
        let retry = div()
            .id("list-retry")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(28.))
            .px(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.wash)
            .text_color(t.ink)
            .text_size(px(12.))
            .line_height(px(18.))
            .font_weight(FontWeight::MEDIUM)
            .hover(|s| s.bg(t.wash_strong))
            .child(lang.t("重试"))
            .on_click(cx.listener(|app, _, _, cx| {
                app.refresh_threads(None, cx);
                cx.notify();
            }));
        let row = div().flex().items_center().gap(px(10.)).text_size(px(13.)).line_height(px(19.5)).text_color(t.ink_2);
        let row = if centered {
            row.flex_1().min_h_0().flex_col().justify_center().px(px(16.))
        } else {
            row.flex_none().mx(px(12.)).my(px(8.)).justify_between().rounded(px(8.)).bg(t.wash).px(px(12.)).py(px(6.))
        };
        row.child(div().child(lang.t("邮件列表加载失败"))).child(retry).into_any_element()
    }

    /// `ListSkeleton`: nine rows, each fainter than the one before, pulsing one after another.
    fn list_skeleton(&self) -> AnyElement {
        let t = self.theme();
        let compact = self.settings.values.list_density == "list";
        let started = self.list.skeleton_since.get().unwrap_or_else(|| {
            let now = Instant::now();
            self.list.skeleton_since.set(Some(now));
            now
        });
        // `animate-pulse` ends at once under Reduce Motion (index.css): each bar at its base.
        let still = self.list.still || crate::motion::reduced_motion();
        let rows = move |elapsed: Duration| {
            (0..9u64).map(move |i| {
                let base = 1. - i as f32 * 0.09;
                let opacity = if still { base } else { pulse_opacity(base, Duration::from_millis(70 * i), elapsed) };
                let bar = |width: f32, strong: bool| {
                    div().h(px(10.)).w(relative(width)).rounded_full().bg(if strong { t.wash_strong } else { t.wash })
                };
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .pl(px(20.))
                    .pr(px(10.))
                    .py(px(8.))
                    .h(px(if compact { 54. } else { 84. }))
                    .flex_none()
                    .opacity(opacity)
                    .child(div().mt(px(2.)).size(px(28.)).flex_none().rounded_full().bg(t.wash_strong))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .pt(px(4.))
                            .child(bar(0.4, true))
                            .child(bar(0.8, false))
                            .when(!compact, |d| d.child(bar(0.6, false))),
                    )
            })
        };
        let body = div().flex_1().min_h_0().overflow_hidden().flex().flex_col().px(px(8.)).py(px(8.));
        if still {
            return body.children(rows(Duration::ZERO)).into_any_element();
        }
        // Drawn again every frame while it shows, each row's opacity from the time it appeared.
        body.with_animation("list-skeleton", Animation::new(Duration::from_secs(2)).repeat(), move |body, _| {
            body.children(rows(started.elapsed()))
        })
        .into_any_element()
    }

    /// The empty state: the mail glyph in a wash square, what the folder says, and 清除筛选
    /// when filters emptied it.
    fn list_empty(&self, text: &'static str, clear: bool, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(32.))
            .child(
                div()
                    .size(px(40.))
                    .flex_none()
                    .rounded(px(16.))
                    .bg(t.wash)
                    .flex()
                    .items_center()
                    .justify_center()
                    .mb(px(10.))
                    .child(icon("mail", 16., t.ink_3)),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink_2)
                    .text_center()
                    .child(lang.t(text)),
            )
            .when(clear, |d| {
                d.child(
                    div()
                        .id("clear-filters")
                        .mt(px(10.))
                        .rounded_full()
                        .bg(t.wash)
                        .hover(|s| s.bg(t.wash_strong))
                        .px(px(12.))
                        .py(px(4.))
                        .text_size(px(11.5))
                        .line_height(px(17.25))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.accent_text)
                        .child(lang.t("清除筛选"))
                        .on_click(cx.listener(|app, _, _, cx| app.clear_filters(cx))),
                )
            })
            .into_any_element()
    }

    // ------------------------------------------------------------------ 全部已读

    /// Unread mail in the folder shown, as the database counts it (`folderUnread`).
    fn folder_unread(&self) -> u32 {
        if let Some(id) = self.open_label() {
            return self.mailbox.folders.iter().find(|f| f.id == id).map_or(0, |f| f.unread);
        }
        let account = self.sidebar.active_account.as_deref();
        self.mailbox
            .folders
            .iter()
            .filter(|f| f.role == self.folder && account.is_none_or(|a| a == f.account_id))
            .map(|f| f.unread)
            .sum()
    }

    /// `canMarkAllRead`: unread mail listed, or (without 有附件) unread mail in the folder.
    /// Not while 待回复 or 分类 narrows the list: it would mark mail that is not shown.
    pub(super) fn can_mark_all_read(&self) -> bool {
        self.folder != "todos"
            && self.effective_triage().is_none()
            && (self.mailbox.threads.iter().any(|t| t.unread) || (!self.list.has_attachment && self.folder_unread() > 0))
    }

    /// The widths `useTooNarrow` compares for 全部已读, measured as the frame is drawn: the
    /// chips (`px-2.5`) with their gaps, and the button (`px-2`, the icon, `gap-1`) with its
    /// words, in the chips' 11px medium.
    pub(super) fn note_filter_widths(&self, window: &Window) {
        if !self.can_mark_all_read() {
            return;
        }
        let lang = self.lang;
        let words = |text: &str| text_width(window, text, 11., FontWeight::MEDIUM, 0., None);
        let chips = ["全部", "未读", "有附件"].iter().map(|label| 20. + words(&lang.t(label))).sum::<f32>() + 2. * 6.
            // 待回复 and 分类▾ when the inbox offers them (app/triage.rs).
            + self.triage_chips_width(&words);
        let full = 8. + 14. + 4. + words(&lang.t("全部已读")) + 8.;
        self.list.filter_widths.set((chips, full));
    }

    /// The list's title: the open label's name, or the folder's.
    pub(super) fn list_heading(&self) -> String {
        self.list_title().unwrap_or_else(|| {
            super::SYSTEM_FOLDERS
                .iter()
                .find(|(r, _, _)| *r == self.folder)
                .map(|(_, l, _)| self.lang.t(l))
                .unwrap_or_else(|| self.lang.t("待办事项"))
        })
    }

    /// The title and its count share a baseline (`flex items-baseline`). gpui's text gives the
    /// layout no baseline, so `items_baseline` lines up the bottoms of the two line boxes,
    /// which left the count 1px low (3 device px at 2x). Instead the count's box starts lower
    /// by how much further down the title's line puts its baseline than the count's line.
    pub(super) fn note_title_baseline(&self, window: &Window) {
        let title = line_baseline(window, &self.list_heading(), 15., 22.5, FontWeight::SEMIBOLD, -0.02 * 15., None);
        let count = self.mailbox.threads.len().to_string();
        let count = line_baseline(window, &count, 11., 16.5, FontWeight::NORMAL, 0., Some(crate::widgets::tabular_nums()));
        self.list.count_drop.set(title - count);
    }

    /// The filter row's 全部已读, when there is something to mark: the icon alone when its
    /// words would not fit beside the chips, and what it does on hover (`title`).
    pub(super) fn mark_all_read_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme();
        let (chips, full) = self.list.filter_widths.get();
        let icon_only = mark_read_icon_only(self.list_pane_width(), chips, full);
        let hint = self.lang.t("把这个文件夹里的未读邮件全部标为已读，包括还没加载的");
        self.can_mark_all_read().then(|| {
            div()
                .id("mark-all-read")
                .ml_auto()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .min_h(px(24.))
                .px(px(8.))
                .rounded(px(9999.))
                .text_size(px(11.))
                .line_height(px(16.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink_3)
                .hover(|s| s.bg(t.wash).text_color(t.ink_2))
                .child(icon("check-check", 14., t.ink_3))
                .when(!icon_only, |d| d.child(self.lang.t("全部已读")))
                // `title=…` (MessageList.tsx): the system's tool tip.
                .map(|d| super::title_tip::title(d, hint.into(), t))
                .on_click(cx.listener(|app, _, _, cx| app.mark_all_read(cx)))
                .into_any_element()
        })
    }

    /// `markFolderRead`: everything unread in the scope shown (the folder or label of the
    /// mailbox or all of them, with 有附件 if it is on), loaded or not, is marked read and the
    /// change goes to the servers; the dots clear at once. Then 已将 {0} 个会话标为已读 with
    /// 撤销, or 没有未读邮件.
    pub(super) fn mark_all_read(&mut self, cx: &mut Context<Self>) {
        let Some(scope) = self.list_scope() else { return };
        // Clear the dots at once; what the database holds replaces this right after.
        let mut cleared = false;
        for t in self.mailbox.threads.iter_mut().chain(self.mailbox.detached.iter_mut()).filter(|t| t.unread) {
            t.unread = false;
            cleared = true;
        }
        if cleared {
            self.list.touch();
        }
        cx.notify();
        let Some(core) = self.mailbox.core.clone() else {
            let result = self.sample_mark_read(&scope);
            return self.marked_read(Ok(result), cx);
        };
        let task = cx.background_spawn(crate::app::saves::guarded(async move {
            core.mark_folder_read(scope.account_id.as_deref(), &scope.folder_role, scope.folder_id.as_deref(), scope.has_attachment)
                .map_err(|e| e.message().to_owned())
        }));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| app.marked_read(result, cx));
        })
        .detach();
    }

    /// `mark_scope_read` on the sample mailbox: its conversations unread in `scope`.
    fn sample_mark_read(&mut self, scope: &ListScope) -> FolderReadResult {
        let all = ListScope { only_unread: false, ..scope.clone() };
        let ids: Vec<String> =
            self.mailbox.sample_page(&all, usize::MAX, None, None).into_iter().filter(|t| t.unread).map(|t| t.id).collect();
        let _ = self.mailbox.apply(&ids, ThreadAction::Read, &scope.folder_role);
        FolderReadResult { thread_count: ids.len(), message_ids: ids }
    }

    fn marked_read(&mut self, result: Result<FolderReadResult, String>, cx: &mut Context<Self>) {
        self.refresh_all(None, cx);
        let lang = self.lang;
        match result {
            Err(e) => {
                let text = lang.tf("操作未完成：{0}", &[&lang.diagnostic(&e)]);
                self.toast(ToastKind::Error, text, None, cx);
            }
            Ok(result) if result.thread_count == 0 => self.toast(ToastKind::Normal, lang.t("没有未读邮件"), None, cx),
            Ok(result) => {
                let text = lang.tf("已将 {0} 个会话标为已读", &[&result.thread_count.to_string()]);
                let undo = (lang.t("撤销"), MenuAction::List(ListAction::RestoreUnread(result.message_ids)));
                self.toast(ToastKind::Success, text, Some(undo), cx);
            }
        }
    }

    pub(super) fn run_list_action(&mut self, action: ListAction, cx: &mut Context<Self>) {
        match action {
            ListAction::RestoreUnread(ids) => self.restore_unread(ids, cx),
        }
    }

    /// 全部已读's 撤销: exactly the messages it marked are unread again, here and on the
    /// servers; then everything is read again.
    fn restore_unread(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else {
            let _ = self.mailbox.apply(&ids, ThreadAction::Unread, self.folder);
            return self.refresh_all(None, cx);
        };
        let task = cx.background_spawn(crate::app::saves::guarded(async move { core.restore_unread(&ids).map_err(|e| e.message().to_owned()) }));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = result {
                    let text = app.lang.diagnostic(&e);
                    app.toast(ToastKind::Error, text, None, cx);
                }
                app.refresh_all(None, cx);
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ demos

    /// `--demo list-…`: one state of the list on the sample mailbox, as the reference shows it
    /// (ui-reference/main-window.tsx). The skeleton is drawn still there and here.
    pub(super) fn list_state_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        match demo {
            // The pointer resting on 全部已读 (at the filter row's right end), its tooltip shown.
            "list-mark-read-tip" => {
                let at = gpui::point(px(self.sidebar_width() + self.list_pane_width() - 1. - 12. - 15.), px(64.));
                cx.spawn_in(window, async move |_, cx| {
                    cx.background_executor().timer(Duration::from_millis(600)).await;
                    let _ = cx.update(|window, cx| {
                        let modifiers = gpui::Modifiers::default();
                        window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
                    });
                })
                .detach();
            }
            // As the row-focus reference is made (scripts/compare-multiselect.sh): the first row
            // focused with its ring, the pointer left on it at (420, 250), then Escape. As in
            // WebKit, the key press doesn't take the hover away: the action pill shows.
            "list-row-hover" => {
                let first = self.visible_ids().into_iter().next();
                self.multi.focus = first.map(|id| super::selection::RowFocus { id, visible: true });
                self.multi.settle_motion();
                cx.spawn_in(window, async move |_, cx| {
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    let _ = cx.update(|window, cx| {
                        let modifiers = gpui::Modifiers::default();
                        let position = gpui::point(px(420.), px(250.));
                        window.dispatch_event(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent { position, pressed_button: None, modifiers }), cx);
                    });
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                    let _ = cx.update(|window, cx| {
                        let keystroke = gpui::Keystroke::parse("escape").expect("a key");
                        window.dispatch_event(
                            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent { keystroke, is_held: false, prefer_character_input: false }),
                            cx,
                        );
                        println!("[list-row-hover] pointer on the first row, Escape pressed");
                    });
                })
                .detach();
            }
            // The first read of a scope that hasn't come back, nothing listed yet.
            "list-loading" => {
                self.list.still = true;
                self.list.delay = Some(Duration::from_secs(60 * 60));
                self.mailbox.threads.clear();
                self.list.touch();
                self.rebuild_rows_at_top();
                self.show_new_scope(cx);
            }
            // The first read failing: nothing listed, the error centered.
            "list-error" => {
                self.list.fail = true;
                self.show_new_scope(cx);
            }
            // A refresh failing: the error above the rows, which stay.
            "list-error-inline" => {
                self.list.fail = true;
                self.refresh_threads(None, cx);
            }
            // The conversation opened, its read not back yet: ReaderSkeleton (app/detail.rs).
            "list-reader-loading" => {
                self.list.still = true;
                self.reader_loading_demo();
            }
            "list-filter-unread" => self.set_filters(true, false, cx),
            "list-filter-attachment" => self.set_filters(false, true, cx),
            "list-filter-both" => self.set_filters(true, true, cx),
            demo => {
                if let Some(role) = demo.strip_prefix("list-empty-") {
                    if let Some((role, _, _)) = super::SYSTEM_FOLDERS.iter().find(|(r, _, _)| *r == role) {
                        self.select_folder(role, None, cx);
                    }
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Lang;

    #[test]
    fn skeleton_rows_pulse_from_their_own_opacity_to_half_and_back() {
        let ms = Duration::from_millis;
        // Before its delay, a row is as faint as its place makes it.
        assert_eq!(pulse_opacity(0.82, ms(140), ms(100)), 0.82);
        assert_eq!(pulse_opacity(1., ms(0), ms(0)), 1.);
        // Half way through the cycle it is at 0.5, whatever it started from.
        assert!((pulse_opacity(1., ms(0), ms(1000)) - 0.5).abs() < 1e-4);
        assert!((pulse_opacity(0.28, ms(560), ms(1560)) - 0.5).abs() < 1e-4);
        // A quarter of the way, the curve is half done (it is symmetric): 0.75 for a row at 1.
        assert!((pulse_opacity(1., ms(0), ms(500)) - 0.75).abs() < 1e-3);
        // `cubic-bezier(0.4, 0, 0.6, 1)` at 0.2 is 0.0865 (solved by bisection in Python): at
        // 200 ms a row at 1 is at 1 - 0.5 × 0.0865.
        let at = PULSE.at(0.2);
        assert!((at - 0.0865).abs() < 1e-3, "{at}");
        assert!((pulse_opacity(1., ms(0), ms(200)) - (1. - 0.5 * at)).abs() < 1e-5);
        // Back to its own at the end of the cycle, and round again.
        assert!((pulse_opacity(0.64, ms(280), ms(2280)) - 0.64).abs() < 1e-4);
        assert!((pulse_opacity(1., ms(0), ms(2500)) - pulse_opacity(1., ms(0), ms(500))).abs() < 1e-4);
    }

    #[test]
    fn an_empty_list_waits_for_the_first_mail_of_a_mailbox() {
        let account = |id: &str, last_synced_at| AccountDetails { id: id.into(), last_synced_at, ..Default::default() };
        let sync = |id: &str, state: &str| SyncStatusPayload {
            account_id: id.into(),
            state: state.into(),
            detail: String::new(),
            pending_ops_count: 0,
            progress: None,
            needs_review: false,
            needs_reauth: false,
        };
        let accounts = [account("known", Some(1)), account("new", None)];
        assert!(first_mail_comes([sync("known", "idle"), sync("new", "syncing")].iter(), &accounts));
        // It has all there is, or could not get it: the list says that it is empty.
        assert!(!first_mail_comes([sync("known", "syncing")].iter(), &accounts));
        assert!(!first_mail_comes([sync("new", "error")].iter(), &accounts));
        assert!(!first_mail_comes([].iter(), &accounts));
    }

    #[test]
    fn the_list_states_have_their_words_in_every_language() {
        let words = ["邮件列表加载失败", "重试", "没有符合筛选条件的邮件", "这个文件夹还是空的", "这里还没有邮件", "清除筛选", "全部已读", "没有未读邮件", "撤销", "把这个文件夹里的未读邮件全部标为已读，包括还没加载的"];
        // Traditional Chinese keeps some of them as they are (收件箱已清空).
        for lang in [Lang::En, Lang::Ja, Lang::Fr, Lang::Es] {
            for source in words.iter().chain(EMPTY_COPY.iter().map(|(_, text)| text)) {
                assert_ne!(lang.t(source), *source, "{source} in {lang:?}");
            }
        }
        for lang in [Lang::ZhHant, Lang::En, Lang::Ja, Lang::Fr, Lang::Es] {
            let marked = lang.tf("已将 {0} 个会话标为已读", &["3"]);
            assert!(marked.contains('3') && !marked.contains("{0}"), "{marked}");
            assert_ne!(lang.t("邮件列表加载失败"), "邮件列表加载失败", "{lang:?}");
        }
    }

    #[test]
    fn mark_all_read_keeps_only_its_icon_when_its_words_do_not_fit() {
        // At the default 368px the row holds 343px: the chips and the button fit with room.
        assert!(!mark_read_icon_only(368., 150., 78.));
        // Exactly full (150 + 6 + 187 = 343) still fits; a pixel more does not.
        assert!(!mark_read_icon_only(368., 150., 187.));
        assert!(mark_read_icon_only(368., 150., 188.));
        // At the narrowest list (304px, 279px inside) longer words drop to the icon.
        assert!(mark_read_icon_only(304., 190., 120.));
        assert!(!mark_read_icon_only(304., 150., 78.));
    }
}
