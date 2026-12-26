//! 决策模型 (DecisionSettings.tsx), the second pane of AI 与安全, and 待办提取
//! (AiTodoSettings.tsx), a feature page of AI 模型 — what they do; how they are drawn is
//! `view/decision_page.rs`.
//!
//! 决策模型 works as in the app: the four services (a service tried and left keeps what was
//! typed for it during the visit), 接口类型 for 自定义, the address and model saved when the
//! field is left or Return is pressed and they differ from what is stored, the key tested when
//! pasted, on Return, or when the field is left with a key not yet tried — and saved if the
//! service answers (仍然保存 keeps one that failed), 清除密钥, 测试连接, the four feature
//! switches, 补分拣 (start, stop, 正在停止… until the pass says it ended), the status line
//! (正在分拣新邮件… only once a pass has run 400 ms) and the failure banner with 重试. Saves
//! go one after another, each with what the page shows. The configuration the window uses
//! (`decisionConfig`, the inbox's filters) is `app/triage.rs`'s.
//!
//! 待办提取: 自动提取待办事项 and 待办扫描范围 (saved at once with the app's settings), the
//! rules (saved 400 ms after typing stops, or when the field is left), the four example rules
//! added or taken out with one click, and 恢复默认 with 撤销.
//!
//! Without the mail database (the sample mailbox) the configuration lives in memory for the
//! run, keys too, and 测试连接 answers as a working service would, asking nothing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::TimeZone;
use gpui::{prelude::*, AsyncApp, Context, Entity, Focusable, Subscription, Task, WeakEntity, Window};
use waftmail_core::decision_model::{decision_config_preview, DecisionConfig, SaveDecisionConfigRequest};
use waftmail_core::models::AiTestResult;

mod demo;
mod e2e;

use super::field::{Field, FieldEvent};
use super::values::Change;
use crate::app::toast::ToastKind;
use crate::app::triage::{decision_gap, is_local_service, Gap};
use crate::app::{MenuAction, WaftApp};
use crate::i18n::Lang;

/// `DECISION_SERVICES`: id, name (source text; Jev's is a name), note, model, interface.
pub const SERVICES: [(&str, &str, &str, &str, &str); 4] = [
    ("jev", "Jev", "TypeSafe 决策模型", "jev-latest", "systemone"),
    ("aliyun", "阿里云百炼", "决策模型", "decision-model", "systemone"),
    ("tencent", "腾讯云", "混元对话模型代答", "hy4-flash", "chat"),
    ("custom", "自定义", "其他服务或小模型", "", "chat"),
];

/// `TODO_RULES_LIMIT`: as much of the rules as is sent to the AI service.
pub const TODO_RULES_LIMIT: usize = 1000;
/// `EXAMPLES`: rules most people want, one click to add or take out again.
pub const TODO_EXAMPLES: [&str; 4] = ["只提取需要我本人去做的事", "忽略营销、订阅和系统通知", "会议邀请也算一项待办", "待办标题不超过 15 个字"];
/// `TODO_SCAN_RANGES`: hours and their labels.
pub const TODO_SCAN_RANGES: [(u32, &str); 3] = [(24, "近 24 小时"), (48, "近 48 小时"), (168, "近 7 天")];

/// `decisionService`: the service of this id, Jev for an unknown one.
pub fn service(id: &str) -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    SERVICES.iter().copied().find(|s| s.0 == id).unwrap_or(SERVICES[0])
}

/// `aliyunHost`: the workspace's host from a stored address, if it is one of Alibaba Cloud's.
pub fn aliyun_host(base_url: &str) -> String {
    let rest = base_url.trim().split_once("://").map_or("", |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = host.rsplit_once(':').map_or(host, |(h, _)| h).to_ascii_lowercase();
    if host.ends_with(".maas.aliyuncs.com") { host } else { String::new() }
}

/// `DecisionDraft`: what the page edits; the address is what the user typed, not the endpoint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub enabled: bool,
    pub provider: String,
    pub address: String,
    pub model: String,
    pub protocol: String,
    pub reply: bool,
    pub categories: bool,
    pub send_check: bool,
    pub phishing: bool,
}

/// `decisionDraftOf`.
pub fn draft_of(config: Option<&DecisionConfig>) -> Draft {
    let s = service(config.map_or("jev", |c| c.provider.as_str()));
    let base = config.map_or("", |c| c.base_url.as_str());
    let model = config.map(|c| c.model.trim()).filter(|m| !m.is_empty()).unwrap_or(s.3);
    let protocol = if s.0 == "custom" {
        if config.is_some_and(|c| c.protocol == "systemone") { "systemone" } else { "chat" }
    } else {
        s.4
    };
    Draft {
        enabled: config.is_some_and(|c| c.enabled),
        provider: s.0.to_owned(),
        address: match s.0 {
            "aliyun" => aliyun_host(base),
            "custom" => base.to_owned(),
            _ => String::new(),
        },
        model: model.to_owned(),
        protocol: protocol.to_owned(),
        reply: config.is_none_or(|c| c.reply),
        categories: config.is_none_or(|c| c.categories),
        send_check: config.is_none_or(|c| c.send_check),
        phishing: config.is_none_or(|c| c.phishing),
    }
}

/// `switchDecisionService`: that service's own model and interface, or what was typed for it
/// earlier in this visit.
pub fn switch_service(draft: &Draft, to: &str, remembered: Option<&Draft>) -> Draft {
    let s = service(to);
    Draft {
        provider: s.0.to_owned(),
        address: if matches!(s.0, "aliyun" | "custom") { remembered.map(|r| r.address.clone()).unwrap_or_default() } else { String::new() },
        model: remembered.map(|r| r.model.trim()).filter(|m| !m.is_empty()).unwrap_or(s.3).to_owned(),
        protocol: if s.0 == "custom" {
            if remembered.is_some_and(|r| r.protocol == "systemone") { "systemone" } else { "chat" }.to_owned()
        } else {
            s.4.to_owned()
        },
        ..draft.clone()
    }
}

/// `requestOf`.
pub fn request_of(draft: &Draft, api_key: Option<String>) -> SaveDecisionConfigRequest {
    SaveDecisionConfigRequest {
        enabled: draft.enabled,
        provider: draft.provider.clone(),
        base_url: draft.address.trim().to_owned(),
        model: draft.model.trim().to_owned(),
        protocol: draft.protocol.clone(),
        reply: draft.reply,
        categories: draft.categories,
        send_check: draft.send_check,
        phishing: draft.phishing,
        api_key,
    }
}

/// `clock(at)`: `toLocaleTimeString(language, { hour: "2-digit", minute: "2-digit" })`, as
/// WebKit writes it on macOS (the system's `jsc`): Traditional Chinese with CLDR's day periods.
pub fn clock(ms: i64, lang: Lang) -> String {
    let at = chrono::Local.timestamp_millis_opt(ms).single().unwrap_or_else(chrono::Local::now);
    match lang {
        Lang::En => at.format("%I:%M %p").to_string(),
        Lang::ZhHant => {
            let period = match chrono::Timelike::hour(&at) {
                0..=4 => "凌晨",
                5..=7 => "清晨",
                8..=11 => "上午",
                12 => "中午",
                13..=18 => "下午",
                _ => "晚上",
            };
            format!("{period}{}", at.format("%I:%M"))
        }
        _ => at.format("%H:%M").to_string(),
    }
}

/// A text that swaps with an animation (`AnimatePresence mode="wait"`): what it shows, what
/// it showed before, since when, and a number for the change.
pub struct Swap {
    pub text: String,
    pub prev: Option<String>,
    pub at: Instant,
    pub n: u64,
}

/// Something shown or not (`AnimatePresence`): whether it is, its text (kept while it leaves),
/// when that last changed (none before the first change: `initial={false}`), and a number.
pub struct Seen {
    pub on: bool,
    pub text: String,
    pub at: Option<Instant>,
    pub n: u64,
}

impl Seen {
    /// The state drawn now, updated for `on` (and `text` while it shows).
    pub fn update(cell: &RefCell<Option<Seen>>, on: bool, text: &str, n: impl FnOnce() -> u64) -> (bool, String, Option<(Instant, u64)>) {
        let mut seen = cell.borrow_mut();
        let seen = seen.get_or_insert_with(|| Seen { on, text: text.to_owned(), at: None, n: 0 });
        if seen.on != on {
            seen.on = on;
            seen.at = Some(Instant::now());
            seen.n = n();
        }
        if on {
            seen.text = text.to_owned();
        }
        (seen.on, seen.text.clone(), seen.at.map(|at| (at, seen.n)))
    }
}

impl Swap {
    /// The text drawn now, updated for `text`.
    pub fn update(cell: &RefCell<Option<Swap>>, text: &str, n: impl FnOnce() -> u64) -> (String, Option<String>, Option<(Instant, u64)>) {
        let mut swap = cell.borrow_mut();
        let swap = swap.get_or_insert_with(|| Swap { text: text.to_owned(), prev: None, at: Instant::now(), n: 0 });
        if swap.text != text {
            swap.prev = Some(std::mem::replace(&mut swap.text, text.to_owned()));
            swap.at = Instant::now();
            swap.n = n();
        }
        (swap.text.clone(), swap.prev.clone(), (swap.n > 0).then_some((swap.at, swap.n)))
    }
}

/// The status line's tone (`data-decision-status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    Todo,
    Working,
    Error,
    Ready,
}

/// The decision pane while it is shown.
pub struct DecisionPage {
    pub enabled: bool,
    pub provider: String,
    pub protocol: String,
    pub reply: bool,
    pub categories: bool,
    pub send_check: bool,
    pub phishing: bool,
    pub address: Entity<Field>,
    pub model: Entity<Field>,
    pub key: Entity<Field>,
    /// What was typed for each service tried during this visit.
    remembered: HashMap<String, Draft>,
    /// Saves not yet answered (`saving`).
    pub saving: usize,
    pub testing: bool,
    pub test_result: Option<AiTestResult>,
    test_version: u64,
    last_tested_key: String,
    pub stopping: bool,
    pub retrying: bool,
    /// A pass has run 400 ms (`showWorking`).
    pub show_working: bool,
    working_timer: Option<Task<()>>,
    /// The status line's text as drawn last (`AnimatePresence mode="wait"`).
    pub status_seen: RefCell<Option<Swap>>,
    /// The failure banner as drawn last.
    pub failure_seen: RefCell<Option<Seen>>,
    _subscriptions: Vec<Subscription>,
}

/// 待办提取 while it is shown.
pub struct TodoRulesPage {
    pub rules: Entity<Field>,
    /// Typed and not saved yet (`pending`).
    pending: Option<String>,
    timer: Option<Task<()>>,
    /// Each example's state as drawn last and a number for each change (its icon swaps).
    pub examples: RefCell<[(bool, u64); 4]>,
    /// The banner and 恢复默认 as drawn last.
    pub banner_seen: RefCell<Option<Seen>>,
    pub restore_seen: RefCell<Option<Seen>>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Default)]
pub struct DecisionSettings {
    pub page: Option<DecisionPage>,
    pub todos: Option<TodoRulesPage>,
    /// The last save queued; each waits for the one before.
    writes: Option<Task<()>>,
    /// The sample mailbox's keys, by service and address.
    sample_keys: HashMap<(String, String), String>,
    pub changes: std::cell::Cell<u64>,
    /// The failure banner's height as last laid out (it opens to it).
    pub banner_height: std::rc::Rc<std::cell::Cell<f32>>,
}

impl DecisionSettings {
    pub fn next_change(&self) -> u64 {
        let n = self.changes.get() + 1;
        self.changes.set(n);
        n
    }
}

/// What a save does to the page once it is saved.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Nothing,
    /// The key field emptied (a key that works, 清除密钥).
    ClearKey,
    /// 仍然保存: the key field emptied and the failed test's box gone.
    ClearKeyAndResult,
}

impl WaftApp {
    /// Made with the AI page; filled in as the pane is shown.
    pub(super) fn mount_decision_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let style = super::view::field_style(self.theme());
        let mut field = |secure: bool| {
            cx.new(|cx| {
                let mut f = Field::new("", false, style, window, cx);
                f.tab_stop = true;
                f.secure = secure;
                f.allow_secret_copy = secure;
                // DecisionSettings' address and model have `spellCheck={false}`.
                f.spellcheck = false;
                f
            })
        };
        let (address, model, key) = (field(false), field(false), field(true));
        let subscriptions = vec![
            cx.subscribe_in(&address, window, |app, _, event: &FieldEvent, window, cx| {
                if matches!(event, FieldEvent::Blurred | FieldEvent::Submitted) {
                    app.commit_decision_text(window, cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&model, window, |app, _, event: &FieldEvent, window, cx| {
                if matches!(event, FieldEvent::Blurred | FieldEvent::Submitted) {
                    app.commit_decision_text(window, cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&key, window, |app, f, event: &FieldEvent, window, cx| {
                let typed = f.read(cx).text().trim().to_owned();
                match event {
                    // The pasted key replaces what was there, and is tried at once.
                    FieldEvent::Pasted => {
                        let pasted = cx.read_from_clipboard().and_then(|c| c.text()).map(|t| t.trim().to_owned()).unwrap_or_default();
                        if !pasted.is_empty() {
                            f.update(cx, |f, cx| f.normalize_edit(&pasted, cx));
                            app.test_decision(Some(pasted), window, cx);
                        }
                    }
                    FieldEvent::Blurred => {
                        let fresh = app.settings.decision.page.as_ref().is_some_and(|p| typed != p.last_tested_key && !p.testing);
                        if !typed.is_empty() && fresh {
                            app.test_decision(Some(typed), window, cx);
                        }
                    }
                    FieldEvent::Submitted if !typed.is_empty() => app.test_decision(None, window, cx),
                    _ => {}
                }
                cx.notify();
            }),
        ];
        self.settings.decision.page = Some(DecisionPage {
            enabled: false,
            provider: "jev".into(),
            protocol: "systemone".into(),
            reply: true,
            categories: true,
            send_check: true,
            phishing: true,
            address,
            model,
            key,
            remembered: HashMap::new(),
            saving: 0,
            testing: false,
            test_result: None,
            test_version: 0,
            last_tested_key: String::new(),
            stopping: false,
            retrying: false,
            show_working: false,
            working_timer: None,
            status_seen: RefCell::new(None),
            failure_seen: RefCell::new(None),
            _subscriptions: subscriptions,
        });
        // 待办提取's rules field.
        let rules_style = super::field::FieldStyle { line_height: 13. * 1.625, ..style };
        let placeholder = self.lang.t("例如：只提取需要我本人去做的事；忽略营销和系统通知；有截止时间的写明日期");
        let saved = self.settings.values.todo_rules.clone();
        let rules = cx.new(|cx| {
            let mut f = Field::new(placeholder, true, rules_style, window, cx);
            f.tab_stop = true;
            f.set_text(&saved, cx);
            f
        });
        let subscription = cx.subscribe(&rules, |app, f, event: &FieldEvent, cx| {
            match event {
                FieldEvent::Changed | FieldEvent::Pasted => {
                    let text = f.read(cx).text().to_owned();
                    let pending = app.settings.decision.todos.as_ref().and_then(|p| p.pending.clone());
                    if pending.as_deref() != Some(text.as_str()) {
                        app.set_todo_rules(text, false, cx);
                    }
                }
                FieldEvent::Blurred => app.flush_todo_rules(cx),
                _ => {}
            }
            cx.notify();
        });
        let examples = {
            let rules = self.settings.values.todo_rules.clone();
            let chosen = rule_lines(&rules);
            let lang = self.lang;
            RefCell::new(std::array::from_fn(|i| (chosen.contains(&lang.t(TODO_EXAMPLES[i])), 0)))
        };
        self.settings.decision.todos = Some(TodoRulesPage {
            rules,
            pending: None,
            timer: None,
            examples,
            banner_seen: RefCell::new(None),
            restore_seen: RefCell::new(None),
            _subscriptions: vec![subscription],
        });
    }

    /// Leaving the AI page: what was typed in the rules is saved (`useEffect(() => flush)`).
    pub(super) fn unmount_decision_page(&mut self, cx: &mut Context<Self>) {
        self.flush_todo_rules(cx);
        self.settings.decision.page = None;
        self.settings.decision.todos = None;
    }

    /// The pane shown (DecisionSettings mounting): the configuration, 补分拣 and the status read
    /// afresh, the draft made from what is stored, nothing typed or tested.
    pub(super) fn enter_decision_pane(&mut self, cx: &mut Context<Self>) {
        if let Some(core) = self.mailbox.core.clone() {
            if let Ok(config) = core.decision_config() {
                self.set_decision_config(config, cx);
            }
            self.triage.backfill_version += 1;
            self.triage.backfilling = core.decision_backfill(None).unwrap_or(false);
            self.triage.status = Some(core.decision_status());
        }
        let draft = draft_of(self.triage.config.as_ref());
        let Some(page) = self.settings.decision.page.as_mut() else { return };
        page.remembered.clear();
        page.saving = 0;
        page.testing = false;
        page.test_result = None;
        page.test_version += 1;
        page.last_tested_key.clear();
        page.stopping = false;
        page.retrying = false;
        page.show_working = false;
        page.working_timer = None;
        *page.status_seen.borrow_mut() = None;
        *page.failure_seen.borrow_mut() = None;
        let key = page.key.clone();
        self.show_draft(&draft, cx);
        key.update(cx, |f, cx| f.set_text("", cx));
        self.decision_status_changed(cx);
        // A pass already running shows at once: it has run long enough.
        if let Some(page) = self.settings.decision.page.as_mut() {
            if self.triage.status.as_ref().is_some_and(|s| s.working) {
                page.show_working = true;
                page.working_timer = None;
            }
        }
        cx.notify();
    }

    /// The draft onto the page: its switches and choices, and its texts into the fields.
    fn show_draft(&mut self, draft: &Draft, cx: &mut Context<Self>) {
        let Some(page) = self.settings.decision.page.as_mut() else { return };
        page.enabled = draft.enabled;
        page.provider = draft.provider.clone();
        page.protocol = draft.protocol.clone();
        page.reply = draft.reply;
        page.categories = draft.categories;
        page.send_check = draft.send_check;
        page.phishing = draft.phishing;
        let (address, model) = (page.address.clone(), page.model.clone());
        if address.read(cx).text() != draft.address {
            address.update(cx, |f, cx| f.set_text(&draft.address, cx));
        }
        if model.read(cx).text() != draft.model {
            model.update(cx, |f, cx| f.set_text(&draft.model, cx));
        }
    }

    /// `latest.current`: what the page shows.
    pub(super) fn decision_draft(&self, cx: &Context<Self>) -> Option<Draft> {
        let page = self.settings.decision.page.as_ref()?;
        Some(Draft {
            enabled: page.enabled,
            provider: page.provider.clone(),
            address: page.address.read(cx).text().to_owned(),
            model: page.model.read(cx).text().to_owned(),
            protocol: page.protocol.clone(),
            reply: page.reply,
            categories: page.categories,
            send_check: page.send_check,
            phishing: page.phishing,
        })
    }

    /// `stored`: the configuration as saved, when it is for the service shown.
    pub(super) fn decision_stored(&self) -> Option<&DecisionConfig> {
        let page = self.settings.decision.page.as_ref()?;
        self.triage.config.as_ref().filter(|c| c.provider == page.provider)
    }

    /// `gap`: what the service shown still lacks.
    pub(super) fn decision_page_gap(&self) -> Option<Gap> {
        let page = self.settings.decision.page.as_ref()?;
        match self.decision_stored() {
            Some(stored) => decision_gap(&stored.base_url, Some(&stored.model), stored.has_api_key),
            None if matches!(page.provider.as_str(), "aliyun" | "custom") => Some(Gap::Address),
            None => Some(Gap::Key),
        }
    }

    /// `local`: 自定义 with an address on this computer needs no key.
    pub(super) fn decision_local(&self, cx: &Context<Self>) -> bool {
        self.settings.decision.page.as_ref().is_some_and(|p| p.provider == "custom" && is_local_service(p.address.read(cx).text()))
    }

    /// The status line: its tone and text (`status`).
    pub(super) fn decision_status_line(&self) -> (Tone, String) {
        let lang = self.lang;
        let Some(page) = self.settings.decision.page.as_ref() else { return (Tone::Quiet, String::new()) };
        let has_key = self.decision_stored().is_some_and(|s| s.has_api_key);
        let runtime = self.triage.status.as_ref();
        if page.saving > 0 {
            return (Tone::Quiet, lang.t("保存中…"));
        }
        if !page.enabled {
            let text = if has_key { "密钥已保存。开启后自动分拣新邮件" } else { "粘贴密钥后会自动测试并保存，修改即生效" };
            return (Tone::Quiet, lang.t(text));
        }
        match self.decision_page_gap() {
            Some(Gap::Address) => return (Tone::Todo, lang.t("还差服务地址，填好后开始工作")),
            Some(Gap::Model) => return (Tone::Todo, lang.t("还差模型名称，填好后开始工作")),
            Some(Gap::Key) => return (Tone::Todo, lang.t("还差 API 密钥，填好后开始工作")),
            None => {}
        }
        if page.show_working || page.retrying {
            return (Tone::Working, lang.t("正在分拣新邮件…"));
        }
        if runtime.is_some_and(|r| r.error.is_some()) {
            return (Tone::Error, lang.t("分拣已暂停"));
        }
        match runtime.and_then(|r| r.checked_at.filter(|_| r.decided > 0).map(|at| (at, r.decided))) {
            Some((at, decided)) => (Tone::Ready, lang.tf("已就绪，{0} 分拣了 {1} 封新邮件", &[&clock(at, lang), &decided.to_string()])),
            None => (Tone::Ready, lang.t("已就绪，新邮件会自动分拣")),
        }
    }

    /// `failure`: why sorting stopped, while the model is on, set up and not being saved.
    pub(super) fn decision_failure(&self) -> Option<String> {
        let page = self.settings.decision.page.as_ref()?;
        if !page.enabled || page.saving > 0 || self.decision_page_gap().is_some() {
            return None;
        }
        self.triage.status.as_ref()?.error.clone()
    }

    // ------------------------------------------------------------------ what the page does

    /// `change(patch)`: a switch or a choice, shown and saved at once.
    pub(super) fn change_decision(&mut self, patch: impl FnOnce(&mut DecisionPage), window: &mut Window, cx: &mut Context<Self>) {
        let gap_key = self.decision_page_gap() == Some(Gap::Key);
        let Some(page) = self.settings.decision.page.as_mut() else { return };
        let was_enabled = page.enabled;
        patch(page);
        let enabling = page.enabled && !was_enabled;
        let key = page.key.clone();
        self.save_decision(None, None, After::Nothing, cx).detach();
        // Turned on without a key: the key field takes the focus.
        if enabling && gap_key {
            let focus = key.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// 接口类型: the test's box goes too.
    pub(super) fn choose_decision_protocol(&mut self, protocol: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.settings.decision.page.as_mut() {
            page.test_result = None;
        }
        self.change_decision(|p| p.protocol = protocol, window, cx);
    }

    /// `commitText`: the address or model saved if they differ from what is stored.
    fn commit_decision_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.decision_draft(cx) else { return };
        let stored = draft_of(self.triage.config.as_ref());
        if current.address.trim() != stored.address || current.model.trim() != stored.model {
            if let Some(page) = self.settings.decision.page.as_mut() {
                page.test_result = None;
            }
            self.save_decision(None, None, After::Nothing, cx).detach();
        }
    }

    /// `choose(id)`: another service, with what was typed for it before.
    pub(super) fn choose_decision_service(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(current) = self.decision_draft(cx) else { return };
        if current.provider == id {
            return;
        }
        let Some(page) = self.settings.decision.page.as_mut() else { return };
        page.remembered.insert(current.provider.clone(), current.clone());
        let next = switch_service(&current, id, page.remembered.get(id));
        page.test_result = None;
        page.last_tested_key.clear();
        page.test_version += 1;
        page.testing = false;
        let key = page.key.clone();
        key.update(cx, |f, cx| f.set_text("", cx));
        self.show_draft(&next, cx);
        self.save_decision(None, None, After::Nothing, cx).detach();
        cx.notify();
    }

    /// `test(key)`: the service asked with the key typed (else the one saved); a typed key it
    /// accepts is saved.
    pub(super) fn test_decision(&mut self, key: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.decision_draft(cx) else { return };
        let has_key = self.decision_stored().is_some_and(|s| s.has_api_key);
        let local = self.decision_local(cx);
        let lang = self.lang;
        let Some(page) = self.settings.decision.page.as_mut() else { return };
        let key = key.unwrap_or_else(|| page.key.read(cx).text().trim().to_owned());
        let refuse = |message: &str| AiTestResult { ok: false, message: lang.t(message), detail: String::new(), latency_ms: 0 };
        if matches!(current.provider.as_str(), "aliyun" | "custom") && current.address.trim().is_empty() {
            page.test_result = Some(refuse("请先填写服务地址"));
            let focus = page.address.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
            return;
        }
        if key.is_empty() && !has_key && !local {
            page.test_result = Some(refuse("请先填入 API 密钥"));
            let focus = page.key.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            cx.notify();
            return;
        }
        page.testing = true;
        page.test_result = None;
        page.last_tested_key = key.clone();
        page.test_version += 1;
        let version = page.test_version;
        let req = request_of(&Draft { enabled: true, ..current.clone() }, (!key.is_empty()).then(|| key.clone()));
        let test = self.decision_test_request(req);
        cx.spawn(async move |this, cx| {
            let result = test.await.unwrap_or_else(|e| AiTestResult { ok: false, message: e, detail: String::new(), latency_ms: 0 });
            let Ok(save) = this.update(cx, |app, cx| -> Option<Task<()>> {
                let next = app.decision_draft(cx)?;
                let same = |a: &Draft, b: &Draft| a.provider == b.provider && a.address == b.address && a.model == b.model && a.protocol == b.protocol;
                let page = app.settings.decision.page.as_mut()?;
                if version != page.test_version || !same(&next, &current) {
                    if version == page.test_version {
                        page.testing = false;
                    }
                    cx.notify();
                    return None;
                }
                let ok = result.ok;
                page.test_result = Some(result);
                let save = if ok && !key.is_empty() {
                    Some(app.save_decision(Some(key.clone()), Some(lang.t("决策模型配置已保存")), After::ClearKey, cx))
                } else {
                    page_done(app, version);
                    None
                };
                cx.notify();
                save
            }) else {
                return;
            };
            // `finally`: 测试中… until the key it accepted is saved.
            if let Some(save) = save {
                save.await;
                let _ = this.update(cx, |app, cx| {
                    page_done(app, version);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// 仍然保存 (`saveUntestedKey`).
    pub(super) fn keep_untested_decision_key(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings.decision.page.as_ref() else { return };
        let key = page.key.read(cx).text().trim().to_owned();
        if key.is_empty() {
            return;
        }
        let lang = self.lang;
        self.save_decision(Some(key), Some(lang.t("决策模型配置已保存")), After::ClearKeyAndResult, cx).detach();
    }

    /// 清除密钥.
    pub(super) fn clear_decision_key(&mut self, cx: &mut Context<Self>) {
        let lang = self.lang;
        self.save_decision(Some(String::new()), Some(lang.t("已清除 API Key")), After::ClearKey, cx).detach();
    }

    /// 开始补分拣 / 停止补分拣 (`toggleBackfill`).
    pub(super) fn toggle_backfill(&mut self, cx: &mut Context<Self>) {
        self.triage.backfill_version += 1;
        let version = self.triage.backfill_version;
        let running = self.triage.backfilling;
        if running {
            if let Some(page) = self.settings.decision.page.as_mut() {
                page.stopping = true;
            }
        }
        let Some(core) = self.mailbox.core.clone() else {
            // The sample mailbox has nothing to sort: the pass ends as it starts.
            self.triage.backfilling = false;
            if let Some(page) = self.settings.decision.page.as_mut() {
                page.stopping = false;
            }
            cx.notify();
            return;
        };
        let task = cx.background_spawn(async move {
            core.decision_backfill(Some(!running))?;
            core.decision_backfill(None)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(active) if app.triage.backfill_version == version => {
                        app.triage.backfilling = active;
                        if !active {
                            if let Some(page) = app.settings.decision.page.as_mut() {
                                page.stopping = false;
                            }
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        if let Some(page) = app.settings.decision.page.as_mut() {
                            page.stopping = false;
                        }
                        let text = app.lang.diagnostic(e.message());
                        app.toast(ToastKind::Error, text, None, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 重试 (`retrySorting`): 重试中… until the pass that starts has ended.
    pub(super) fn retry_sorting(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings.decision.page.as_mut() else { return };
        page.retrying = true;
        cx.notify();
        let Some(core) = self.mailbox.core.clone() else {
            page.retrying = false;
            return;
        };
        let task = cx.background_spawn(async move { core.decision_retry() });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(page) = app.settings.decision.page.as_mut() {
                        page.retrying = false;
                    }
                    let text = app.lang.diagnostic(e.message());
                    app.toast(ToastKind::Error, text, None, cx);
                });
            }
        })
        .detach();
    }

    /// `save(next, apiKey, done)`: what the page shows, queued after the saves before it.
    /// The task ends once it is saved (or refused).
    fn save_decision(&mut self, api_key: Option<String>, done: Option<String>, after: After, cx: &mut Context<Self>) -> Task<()> {
        let Some(next) = self.decision_draft(cx) else { return Task::ready(()) };
        if let Some(page) = self.settings.decision.page.as_mut() {
            page.saving += 1;
        }
        let req = request_of(&next, api_key);
        // Written from now, after the saves asked for before it (`decision_save_request`);
        // what each one comes back with is shown in that same order.
        let save = self.decision_save_request(req, cx);
        let before = self.settings.decision.writes.take();
        let (tx, rx) = futures::channel::oneshot::channel::<()>();
        let task = cx.spawn(async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            run_save(this, cx, next, save, done, after).await;
            let _ = tx.send(());
        });
        self.settings.decision.writes = Some(task);
        cx.notify();
        cx.background_spawn(async move {
            let _ = rx.await;
        })
    }

    /// `saveDecisionConfig` (in memory without a core), started as it is asked for: written on
    /// a thread of its own after the saves asked for before it (React chains them on
    /// `queue.current`), and waited for at quit from then on (app/saves.rs), so a save queued
    /// behind another still lands where React's would be lost.
    fn decision_save_request(&mut self, req: SaveDecisionConfigRequest, cx: &mut Context<Self>) -> Task<Result<DecisionConfig, String>> {
        match self.mailbox.core.clone() {
            Some(core) => {
                let (tx, rx) = futures::channel::oneshot::channel();
                let running = crate::app::saves::begin();
                write_in_order(Box::new(move || {
                    let _ = tx.send(core.save_decision_config(req).map_err(|e| e.message().to_owned()));
                    drop(running);
                }));
                // A write that panicked (the panic is on stderr) comes back as an empty error.
                cx.background_spawn(async move { rx.await.unwrap_or_else(|_| Err(String::new())) })
            }
            None => {
                let mut cfg = match decision_config_preview(&req) {
                    Ok(cfg) => cfg,
                    Err(e) => return Task::ready(Err(e)),
                };
                let id = (cfg.provider.clone(), cfg.base_url.clone());
                let keys = &mut self.settings.decision.sample_keys;
                match req.api_key.as_deref().map(str::trim) {
                    _ if cfg.base_url.is_empty() => {}
                    Some("") => {
                        keys.remove(&id);
                    }
                    Some(key) => {
                        keys.insert(id.clone(), key.to_owned());
                    }
                    None => {}
                }
                cfg.has_api_key = keys.contains_key(&id);
                Task::ready(Ok(cfg))
            }
        }
    }

    /// `testDecisionConnection` (without a core: what a working service answers).
    fn decision_test_request(&self, req: SaveDecisionConfigRequest) -> futures::future::BoxFuture<'static, Result<AiTestResult, String>> {
        use futures::FutureExt;
        match &self.mailbox.core {
            Some(core) => core.test_decision_connection(req).map(|r| r.map_err(|e| e.message().to_owned())).boxed(),
            None => {
                let result = match decision_config_preview(&req) {
                    Err(message) => AiTestResult { ok: false, message, detail: String::new(), latency_ms: 0 },
                    Ok(cfg) => AiTestResult {
                        ok: true,
                        message: format!("连接成功（模型：{}）", cfg.model.trim()),
                        detail: String::new(),
                        latency_ms: 0,
                    },
                };
                futures::future::ready(Ok(result)).boxed()
            }
        }
    }

    // ------------------------------------------------------------------ what the window tells it

    /// `decision-status` came, or the pane was shown: 正在分拣新邮件… once a pass has run
    /// 400 ms, and gone as it ends.
    pub(crate) fn decision_status_changed(&mut self, cx: &mut Context<Self>) {
        let working = self.triage.status.as_ref().is_some_and(|s| s.working);
        let Some(page) = self.settings.decision.page.as_mut() else { return };
        if !working {
            page.show_working = false;
            page.working_timer = None;
            return;
        }
        if page.show_working || page.working_timer.is_some() {
            return;
        }
        page.working_timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let _ = this.update(cx, |app, cx| {
                let working = app.triage.status.as_ref().is_some_and(|s| s.working);
                if let Some(page) = app.settings.decision.page.as_mut() {
                    page.working_timer = None;
                    page.show_working = working;
                }
                cx.notify();
            });
        }));
    }

    /// A pass ended: 重试中… is over.
    pub(crate) fn decision_retry_done(&mut self) {
        if let Some(page) = self.settings.decision.page.as_mut() {
            page.retrying = false;
        }
    }

    /// `decision-backfill` came: 正在停止… is over.
    pub(crate) fn decision_backfill_changed(&mut self) {
        if let Some(page) = self.settings.decision.page.as_mut() {
            page.stopping = false;
        }
    }

    // ------------------------------------------------------------------ 待办提取

    /// `change(next, now)`: the rules shown, saved 400 ms after the last change (or `now`).
    pub(crate) fn set_todo_rules(&mut self, text: String, now: bool, cx: &mut Context<Self>) {
        let text: String = text.chars().take(TODO_RULES_LIMIT).collect();
        let Some(page) = self.settings.decision.todos.as_mut() else {
            // The page is gone (a toast's 撤销 after the dialog closed): saved as it is.
            if text != self.settings.values.todo_rules {
                self.change_setting(Change::TodoRules(text), cx);
            }
            return;
        };
        page.pending = Some(text.clone());
        let field = page.rules.clone();
        if field.read(cx).text() != text {
            field.update(cx, |f, cx| {
                if now {
                    f.set_text(&text, cx);
                } else {
                    f.normalize_edit(&text, cx);
                }
            });
        }
        page.timer = None;
        if now {
            self.flush_todo_rules(cx);
        } else {
            page.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(400)).await;
                let _ = this.update(cx, |app, cx| app.flush_todo_rules(cx));
            }));
        }
        cx.notify();
    }

    /// `flush`: what is typed and not saved yet, saved.
    pub(crate) fn flush_todo_rules(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings.decision.todos.as_mut() else { return };
        page.timer = None;
        if let Some(next) = page.pending.take() {
            self.change_setting(Change::TodoRules(next), cx);
        }
    }

    /// The rules as the page shows them (`rules`).
    pub(super) fn todo_rules_shown(&self, cx: &Context<Self>) -> String {
        match &self.settings.decision.todos {
            Some(page) => page.rules.read(cx).text().to_owned(),
            None => self.settings.values.todo_rules.clone(),
        }
    }

    /// `toggleExample`: the example's line added at the end, or taken out.
    pub(super) fn toggle_todo_example(&mut self, example: &str, cx: &mut Context<Self>) {
        let text = self.lang.t(example);
        let rules = self.todo_rules_shown(cx);
        let next = toggle_rule(&rules, &text);
        self.set_todo_rules(next, true, cx);
    }

    /// 恢复默认: the rules emptied, with 撤销 in the toast.
    pub(super) fn restore_todo_rules(&mut self, cx: &mut Context<Self>) {
        let before = self.todo_rules_shown(cx);
        self.set_todo_rules(String::new(), true, cx);
        let lang = self.lang;
        let undo = Some((lang.t("撤销"), MenuAction::Todos(crate::app::todos::TodoAction::RestoreRules(before))));
        self.toast(ToastKind::Normal, lang.t("已恢复默认的提取规则"), undo, cx);
    }

    /// The banner's 去设置: back to AI 模型 (`onSetUpAi`).
    pub(super) fn todo_rules_set_up_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.settings.ai.page.as_mut() {
            page.page_scroll = Default::default();
        }
        self.show_ai_detail(None, false, window, cx);
    }
}

/// The test ended: 测试中… is over, unless another test started since.
fn page_done(app: &mut WaftApp, version: u64) {
    if let Some(page) = app.settings.decision.page.as_mut() {
        if page.test_version == version {
            page.testing = false;
        }
    }
}

/// `lines(rules)`: the rules' non-empty lines, trimmed.
pub fn rule_lines(rules: &str) -> Vec<String> {
    rules.split('\n').map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

/// `toggleExample`'s text: `example` taken out where it is a line, else added on a line of its own.
pub fn toggle_rule(rules: &str, example: &str) -> String {
    if rule_lines(rules).iter().any(|l| l == example) {
        let kept: Vec<&str> = rules.split('\n').filter(|l| l.trim() != example).collect();
        kept.join("\n").trim_matches('\n').to_owned()
    } else if rules.trim().is_empty() {
        example.to_owned()
    } else {
        format!("{}\n{example}", rules.trim_end())
    }
}

/// The decision configuration's writes, one at a time in the order they were asked for (one
/// that panics takes nothing else with it).
fn write_in_order(job: Box<dyn FnOnce() + Send>) {
    type Jobs = std::sync::Mutex<std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>>;
    static LANE: std::sync::OnceLock<Jobs> = std::sync::OnceLock::new();
    let lane = LANE.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
        std::thread::Builder::new()
            .name("waftmail-decision-writes".into())
            .spawn(move || {
                for job in rx {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                }
            })
            .expect("start the decision settings' writer");
        std::sync::Mutex::new(tx)
    });
    let _ = lane.lock().unwrap_or_else(|e| e.into_inner()).send(job);
}

/// What a save came back with, shown once the saves before it have been.
async fn run_save(this: WeakEntity<WaftApp>, cx: &mut AsyncApp, next: Draft, save: Task<Result<DecisionConfig, String>>, done: Option<String>, after: After) {
    let result = save.await;
    let _ = this.update(cx, |app, cx| {
        let lang = app.lang;
        let ok = result.is_ok();
        match result {
            Ok(saved) => {
                // The address comes back in its full form; the field keeps the short one.
                let shown = draft_of(Some(&saved)).address;
                app.set_decision_config(saved, cx);
                if let Some(latest) = app.decision_draft(cx) {
                    if latest.provider == next.provider && latest.address == next.address && latest.address != shown {
                        if let Some(page) = app.settings.decision.page.as_ref() {
                            let field = page.address.clone();
                            field.update(cx, |f, cx| f.set_text(&shown, cx));
                        }
                    }
                }
                if let Some(done) = done {
                    app.toast(ToastKind::Success, done, None, cx);
                }
            }
            Err(e) if e.is_empty() => {}
            Err(e) => app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx),
        }
        if let Some(page) = app.settings.decision.page.as_mut() {
            page.saving = page.saving.saturating_sub(1);
            if ok && after != After::Nothing {
                if after == After::ClearKeyAndResult {
                    page.test_result = None;
                }
                let key = page.key.clone();
                key.update(cx, |f, cx| f.set_text("", cx));
            }
        }
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test's time as WebKit's `toLocaleTimeString(language, { hour: "2-digit", minute:
    /// "2-digit" })` writes it (the system's `jsc`, macOS 27).
    #[test]
    fn the_clock_reads_as_to_locale_time_string() {
        let at = |h| chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 12, 5, h, 5, 0).unwrap().timestamp_millis();
        let zh_hant = [(0, "凌晨12:05"), (5, "清晨05:05"), (9, "上午09:05"), (12, "中午12:05"), (13, "下午01:05"), (21, "晚上09:05")];
        for (h, text) in zh_hant {
            assert_eq!(clock(at(h), Lang::ZhHant), text);
        }
        assert_eq!(clock(at(0), Lang::En), "12:05 AM");
        assert_eq!(clock(at(13), Lang::En), "01:05 PM");
        for lang in [Lang::ZhCn, Lang::Ja, Lang::Fr, Lang::Es] {
            assert_eq!(clock(at(0), lang), "00:05");
            assert_eq!(clock(at(21), lang), "21:05");
        }
    }

    fn config(provider: &str, base: &str, model: &str, protocol: &str) -> DecisionConfig {
        DecisionConfig {
            enabled: true,
            provider: provider.into(),
            base_url: base.into(),
            model: model.into(),
            protocol: protocol.into(),
            reply: false,
            categories: true,
            send_check: true,
            phishing: false,
            has_api_key: true,
        }
    }

    #[test]
    fn the_draft_shows_what_the_user_typed() {
        let d = draft_of(None);
        assert_eq!((d.provider.as_str(), d.model.as_str(), d.protocol.as_str(), d.enabled), ("jev", "jev-latest", "systemone", false));
        assert!(d.reply && d.categories && d.send_check && d.phishing);
        let aliyun = config("aliyun", "https://llm-abc.cn-beijing.maas.aliyuncs.com/compatible-mode/v1/systemone", "", "systemone");
        let d = draft_of(Some(&aliyun));
        assert_eq!(d.address, "llm-abc.cn-beijing.maas.aliyuncs.com");
        assert_eq!(d.model, "decision-model");
        assert!(!d.reply && !d.phishing);
        let custom = config("custom", "http://localhost:8080/v1", "small", "systemone");
        assert_eq!(draft_of(Some(&custom)).address, "http://localhost:8080/v1");
        assert_eq!(draft_of(Some(&custom)).protocol, "systemone");
        let jev = config("jev", "https://api.typesafe.ai/v1/systemone", "jev-latest", "systemone");
        assert_eq!(draft_of(Some(&jev)).address, "");
        assert_eq!(draft_of(Some(&config("nonsense", "", "", ""))).provider, "jev");
    }

    #[test]
    fn a_service_tried_and_left_keeps_what_was_typed() {
        let custom = Draft { address: "https://x.example/v1".into(), model: "mini".into(), protocol: "systemone".into(), provider: "custom".into(), ..draft_of(None) };
        let tencent = switch_service(&custom, "tencent", None);
        assert_eq!((tencent.address.as_str(), tencent.model.as_str(), tencent.protocol.as_str()), ("", "hy4-flash", "chat"));
        let back = switch_service(&tencent, "custom", Some(&custom));
        assert_eq!((back.address.as_str(), back.model.as_str(), back.protocol.as_str()), ("https://x.example/v1", "mini", "systemone"));
        let fresh = switch_service(&tencent, "custom", None);
        assert_eq!((fresh.address.as_str(), fresh.model.as_str(), fresh.protocol.as_str()), ("", "", "chat"));
    }

    #[test]
    fn example_rules_are_added_and_taken_out_as_lines() {
        assert_eq!(toggle_rule("", "A"), "A");
        assert_eq!(toggle_rule("X  \n", "A"), "X\nA");
        assert_eq!(toggle_rule("X\nA\nY", "A"), "X\nY");
        assert_eq!(toggle_rule("A\nX", "A"), "X");
        assert_eq!(toggle_rule("X\n  A  ", "A"), "X");
        assert_eq!(rule_lines(" a \n\n b"), vec!["a", "b"]);
    }

    #[test]
    fn aliyun_hosts_only() {
        assert_eq!(aliyun_host("https://llm-x.cn-beijing.maas.aliyuncs.com/compatible-mode/v1"), "llm-x.cn-beijing.maas.aliyuncs.com");
        assert_eq!(aliyun_host("https://evil.example/x.maas.aliyuncs.com"), "");
        assert_eq!(aliyun_host("not a url"), "");
    }

    #[test]
    fn the_clock_reads_as_webkit_writes_it() {
        let ms = chrono::Local.with_ymd_and_hms(2026, 12, 14, 14, 5, 0).unwrap().timestamp_millis();
        assert_eq!(clock(ms, Lang::ZhCn), "14:05");
        assert_eq!(clock(ms, Lang::En), "02:05 PM");
        assert_eq!(clock(ms, Lang::ZhHant), "下午02:05");
    }

    #[test]
    fn saves_are_written_in_the_order_asked_for_and_one_failing_stops_none() {
        let (tx, rx) = std::sync::mpsc::channel();
        for n in 0..5 {
            let tx = tx.clone();
            write_in_order(Box::new(move || {
                // The first one takes longest: the ones asked for after it wait.
                if n == 0 {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if n == 2 {
                    panic!("a write that fails");
                }
                tx.send(n).unwrap();
            }));
        }
        let written: Vec<i32> = (0..4).map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap()).collect();
        assert_eq!(written, [0, 1, 3, 4]);
    }
}
