//! MessageList's quiet verification card. Only the current inbox code is interactive.
//! Keep the departing card for its 180 ms exit, without retaining a thread or its body.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, Window};

use super::{ListData, Thread, ThreadAction, ToastKind, WaftApp};
use crate::app::MONO;
use crate::motion::{reduced_motion, Spring, Transition, Tween, EASE_APPLE, SPRING_TACTILE, TRANSITION_FAST};
use crate::theme::shadows;
use crate::widgets::icon;

const SHOW: Tween = Tween { duration: Duration::from_millis(180), ease: EASE_APPLE };
const COPIED: Duration = Duration::from_millis(600);
// mt-2, py-2, the two lines (10.5px × 1.5 and 13.5px × 1.25).
const HEIGHT: f32 = 8. + 16. + 15.75 + 16.875;

struct Code {
    id: String,
    account: String,
    date: i64,
    text: String,
}

impl Code {
    fn matches(&self, row: &Thread) -> bool {
        self.id == row.id && self.account == row.account_id && self.date == row.date_ms && row.otp.as_deref() == Some(self.text.as_str())
    }
}

struct Card {
    code: Rc<Code>,
    sender: String,
    show: Transition,
    copied: Option<Instant>,
}

impl Card {
    fn height(&self, now: Instant, reduce: bool) -> f32 {
        HEIGHT * if reduce { self.show.target() } else { self.show.sample(now).0 }
    }

    /// AnimatePresence mode="wait": 复制 fades out first, then 已复制 springs in.
    fn label(&self, now: Instant) -> (bool, f32, f32, bool) {
        let Some(start) = self.copied else { return (false, 1., 1., false) };
        let elapsed = now.saturating_duration_since(start);
        if elapsed < TRANSITION_FAST.duration {
            let p = TRANSITION_FAST.ease.at(elapsed.as_secs_f32() / TRANSITION_FAST.duration.as_secs_f32());
            return (false, 1. - p, if reduced_motion() { 1. } else { 1. - 0.15 * p }, true);
        }
        let mut spring = Spring::at_rest(SPRING_TACTILE, 0.).fading();
        spring.retarget(1., start + TRANSITION_FAST.duration);
        let (p, _, done) = spring.sample(now);
        (true, p.clamp(0., 1.), if reduced_motion() { 1. } else { 0.6 + 0.4 * p }, !done)
    }
}

#[derive(Default)]
pub(super) struct Otp {
    rows: Vec<usize>,
    mounted: bool,
    active: Option<Card>,
    leaving: Option<Card>,
}

impl Otp {
    /// Only scan pages when they arrive. A row's unread flag can change in place.
    pub(super) fn index(&mut self, threads: &[Thread], from: usize) {
        if from == 0 {
            self.rows.clear();
        }
        self.rows.extend(threads.iter().enumerate().skip(from).filter(|(_, t)| t.otp.as_ref().is_some_and(|s| !s.is_empty())).map(|(i, _)| i));
    }

    fn follow(&mut self, row: Option<&Thread>, now: Instant) -> bool {
        if let Some(old) = self.active.as_mut() {
            if let Some(row) = row.filter(|t| old.code.matches(t)) {
                if old.sender != row.sender_name {
                    old.sender.clone_from(&row.sender_name);
                }
            } else {
                old.show.animate(0., now);
                self.leaving = self.active.take();
            }
        }
        if let Some(row) = row.filter(|_| self.active.is_none()) {
            let mut show = Transition::at_rest(SHOW, if self.mounted { 0. } else { 1. });
            show.animate(1., now);
            let code =
                Rc::new(Code { id: row.id.clone(), account: row.account_id.clone(), date: row.date_ms, text: row.otp.clone().unwrap_or_default() });
            self.active = Some(Card { code, sender: row.sender_name.clone(), show, copied: None });
        }
        self.mounted = true;
        if self.leaving.as_ref().is_some_and(|card| card.show.sample(now).1) {
            self.leaving = None;
        }
        self.leaving.is_some() || self.active.as_ref().is_some_and(|c| !c.show.sample(now).1 || c.label(now).3)
    }
}

impl ListData {
    fn current_otp<'a>(&self, folder: &str, threads: &'a [Thread]) -> Option<&'a Thread> {
        if folder != "inbox" || self.loaded_scope != Some(self.scope_version) {
            return None;
        }
        self.otp.rows.iter().filter_map(|&i| threads.get(i)).find(|t| t.unread && t.otp.as_ref().is_some_and(|s| !s.is_empty()))
    }

    fn follow_otp(&mut self, folder: &str, threads: &[Thread], now: Instant) -> bool {
        self.otp.follow(self.current_otp(folder, threads), now)
    }

    fn can_copy_otp(&self, folder: &str, threads: &[Thread], code: &Rc<Code>) -> bool {
        self.otp.active.as_ref().is_some_and(|c| Rc::ptr_eq(&c.code, code)) && self.current_otp(folder, threads).is_some_and(|row| code.matches(row))
    }
}

impl WaftApp {
    pub(in crate::app) fn prepare_list_otp(&mut self, now: Instant, window: &mut Window) {
        if self.list.follow_otp(self.folder, &self.mailbox.threads, now) {
            window.request_animation_frame();
        }
    }

    fn copy_list_otp(&mut self, code: Rc<Code>, cx: &mut Context<Self>) {
        if !self.list.can_copy_otp(self.folder, &self.mailbox.threads, &code) {
            return;
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(code.text.clone()));
        let Some(card) = self.list.otp.active.as_mut() else { return };
        if card.copied.is_some() {
            return;
        }
        card.copied = Some(Instant::now());
        let title = self.lang.tf("验证码 {0} 已复制", &[&code.text]);
        self.toast(ToastKind::Success, title, None, cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED).await;
            let _ = this.update(cx, |app, cx| {
                // A later message in this same thread may already have another code.
                if app.mailbox.threads.iter().any(|t| t.unread && code.matches(t)) {
                    let ok = app.apply_quietly(vec![code.id.clone()], ThreadAction::Read, cx);
                    if !ok {
                        if let Some(card) = app.list.otp.active.as_mut().filter(|c| Rc::ptr_eq(&c.code, &code)) {
                            card.copied = None;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::app) fn list_otp(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = &self.list.otp;
        if state.active.is_none() && state.leaving.is_none() {
            return None;
        }
        let now = Instant::now();
        let mut cards = div().flex_none().flex().flex_col();
        if let Some(old) = &state.leaving {
            cards = cards.child(self.otp_card(old, false, now, cx));
        }
        if let Some(active) = &state.active {
            cards = cards.child(self.otp_card(active, true, now, cx));
        }
        Some(cards.into_any_element())
    }

    fn otp_card(&self, card: &Card, active: bool, now: Instant, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let lang = self.lang;
        let (copied, alpha, scale, _) = card.label(now);
        let copy_color = if copied { t.green } else { t.ink };
        let sender = if card.sender.is_empty() { lang.t("未知发件人") } else { card.sender.clone() };
        let copy = card.code.clone();
        let label = div()
            .flex()
            .items_center()
            .gap(px(4.))
            .opacity(alpha)
            .text_color(copy_color)
            .child(icon(if copied { "check" } else { "copy" }, 12., copy_color))
            .child(lang.t(if copied { "已复制" } else { "复制" }));
        let inner = div()
            .flex_none()
            .mx(px(10.))
            .mt(px(8.))
            .rounded(px(10.))
            .bg(t.row_active_bg)
            .shadow(shadows(&t.row_active_shadow))
            .px(px(12.))
            .py(px(8.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .min_w_0()
                    .child(div().size(px(24.)).flex_none().rounded(px(6.)).bg(t.accent_soft).flex().items_center().justify_center().child(icon(
                        "key-round",
                        14.,
                        t.accent_text,
                    )))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .line_height(px(15.75))
                                    .text_color(t.ink_3)
                                    .truncate()
                                    .child(lang.tf("{0} · 验证码", &[&sender])),
                            )
                            .child(
                                // font-mono 13.5px bold, tracking-widest (0.1em after each character).
                                div()
                                    .flex()
                                    .font_family(MONO)
                                    .text_size(px(13.5))
                                    .line_height(px(16.875))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(t.ink)
                                    .children(card.code.text.chars().map(|c| div().mr(px(1.35)).child(c.to_string()))),
                            ),
                    ),
            )
            .child(
                div()
                    .id(if active { "otp-copy" } else { "otp-leaving" })
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(26.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(t.border_subtle)
                    .bg(t.wash)
                    .text_size(px(11.))
                    .line_height(px(16.5))
                    .font_weight(FontWeight::MEDIUM)
                    .when(active, |button| {
                        button.hover(|s| s.bg(t.wash_strong)).on_click(cx.listener(move |app, _, _, cx| app.copy_list_otp(copy.clone(), cx)))
                    })
                    .child(gpui::scaled(scale, label)),
            );
        div().flex_none().flex().flex_col().overflow_hidden().h(px(card.height(now, reduced_motion()))).opacity(card.show.sample(now).0).child(inner)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::page;
    use super::*;

    #[test]
    fn the_otp_card_follows_unread_codes_across_pages_and_ignores_a_stale_click() {
        let mut threads = page(0, 150);
        threads[3].otp = Some("111111".into());
        threads[4].otp = Some(String::new());
        threads[4].unread = true;
        let mut list = ListData::new(&threads, true);
        list.otp.index(&threads, 0);
        assert!(list.current_otp("inbox", &threads).is_none());
        threads.extend(page(150, 150));
        threads[170].unread = true;
        threads[170].otp = Some("222222".into());
        list.otp.index(&threads, 150);
        let now = Instant::now();
        list.follow_otp("inbox", &threads, now);
        let button = list.otp.active.as_ref().unwrap().code.clone();
        assert!(list.can_copy_otp("inbox", &threads, &button));
        assert!(!list.can_copy_otp("sent", &threads, &button));
        threads[3].unread = true;
        assert!(!list.can_copy_otp("inbox", &threads, &button));
        list.follow_otp("inbox", &threads, now);
        let next = list.otp.active.as_ref().unwrap().code.clone();
        assert!(list.can_copy_otp("inbox", &threads, &next));
        threads[3].otp = Some("333333".into());
        assert!(!list.can_copy_otp("inbox", &threads, &next));
        list.new_scope(true);
        assert!(list.current_otp("inbox", &threads).is_none());
    }

    #[test]
    fn the_first_card_is_still_and_a_replacement_takes_its_place_in_180ms() {
        let mut threads = page(0, 2);
        threads[0].otp = Some("123456".into());
        threads[1].otp = Some("654321".into());
        let mut otp = Otp::default();
        let start = Instant::now();
        assert!(!otp.follow(Some(&threads[0]), start));
        assert_eq!(otp.active.as_ref().unwrap().height(start, false), HEIGHT);
        assert!(otp.follow(Some(&threads[1]), start));
        for ms in [0, 30, 90, 155] {
            let at = start + Duration::from_millis(ms);
            assert!(otp.follow(Some(&threads[1]), at));
            let before = otp.leaving.as_ref().unwrap();
            let after = otp.active.as_ref().unwrap();
            assert!((before.height(at, false) + after.height(at, false) - HEIGHT).abs() < 0.0001);
            assert_eq!(before.height(at, true), 0.);
            assert_eq!(after.height(at, true), HEIGHT);
        }
        let end = start + SHOW.duration;
        assert!(!otp.follow(Some(&threads[1]), end));
        assert!(otp.leaving.is_none());
        assert!(otp.follow(None, end));
        assert!(otp.active.is_none());
        assert!(!otp.follow(None, end + SHOW.duration));
        assert!(otp.leaving.is_none());
    }

    #[test]
    fn copy_and_copied_move_in_sequence_and_the_next_code_starts_fresh() {
        let mut threads = page(0, 1);
        threads[0].otp = Some("123456".into());
        let mut otp = Otp::default();
        let start = Instant::now();
        otp.follow(Some(&threads[0]), start);
        let card = otp.active.as_mut().unwrap();
        card.copied = Some(start);
        crate::motion::with_reduced_motion(false, || {
            assert_eq!(card.label(start), (false, 1., 1., true));
            assert_eq!(card.label(start + TRANSITION_FAST.duration), (true, 0., 0.6, true));
            let (ok, alpha, scale, _) = card.label(start + Duration::from_millis(162));
            assert!(ok && alpha > 0. && alpha < 1. && scale > 0.6 && scale < 1.);
        });
        crate::motion::with_reduced_motion(true, || {
            assert_eq!(card.label(start + TRANSITION_FAST.duration), (true, 0., 1., true));
        });
        threads[0].otp = Some("654321".into());
        otp.follow(Some(&threads[0]), start + COPIED);
        assert_eq!(otp.active.as_ref().unwrap().label(start + COPIED), (false, 1., 1., false));
    }
}
