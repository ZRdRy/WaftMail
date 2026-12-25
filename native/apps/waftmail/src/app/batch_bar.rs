//! The bar above the list while conversations are ticked (MessageList.tsx, "Smooth
//! Height-Animated Batch Selection Bar"): 已选 N and the actions for all of them, in the
//! filter strip under the chips.
//!
//! It comes and goes as `motion.div` animates it: `{ opacity: 0, height: 0, marginTop: 0 }`
//! to `{ 1, auto (36px), 6 }`, 160 ms along `EASE_APPLE`, clipped (`overflow-hidden`), each
//! change from where it is over the whole duration. While it leaves it shows what it showed
//! last (AnimatePresence keeps the last render). With Reduce Motion the height jumps (it is
//! one of motion's positional values) and the opacity and margin still move.
//!
//! The buttons follow the ticked conversations listed (`checkedThreads`): 标为已读 if any is
//! unread (else 标为未读), 取消星标 if all are starred, 恢复 if all are in the Trash (else
//! 移至废纸篓, or 舍弃草稿 in Drafts). With too little room the count drops 已选
//! (`batchCountOnly`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{canvas, div, prelude::*, px, AnyElement, AnyView, App, Bounds, Context, FontWeight, Pixels, Rgba, SharedString, Window};

use super::multiselect::MultiState;
use super::{WaftApp, MONO};
use crate::model::ThreadAction;
use crate::motion::{reduced_motion, Transition, Tween, EASE_APPLE};
use crate::theme::{shadows, Shadow, Theme};
use crate::widgets::{icon, tabular_nums};

/// `transition={{ duration: 0.16, ease: EASE_APPLE }}`.
const SHOW: Tween = Tween { duration: Duration::from_millis(160), ease: EASE_APPLE };
/// The bar's row: `py-1` around the 28px buttons.
const HEIGHT: f32 = 36.;
/// `marginTop: 6`.
const MARGIN: f32 = 6.;
/// Seven 28px buttons with 1px between them (`gap-px`).
const BUTTONS: f32 = 7. * 28. + 6.;

/// What the bar shows, kept for while it leaves.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    pub count: usize,
    pub any_unread: bool,
    pub all_starred: bool,
    /// `deleteEntry`: 恢复 when every one is in the Trash.
    pub restore: bool,
    /// 舍弃草稿 rather than 移至废纸篓 (in Drafts, every one holding a draft).
    pub discard: bool,
}

/// The bar's motion and what it showed.
pub(crate) struct BarState {
    shown: Cell<Transition>,
    last: RefCell<Option<Shown>>,
    /// The clock button, which the snooze choices hang from (`SnoozePopover align="end"`).
    pub clock: Rc<Cell<Bounds<Pixels>>>,
    /// Where each button was drawn, by id (`batch-archive`, …), for the window test.
    pub buttons: Rc<RefCell<std::collections::HashMap<&'static str, Bounds<Pixels>>>>,
}

impl Default for BarState {
    fn default() -> Self {
        BarState { shown: Cell::new(Transition::at_rest(SHOW, 0.)), last: RefCell::new(None), clock: Default::default(), buttons: Default::default() }
    }
}

impl BarState {
    /// In while anything is ticked, out when nothing is.
    pub fn follow(&self, count: usize, now: Instant) {
        let mut shown = self.shown.get();
        shown.animate(if count > 0 { 1. } else { 0. }, now);
        self.shown.set(shown);
    }

    /// Shown or not at once (screenshots).
    pub fn settle(&self, count: usize) {
        self.shown.set(Transition::at_rest(SHOW, if count > 0 { 1. } else { 0. }));
    }

    pub fn moving(&self, now: Instant) -> bool {
        !self.shown.get().sample(now).1
    }

    /// Its height, top margin and opacity at `now`.
    pub fn place(&self, now: Instant, reduce: bool) -> (f32, f32, f32) {
        let shown = self.shown.get();
        let (p, _) = shown.sample(now);
        let height = if reduce { shown.target() } else { p };
        (HEIGHT * height, MARGIN * p, p)
    }

    pub fn visible(&self, now: Instant) -> bool {
        let shown = self.shown.get();
        shown.target() > 0. || shown.sample(now).0 > 0.
    }
}

impl MultiState {
    /// The count the bar shows (the last one while it leaves).
    pub fn bar_count(&self) -> usize {
        match self.selection.len() {
            0 => self.bar.last.borrow().as_ref().map_or(0, |s| s.count),
            n => n,
        }
    }
}

/// `useTooNarrow`: the buttons, the 6px gap and "已选 N" wider than the bar inside its
/// padding (`pl-2.5 pr-1`) leave only the number.
pub(crate) fn count_only(list_width: f32, full_count: f32, restore: bool) -> bool {
    // The filter strip's `px-3` inside the list's 1px right border.
    let inner = list_width - 1. - 24. - 10. - 4.;
    let buttons = if restore { BUTTONS + 29. } else { BUTTONS };
    buttons + 6. + full_count > inner
}

/// PressButton's tooltip with its key (`kbd`): `rounded-md border-strong surface-elevated
/// px-2 py-1 text-[11px] font-medium shadow-md`, the key `rounded bg-wash-strong px-1 py-0.5
/// font-mono text-[10px] ink-2`.
struct KeyTip {
    text: SharedString,
    key: Option<SharedString>,
    theme: &'static Theme,
}

impl Render for KeyTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let rgba = |r: u8, g: u8, b: u8, a: f32| Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a };
        let md = if t.dark {
            [Shadow(0., 10., 28., 0., rgba(0, 0, 0, 0.40), false), Shadow(0., 0., 0., 0.5, rgba(255, 255, 255, 0.08), true)]
        } else {
            [Shadow(0., 8., 24., 0., rgba(15, 18, 28, 0.08), false), Shadow(0., 0., 0., 0.5, rgba(15, 18, 28, 0.06), false)]
        };
        div()
            .font_family(".SystemUIFont")
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .px(px(8.))
            .py(px(4.))
            .text_size(px(12.))
            .line_height(px(18.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.ink)
            // GPUI sizes a tooltip to its min-content width, where Chinese breaks after every
            // character: one line, as the app's `whitespace-nowrap`.
            .whitespace_nowrap()
            .shadow(shadows(&md))
            .child(self.text.clone())
            .children(self.key.clone().map(|key| {
                div()
                    .rounded(px(4.))
                    .bg(t.wash_strong)
                    .px(px(4.))
                    .py(px(2.))
                    .font_family(MONO)
                    .text_size(px(11.))
                    .line_height(px(16.5))
                    .text_color(t.ink_2)
                    .child(key)
            }))
    }
}

pub(crate) fn key_tip(text: String, key: Option<&'static str>, theme: &'static Theme) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = SharedString::from(text);
    move |_, cx| cx.new(|_| KeyTip { text: text.clone(), key: key.map(SharedString::from), theme }).into()
}

/// The rules over the ticked conversations listed, each `(unread, starred, in the Trash)`:
/// 标为已读 if any is unread (`checkedUnread`), 取消星标 if all are starred
/// (`checkedAllStarred`), 恢复 if all are in the Trash (`deleteEntry`). None listed (ticked
/// ones the list no longer shows) is not "all".
fn shown_for(count: usize, checked: &[(bool, bool, bool)], discard: bool) -> Shown {
    Shown {
        count,
        any_unread: checked.iter().any(|c| c.0),
        all_starred: !checked.is_empty() && checked.iter().all(|c| c.1),
        restore: !checked.is_empty() && checked.iter().all(|c| c.2),
        discard,
    }
}

/// `DELETE_KEY`.
pub(crate) const DELETE_KEY: &str = if cfg!(target_os = "macos") { "⌫" } else { "Del" };

impl WaftApp {
    /// What the bar shows for the ticked conversations listed (`checkedThreads`).
    pub(super) fn bar_shown(&self) -> Shown {
        let ids = self.multi.selection.ids();
        let checked = super::selection::threads_in_list_order(&self.mailbox.threads, ids, |t| t.id.as_str());
        let listed: Vec<String> = checked.iter().map(|t| t.id.clone()).collect();
        let flags: Vec<(bool, bool, bool)> = checked.iter().map(|t| (t.unread, t.starred, t.folder == "trash")).collect();
        shown_for(ids.len(), &flags, self.discards_drafts(&listed))
    }

    /// The bar under the filter chips, while it shows.
    pub(super) fn batch_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = Instant::now();
        let bar = &self.multi.bar;
        if !bar.visible(now) {
            if bar.last.borrow_mut().take().is_some() {
                // Shown again later, the count comes without moving.
                self.numbers.forget("batch");
            }
            return None;
        }
        let shown = if self.multi.selection.is_empty() {
            bar.last.borrow().clone()?
        } else {
            let shown = self.bar_shown();
            *bar.last.borrow_mut() = Some(shown.clone());
            shown
        };
        let (height, margin, opacity) = bar.place(now, reduced_motion());
        if bar.moving(now) {
            super::multiselect::trace_frame("bar", format_args!("{height:.2} {margin:.3} {opacity:.3}"));
        }
        let t = self.theme();
        let lang = self.lang;
        let only_count = count_only(self.list_pane_width(), self.layout.batch_full_width.get(), shown.restore);

        let placed = bar.buttons.clone();
        // Only the buttons drawn this time: 恢复 and 移至废纸篓 take turns in one place.
        placed.borrow_mut().clear();
        let button = |id: &'static str, glyph: gpui::Svg, danger: bool, tip: String, key: Option<&'static str>| {
            let group = SharedString::from(format!("batch-{id}"));
            let placed = placed.clone();
            let (ink, hover_bg) = if danger { (t.red, Rgba { r: 229. / 255., g: 72. / 255., b: 77. / 255., a: 0.1 }) } else { (t.ink, t.wash) };
            div()
                .id(id)
                .group(group.clone())
                .relative()
                .size(px(28.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .hover(move |s| s.bg(hover_bg))
                .child(glyph.group_hover(group, move |s| s.text_color(ink)))
                .child(canvas(move |b, _, _| {
                    placed.borrow_mut().insert(id, b);
                }, |_, _, _, _| {}).absolute().size_full())
                .tooltip(key_tip(tip, key, t))
                .tooltip_show_delay(crate::compose::tooltip::DELAY)
        };
        let ink2 = t.ink_2;
        let clock_bounds = bar.clock.clone();
        let buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(1.))
            .child(button("batch-archive", icon("archive", 14., ink2), false, lang.t(self.archive_action(self.multi.selection.ids()).archive_label()), Some("E")).on_click(cx.listener(|app, _, window, cx| {
                app.archive_targets(window, cx);
            })))
            .child(
                button("batch-snooze", icon("clock", 14., ink2), false, lang.t("稍后提醒"), Some("L"))
                    .child(canvas(move |b, _, _| clock_bounds.set(b), |_, _, _, _| {}).absolute().size_full())
                    .on_click(cx.listener(|app, _, window, cx| app.open_batch_snooze(window, cx))),
            )
            .child({
                let any_unread = shown.any_unread;
                button(
                    "batch-read",
                    icon(if any_unread { "mail-open" } else { "mail" }, 14., ink2),
                    false,
                    lang.t(if any_unread { "标为已读" } else { "标为未读" }),
                    Some("U"),
                )
                .on_click(cx.listener(move |app, _, window, cx| {
                    let ids = app.multi.selection.ids().to_vec();
                    app.mutate(ids, if any_unread { ThreadAction::Read } else { ThreadAction::Unread }, window, cx);
                }))
            })
            .child({
                let all_starred = shown.all_starred;
                let glyph = if all_starred { icon("star-fill", 14., t.amber) } else { icon("star", 14., ink2) };
                button("batch-star", glyph, false, lang.t(if all_starred { "取消星标" } else { "添加星标" }), Some("S"))
                    .when(all_starred, |d| d.text_color(t.amber))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        let ids = app.multi.selection.ids().to_vec();
                        app.mutate(ids, if all_starred { ThreadAction::Unstar } else { ThreadAction::Star }, window, cx);
                    }))
            })
            .child(button("batch-move", icon("folder-input", 14., ink2), false, lang.t("移到文件夹…"), Some("V")).on_click(cx.listener(|app, _, window, cx| {
                let ids = app.multi.selection.ids().to_vec();
                app.open_move_picker(ids, window, cx);
            })))
            .child(if shown.restore {
                button("batch-restore", icon("rotate-ccw", 14., ink2), false, lang.t("恢复"), None).on_click(cx.listener(|app, _, window, cx| {
                    let ids = app.multi.selection.ids().to_vec();
                    app.mutate(ids, ThreadAction::Restore, window, cx);
                }))
            } else {
                let label = if shown.discard { "舍弃草稿" } else { "移至废纸篓" };
                button("batch-trash", icon("trash2", 14., t.red), true, lang.t(label), Some(DELETE_KEY)).on_click(cx.listener(|app, _, window, cx| {
                    let ids = app.multi.selection.ids().to_vec();
                    app.mutate(ids, ThreadAction::Trash, window, cx);
                }))
            })
            .when(shown.restore, |d| {
                d.child(button("batch-purge", icon("trash2", 14., t.red), true, lang.t("彻底舍弃"), None).on_click(cx.listener(|app, _, window, cx| {
                    app.confirm_purge(&app.targets(), None, window, cx);
                })))
            })
            .child(button("batch-clear", icon("x", 14., ink2), false, lang.t("取消"), None).on_click(cx.listener(|app, _, _, cx| {
                app.clear_selection();
                cx.notify();
            })));

        let count = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .min_w_0()
            .whitespace_nowrap()
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.accent_text)
            .when(!only_count, |d| d.child(lang.t("已选")))
            .child(self.numbers.draw("batch", shown.count, |d| d.font_features(tabular_nums())));

        let row = div()
            .relative()
            .flex_none()
            .h(px(HEIGHT))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.))
            .rounded(px(9.))
            .bg(t.accent_soft)
            .pl(px(10.))
            .pr(px(4.))
            .py(px(4.))
            .text_size(px(13.))
            .line_height(px(19.5))
            .child(count)
            .child(buttons);

        Some(
            div()
                .id("batch-bar")
                .flex()
                .flex_col()
                .flex_none()
                .overflow_hidden()
                .h(px(height))
                .mt(px(margin))
                .opacity(opacity)
                .child(row)
                .into_any_element(),
        )
    }

    /// The batch bar's clock (and L with conversations ticked): the snooze choices for all of
    /// them, below the button (`SnoozePopover scope="selection"`).
    pub(super) fn open_batch_snooze(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.multi.selection.ids().to_vec();
        let at = self.multi.bar.clock.get();
        if ids.is_empty() || at.size.width <= px(0.) || !self.list_shown() {
            return;
        }
        self.open_snooze_popover(gpui::point(at.right(), at.bottom()), &ids, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_grows_from_nothing_to_36px_and_shrinks_back_from_where_it_is() {
        let start = Instant::now();
        let bar = BarState::default();
        assert!(!bar.visible(start));
        bar.follow(2, start);
        assert_eq!(bar.place(start, false), (0., 0., 0.));
        let (h, m, o) = bar.place(start + Duration::from_millis(80), false);
        let e = EASE_APPLE.at(0.5);
        assert!((h - 36. * e).abs() < 1e-3 && (m - 6. * e).abs() < 1e-3 && (o - e).abs() < 1e-4);
        assert_eq!(bar.place(start + Duration::from_millis(160), false), (36., 6., 1.));
        // Cleared 40 ms in: back from where it was, over the whole 160 ms.
        let mid = start + Duration::from_millis(40);
        let (h0, _, _) = bar.place(mid, false);
        bar.follow(0, mid);
        assert_eq!(bar.place(mid, false).0, h0);
        assert!(bar.moving(mid + Duration::from_millis(159)));
        assert_eq!(bar.place(mid + Duration::from_millis(160), false), (0., 0., 0.));
        assert!(!bar.visible(mid + Duration::from_millis(160)));
    }

    #[test]
    fn with_reduce_motion_the_height_jumps_and_the_fade_runs() {
        let start = Instant::now();
        let bar = BarState::default();
        bar.follow(1, start);
        let (h, m, o) = bar.place(start + Duration::from_millis(40), true);
        assert_eq!(h, 36.);
        assert!(m > 0. && m < 6. && o > 0. && o < 1.);
        bar.follow(0, start + Duration::from_millis(160));
        let (h, _, o) = bar.place(start + Duration::from_millis(200), true);
        assert_eq!(h, 0.);
        assert!(o > 0.);
    }

    #[test]
    fn the_buttons_follow_any_unread_all_starred_and_all_in_the_trash() {
        // (unread, starred, in the Trash): one unread is enough for 标为已读.
        let s = shown_for(2, &[(false, true, false), (true, true, false)], false);
        assert!(s.any_unread && s.all_starred && !s.restore, "{s:?}");
        // None unread: 标为未读; one unstarred: 添加星标; all in the Trash: 恢复.
        let s = shown_for(2, &[(false, true, true), (false, false, true)], false);
        assert!(!s.any_unread && !s.all_starred && s.restore, "{s:?}");
        // One outside the Trash: 移至废纸篓 (or 舍弃草稿, as `discard` says).
        let s = shown_for(2, &[(false, false, true), (false, false, false)], true);
        assert!(!s.restore && s.discard, "{s:?}");
        // Ticked but none listed: the count still, and nothing is "all".
        let s = shown_for(3, &[], false);
        assert_eq!(s, Shown { count: 3, any_unread: false, all_starred: false, restore: false, discard: false });
    }

    #[test]
    fn the_count_drops_its_word_when_the_buttons_need_the_room() {
        // 368px list: 368 - 1 - 24 - 14 = 329 inside; 202 + 6 + 30 fits.
        assert!(!count_only(368., 30., false));
        // 304px: 265 inside; "Selected 12" at about 62px does not fit beside the buttons.
        assert!(count_only(304., 62., false));
        assert!(!count_only(304., 57., false));
        assert!(count_only(304., 57., true));
    }
}
