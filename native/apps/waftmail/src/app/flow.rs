//! 逐封处理, the Flow view (src/components/FlowView.tsx and the store's `setViewMode`,
//! `stepFlow`): the conversations the list holds, one at a time, the newest mail of each as a
//! card with the actions under it, until none is left.
//!
//! - **The queue** is the list as it is read (`threads[flowIndex] ?? threads[0]`): the scope and
//!   filters the list had, its pages, its refreshes. `flowIndex` only ever falls back towards
//!   the end, so the card is the list's first conversation.
//! - **The card** is the conversation's `latestReplyMessage` (its newest mail that isn't a draft):
//!   sender, time, subject, recipients, the security line, a one-time code, blocked pictures and
//!   the body, laid out by the reader's own code (`app/thread_reader.rs`). While the flow shows,
//!   the reader state holds the card's conversation (`selected`), opened without being marked
//!   read; the Inbox's own open conversation is kept aside and given back when the flow ends.
//! - **完成 (E)** and **稍后 (L)** are `stepFlow`: archived without a toast, or snoozed with one,
//!   then counted in 今日已处理. Delete (⌫), star (S), read (U), move (V), reply (R) and translate
//!   (T) act on the card as `mutateThreads` and the reader's actions do. AI 回复 (I) opens the
//!   reader's AiReplyPopover above its button (app/ai_reply.rs).
//! - **Motion**: the card comes in on `SPRING_GENTLE` (opacity 0 → 1, 12px up) once the one before
//!   has left (160 ms on `EASE_APPLE`, to the left when archived, up and right when snoozed, down
//!   when deleted, as set by the last button or snooze choice); the progress bar's width springs;
//!   the counts roll (`AnimatedNumber`); switching between the Inbox and the flow fades the old
//!   view out 4px up, then the new one in from 4px below (160 ms each). The cards' and the
//!   finished state's scale (0.95–0.99, 0.92) are drawn with `gpui::scaled` (a paint-time
//!   transform about the centre, vendored GPUI), jumping to their end under Reduce Motion.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use chrono::{Datelike, Local, TimeZone, Timelike};
use gpui::{
    actions, canvas, div, prelude::*, px, relative, AnimationExt, AnyElement, App, Bounds, ClipboardItem, Context, Div, ElementId,
    FontWeight, KeyBinding, MouseButton, Pixels, Rgba, ScrollHandle, SharedString, Stateful, Window,
};
use waftmail_mail_view::MailBody;

use super::batch_bar::DELETE_KEY;
use super::list::Status;
use super::thread_reader::{Card, CodeSwap, ThreadView};
use super::{toast::ToastKind, MenuAction, WaftApp, COLLAPSED_SIDEBAR_WIDTH, MONO, SIDEBAR_WIDTH};
use crate::compose::ReplyMode;
use crate::i18n::Lang;
use crate::model::{Thread, ThreadAction};
use crate::motion::{Spring, EASE_APPLE, SPRING_GENTLE};
use crate::scrollbar::{gutter_px, scrollbar, Source};
use crate::theme::{shadows, Theme};
use crate::widgets::{avatar, icon, tabular_nums, Smoothed};

// `--demo flow-e2e`, driven by tests/flow_e2e.rs.
mod e2e;

actions!(flow, [FlowAiReply]);

/// The key context the main window adds while the flow shows.
pub const FLOW: &str = "Flow";

/// I in the flow: its AI reply (`waftmail:ai-reply`). The other keys are the window's own,
/// pointed at the card here (`with_flow_actions`).
pub(crate) fn bind_keys(cx: &mut App, list: &str) {
    let context = format!("{list} && {FLOW}");
    cx.bind_keys([KeyBinding::new("i", FlowAiReply, Some(&context))]);
}

/// A card's exit and each half of the switch between the Inbox and the flow
/// (`{ duration: 0.16, ease: EASE_APPLE }`).
const EXIT: Duration = Duration::from_millis(160);
/// `@max-[560px]`: 完成 and 稍后 keep only their icons and keys below this container width.
const NARROW: f32 = 560.;
/// `@max-3xl` (48rem): AI 回复, 翻译 and 回复 too.
const NARROW_3XL: f32 = 768.;
const WHITE: Rgba = Rgba { r: 1., g: 1., b: 1., a: 1. };

/// Where the card goes as it leaves (`exitDir`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ExitDir {
    #[default]
    Archive,
    Snooze,
    Trash,
}

impl ExitDir {
    /// `flowCardVariants.exit` `p` of the way (eased): its opacity and offset (x, y).
    pub(crate) fn at(self, p: f32) -> (f32, f32, f32) {
        let (x, y) = match self {
            ExitDir::Archive => (-44., 0.),
            ExitDir::Snooze => (24., -24.),
            ExitDir::Trash => (0., 22.),
        };
        (1. - p, x * p, y * p)
    }

    /// The exit's scale `p` of the way: 0.98 archived, 0.96 snoozed, 0.95 deleted.
    pub(crate) fn scale_at(self, p: f32) -> f32 {
        let end = match self {
            ExitDir::Archive => 0.98,
            ExitDir::Snooze => 0.96,
            ExitDir::Trash => 0.95,
        };
        1. - (1. - end) * p
    }
}

/// What a menu or a button asks of the flow.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FlowAction {
    /// `setViewMode("flow")`: the list header's 逐封处理, the palette's 进入逐封处理.
    Enter,
    /// `setViewMode("inbox")`: 返回收件箱.
    Leave,
}

/// The card on its way out, drawn from what it showed (`AnimatePresence` keeps it).
struct Leaving {
    view: ThreadView,
    thread: Thread,
    dir: ExitDir,
    since: Instant,
}

/// The card shown and its way in.
struct Shown {
    thread: Thread,
    enter: Spring,
}

/// The switch between the Inbox and the flow: the old view leaves, then the new one comes in.
#[derive(Clone, Copy)]
struct Switch {
    since: Instant,
    to_flow: bool,
    /// Whether the reader state was handed over (at the end of the first half).
    swapped: bool,
}

pub(crate) struct FlowState {
    /// `viewMode === "flow"`.
    pub active: bool,
    /// `flowIndex`.
    index: usize,
    /// `flowHandledToday`: archived and snoozed in the flow since the app started.
    handled: usize,
    exit: ExitDir,
    leaving: Option<Leaving>,
    shown: Option<Shown>,
    /// The Inbox's open conversation and where it was in the list, given back when the flow ends.
    inbox_selected: Option<(String, usize)>,
    /// The conversation opened (and marked read) when the flow ends instead (查看会话中其他有风险提示的邮件).
    select_on_leave: Option<String>,
    /// The list's scope and mailbox when the flow started: another folder ends it, another
    /// mailbox keeps it (`selectFolder` sets `viewMode: "inbox"`, `selectAccount` doesn't).
    scope: u64,
    account: Option<String>,
    switch: Option<Switch>,
    /// The progress bar's width in percent (`initial={false}`: none until the flow shows).
    progress: Option<Spring>,
    /// When the finished state came in.
    finished_since: Option<Instant>,
    scroll: ScrollHandle,
    /// The 稍后 button, which the snooze choices hang from.
    snooze_button: Rc<Cell<Bounds<Pixels>>>,
    /// The code whose 复制 says 已复制 (1.4 s), and its swap.
    otp_copied: Option<String>,
    otp_swap: Option<(String, CodeSwap)>,
}

impl Default for FlowState {
    fn default() -> Self {
        FlowState {
            active: false,
            index: 0,
            handled: 0,
            exit: ExitDir::Archive,
            leaving: None,
            shown: None,
            inbox_selected: None,
            select_on_leave: None,
            scope: 0,
            account: None,
            switch: None,
            progress: None,
            finished_since: None,
            scroll: ScrollHandle::new(),
            snooze_button: Rc::new(Cell::new(Bounds::default())),
            otp_copied: None,
            otp_swap: None,
        }
    }
}

/// `Math.round(handled / (threads.length + handled) * 100)`, 100 when both are 0.
pub(crate) fn progress_pct(left: usize, handled: usize) -> f32 {
    let total = left + handled;
    if total == 0 {
        100.
    } else {
        (handled as f32 / total as f32 * 100.).round()
    }
}

/// The card's time: `toLocaleString(locale, { month: "short", day: "numeric", hour: "2-digit",
/// minute: "2-digit" })`, with the year when it is from another year (`withYearWhenOlder`), as
/// WebKit's ICU writes it on macOS (checked with the system's `jsc`): `Dec 10 at 09:05 AM`,
/// `10 déc. à 09:05`, and Traditional Chinese's day periods (`凌晨12:05`, `中午12:30`).
pub(crate) fn flow_date(ms: i64, now_ms: i64, lang: Lang) -> String {
    let (Some(d), Some(now)) = (Local.timestamp_millis_opt(ms).single(), Local.timestamp_millis_opt(now_ms).single()) else {
        return String::new();
    };
    let (y, m, day, h, min) = (d.year(), d.month(), d.day(), d.hour(), d.minute());
    let same_year = y == now.year();
    // 12-hour clocks keep two digits: 09:05 AM, 下午01:05.
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let ix = (m - 1) as usize;
    let year = |sep: &str| if same_year { String::new() } else { format!("{sep}{y}") };
    match lang {
        Lang::ZhCn | Lang::Ja if same_year => format!("{m}月{day}日 {h:02}:{min:02}"),
        Lang::ZhCn | Lang::Ja => format!("{y}年{m}月{day}日 {h:02}:{min:02}"),
        Lang::ZhHant => {
            let period = match h {
                0..=4 => "凌晨",
                5..=7 => "清晨",
                8..=11 => "上午",
                12 => "中午",
                13..=18 => "下午",
                _ => "晚上",
            };
            let date = if same_year { format!("{m}月{day}日") } else { format!("{y}年{m}月{day}日") };
            format!("{date} {period}{h12:02}:{min:02}")
        }
        Lang::En => {
            const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let half = if h < 12 { "AM" } else { "PM" };
            format!("{} {day}{} at {h12:02}:{min:02} {half}", MONTHS[ix], year(", "))
        }
        Lang::Fr => {
            const MONTHS: [&str; 12] =
                ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
            format!("{day} {}{} à {h:02}:{min:02}", MONTHS[ix], year(" "))
        }
        Lang::Es => {
            const MONTHS: [&str; 12] = ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"];
            format!("{day} {}{}, {h:02}:{min:02}", MONTHS[ix], year(" "))
        }
    }
}

/// `latestReplyMessage`: the newest message that isn't a draft, else the newest.
pub(crate) fn reply_card(view: &ThreadView) -> Option<usize> {
    if view.cards.is_empty() {
        return None;
    }
    Some(view.cards.iter().rposition(|c| !c.msg.is_draft).unwrap_or(view.cards.len() - 1))
}

/// `Intl.NumberFormat(locale).format(n)`: thousands grouped as each language groups them.
pub(crate) fn number(n: usize, lang: Lang) -> String {
    let digits = n.to_string();
    if digits.len() <= 3 || (digits.len() == 4 && lang == Lang::Es) {
        return digits;
    }
    let sep = match lang {
        // U+202F, as `Intl.NumberFormat("fr")` writes it.
        Lang::Fr => "\u{202f}",
        Lang::Es => ".",
        _ => ",",
    };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push_str(sep);
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Variant {
    Primary,
    Ghost,
    Danger,
    Subtle,
}

/// `PressButton size="md"` with `rounded-full`: 34px tall, 14px medium, 6px between its parts.
/// `ink` is a ghost button's text (`--waftmail-ink-2`, the ink itself in the dark bar).
fn press_button(t: &'static Theme, id: impl Into<ElementId>, group: &SharedString, variant: Variant, ink: Rgba, disabled: bool) -> Stateful<Div> {
    let base = div()
        .id(id)
        .group(group.clone())
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(34.))
        .rounded(px(9999.))
        .text_size(px(14.))
        .line_height(px(21.))
        .font_weight(FontWeight::MEDIUM)
        .when(disabled, |d| d.opacity(0.45));
    match variant {
        Variant::Primary => {
            let lit = brighter(t.accent, 1.05);
            base.bg(t.accent).text_color(WHITE).shadow(shadows(&t.shadow_sm)).when(!disabled, |d| d.hover(move |s| s.bg(lit)))
        }
        Variant::Ghost => {
            let (wash, hover_ink) = (t.wash, if ink == t.accent { t.accent } else { t.ink });
            base.text_color(ink).when(!disabled, |d| d.hover(move |s| s.bg(wash).text_color(hover_ink)))
        }
        Variant::Danger => {
            let wash = Rgba { r: 229. / 255., g: 72. / 255., b: 77. / 255., a: 0.1 };
            base.text_color(ink).hover(move |s| s.text_color(t.red).bg(wash))
        }
        Variant::Subtle => {
            let strong = t.wash_strong;
            base.border_1().border_color(t.border_subtle).bg(t.wash).text_color(t.ink).hover(move |s| s.bg(strong))
        }
    }
}

/// `hover:brightness-105`.
fn brighter(c: Rgba, by: f32) -> Rgba {
    Rgba { r: (c.r * by).min(1.), g: (c.g * by).min(1.), b: (c.b * by).min(1.), a: c.a }
}

/// `KeyCap`: the key inside a button (`h-[18px] min-w-[18px] rounded-[5px] px-1 text-[10.5px]
/// font-semibold leading-none`), white on the accent button.
fn key_cap(t: &Theme, key: &str, on_accent: bool) -> Div {
    let (bg, ink) = if on_accent { (Rgba { r: 1., g: 1., b: 1., a: 0.2 }, WHITE) } else { (t.keycap_bg, t.ink) };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(18.))
        .min_w(px(18.))
        .rounded(px(5.))
        .px(px(4.))
        .bg(bg)
        .text_color(ink)
        .text_size(px(11.5))
        .line_height(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .child(key.to_owned())
}

/// The press that keeps a click on a button from moving the window or reaching the mail.
fn keep_press(_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// The header's drag region (`data-tauri-drag-region`).
pub(super) fn drag(e: &gpui::MouseDownEvent, window: &mut Window, _: &mut App) {
    if e.click_count >= 2 {
        window.titlebar_double_click()
    } else {
        window.start_window_move()
    }
}

impl WaftApp {
    /// `threads[flowIndex] ?? threads[0]`.
    fn flow_current(&self) -> Option<&Thread> {
        let threads = &self.mailbox.threads;
        threads.get(self.flow.index).or_else(|| threads.first())
    }

    fn flow_current_id(&self) -> Option<String> {
        self.flow_current().map(|t| t.id.clone())
    }

    /// Whether the flow is what the window shows (it still shows while it fades out).
    fn flow_displayed(&self) -> bool {
        match self.flow.switch {
            Some(s) if !s.swapped => !s.to_flow,
            _ => self.flow.active,
        }
    }

    pub(super) fn run_flow_action(&mut self, action: FlowAction, _window: &mut Window, cx: &mut Context<Self>) {
        match action {
            FlowAction::Enter => self.enter_flow(true, cx),
            FlowAction::Leave => self.leave_flow(true, None, cx),
        }
    }

    /// `setViewMode("flow")`: from the card at the top of the list, the Inbox's open
    /// conversation kept aside. Again while it shows: back to the first card.
    /// `flowIndex` and `flowHandledToday`, which a rebuilt main window takes over
    /// (releasedView.ts; src/system/release.rs).
    pub(super) fn flow_place(&self) -> (usize, usize) {
        (self.flow.index, self.flow.handled)
    }

    pub(super) fn set_flow_place(&mut self, index: usize, handled: usize) {
        self.flow.index = index;
        self.flow.handled = handled;
    }

    pub(super) fn enter_flow(&mut self, animate: bool, cx: &mut Context<Self>) {
        self.flow.index = 0;
        if self.flow.active {
            cx.notify();
            return;
        }
        self.flow.active = true;
        self.flow.scope = self.list.scope_version();
        self.flow.account = self.sidebar.active_account.clone();
        self.flow.inbox_selected = self.selected.clone().map(|id| {
            let at = self.mailbox.threads.iter().position(|t| t.id == id).unwrap_or(0);
            (id, at)
        });
        self.flow.select_on_leave = None;
        self.flow.switch = match self.flow.switch {
            // Turned back halfway: the view that was leaving comes back in.
            Some(s) if !s.swapped => None,
            _ if animate => Some(Switch { since: Instant::now(), to_flow: true, swapped: false }),
            _ => None,
        };
        if self.flow.switch.is_none() {
            self.flow_swap(true);
        }
        cx.notify();
    }

    /// `setViewMode("inbox")`: the Inbox's open conversation back in the reader, or `select`
    /// opened (`selectThread`, marked read as an opened conversation is).
    pub(super) fn leave_flow(&mut self, animate: bool, select: Option<String>, cx: &mut Context<Self>) {
        if !self.flow.active {
            return;
        }
        self.flow.active = false;
        self.flow.select_on_leave = select;
        self.flow.switch = match self.flow.switch {
            Some(s) if !s.swapped => None,
            _ if animate => Some(Switch { since: Instant::now(), to_flow: false, swapped: false }),
            _ => None,
        };
        if self.flow.switch.is_none() {
            self.flow_swap(false);
        }
        cx.notify();
    }

    /// The reader state handed to the view coming in.
    fn flow_swap(&mut self, to_flow: bool) {
        self.flow.leaving = None;
        self.flow.shown = None;
        self.flow.progress = None;
        self.flow.finished_since = None;
        if to_flow {
            // FlowView mounts afresh: scrolled to the top, its card read without marking it read.
            self.flow.scroll.set_offset(gpui::point(px(0.), px(0.)));
            self.flow_point();
            return;
        }
        if let Some(id) = self.flow.select_on_leave.take() {
            self.flow.inbox_selected = None;
            self.select_thread(&id);
            return;
        }
        // What `selectedThreadId` is: kept, or the one that took its place in the list.
        let restored = self.flow.inbox_selected.take().and_then(|(id, at)| {
            if self.mailbox.thread(&id).is_some() {
                Some(id)
            } else {
                let threads = &self.mailbox.threads;
                threads.get(at.min(threads.len().saturating_sub(1))).map(|t| t.id.clone())
            }
        });
        self.detail.mark_on_open = None;
        if self.selected != restored || self.reader.thread.is_none() {
            self.selected = restored;
            self.load_thread();
        }
        self.reveal_selected();
    }

    /// Points the reader state at the card (`getThreadDetail(current.id)`, no read mark).
    fn flow_point(&mut self) {
        let current = self.flow_current_id();
        if current.is_none() {
            if self.selected.is_some() {
                self.selected = None;
                self.reader.thread = None;
            }
            return;
        }
        if self.selected != current || (self.reader.thread.is_none() && !self.reader_waits()) {
            self.detail.mark_on_open = None;
            self.selected = current;
            self.load_thread();
        }
    }

    /// Each frame before anything reads the reader state: the switch moved on, the flow ended
    /// by another folder, the card the reader's conversation, its reply message laid out.
    pub(super) fn sync_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self.flow.active && self.list.scope_version() != self.flow.scope {
            let account_changed = self.sidebar.active_account != self.flow.account;
            if account_changed && self.folder == "inbox" && self.open_label().is_none() {
                // `selectAccount` keeps the flow, on the new mailbox's Inbox.
                self.flow.scope = self.list.scope_version();
                self.flow.account = self.sidebar.active_account.clone();
                self.flow.inbox_selected = None;
                self.flow.index = 0;
            } else {
                // `selectFolder` (or 待办事项) ends it; the list opens its first conversation.
                self.flow.active = false;
                self.flow.switch = None;
                self.flow.inbox_selected = None;
                self.flow.leaving = None;
                self.flow.shown = None;
            }
        }
        if let Some(mut s) = self.flow.switch {
            if !s.swapped && now >= s.since + EXIT {
                s.swapped = true;
                self.flow.switch = Some(s);
                self.flow_swap(s.to_flow);
            }
            if now >= s.since + EXIT * 2 {
                self.flow.switch = None;
            }
        }
        if !(self.flow.active && self.flow_displayed()) {
            return;
        }
        // The Inbox's conversation leaving the list gives way as in `mutateThreads`.
        if let Some((id, at)) = self.flow.inbox_selected.clone() {
            match self.mailbox.threads.iter().position(|t| t.id == id) {
                Some(p) => self.flow.inbox_selected = Some((id, p)),
                None if self.mailbox.thread(&id).is_none() => {
                    let threads = &self.mailbox.threads;
                    self.flow.inbox_selected = threads.get(at.min(threads.len().saturating_sub(1))).map(|t| (t.id.clone(), at));
                }
                None => {}
            }
        }
        // `flowIndex: Math.min(flowIndex, threads.length - 1)`.
        self.flow.index = self.flow.index.min(self.mailbox.threads.len().saturating_sub(1));
        self.flow_point();
        // The reply message's body is laid out even when a draft follows it.
        let fold = self.reader.thread.as_ref().filter(|v| self.selected.as_deref() == Some(v.thread_id.as_str())).and_then(|v| {
            let ix = reply_card(v)?;
            (!v.flat() && !v.cards[ix].expanded).then_some(ix)
        });
        if let Some(ix) = fold {
            self.toggle_card(ix, window, cx);
        }
    }

    /// From `load_thread`: the card's conversation giving way to the next keeps its messages
    /// while it leaves. A card already leaving stays (`mode="wait"`): the one after it never shows.
    pub(super) fn flow_card_leaves(&mut self) {
        if !(self.flow.active && self.flow_displayed()) {
            return;
        }
        let Some(next) = self.selected.as_deref() else { return };
        let Some(view) = self.reader.thread.as_ref() else { return };
        let Some(shown) = self.flow.shown.as_ref().filter(|s| s.thread.id == view.thread_id) else { return };
        if view.thread_id == next {
            return;
        }
        if self.flow.leaving.as_ref().is_some_and(|l| l.since.elapsed() < EXIT) {
            return;
        }
        let thread = shown.thread.clone();
        let Some(view) = self.reader.thread.take() else { return };
        self.flow.leaving = Some(Leaving { view, thread, dir: self.flow.exit, since: Instant::now() });
        self.flow.shown = None;
    }

    /// `stepFlow`: the card archived (quietly) or snoozed (with its toast), from the buttons,
    /// E, the palette or the snooze choices, then counted. False for anything else.
    pub(super) fn flow_step(&mut self, ids: &[String], action: ThreadAction, cx: &mut Context<Self>) -> bool {
        if !self.flow.active {
            return false;
        }
        let Some(current) = self.flow_current_id() else { return false };
        if ids.len() != 1 || ids[0] != current {
            return false;
        }
        let snooze = match action {
            ThreadAction::Archive => None,
            ThreadAction::Snooze(until) => Some(until),
            _ => return false,
        };
        // The snooze choices are `handleStep("snooze")`; E and the palette keep the last direction.
        if snooze.is_some() {
            self.flow.exit = ExitDir::Snooze;
        }
        // `mutateThreads([id], action, { snoozeUntil, silent: action !== "snooze" })`.
        if !self.apply_quietly(ids.to_vec(), action, cx) {
            return true;
        }
        if let Some(until) = snooze {
            let lang = self.lang;
            let when = Local.timestamp_millis_opt(until).single().map(|d| crate::snooze::medium_datetime(d, lang));
            let title = match when {
                Some(when) => lang.tf("将于 {0} 回到收件箱", &[&when]),
                None => lang.t("已设稍后提醒"),
            };
            let undo = action.undo().map(|undo| (lang.t("撤销"), MenuAction::Undo(ids.to_vec(), undo)));
            self.toast(ToastKind::Success, title, undo, cx);
        }
        self.flow.handled += 1;
        self.flow.index = self.flow.index.min(self.mailbox.threads.len().saturating_sub(1));
        cx.notify();
        true
    }

    /// L in the flow (`requestSnoozeChoices`): the choices above the 稍后 button, for the card.
    pub(super) fn flow_snooze_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.flow.active {
            return false;
        }
        let Some(id) = self.flow_current_id() else { return true };
        let b = self.flow.snooze_button.get();
        let (right, top, bottom) = if b.size.width > px(0.) {
            (f32::from(b.right()), f32::from(b.top()), f32::from(b.bottom()))
        } else {
            // Not drawn yet: where the bar puts it.
            let vw = f32::from(window.viewport_size().width);
            let vh = f32::from(window.viewport_size().height);
            (vw / 2., vh - 62., vh - 30.)
        };
        self.open_snooze_popover(gpui::point(px(right), px(bottom)), &[id], window, cx);
        if let Some(menu) = self.menu.as_mut() {
            menu.above = Some(top);
        }
        true
    }

    /// The window's single-key shortcuts, aimed at the card while the flow shows
    /// (useHotkeys.ts' flow branch); J and K do nothing there.
    pub(super) fn with_flow_actions(root: Div, cx: &mut Context<Self>) -> Div {
        use super::{Archive, MoveTo, NextMail, PreviousMail, ToggleRead, ToggleStar, Trash};
        use crate::compose::{ForwardMail, ReplyAllMail, ReplyMail};
        fn card(app: &WaftApp, cx: &mut Context<WaftApp>) -> Option<String> {
            let id = app.flow.active.then(|| app.flow_current_id()).flatten();
            if app.flow.active {
                cx.stop_propagation();
            }
            id
        }
        root.capture_action(cx.listener(|app, _: &NextMail, _, cx| {
            card(app, cx);
        }))
        .capture_action(cx.listener(|app, _: &PreviousMail, _, cx| {
            card(app, cx);
        }))
        .capture_action(cx.listener(|app, _: &Archive, window, cx| {
            if let Some(id) = card(app, cx) {
                app.mutate(vec![id], ThreadAction::Archive, window, cx);
            }
        }))
        .capture_action(cx.listener(|app, _: &Trash, window, cx| {
            if let Some(id) = card(app, cx) {
                app.mutate(vec![id], ThreadAction::Trash, window, cx);
            }
        }))
        .capture_action(cx.listener(|app, _: &ToggleStar, window, cx| {
            if let Some(id) = card(app, cx) {
                let starred = app.mailbox.thread(&id).is_some_and(|t| t.starred);
                app.mutate(vec![id], if starred { ThreadAction::Unstar } else { ThreadAction::Star }, window, cx);
            }
        }))
        .capture_action(cx.listener(|app, _: &ToggleRead, window, cx| {
            if let Some(id) = card(app, cx) {
                let unread = app.mailbox.thread(&id).is_some_and(|t| t.unread);
                app.mutate(vec![id], if unread { ThreadAction::Read } else { ThreadAction::Unread }, window, cx);
            }
        }))
        .capture_action(cx.listener(|app, _: &MoveTo, window, cx| {
            if let Some(id) = card(app, cx) {
                app.open_move_picker(vec![id], window, cx);
            }
        }))
        .capture_action(cx.listener(|app, _: &super::reader::ToggleTranslate, _, cx| {
            if card(app, cx).is_some() && app.flow_reply_card().is_some() {
                app.toggle_mail_translation(cx);
            }
        }))
        .capture_action(cx.listener(|app, _: &ReplyMail, window, cx| app.flow_reply_key(ReplyMode::Reply, window, cx)))
        .capture_action(cx.listener(|app, _: &ReplyAllMail, window, cx| app.flow_reply_key(ReplyMode::ReplyAll, window, cx)))
        .capture_action(cx.listener(|app, _: &ForwardMail, window, cx| app.flow_reply_key(ReplyMode::Forward, window, cx)))
        .on_action(cx.listener(|app, _: &FlowAiReply, window, cx| {
            // `waftmail:ai-reply`: the popover for the card, unless it is open already.
            let open = app.reader.ai_reply.popover.as_ref().is_some_and(|p| p.open);
            if app.flow.active && app.flow_reply_card().is_some() && !app.reader_waits() && !open {
                app.toggle_ai_reply(window, cx);
            }
        }))
    }

    /// R, ⇧R and F: `openReply(flowCurrent.id, mode)`.
    fn flow_reply_key(&mut self, mode: ReplyMode, window: &mut Window, cx: &mut Context<Self>) {
        if !self.flow.active {
            return;
        }
        cx.stop_propagation();
        let current = self.flow_current_id();
        if current.is_some() && current == self.selected {
            self.reply_to_selected(mode, window, cx);
        }
    }

    /// The card's conversation as read, and its reply message.
    fn flow_reply_card(&self) -> Option<(&ThreadView, usize)> {
        let current = self.flow_current()?;
        let view = self.reader.thread.as_ref().filter(|v| v.thread_id == current.id)?;
        Some((view, reply_card(view)?))
    }

    // ------------------------------------------------------------------ rendering

    /// The list and the reader, or the flow in their place, with the switch between them
    /// (`AnimatePresence mode="wait"`: opacity and 4px, 160 ms each way).
    pub(super) fn render_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        // Reduce motion (`MotionConfig reducedMotion="user"`): y is set at once, opacity still
        // fades (motion.rs, `reduced_motion`).
        let reduce = crate::motion::reduced_motion();
        let place = self.flow.switch.map(|s| {
            let t = now.saturating_duration_since(s.since).as_secs_f32() / EXIT.as_secs_f32();
            if t < 1. {
                let p = EASE_APPLE.at(t);
                (1. - p, if reduce { -4. } else { -4. * p })
            } else {
                let p = EASE_APPLE.at((t - 1.).min(1.));
                (p, if reduce { 0. } else { 4. * (1. - p) })
            }
        });
        if let Some((opacity, y)) = place {
            window.request_animation_frame();
            // WAFT_MOTION_TRACE: timed against ui-reference's "motion-list" demo (flow-in, flow-out).
            let view = if self.flow_displayed() { "flow" } else { "inbox" };
            super::multiselect::trace_frame("mode", format_args!("{view} {y:.2} {opacity:.3}"));
        }
        let panes = if self.flow_displayed() {
            self.render_flow(window, cx)
        } else {
            // Side by side, or one at a time in a narrow window (app/layout.rs).
            self.render_inbox(window, cx)
        };
        // Where the panes are, for the tour's list and reader steps (app/tour.rs).
        let wrap = div().relative().flex_1().min_w_0().h_full().flex().child(super::tour::anchor(&self.tour.anchors, "panes"));
        match place {
            None => wrap.child(panes).into_any_element(),
            Some((opacity, y)) => wrap.top(px(y)).opacity(opacity).child(panes).into_any_element(),
        }
    }

    /// FlowView.
    fn render_flow(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let now = Instant::now();
        let root = div().id("flow").relative().flex_1().min_w_0().h_full().flex().flex_col().bg(t.paper).overflow_hidden();
        let Some(current) = self.flow_current().cloned() else {
            self.flow.shown = None;
            self.flow.leaving = None;
            return self.render_flow_empty(root, window, cx);
        };
        self.flow.finished_since = None;

        // The card shown: a new one comes in once the one leaving has gone.
        let leaving_until = self.flow.leaving.as_ref().map(|l| l.since + EXIT).filter(|&end| end > now);
        if leaving_until.is_none() {
            self.flow.leaving = None;
        }
        match self.flow.shown.as_mut() {
            Some(shown) if shown.thread.id == current.id => shown.thread = current.clone(),
            _ => {
                // It drives the opacity too, which still springs under Reduce Motion; the 12px
                // rise jumps then (below).
                let mut enter = Spring::at_rest(SPRING_GENTLE, 0.).fading();
                enter.retarget(1., leaving_until.unwrap_or(now));
                self.flow.shown = Some(Shown { thread: current.clone(), enter });
            }
        }

        let left = self.mailbox.threads.len();
        let handled = self.flow.handled;
        let pct = progress_pct(left, handled);
        let progress = self.flow.progress.get_or_insert_with(|| Spring::at_rest(SPRING_GENTLE, pct));
        progress.retarget(pct, now);
        let (width, _, at_rest) = progress.sample(now);

        // `h-[52px] px-8 … text-[12px] text-ink-3`, the bar's hairline under it.
        let count = |key: &str, value: usize, numbers: &super::animated_number::Numbers| {
            numbers.draw(key, value, |d| d.font_features(tabular_nums()))
        };
        let header = div()
            .flex_none()
            .child(
                div()
                    .h(px(52.))
                    .px(px(32.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .text_color(t.ink_3)
                    .on_mouse_down(MouseButton::Left, drag)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink_2)
                            .child(lang.t("逐封处理 · 还剩"))
                            .child(count("flow-left", left, &self.numbers))
                            .child(lang.t("封")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .font_features(tabular_nums())
                            .child(lang.t("今日已处理"))
                            .child(count("flow-handled", handled, &self.numbers))
                            .child(lang.t("封")),
                    ),
            )
            .child(div().h(px(1.5)).w_full().bg(t.border_subtle).child(div().h_full().w(relative(width / 100.)).bg(t.accent)));
        if !at_rest {
            window.request_animation_frame();
        }

        let flow_wide = self.reader.thread.as_ref().is_some_and(|v| v.thread_id == current.id && v.mail_wide());
        // The card, or the one leaving.
        let card = match self.flow.leaving.take() {
            Some(leaving) if leaving_until.is_some() => {
                let p = EASE_APPLE.at(now.saturating_duration_since(leaving.since).as_secs_f32() / EXIT.as_secs_f32());
                let (opacity, x, y) = leaving.dir.at(p);
                // Under Reduce Motion framer jumps `x` and `y` to the exit's; the opacity fades.
                let (_, x, y) = if crate::motion::reduced_motion() { leaving.dir.at(1.) } else { (opacity, x, y) };
                let scale = leaving.dir.scale_at(if crate::motion::reduced_motion() { 1. } else { p });
                let el = self.flow_card(&leaving.thread, Some(&leaving.view), false, window, cx);
                self.flow.leaving = Some(leaving);
                window.request_animation_frame();
                gpui::scaled(scale, el.relative().left(px(x)).top(px(y)).opacity(opacity)).into_any_element()
            }
            _ => {
                let (p, _, done) = self.flow.shown.as_ref().map_or((1., 0., true), |s| s.enter.sample(now));
                if !done {
                    window.request_animation_frame();
                }
                let view = self.reader.thread.take();
                let el = self.flow_card(&current, view.as_ref().filter(|v| v.thread_id == current.id), true, window, cx);
                self.reader.thread = view;
                // `enter`: opacity 0, 12px down, scale 0.99 → `center` on SPRING_GENTLE (one
                // spring: the three move alike). Under Reduce Motion the rise and scale jump.
                let still = crate::motion::reduced_motion();
                let scale = if still { 1. } else { 0.99 + 0.01 * p };
                gpui::scaled(scale, el.relative().top(px(if still { 0. } else { 12. * (1. - p) })).opacity(p.clamp(0., 1.)))
                    .into_any_element()
            }
        };

        let scroll_source = Source::Div(&self.flow.scroll);
        let gutter = gutter_px(&scroll_source);
        let scroller = div()
            .id("flow-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.flow.scroll)
            .pl(px(32.))
            .pr(px(32.) + gutter)
            .pt(px(16.))
            .pb(px(112.))
            // `.waftmail-reading-column:has([data-mail-wide])`: no max-width while the body is wide.
            .child(div().w_full().when(!flow_wide, |d| d.max_w(px(740.))).mx_auto().child(card));
        let error = self.list.status == Status::Error;
        let top = 53.5 + if error { 38. } else { 0. };

        root.child(header)
            .when(error, |d| d.child(self.list_error(false, cx)))
            .child(scroller)
            .children(scrollbar(t, Source::Div(&self.flow.scroll), top))
            .child(self.flow_actions(&current, window, cx))
            .into_any_element()
    }

    /// The card (`space-y-5`): who and when, the subject and recipients, the security line, the
    /// way to the conversation's other flagged mail, the one-time code, blocked pictures, the body.
    fn flow_card(&mut self, thread: &Thread, view: Option<&ThreadView>, live: bool, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let reply = view.and_then(|v| reply_card(v).map(|ix| (ix, &v.cards[ix])));
        let (name, email) = match reply {
            Some((_, c)) => (c.msg.from.name.clone(), c.msg.from.email.clone()),
            None if thread.sender_name.is_empty() && thread.sender_email.is_empty() => (lang.t("未知发件人"), String::new()),
            None => (thread.sender_name.clone(), thread.sender_email.clone()),
        };
        let mut blocks: Vec<AnyElement> = Vec::new();
        blocks.push(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .min_w_0()
                        .child(avatar(t, &name, &email, 32., 12.5))
                        .child(
                            div()
                                .min_w_0()
                                .child(div().text_size(px(13.5)).line_height(px(20.25)).font_weight(FontWeight::SEMIBOLD).text_color(t.ink).child(name.clone()))
                                .child(div().text_size(px(12.)).line_height(px(18.)).text_color(t.ink_3).child(email.clone())),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(13.))
                        .line_height(px(19.5))
                        .text_color(t.ink_3)
                        .font_features(tabular_nums())
                        .child(flow_date(thread.date_ms, self.mailbox.now_ms, lang)),
                )
                .into_any_element(),
        );
        // `displaySubject`: the translation while the mail is shown translated.
        let subject = if live { self.display_subject(thread) } else { thread.subject.clone() };
        let subject = if subject.is_empty() { lang.t("(无主题)") } else { subject };
        blocks.push(
            div()
                .child(
                    div()
                        .text_size(px(20.))
                        .line_height(px(27.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .letter_spacing(px(-0.022 * 20.))
                        .text_color(t.ink)
                        .child(self.reader.header.subject(subject, &t)),
                )
                .children(reply.and_then(|(ix, c)| self.recipients(c, ix, cx)))
                .into_any_element(),
        );
        // `space-y-5` puts its 20px after each block, which an inline element ignores: the
        // plain 本封邮件的风险检查暂不可用 is a `<span>`, its line followed by the next block at once.
        let mut inline = None;
        if let Some((_, c)) = reply {
            blocks.push(self.security_line(c, cx));
            let model = self.card_model(super::security::Mount::of(&c.msg, true, &c.trackers));
            let plain = model.look() == super::security::text::Look::Unavailable
                && super::security::text::blocked_label(lang, model.mount.blocked, &model.mount.vendors).is_none();
            if plain {
                inline = Some(blocks.len() - 1);
            }
        }
        // `earlierRisk`: another message of the conversation was flagged.
        let earlier_risk = reply.is_some_and(|(_, r)| {
            view.is_some_and(|v| {
                v.cards.iter().any(|c| c.msg.id != r.msg.id && c.msg.security_analysis.as_ref().is_some_and(|a| a.risk_level != "safe"))
            })
        });
        if earlier_risk {
            let id = thread.id.clone();
            blocks.push(
                // A button in a line of its own: the 24px line box of the 16px text around it.
                div()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id("flow-earlier-risk")
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(t.amber)
                            .underline()
                            .child(lang.t("查看会话中其他有风险提示的邮件"))
                            .on_mouse_down(MouseButton::Left, keep_press)
                            .on_click(cx.listener(move |app, _, _, cx| app.leave_flow(true, Some(id.clone()), cx))),
                    )
                    .into_any_element(),
            );
        }
        if let Some(code) = thread.otp.clone() {
            blocks.push(self.flow_code(&thread.id, code, cx).into_any_element());
        }
        if let Some((ix, c)) = reply.filter(|(_, c)| c.body.is_some() && c.blocked_images > 0) {
            blocks.push(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(8.))
                    .bg(t.wash)
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(px(13.))
                    // WebKit lays these 16px lines out 1/64px short (the span and the button
                    // measure 15.984375), so below the 1.5px progress bar the notice spans
                    // y + .5 to y + 32.484, which WebKit snaps edge by edge to 31 rows (243 to
                    // 274 in flow-long). GPUI rounds a box's origin and size apart (243 and 32
                    // rows), which put the notice's bottom and the whole mail below a pixel
                    // lower; half a pixel less line keeps both where WebKit draws them.
                    .line_height(px(16. - 1. / 64. - 0.5))
                    .text_color(t.ink)
                    .child(div().child(lang.tf("已屏蔽 {0} 张远程图片", &[&c.blocked_images.to_string()])))
                    .child(
                        div()
                            .id("flow-show-images")
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.accent_text)
                            .underline()
                            .child(waftmail_mail_view::skip_ink_text(lang.t("显示这封邮件的图片")))
                            .on_mouse_down(MouseButton::Left, keep_press)
                            .on_click(cx.listener(move |app, _, _, cx| app.show_card_images(ix, cx))),
                    )
                    .into_any_element(),
            );
        }
        blocks.push(match reply {
            Some((ix, c)) if c.body.is_some() => self.flow_body(c, ix, cx),
            // `bodyError ?? current.snippet`: 14px, leading-relaxed.
            _ => div()
                .text_size(px(14.))
                .line_height(px(22.75))
                .text_color(t.ink_2)
                .child(reply.and_then(|(_, c)| c.error.clone()).unwrap_or_else(|| thread.snippet.clone()))
                .into_any_element(),
        });
        let last = blocks.len().saturating_sub(1);
        div().flex().flex_col().children(
            blocks.into_iter().enumerate().map(|(i, block)| div().when(i < last && inline != Some(i), |d| d.mb(px(20.))).child(block)),
        )
    }

    /// The reply message's body (SandboxedEmailFrame), with its quoted-history button.
    fn flow_body(&self, card: &Card, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        match (&card.body, &card.caches, &card.focus) {
            (Some(body), Some(caches), Some(focus)) => {
                let element = Smoothed(MailBody { state: body.clone(), caches: caches.clone() }.into_any_element()).into_any_element();
                div().child(self.reader_body(focus, body, ix, element, cx)).children(self.quote_toggle(body, ix, cx)).into_any_element()
            }
            _ => div().into_any_element(),
        }
    }

    /// The one-time code (`inline-flex items-center gap-2.5 rounded-lg border bg-wash px-3
    /// py-1`) with 复制, which says 已复制 for 1.4 s. Copying doesn't mark the mail read.
    fn flow_code(&self, thread_id: &str, code: String, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let copied = self.flow.otp_copied.as_deref() == Some(thread_id);
        let (copy, done) = (lang.t("复制"), lang.t("已复制"));
        let label = move |ok: bool, scale: f32, opacity: f32| {
            let color = if ok { t.green } else { t.accent_text };
            div()
                .flex()
                .items_center()
                .gap(px(4. * scale))
                .text_size(px(11.5 * scale))
                .line_height(px(17.25 * scale))
                .text_color(color)
                .opacity(opacity)
                .child(icon(if ok { "check" } else { "copy" }, 12. * scale, color))
                .child(if ok { done.clone() } else { copy.clone() })
        };
        let now = Instant::now();
        let shown = match self.flow.otp_swap.as_ref().filter(|(id, _)| id == thread_id).map(|(_, s)| *s) {
            Some(swap) if swap.remaining(now).is_some() => {
                // The step's whole run, not the time left (see `Spring::span`).
                let span = swap.span(now).unwrap_or_default();
                div()
                    .with_animation(
                        SharedString::from(format!("flow-code-{thread_id}-{}", swap.generation)),
                        gpui::Animation::new(span + Duration::from_millis(17)),
                        move |d, _| {
                            let (ok, scale, opacity) = swap.at(Instant::now());
                            d.relative().child(label(ok, 1., 0.)).child(
                                div().absolute().inset_0().flex().items_center().justify_center().child(label(ok, scale, opacity)),
                            )
                        },
                    )
                    .into_any_element()
            }
            _ => label(copied, 1., 1.).into_any_element(),
        };
        let id = thread_id.to_owned();
        let copy_code = code.clone();
        div().flex().flex_wrap().items_center().gap(px(8.)).child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(8.))
                .border_1()
                .border_color(t.border)
                .bg(t.wash)
                .px(px(12.))
                .py(px(4.))
                .child(icon("key-round", 14., t.accent))
                .child(
                    div()
                        .font_family(MONO)
                        .text_size(px(14.))
                        .line_height(px(21.))
                        .font_weight(FontWeight::BOLD)
                        .letter_spacing(px(1.4))
                        .text_color(t.ink)
                        .child(code),
                )
                .child(
                    div()
                        .id("flow-copy-code")
                        .flex()
                        .items_center()
                        .hover(|s| s.underline())
                        .child(shown)
                        .on_mouse_down(MouseButton::Left, keep_press)
                        .on_click(cx.listener(move |app, _, window, cx| app.flow_copy_code(id.clone(), copy_code.clone(), window, cx))),
                ),
        )
    }

    fn flow_copy_code(&mut self, id: String, code: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
        let title = self.lang.tf("验证码 {0} 已复制", &[&code]);
        self.toast(ToastKind::Success, title, None, cx);
        if self.flow.otp_copied.as_deref() != Some(id.as_str()) {
            let generation = self.flow.otp_swap.as_ref().map_or(0, |(_, s)| s.generation + 1);
            self.flow.otp_swap = Some((id.clone(), CodeSwap::copied(Instant::now(), generation)));
        }
        self.flow.otp_copied = Some(id.clone());
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1400)).await;
            let _ = this.update(cx, |app, cx| {
                if app.flow.otp_copied.as_deref() == Some(id.as_str()) {
                    app.flow.otp_copied = None;
                    if let Some((_, swap)) = app.flow.otp_swap.as_mut().filter(|(swap_id, _)| *swap_id == id) {
                        swap.clear(Instant::now());
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// The bar at the bottom (`waftmail-glass waftmail-flow-actions`, `rounded-full p-1.5`):
    /// 完成, 稍后 | AI 回复, 翻译, 回复 | star, delete, each with its key.
    fn flow_actions(&self, current: &Thread, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        // `.dark .waftmail-flow-actions { --waftmail-ink-2: var(--waftmail-ink) }`.
        let ink = if t.dark { t.ink } else { t.ink_2 };
        let sidebar = if self.sidebar_collapsed { COLLAPSED_SIDEBAR_WIDTH } else { SIDEBAR_WIDTH };
        // The `@container` is the bar's row, `px-4` inside the flow's width.
        let room = f32::from(window.viewport_size().width) - sidebar - 32.;
        let (narrow, narrow_3xl) = (room < NARROW, room < NARROW_3XL);
        let reply = self.flow_reply_card().map(|(v, ix)| (v.cards[ix].msg.clone(), v.cards[ix].html.clone()));
        let has_message = reply.is_some();
        let translated = self.translation_target().is_some();
        let tip = |text: String| crate::compose::tooltip::tip(SharedString::from(text), t, t.dark);
        let delay = crate::compose::tooltip::DELAY;
        let group = |name: &str| SharedString::from(format!("flow-{name}"));
        let hover_ink = t.ink;
        let id = current.id.clone();

        let done_group = group("done");
        let done = press_button(t, "flow-done", &done_group, Variant::Primary, ink, false)
            .pl(px(12.))
            .pr(px(8.))
            .child(icon("archive", 16., WHITE))
            .when(!narrow, |d| d.child(lang.t("完成")))
            .child(key_cap(t, "E", true))
            .tooltip(tip(lang.t("完成")))
            .tooltip_show_delay(delay)
            .on_mouse_down(MouseButton::Left, keep_press)
            .on_click({
                let id = id.clone();
                cx.listener(move |app, _, window, cx| {
                    app.flow.exit = ExitDir::Archive;
                    app.mutate(vec![id.clone()], ThreadAction::Archive, window, cx);
                })
            });

        let later_group = group("later");
        let bounds = self.flow.snooze_button.clone();
        let later = press_button(t, "flow-later", &later_group, Variant::Ghost, ink, false)
            .pl(px(12.))
            .pr(px(8.))
            .child(icon("clock", 16., t.amber))
            .when(!narrow, |d| d.child(lang.t("稍后")))
            .child(key_cap(t, "L", false))
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .tooltip(tip(lang.t("稍后")))
            .tooltip_show_delay(delay)
            .on_mouse_down(MouseButton::Left, keep_press)
            .on_click(cx.listener(|app, _, window, cx| {
                app.flow_snooze_menu(window, cx);
            }));

        let divider = || div().mx(px(4.)).h(px(16.)).w(px(1.)).flex_none().bg(t.border_strong);

        let ai_group = group("ai");
        let ai = has_message.then(|| {
            // AiReplyPopover hangs from this button while the flow shows (app/ai_reply.rs).
            let anchor = self.reader.ai_reply.button.clone();
            press_button(t, "flow-ai", &ai_group, Variant::Ghost, ink, false)
                .relative()
                .child(canvas(move |b, _, _| anchor.set(b), |_, _, _, _| {}).absolute().size_full())
                .pl(px(12.))
                .pr(px(8.))
                .child(icon("sparkles", 16., t.accent))
                .when(!narrow_3xl, |d| d.child(lang.t("AI 回复")))
                .child(key_cap(t, "I", false))
                .tooltip(tip(lang.t("AI 回复")))
                .tooltip_show_delay(delay)
                .on_mouse_down(MouseButton::Left, keep_press)
                .on_click(cx.listener(|app, _, window, cx| app.toggle_ai_reply(window, cx)))
        });

        let translate_group = group("translate");
        let translate = press_button(t, "flow-translate", &translate_group, Variant::Ghost, if translated { t.accent } else { ink }, !has_message)
            .pl(px(12.))
            .pr(px(8.))
            .child(self.translate_toggle_icon_at(t, 16., ink, false))
            .when(!narrow_3xl, |d| d.child(lang.t(if translated { "原文" } else { "翻译" })))
            .child(key_cap(t, "T", false))
            .tooltip(tip(lang.t(if translated { "显示原文" } else { "翻译邮件" })))
            .tooltip_show_delay(delay)
            .on_mouse_down(MouseButton::Left, keep_press)
            .when(has_message, |d| d.on_click(cx.listener(|app, _, _, cx| app.toggle_mail_translation(cx))));

        let reply_group = group("reply");
        let answer = press_button(t, "flow-reply", &reply_group, Variant::Ghost, ink, !has_message)
            .pl(px(12.))
            .pr(px(8.))
            .child(icon("reply", 16., ink).group_hover(reply_group.clone(), move |s| s.text_color(hover_ink)))
            .when(!narrow_3xl, |d| d.child(lang.t("回复")))
            .child(key_cap(t, "R", false))
            .tooltip(tip(lang.t("回复")))
            .tooltip_show_delay(delay)
            .on_mouse_down(MouseButton::Left, keep_press)
            .when_some(reply, |d, (msg, html)| {
                d.on_click(cx.listener(move |app, _, window, cx| app.reply_to_message(msg.clone(), html.clone(), ReplyMode::Reply, window, cx)))
            });

        let star_group = group("star");
        let starred = current.starred;
        let star = press_button(t, "flow-star", &star_group, Variant::Ghost, ink, false)
            .pl(px(10.))
            .pr(px(8.))
            .child(if starred {
                icon("star-fill", 16., t.amber)
            } else {
                icon("star", 16., ink).group_hover(star_group.clone(), move |s| s.text_color(hover_ink))
            })
            .child(key_cap(t, "S", false))
            .tooltip(tip(lang.t(if starred { "取消星标" } else { "星标" })))
            .tooltip_show_delay(delay)
            .on_mouse_down(MouseButton::Left, keep_press)
            .on_click({
                let id = id.clone();
                cx.listener(move |app, _, window, cx| {
                    app.mutate(vec![id.clone()], if starred { ThreadAction::Unstar } else { ThreadAction::Star }, window, cx)
                })
            });

        let trash_group = group("trash");
        let red = t.red;
        let trash = press_button(t, "flow-trash", &trash_group, Variant::Danger, ink, false)
            .pl(px(10.))
            .pr(px(8.))
            .child(icon("trash2", 16., ink).group_hover(trash_group.clone(), move |s| s.text_color(red)))
            .child(key_cap(t, DELETE_KEY, false))
            .tooltip(tip(lang.t("移至废纸篓")))
            .tooltip_show_delay(delay)
            .on_mouse_down(MouseButton::Left, keep_press)
            .on_click(cx.listener(move |app, _, window, cx| {
                app.flow.exit = ExitDir::Trash;
                app.mutate(vec![id.clone()], ThreadAction::Trash, window, cx);
            }));

        let bar = div()
            .id("flow-actions")
            .occlude()
            .flex()
            .items_center()
            .gap(px(4.))
            .rounded(px(9999.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.glass)
            .backdrop_blur(px(22.))
            .backdrop_saturate(1.65)
            .shadow(shadows(&t.modal_shadow))
            .p(px(6.))
            .child(done)
            .child(later)
            .child(divider())
            .children(ai)
            .child(translate)
            .child(answer)
            .child(divider())
            .child(star)
            .child(trash);
        div().absolute().bottom(px(24.)).left_0().right_0().flex().justify_center().px(px(16.)).child(bar).into_any_element()
    }

    /// No card: 正在加载邮件… or the read error while the list isn't read, else 待处理已清空.
    fn render_flow_empty(&mut self, root: Stateful<Div>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let strip = div().h(px(52.)).flex_none().on_mouse_down(MouseButton::Left, drag);
        match self.list.status {
            Status::Ready => {}
            Status::Error => {
                self.flow.finished_since = None;
                return root.child(strip).child(self.list_error(true, cx)).into_any_element();
            }
            _ => {
                self.flow.finished_since = None;
                return root
                    .child(strip)
                    .child(
                        div().flex_1().flex().items_center().justify_center().child(
                            div().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink_3).child(lang.t("正在加载邮件…")),
                        ),
                    )
                    .into_any_element();
            }
        }
        let now = Instant::now();
        let since = *self.flow.finished_since.get_or_insert(now);
        // `initial={{ scale: 0.92, opacity: 0 }}` → 1 on SPRING_GENTLE; the opacity still
        // springs under Reduce Motion, the scale jumps.
        let mut spring = Spring::at_rest(SPRING_GENTLE, 0.).fading();
        spring.retarget(1., since);
        let (p, _, done) = spring.sample(now);
        if !done {
            window.request_animation_frame();
        }
        let handled = number(self.flow.handled, lang);
        let back = press_button(t, "flow-back", &SharedString::from("flow-back"), Variant::Subtle, t.ink, false)
            .px(px(12.))
            .child(icon("arrow-left", 16., t.ink))
            .child(lang.t("返回收件箱"))
            .on_click(cx.listener(|app, _, _, cx| app.leave_flow(true, None, cx)));
        let content = div()
            .max_w(px(384.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(16.))
            .opacity(p.clamp(0., 1.))
            .child(
                div()
                    .size(px(56.))
                    .rounded(px(16.))
                    .bg(Rgba { r: 22. / 255., g: 163. / 255., b: 74. / 255., a: 0.12 })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon("check-circle2", 28., t.green)),
            )
            .child(
                div()
                    .text_size(px(20.))
                    .line_height(px(30.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.ink)
                    .child(lang.t("待处理已清空")),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(21.125))
                    .text_color(t.ink_2)
                    .text_center()
                    .child(lang.tf("今天已处理 {0} 封邮件。保持从容与专注。", &[&handled])),
            )
            .child(back);
        root.child(strip)
            .child(div().flex_1().flex().flex_col().items_center().justify_center().p(px(32.)).child(gpui::scaled(
                if crate::motion::reduced_motion() { 1. } else { 0.92 + 0.08 * p },
                content,
            )))
            .into_any_element()
    }

    // ------------------------------------------------------------------ demos

    /// `--demo flow…` for screenshots, as ui-reference/main-window.tsx opens them: `flow` the
    /// first card; `flow-step:N` after N cards were archived with E (`flow-mid` one, `flow-long`
    /// ten, `flow-done` all); `flow-snooze` the snooze choices above 稍后 (L).
    pub(super) fn flow_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo.starts_with("flow-e2e") {
            return self.flow_e2e(demo, window, cx);
        }
        // `flow-loading` and `flow-error`: no card while the list's first read is under way or
        // has failed, the list left as its own demos leave it (list_view.rs), then 逐封处理.
        if let Some(state) = demo.strip_prefix("flow-").filter(|s| matches!(*s, "loading" | "error")) {
            self.list_state_demo(&format!("list-{state}"), window, cx);
            self.enter_flow(false, cx);
            return;
        }
        let steps: usize = match demo {
            "flow-mid" | "flow-snooze" => 1,
            "flow-long" => 10,
            "flow-done" => usize::MAX,
            d => d.strip_prefix("flow-step:").and_then(|n| n.parse().ok()).unwrap_or(0),
        };
        self.enter_flow(false, cx);
        let snooze = demo == "flow-snooze";
        self.when_list_settled(window, cx, move |app, window, cx| {
            let mut left = steps;
            while left > 0 {
                let Some(id) = app.flow_current_id() else { break };
                app.mutate(vec![id], ThreadAction::Archive, window, cx);
                left -= 1;
            }
            // Drawn at rest, as the reference captures it (`MotionGlobalConfig.skipAnimations`).
            app.flow.leaving = None;
            app.flow.shown = None;
            app.flow.progress = None;
            if snooze {
                app.flow_snooze_menu(window, cx);
            }
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        Local.with_ymd_and_hms(y, m, d, h, min, 0).single().map(|d| d.timestamp_millis()).unwrap_or_default()
    }

    /// Every text FlowView.tsx shows has its translation in each of the other five languages.
    #[test]
    fn every_text_is_translated() {
        let texts = [
            "(无主题)", "今天已处理 {0} 封邮件。保持从容与专注。", "今日已处理", "原文", "取消星标", "回复", "复制", "完成", "封",
            "已复制", "已屏蔽 {0} 张远程图片", "待处理已清空", "星标", "显示原文", "显示这封邮件的图片", "未知发件人",
            "查看会话中其他有风险提示的邮件", "正在加载邮件…", "移至废纸篓", "稍后", "翻译", "翻译失败", "翻译设置", "翻译邮件",
            "返回收件箱", "逐封处理 · 还剩", "验证码 {0} 已复制", "AI 回复", "撤销", "已设稍后提醒",
        ];
        for lang in [Lang::ZhHant, Lang::En, Lang::Ja, Lang::Fr, Lang::Es] {
            for text in texts {
                let shown = lang.t(text);
                assert!(!shown.is_empty(), "{lang:?}: {text}");
                // A few are written the same in Japanese or traditional Chinese, as the desktop's
                // ja.json and zh-Hant.json have them.
                let same = match lang {
                    Lang::Ja => ["原文"].as_slice(),
                    Lang::ZhHant => ["原文", "完成", "封", "返回收件箱"].as_slice(),
                    _ => [].as_slice(),
                };
                if !same.contains(&text) {
                    assert_ne!(shown, text, "{lang:?}: {text}");
                }
                assert_eq!(shown.contains("{0}"), text.contains("{0}"), "{lang:?}: {text}");
            }
        }
    }

    /// The card's time as WebKit's `toLocaleString` writes it in each language (the system's
    /// `jsc`, which uses the same ICU).
    #[test]
    fn the_time_reads_as_to_locale_string() {
        let now = ms(2026, 12, 10, 9, 30);
        let (this_year, last_year) = (ms(2026, 12, 10, 9, 5), ms(2025, 3, 3, 21, 7));
        let cases = [
            (Lang::ZhCn, "12月10日 09:05", "2025年3月3日 21:07"),
            (Lang::ZhHant, "12月10日 上午09:05", "2025年3月3日 晚上09:07"),
            (Lang::En, "Dec 10 at 09:05 AM", "Mar 3, 2025 at 09:07 PM"),
            (Lang::Ja, "12月10日 09:05", "2025年3月3日 21:07"),
            (Lang::Fr, "10 déc. à 09:05", "3 mars 2025 à 21:07"),
            (Lang::Es, "10 dic, 09:05", "3 mar 2025, 21:07"),
        ];
        for (lang, a, b) in cases {
            assert_eq!(flow_date(this_year, now, lang), a, "{lang:?}");
            assert_eq!(flow_date(last_year, now, lang), b, "{lang:?}");
        }
        // Midnight and the afternoon on a 12-hour clock, and Traditional Chinese's day periods.
        assert_eq!(flow_date(ms(2026, 12, 5, 0, 5), now, Lang::En), "Dec 5 at 12:05 AM");
        assert_eq!(flow_date(ms(2026, 12, 5, 13, 5), now, Lang::En), "Dec 5 at 01:05 PM");
        for (h, text) in [(0, "凌晨12:05"), (5, "清晨05:05"), (8, "上午08:05"), (12, "中午12:05"), (13, "下午01:05"), (18, "下午06:05"), (19, "晚上07:05")] {
            assert_eq!(flow_date(ms(2026, 12, 5, h, 5), now, Lang::ZhHant), format!("12月5日 {text}"));
        }
    }

    /// The reader header's date (ThreadReader: `hour12: false`) as WebKit's `toLocaleString`
    /// writes it in each language (the system's `jsc`, macOS 27): "at" in English, "à" in
    /// French, no day period in Traditional Chinese.
    #[test]
    fn the_reader_heads_date_reads_as_to_locale_string() {
        use crate::model::reader_date;
        let now = ms(2026, 12, 10, 9, 30);
        let cases = [
            (Lang::ZhCn, ["12月10日 09:05", "12月5日 00:05", "12月5日 13:05", "9月30日 21:07", "2025年3月3日 21:07"]),
            (Lang::ZhHant, ["12月10日 09:05", "12月5日 00:05", "12月5日 13:05", "9月30日 21:07", "2025年3月3日 21:07"]),
            (Lang::En, ["Dec 10 at 09:05", "Dec 5 at 00:05", "Dec 5 at 13:05", "Sep 30 at 21:07", "Mar 3, 2025 at 21:07"]),
            (Lang::Ja, ["12月10日 09:05", "12月5日 00:05", "12月5日 13:05", "9月30日 21:07", "2025年3月3日 21:07"]),
            (Lang::Fr, ["10 déc. à 09:05", "5 déc. à 00:05", "5 déc. à 13:05", "30 sept. à 21:07", "3 mars 2025 à 21:07"]),
            (Lang::Es, ["10 dic, 09:05", "5 dic, 00:05", "5 dic, 13:05", "30 sept, 21:07", "3 mar 2025, 21:07"]),
        ];
        let at = [ms(2026, 12, 10, 9, 5), ms(2026, 12, 5, 0, 5), ms(2026, 12, 5, 13, 5), ms(2026, 9, 30, 21, 7), ms(2025, 3, 3, 21, 7)];
        for (lang, texts) in cases {
            for (ms, text) in at.iter().zip(texts) {
                assert_eq!(reader_date(*ms, now, lang), text, "{lang:?}");
            }
        }
        assert_eq!(reader_date(ms(2025, 9, 30, 0, 7), now, Lang::Es), "30 sept 2025, 00:07");
        assert_eq!(reader_date(ms(2025, 9, 30, 0, 7), now, Lang::Fr), "30 sept. 2025 à 00:07");
    }

    #[test]
    fn progress_is_the_share_handled_rounded() {
        assert_eq!(progress_pct(0, 0), 100.);
        assert_eq!(progress_pct(16, 0), 0.);
        assert_eq!(progress_pct(15, 1), 6.);
        assert_eq!(progress_pct(6, 10), 63.);
        assert_eq!(progress_pct(0, 16), 100.);
    }

    #[test]
    fn the_exit_goes_where_the_action_sends_it() {
        assert_eq!(ExitDir::Archive.at(1.), (0., -44., 0.));
        assert_eq!(ExitDir::Snooze.at(1.), (0., 24., -24.));
        assert_eq!(ExitDir::Trash.at(1.), (0., 0., 22.));
        assert_eq!(ExitDir::Trash.at(0.), (1., 0., 0.));
        // `scale`: 0.98, 0.96, 0.95 at the end, 1 at the start.
        assert_eq!(ExitDir::Archive.scale_at(0.), 1.);
        assert!((ExitDir::Archive.scale_at(1.) - 0.98).abs() < 1e-6);
        assert!((ExitDir::Snooze.scale_at(1.) - 0.96).abs() < 1e-6);
        assert!((ExitDir::Trash.scale_at(0.5) - 0.975).abs() < 1e-6);
    }

    #[test]
    fn counts_are_grouped_as_intl_number_format_groups_them() {
        assert_eq!(number(7, Lang::ZhCn), "7");
        assert_eq!(number(1234, Lang::En), "1,234");
        assert_eq!(number(1234, Lang::Es), "1234");
        assert_eq!(number(12345, Lang::Es), "12.345");
        assert_eq!(number(1234, Lang::Fr), "1\u{202f}234");
    }
}
