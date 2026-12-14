//! The decision model in the mail window, as the app shows it: the inbox's 待回复 and 分类
//! filters (TriageChips.tsx), the 待回复 badge on rows and in the reader (`ReplyBadge`), the
//! reader's tag with its menu to correct the filing (`TriageTag`), the 分类 submenu of a
//! conversation's menu (MessageList.tsx `ThreadMenuItems`), and the store's `triageFilter`,
//! `setTriageFilter`, `fileThreads` and `setDecisionConfig` (src/store/useWaftmailStore.ts).
//! The rules of when each is offered are `src/lib/triage.ts`'s.
//!
//! The settings page of the decision model is `settings/decision.rs`; the mail core's side is
//! `waftmail_core::decision_model` (the desktop's `decision.rs`, compiled whole).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use gpui::{
    canvas, div, point, prelude::*, px, Animation, AnimationExt, AnyElement, Bounds, Context, FontWeight, MouseButton,
    Pixels, Rgba, SharedString, Window,
};
use waftmail_core::decision_model::{DecisionConfig, DecisionStatus, TriageChange, TriageCounts, DECISION_BACKFILL, DECISION_STATUS};
use waftmail_core::MailEvent;

pub(crate) mod demo;

use super::menu::{Entry, Item, MenuState, MenuStyle};
use super::toast::ToastKind;
use super::{MenuAction, WaftApp};
use crate::motion::{Spring, EASE_APPLE, SPRING_TACTILE};
use crate::theme::Theme;
use crate::widgets::icon;

/// `TRIAGE_CATEGORIES`: the ids the database stores and the Chinese source text of their names.
pub const CATEGORIES: [(&str, &str); 7] = [
    ("people", "往来邮件"),
    ("notification", "通知"),
    ("newsletter", "订阅"),
    ("receipt", "账单与订单"),
    ("verification", "验证码"),
    ("promotion", "推广"),
    ("other", "其他"),
];

/// `triageCategoryLabel`.
pub fn category_label(id: &str) -> Option<&'static str> {
    CATEGORIES.iter().find(|(c, _)| *c == id).map(|(_, label)| *label)
}

/// `isLocalService`: a service on this computer needs no key (`localhost`, `::1`, `127.x.x.x`).
pub fn is_local_service(base_url: &str) -> bool {
    let trimmed = base_url.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else { return false };
    if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let authority = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let host = match authority.strip_prefix('[') {
        Some(v6) => match v6.split_once(']') {
            Some((h, _)) => h,
            None => return false,
        },
        None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
    }
    .to_ascii_lowercase();
    if host == "localhost" || host == "::1" {
        return true;
    }
    let parts: Vec<&str> = host.split('.').collect();
    parts.len() == 4
        && parts[0] == "127"
        && parts[1..].iter().all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()))
}

/// `DecisionGap`: what a configuration still lacks before the service can be asked anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    Address,
    Model,
    Key,
}

/// `decisionGap`; `model` is `None` where the configuration has no model to check.
pub fn decision_gap(base_url: &str, model: Option<&str>, has_api_key: bool) -> Option<Gap> {
    if base_url.trim().is_empty() {
        return Some(Gap::Address);
    }
    if model.is_some_and(|m| m.trim().is_empty()) {
        return Some(Gap::Model);
    }
    if !has_api_key && !is_local_service(base_url) {
        return Some(Gap::Key);
    }
    None
}

/// `decisionReady`: turned on and set up far enough to be asked anything.
pub fn decision_ready(config: Option<&DecisionConfig>) -> bool {
    config.is_some_and(|c| c.enabled && decision_gap(&c.base_url, Some(&c.model), c.has_api_key).is_none())
}

/// `triageFiltersOffered`: (待回复, 分类) with this configuration in this folder.
pub fn filters_offered(config: Option<&DecisionConfig>, folder_role: &str) -> (bool, bool) {
    let usable = decision_ready(config) && folder_role == "inbox";
    (usable && config.is_some_and(|c| c.reply), usable && config.is_some_and(|c| c.categories))
}

/// `effectiveTriageFilter`: the filter sent with a list request — the chosen one while the
/// inbox offers it, otherwise none.
pub fn effective_filter(config: Option<&DecisionConfig>, folder_role: &str, chosen: Option<&str>) -> Option<String> {
    let chosen = chosen?;
    let (reply, categories) = filters_offered(config, folder_role);
    if chosen == "reply" {
        return reply.then(|| "reply".to_owned());
    }
    (categories && category_label(chosen).is_some()).then(|| chosen.to_owned())
}

/// What the menus and the chips ask of the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TriageAction {
    /// `setTriageFilter`: 待回复, a category, or none.
    Filter(Option<String>),
    /// `fileThreads`: these conversations filed under a category, or (un)marked 待回复.
    File { ids: Vec<String>, category: Option<String>, needs_reply: Option<bool> },
}

/// Which trigger a triage drop-down belongs to.
pub(crate) const CHIP_MENU: &str = "triage-chip";
pub(crate) const TAG_MENU: &str = "triage-tag";

/// The badge drawn for one place (a row or the reader), and what it last showed.
#[derive(Clone, Copy)]
struct BadgeSeen {
    on: bool,
    /// When it last changed, and a number for the change (the animation's id).
    changed: Option<(Instant, u64)>,
}

#[derive(Default)]
pub(crate) struct TriageState {
    /// `decisionConfig`, as read at start and saved since.
    pub config: Option<DecisionConfig>,
    /// `triageFilter`: what was chosen, kept while another folder is shown.
    pub chosen: Option<String>,
    /// The counts the 分类 drop-down shows, read as it opened.
    pub counts: Option<TriageCounts>,
    /// Where the 分类 chip and the reader's tag were drawn (the drop-downs open below them).
    pub chip_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub tag_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// How the background pass is going (`getDecisionStatus`, then `decision-status`).
    pub status: Option<DecisionStatus>,
    /// Whether 补分拣 runs (`decisionBackfill()`, then `decision-backfill`), and how many
    /// times that changed (`backfillVersion`).
    pub backfilling: bool,
    pub backfill_version: u64,
    badges: RefCell<HashMap<String, BadgeSeen>>,
    /// The category the reader's tag showed last, and when it changed.
    tag_category: RefCell<HashMap<String, (Option<String>, Option<(Instant, u64)>)>>,
    changes: Cell<u64>,
    _events: Option<gpui::Task<()>>,
}

impl WaftApp {
    /// At start: `decisionConfig` read (as `bootstrap` reads it), and the decision model's and
    /// the to-dos' events followed.
    pub(super) fn start_triage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else { return };
        self.triage.config = core.decision_config().ok();
        self.triage.status = Some(core.decision_status());
        self.triage.backfilling = core.decision_backfill(None).unwrap_or(false);
        // What is still being written as the app quits (a filing, a to-do) is waited for, and
        // a to-do ticked within its 280 ms is saved done (app/saves.rs, app/todos.rs).
        super::saves::install(cx);
        cx.on_app_quit(|app, _| {
            app.finish_todo_at_quit();
            async {}
        })
        .detach();
        let mut events = core.events();
        self.triage._events = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update_in(cx, |app, window, cx| app.on_triage_event(event, window, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn on_triage_event(&mut self, event: MailEvent, _window: &mut Window, cx: &mut Context<Self>) {
        match event {
            MailEvent::Other { name, payload } if name == DECISION_STATUS => {
                let Ok(status) = serde_json::from_value::<StatusPayload>(payload) else { return };
                let status = status.into_status();
                if !status.working {
                    self.decision_retry_done();
                }
                self.triage.status = Some(status);
                self.decision_status_changed(cx);
                cx.notify();
            }
            MailEvent::Other { name, payload } if name == DECISION_BACKFILL => {
                self.triage.backfill_version += 1;
                self.triage.backfilling = payload.as_bool().unwrap_or(false);
                self.decision_backfill_changed();
                cx.notify();
            }
            MailEvent::Other { name, .. } if name == waftmail_core::todo_list::TODOS_CHANGED => self.reload_todos(cx),
            MailEvent::DataChanged(change) => {
                if self.folder == "todos" {
                    self.todos_data_changed(change.as_ref(), cx);
                }
            }
            _ => {}
        }
    }

    /// `triageFiltersOffered` for the folder shown.
    pub(super) fn triage_offered(&self) -> (bool, bool) {
        filters_offered(self.triage.config.as_ref(), self.folder)
    }

    /// `effectiveTriageFilter` for the folder shown: what the list asks for.
    pub(super) fn effective_triage(&self) -> Option<String> {
        effective_filter(self.triage.config.as_ref(), self.folder, self.triage.chosen.as_deref())
    }

    /// `filtersActive`: 未读, 有附件 or a decision-model filter narrows the list.
    pub(super) fn filters_active(&self) -> bool {
        self.list.only_unread || self.list.has_attachment || self.effective_triage().is_some()
    }

    /// `clearFilters`: 全部 and 清除筛选.
    pub(super) fn clear_filters(&mut self, cx: &mut Context<Self>) {
        let triage = self.effective_triage().is_some();
        if triage {
            self.triage.chosen = None;
        }
        if self.list.only_unread || self.list.has_attachment {
            self.set_filters(false, false, cx);
        } else if triage {
            self.list.new_scope(true);
            self.refresh_threads(None, cx);
            cx.notify();
        }
    }

    /// `setTriageFilter`: the list read again from its first page under the new filter.
    pub(super) fn set_triage_filter(&mut self, filter: Option<String>, cx: &mut Context<Self>) {
        if filter == self.triage.chosen {
            return;
        }
        self.triage.chosen = filter;
        self.list.new_scope(true);
        self.refresh_threads(None, cx);
        cx.notify();
    }

    /// `setDecisionConfig`: kept, and turning the decision model (or a filter's feature) off
    /// lifts that filter at once.
    pub(crate) fn set_decision_config(&mut self, config: DecisionConfig, cx: &mut Context<Self>) {
        let before = self.effective_triage();
        self.triage.config = Some(config);
        if self.effective_triage() != before {
            self.list.new_scope(false);
            self.refresh_threads(None, cx);
        }
        cx.notify();
    }

    pub(super) fn run_triage_action(&mut self, action: TriageAction, cx: &mut Context<Self>) {
        match action {
            TriageAction::Filter(filter) => self.set_triage_filter(filter, cx),
            TriageAction::File { ids, category, needs_reply } => self.file_threads(ids, category, needs_reply, cx),
        }
    }

    /// `fileThreads`: shown at once, saved, then the list read again (under a filter the
    /// conversation may now belong elsewhere).
    pub(super) fn file_threads(&mut self, ids: Vec<String>, category: Option<String>, needs_reply: Option<bool>, cx: &mut Context<Self>) {
        if ids.is_empty() {
            return;
        }
        self.mailbox.file_triage(&ids, category.as_deref(), needs_reply);
        self.list.touch();
        cx.notify();
        let Some(core) = self.mailbox.core.clone() else {
            self.refresh_threads(None, cx);
            return;
        };
        let change = TriageChange { thread_ids: ids, category, needs_reply };
        let task = cx.background_spawn(super::saves::guarded(async move { core.set_thread_triage(change).map_err(|e| e.message().to_owned()) }));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                if let Err(e) = result {
                    let text = app.lang.diagnostic(&e);
                    app.toast(ToastKind::Error, text, None, cx);
                }
                app.refresh_threads(None, cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// The 分类 drop-down's numbers (`getTriageCounts`), read as it opens: from the database,
    /// or counted over the sample conversations.
    fn read_triage_counts(&mut self, cx: &mut Context<Self>) {
        let account = self.sidebar.active_account.clone();
        match self.mailbox.core.clone() {
            Some(core) => {
                let task = cx.background_spawn(async move { core.triage_counts(account.as_deref()) });
                cx.spawn(async move |this, cx| {
                    let counts = task.await.ok();
                    let _ = this.update(cx, |app, cx| {
                        app.triage.counts = counts;
                        cx.notify();
                    });
                })
                .detach();
            }
            None => {
                let mut counts = TriageCounts::default();
                for t in self.mailbox.sample.iter().filter(|t| t.folder == "inbox" && account.as_ref().is_none_or(|a| &t.account_id == a)) {
                    if t.needs_reply {
                        counts.reply += 1;
                    }
                    if let Some(c) = &t.triage_category {
                        *counts.categories.entry(c.clone()).or_default() += 1;
                    }
                }
                self.triage.counts = Some(counts);
            }
        }
    }

    // ------------------------------------------------------------------ the chips

    /// TriageChips: 待回复 and 分类▾ after the built-in filters, while the inbox offers them.
    pub(super) fn triage_chips(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = self.theme();
        let lang = self.lang;
        let (reply, categories) = self.triage_offered();
        let active = self.effective_triage();
        let mut chips = Vec::new();
        let chip = |id: &'static str, on: bool| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .min_h(px(24.))
                .pl(px(10.))
                .rounded(px(9999.))
                .whitespace_nowrap()
                .text_size(px(11.))
                .line_height(px(16.5))
                .font_weight(FontWeight::MEDIUM)
                .when(on, |d| d.bg(t.accent_soft).text_color(t.accent_text))
                .when(!on, |d| d.text_color(t.ink_3).hover(|s| s.bg(t.wash).text_color(t.ink_2)))
        };
        if reply {
            let on = active.as_deref() == Some("reply");
            chips.push(
                chip("chip-reply", on)
                    .pr(px(10.))
                    .child(lang.t("待回复"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.set_triage_filter(if on { None } else { Some("reply".into()) }, cx)
                    }))
                    .into_any_element(),
            );
        }
        if categories {
            let category = active.filter(|a| a != "reply");
            let label = category.as_deref().and_then(category_label).map_or_else(|| lang.t("分类"), |l| lang.t(l));
            let on = category.is_some();
            let color = if on { t.accent_text } else { t.ink_3 };
            let bounds = self.triage.chip_bounds.clone();
            chips.push(
                chip("chip-category", on)
                    .relative()
                    .pr(px(6.))
                    .gap(px(2.))
                    .child(label)
                    .child(icon("chevron-down", 12., Theme::alpha(color, 0.7)))
                    .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|app, _, window, cx| app.open_category_menu(window, cx)))
                    .into_any_element(),
            );
        }
        chips
    }

    /// 待回复 and 分类▾ with the gaps before them, for 全部已读's room beside the chips.
    pub(super) fn triage_chips_width(&self, words: &dyn Fn(&str) -> f32) -> f32 {
        let (reply, categories) = self.triage_offered();
        let lang = self.lang;
        let mut width = 0.;
        if reply {
            width += 6. + 20. + words(&lang.t("待回复"));
        }
        if categories {
            let chosen = self.effective_triage().filter(|a| a != "reply");
            let label = chosen.as_deref().and_then(category_label).map_or_else(|| lang.t("分类"), |l| lang.t(l));
            // `pl-2.5 pr-1.5 gap-0.5` and the 12px chevron.
            width += 6. + 10. + words(&label) + 2. + 12. + 6.;
        }
        width
    }

    /// The 分类 chip's drop-down: the categories with a tick on the one chosen and the counts
    /// read as it opens.
    pub(super) fn open_category_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.theme();
        let lang = self.lang;
        self.read_triage_counts(cx);
        let category = self.effective_triage().filter(|a| a != "reply");
        let entries = CATEGORIES
            .iter()
            .map(|(id, label)| {
                let chosen = category.as_deref() == Some(*id);
                Entry::Item(Item {
                    icon: Some(("check", if chosen { t.ink } else { TRANSPARENT })),
                    label: lang.t(label),
                    hint: None,
                    danger: false,
                    action: MenuAction::Triage(TriageAction::Filter(if chosen { None } else { Some((*id).to_owned()) })),
                    submenu: None,
                })
            })
            .collect();
        let anchor = self.triage.chip_bounds.get();
        self.open_dropdown(CHIP_MENU, anchor, entries, window, cx);
    }

    /// The reader tag's menu: 待回复 as a checkbox and the categories, the filing ticked.
    pub(super) fn open_tag_menu(&mut self, thread_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.theme();
        let lang = self.lang;
        let Some(th) = self.mailbox.thread(&thread_id) else { return };
        let (reply, categories) = self.triage_offered();
        let (needs_reply, category) = (th.needs_reply, th.triage_category.clone());
        let mut entries = Vec::new();
        if reply {
            entries.push(Entry::Item(Item {
                icon: Some(("check", if needs_reply { t.ink } else { TRANSPARENT })),
                label: lang.t("待回复"),
                hint: None,
                danger: false,
                action: MenuAction::Triage(TriageAction::File { ids: vec![thread_id.clone()], category: None, needs_reply: Some(!needs_reply) }),
                submenu: None,
            }));
        }
        if reply && categories {
            entries.push(Entry::Separator);
        }
        if categories {
            for (id, label) in CATEGORIES {
                let chosen = category.as_deref() == Some(id);
                // Choosing the category it has changes nothing (`if (item.id !== category)`).
                let action = if chosen {
                    MenuAction::Triage(TriageAction::File { ids: Vec::new(), category: None, needs_reply: None })
                } else {
                    MenuAction::Triage(TriageAction::File { ids: vec![thread_id.clone()], category: Some(id.to_owned()), needs_reply: None })
                };
                entries.push(Entry::Item(Item {
                    icon: Some(("check", if chosen { t.ink } else { TRANSPARENT })),
                    label: lang.t(label),
                    hint: None,
                    danger: false,
                    action,
                    submenu: None,
                }));
            }
        }
        let anchor = self.triage.tag_bounds.get();
        self.open_dropdown(TAG_MENU, anchor, entries, window, cx);
    }

    /// A Radix drop-down (`align="start" sideOffset={6}`) below `anchor`.
    fn open_dropdown(&mut self, trigger: &'static str, anchor: Bounds<Pixels>, entries: Vec<Entry>, window: &mut Window, cx: &mut Context<Self>) {
        let origin = point(anchor.origin.x, anchor.origin.y + anchor.size.height);
        let mut menu = MenuState::new(origin, false, entries, cx);
        menu.style = MenuStyle::Dropdown;
        menu.trigger = Some(trigger);
        menu.width = super::menu::dropdown_width(&menu.entries, window);
        window.focus(&menu.focus, cx);
        self.menu = Some(menu);
        cx.notify();
    }

    /// The 分类 submenu of a conversation's menu (`filing`): 待回复 ticked when every
    /// conversation needs a reply, then the categories, the one they share ticked.
    pub(super) fn triage_submenu(&self, ids: &[String]) -> Option<Entry> {
        let t = self.theme();
        let lang = self.lang;
        let (reply, categories) = self.triage_offered();
        if !reply && !categories {
            return None;
        }
        let members: Vec<_> = ids.iter().filter_map(|id| self.mailbox.thread(id)).collect();
        let all_need_reply = !members.is_empty() && members.iter().all(|m| m.needs_reply);
        let first = members.first().and_then(|m| m.triage_category.clone());
        let same = members.iter().all(|m| m.triage_category == first).then_some(first).flatten();
        let mut sub = Vec::new();
        if reply {
            sub.push(Entry::Item(Item {
                icon: Some(("check", if all_need_reply { t.ink } else { TRANSPARENT })),
                label: lang.t("待回复"),
                hint: None,
                danger: false,
                action: MenuAction::Triage(TriageAction::File { ids: ids.to_vec(), category: None, needs_reply: Some(!all_need_reply) }),
                submenu: None,
            }));
        }
        if reply && categories {
            sub.push(Entry::Separator);
        }
        if categories {
            for (id, label) in CATEGORIES {
                sub.push(Entry::Item(Item {
                    icon: Some(("check", if same.as_deref() == Some(id) { t.ink } else { TRANSPARENT })),
                    label: lang.t(label),
                    hint: None,
                    danger: false,
                    action: MenuAction::Triage(TriageAction::File { ids: ids.to_vec(), category: Some(id.to_owned()), needs_reply: None }),
                    submenu: None,
                }));
            }
        }
        Some(Entry::Item(Item {
            icon: Some(("tags", t.ink_2)),
            label: lang.t("分类"),
            hint: None,
            danger: false,
            action: MenuAction::Pending("triage"),
            submenu: Some(sub),
        }))
    }

    // ------------------------------------------------------------------ the badge and the tag

    /// `replyBadges`: the rows show 待回复 while the inbox offers the filter.
    pub(super) fn reply_badges(&self) -> bool {
        self.triage_offered().0
    }

    /// The 待回复 badge for `key` (a row, or the reader), shown or not: `AnimatePresence
    /// initial={false}` — no animation the first time a place is drawn; afterwards it springs
    /// in (opacity 0 → 1, scale 0.8 → 1, `SPRING_TACTILE`) and fades out in 0.12 s.
    pub(super) fn reply_badge(&self, key: &str, on: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = Instant::now();
        let seen = {
            let mut badges = self.triage.badges.borrow_mut();
            let entry = badges.entry(key.to_owned()).or_insert(BadgeSeen { on, changed: None });
            if entry.on != on {
                let n = self.triage.changes.get() + 1;
                self.triage.changes.set(n);
                *entry = BadgeSeen { on, changed: Some((now, n)) };
                if !on {
                    // Drawn again once the badge has gone (not before: a timer can go off
                    // early on Windows, and the badge is dropped only once `BADGE_EXIT` has
                    // passed).
                    let due = now + BADGE_EXIT + Duration::from_millis(16);
                    cx.spawn(async move |this, cx| {
                        crate::deadline::until(cx.background_executor(), due).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })
                    .detach();
                }
            }
            *entry
        };
        let t = self.theme();
        let label = self.lang.t("待回复");
        match seen.changed {
            None if !on => None,
            None => Some(badge(t, label, 1.).into_any_element()),
            Some((at, _)) if !on && now.duration_since(at) >= BADGE_EXIT => None,
            Some((_, n)) => {
                let animation = if on {
                    Animation::new(BADGE_SPRING_TIME).with_easing(|d| spring_at(d * BADGE_SPRING_TIME.as_secs_f32()))
                } else {
                    Animation::new(BADGE_EXIT).with_easing(|d| 1. - EASE_APPLE.at(d))
                };
                Some(
                    scaled_badge(t, label.clone(), 1.)
                        .with_animation(SharedString::from(format!("reply-badge-{key}-{n}")), animation, move |_, v| {
                            // From 0.8 at no opacity to 1 at full; under Reduce Motion the scale
                            // jumps (framer's positional keys) and the opacity still moves.
                            let scale = if crate::motion::reduced_motion() { if on { 1. } else { 0.8 } } else { 0.8 + 0.2 * v };
                            scaled_badge(t, label.clone(), scale).opacity(v.clamp(0., 1.))
                        })
                        .into_any_element(),
                )
            }
        }
    }

    /// TriageTag: in the reader next to the subject, how the conversation was filed, with the
    /// menu to correct it. Absent while the decision model is off, outside the inbox, or before
    /// it looked at the conversation.
    pub(super) fn triage_tag(&self, thread_id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let th = self.mailbox.thread(thread_id)?;
        let (reply, categories) = self.triage_offered();
        let label = th.triage_category.as_deref().and_then(category_label);
        let show_reply = reply && th.needs_reply;
        let show_category = categories && label.is_some();
        let t = self.theme();
        let lang = self.lang;
        let badge_key = format!("reader:{thread_id}");
        let badge = self.reply_badge(&badge_key, show_reply, cx);
        // Nothing to show: no tag at all, at once (`return null`).
        if !show_reply && !show_category {
            return None;
        }
        let open = self.menu.as_ref().is_some_and(|m| m.trigger == Some(TAG_MENU));
        // The category's text slides in when it changes (`AnimatePresence mode="wait"`).
        let category_text = show_category.then(|| {
            let category = th.triage_category.clone();
            let changed = {
                let mut seen = self.triage.tag_category.borrow_mut();
                let entry = seen.entry(thread_id.to_owned()).or_insert((category.clone(), None));
                if entry.0 != category {
                    let n = self.triage.changes.get() + 1;
                    self.triage.changes.set(n);
                    *entry = (category.clone(), Some((Instant::now(), n)));
                }
                entry.1
            };
            let text = lang.t(label.unwrap_or_default());
            let pill = |text: String| {
                div()
                    .rounded(px(9999.))
                    .px(px(8.))
                    .py(px(2.))
                    .bg(t.wash)
                    // `group-hover/tag:bg-transparent`; while the menu is open (Radix's modal menu
                    // takes the pointer from the page) the pill keeps its wash over the button's.
                    .when(!open, |d| d.group_hover("triage-tag", |s| s.bg(gpui::transparent_black())))
                    .child(text)
            };
            match changed {
                Some((_, n)) => pill(text.clone())
                    .with_animation(
                        SharedString::from(format!("tag-category-{n}")),
                        Animation::new(Duration::from_millis(120)).with_easing(|d| EASE_APPLE.at(d)),
                        // `y` jumps under Reduce Motion; the opacity still fades in.
                        move |el, d| el.opacity(d).relative().top(px(if crate::motion::reduced_motion() { 0. } else { 3. * (1. - d) })),
                    )
                    .into_any_element(),
                None => pill(text).into_any_element(),
            }
        });
        let bounds = self.triage.tag_bounds.clone();
        let id = thread_id.to_owned();
        Some(
            div()
                .id("triage-tag")
                .group("triage-tag")
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .rounded(px(9999.))
                .py(px(2.))
                .pl(px(2.))
                .pr(px(6.))
                .text_size(px(10.5))
                .line_height(px(15.75))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink_2)
                .when(open, |d| d.bg(t.wash))
                .hover(|s| s.bg(t.wash))
                .children(badge)
                .children(category_text)
                .child(
                    icon("chevron-down", 12., t.ink_3)
                        .with_transformation(gpui::Transformation::rotate(gpui::radians(if open { std::f32::consts::PI } else { 0. }))),
                )
                .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |app, _, window, cx| app.open_tag_menu(id.clone(), window, cx)))
                .into_any_element(),
        )
    }
}

/// An invisible tick: the item keeps its room for one (`opacity-0`).
pub(crate) const TRANSPARENT: Rgba = Rgba { r: 0., g: 0., b: 0., a: 0. };

const BADGE_EXIT: Duration = Duration::from_millis(120);
/// Long enough for `SPRING_TACTILE` from 0 to 1 to come to rest.
const BADGE_SPRING_TIME: Duration = Duration::from_millis(500);

/// `SPRING_TACTILE` from 0 to 1, `secs` after it set off. It drives an opacity too, so it
/// keeps moving under Reduce Motion (the scale it drives jumps then).
fn spring_at(secs: f32) -> f32 {
    let start = Instant::now();
    let mut spring = Spring::at_rest(SPRING_TACTILE, 0.).fading();
    spring.retarget(1., start);
    spring.sample(start + Duration::from_secs_f32(secs.max(0.))).0
}

/// `ReplyBadge`: `inline-flex h-4 rounded-full bg-accent-soft px-1.5 text-[10px] font-semibold
/// leading-none text-accent-text`.
fn badge(t: &Theme, label: String, scale: f32) -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(16. * scale))
        .px(px(6. * scale))
        .rounded(px(9999.))
        .bg(t.accent_soft)
        .text_size(px(10. * scale))
        .line_height(px(10. * scale))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.accent_text)
        .whitespace_nowrap()
        .child(label)
}

/// The badge drawn at `scale` about its centre while it keeps its full size in the line (a CSS
/// transform does not move what is around it): an invisible full-size copy holds the room.
fn scaled_badge(t: &'static Theme, label: String, scale: f32) -> gpui::Div {
    div()
        .relative()
        .flex_none()
        .child(badge(t, label.clone(), 1.).opacity(0.))
        .child(div().absolute().inset_0().flex().items_center().justify_center().child(badge(t, label, scale)))
}

/// `decision-status` as it comes from the mail core (`DecisionStatus`, camelCase).
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusPayload {
    working: bool,
    error: Option<String>,
    detail: Option<String>,
    failed_at: Option<i64>,
    checked_at: Option<i64>,
    #[serde(default)]
    decided: usize,
}

impl StatusPayload {
    fn into_status(self) -> DecisionStatus {
        DecisionStatus {
            working: self.working,
            error: self.error,
            detail: self.detail,
            failed_at: self.failed_at,
            checked_at: self.checked_at,
            decided: self.decided,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(enabled: bool, base: &str, key: bool) -> DecisionConfig {
        DecisionConfig {
            enabled,
            provider: "custom".into(),
            base_url: base.into(),
            model: "m".into(),
            protocol: "chat".into(),
            reply: true,
            categories: true,
            send_check: true,
            phishing: true,
            has_api_key: key,
        }
    }

    #[test]
    fn a_local_service_needs_no_key() {
        assert!(is_local_service("http://localhost:11434/v1"));
        assert!(is_local_service("http://127.0.0.1:8080"));
        assert!(is_local_service("http://[::1]:8080/v1"));
        assert!(!is_local_service("https://api.example.com/v1"));
        assert!(!is_local_service("http://127.0.0.1.example.com"));
        assert!(!is_local_service("not a url"));
        assert_eq!(decision_gap("", Some("m"), false), Some(Gap::Address));
        assert_eq!(decision_gap("https://a.example", Some(" "), true), Some(Gap::Model));
        assert_eq!(decision_gap("https://a.example", Some("m"), false), Some(Gap::Key));
        assert_eq!(decision_gap("http://localhost:1/v1", Some("m"), false), None);
    }

    #[test]
    fn filters_are_offered_only_in_the_inbox_of_a_ready_model() {
        let ready = config(true, "https://a.example/v1", true);
        assert_eq!(filters_offered(Some(&ready), "inbox"), (true, true));
        assert_eq!(filters_offered(Some(&ready), "archive"), (false, false));
        assert_eq!(filters_offered(Some(&config(false, "https://a.example/v1", true)), "inbox"), (false, false));
        assert_eq!(filters_offered(Some(&config(true, "https://a.example/v1", false)), "inbox"), (false, false));
        assert_eq!(filters_offered(None, "inbox"), (false, false));
        let only_reply = DecisionConfig { categories: false, ..ready.clone() };
        assert_eq!(filters_offered(Some(&only_reply), "inbox"), (true, false));
        // A filter left from before never hides mail where it is not offered.
        assert_eq!(effective_filter(Some(&ready), "inbox", Some("reply")).as_deref(), Some("reply"));
        assert_eq!(effective_filter(Some(&ready), "inbox", Some("receipt")).as_deref(), Some("receipt"));
        assert_eq!(effective_filter(Some(&ready), "inbox", Some("nonsense")), None);
        assert_eq!(effective_filter(Some(&ready), "sent", Some("reply")), None);
        assert_eq!(effective_filter(Some(&only_reply), "inbox", Some("receipt")), None);
        assert_eq!(effective_filter(None, "inbox", Some("reply")), None);
    }

    #[test]
    fn the_categories_are_the_databases() {
        let ids: Vec<&str> = CATEGORIES.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, waftmail_core::decision_model::TRIAGE_CATEGORIES.to_vec());
        assert_eq!(category_label("receipt"), Some("账单与订单"));
        assert_eq!(category_label("x"), None);
    }

    #[test]
    fn the_badges_spring_comes_to_rest() {
        assert!(spring_at(0.) < 0.01);
        assert!((spring_at(BADGE_SPRING_TIME.as_secs_f32()) - 1.).abs() < 0.01);
    }
}
