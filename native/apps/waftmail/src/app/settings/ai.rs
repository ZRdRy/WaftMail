//! AI 与安全 (`SettingsModal.tsx`'s AI tab): its two panes, AI 模型 and 决策模型, and the AI
//! feature pages (AI 回复, 待办提取) that open from AI 模型.
//!
//! AI 模型 works as in the app: the two switches, 服务商预设 (which sets the address and model
//! and saves), the address and model (saved when the field is left and changed), the key (on a
//! paste, on Return, or on leaving the field with a key not yet tried, it is tested and saved
//! if the service answers, which also turns AI on; 仍然保存 keeps one that failed), 清除密钥,
//! 测试连接, and the key field focused on arrival while no key is saved (except for a local
//! Ollama). Every save sends what the page shows, as `aiRequest` does; saves run one after
//! another. Keys go to the mail core's credential store, per service and address, as the app
//! keeps them (see `crates/waftmail-core/README.md` "Credentials"); the page never shows one.
//!
//! The sample mailbox has no mail core and no network: there the settings live in memory for
//! the run, keys too, and 测试连接 answers as the service would without asking anything.
//!
//! Keyboard navigation follows a feature onto its Back button and returns to the same row.

use std::collections::{BTreeMap, HashMap};

use gpui::{prelude::*, AsyncApp, Context, Entity, Focusable, Subscription, Task, WeakEntity, Window};
use waftmail_core::models::{AiConfig, AiProviderConfig, AiTestResult, SaveAiConfigRequest};

use super::field::{Field, FieldEvent};
use crate::app::toast::ToastKind;
use crate::app::WaftApp;

/// `AI_PRESETS` (src/lib/aiPresets.ts): id, label (source text), address, model.
pub const AI_PRESETS: [(&str, &str, &str, &str); 8] = [
    ("deepseek", "DeepSeek", "https://api.deepseek.com/v1", "deepseek-flash"),
    ("openai", "OpenAI", "https://api.openai.com/v1", "gpt-6-luna"),
    ("anthropic", "Claude", "https://api.anthropic.com/v1", "claude-haiku-5-5"),
    ("gemini", "Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "gemini-3.8-flash"),
    ("openrouter", "OpenRouter", "https://openrouter.ai/api/v1", "openai/gpt-6-luna"),
    ("siliconflow", "硅基流动", "https://api.siliconflow.cn/v1", "deepseek-ai/DeepSeek-V4-Flash"),
    ("ollama", "本地 Ollama", "http://localhost:11434/v1", "qwen3.5:9b"),
    ("custom", "自定义", "", ""),
];

pub(crate) fn provider_settings(id: &str, profiles: &BTreeMap<String, AiProviderConfig>) -> AiProviderConfig {
    if let Some(saved) = profiles.get(id) {
        return saved.clone();
    }
    let (_, _, address, model) = AI_PRESETS.iter().find(|p| p.0 == id).copied().unwrap_or_default();
    AiProviderConfig { base_url: address.into(), model: model.into(), extra_body: None, thinking_enabled: false }
}

/// `KEY_PAGES` (src/lib/keyPages.ts) for the AI presets: who issues the key (source text) and
/// where.
pub fn key_page(service: &str) -> Option<(&'static str, &'static str)> {
    Some(match service {
        "deepseek" => ("DeepSeek", "https://platform.deepseek.com/api_keys"),
        "openai" => ("OpenAI", "https://platform.openai.com/api-keys"),
        "anthropic" => ("Claude", "https://platform.claude.com/settings/keys"),
        "gemini" => ("Google AI Studio", "https://aistudio.google.com/apikey"),
        "openrouter" => ("OpenRouter", "https://openrouter.ai/keys"),
        "siliconflow" => ("硅基流动", "https://cloud.siliconflow.cn/account/ak"),
        _ => return None,
    })
}

/// `onThisComputer` (aiPresets.ts): a model on this computer, reached without a key.
pub fn on_this_computer(base_url: &str) -> bool {
    let rest = base_url.trim().split_once("://").map_or("", |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => authority.rsplit_once(':').map_or(authority, |(h, _)| h),
    }
    .to_ascii_lowercase();
    host == "localhost" || host == "::1" || host.starts_with("127.")
}

/// `aiReady`: whether AI features can run on these settings, or need setting up first.
pub fn ai_ready(cfg: &AiConfig) -> bool {
    cfg.enabled && (cfg.has_api_key || on_this_computer(&cfg.base_url))
}

/// The two panes of the page (`aiPane`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiPane {
    Assistant,
    Decision,
}

/// A feature page opened from AI 模型 (`aiDetail`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiDetail {
    Reply,
    Todos,
}

pub(super) struct AiButton {
    pub focus: gpui::FocusHandle,
    pub bounds: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
}

fn arrival(from: Option<AiDetail>, to: Option<AiDetail>, keyboard: bool) -> Option<Option<AiDetail>> {
    keyboard.then_some(if to.is_some() { None } else { from })
}

/// The page while it is shown (the dialog's AI state).
pub struct AiPage {
    pub pane: AiPane,
    pub detail: Option<AiDetail>,
    buttons: [AiButton; 3],
    /// How many times another page (the main page or a feature page) arrived, and from which
    /// side the last one came (`AI_PAGE`: 1 for a feature page, -1 back to the main page);
    /// none when opened.
    pub arrived: Option<(usize, f32)>,
    pub enabled: bool,
    pub preset: String,
    pub auto_phishing: bool,
    pub thinking_enabled: bool,
    provider_configs: BTreeMap<String, AiProviderConfig>,
    pub base_url: Entity<Field>,
    pub model: Entity<Field>,
    pub key: Entity<Field>,
    pub extra_body: Entity<Field>,
    /// Saves not yet answered (`aiSaving`).
    pub saving: usize,
    pub testing: bool,
    probe_id: u64,
    pub test_result: Option<AiTestResult>,
    /// The tab pill's left edge and width, moving with `SlidingTabs`' spring.
    pub pill: std::cell::Cell<Option<(crate::motion::Spring, crate::motion::Spring)>>,
    /// `lastTestedKey`.
    last_tested_key: String,
    /// `aiPageScroll`: where the AI page was left for a feature's page.
    pub(super) page_scroll: gpui::Point<gpui::Pixels>,
    /// `AnimatePresence mode="wait"`: the page going (the main page or a feature's), the side
    /// it goes to, and since when; the next one arrives once it has gone.
    pub leaving: Option<(Option<AiDetail>, f32, std::time::Instant)>,
    _subscriptions: Vec<Subscription>,
}

/// `AI_PAGE.leave`'s duration.
pub(super) const AI_PAGE_LEAVE: std::time::Duration = std::time::Duration::from_millis(120);
/// An animation key for something that started at `since`: the same while it runs, another
/// for the next.
pub(super) fn instant_key(since: std::time::Instant) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    since.hash(&mut hasher);
    hasher.finish()
}

impl AiPage {
    fn invalidate_probe(&mut self) {
        self.probe_id += 1;
        self.test_result = None;
        self.testing = false;
        self.last_tested_key.clear();
    }

    /// Keep the field consistent with the completed save before the next paint.
    /// A different address or preset must not inherit the saved-key hint.
    pub(super) fn sync_key_placeholder(&self, saved: &AiConfig, lang: crate::i18n::Lang, cx: &mut Context<WaftApp>) {
        let hint = if saved.has_api_key && saved.provider_preset == self.preset && saved.base_url == self.base_url.read(cx).text() {
            lang.t("••••••••（已保存）")
        } else if self.preset == "ollama" {
            lang.t("本地 Ollama 可留空")
        } else {
            "sk-...".to_owned()
        };
        if self.key.read(cx).placeholder() != hint.as_str() {
            self.key.update(cx, |field, cx| field.set_placeholder(hint, cx));
        }
    }

    pub(super) fn button(&self, target: Option<AiDetail>) -> &AiButton {
        &self.buttons[match target { None => 0, Some(AiDetail::Reply) => 1, Some(AiDetail::Todos) => 2 }]
    }

    pub(super) fn visible_buttons(&self) -> &[AiButton] {
        if self.leaving.is_some() {
            &[]
        } else if self.detail.is_some() {
            &self.buttons[..1]
        } else if self.pane == AiPane::Assistant {
            &self.buttons[1..]
        } else {
            &[]
        }
    }


    pub fn fields(&self) -> [&Entity<Field>; 3] {
        [&self.base_url, &self.model, &self.key]
    }
}

#[derive(Default)]
pub struct AiSettings {
    pub page: Option<AiPage>,
    /// AI 回复 while it is shown (`ai_reply_page.rs`).
    pub reply: Option<super::ai_reply_page::AiReplyPage>,
    /// `aiConfig` as last read or saved.
    pub config: Option<AiConfig>,
    /// The last save queued; each waits for the one before.
    writes: Option<Task<()>>,
    /// The sample mailbox's keys, by service and address.
    sample_keys: HashMap<(String, String), String>,
}

/// What a save does to the page once it is saved.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Nothing,
    /// 清除密钥: the key field emptied.
    ClearKeyField,
    /// A key that works, or one kept with 仍然保存: AI on and the key field emptied (and the
    /// failed test's box gone, for 仍然保存).
    KeySaved { drop_result: bool },
}

/// `ai_endpoint` (src-tauri/src/credentials.rs), for the sample mailbox's saves.
fn endpoint_error(base: &str) -> Option<&'static str> {
    let base = base.trim();
    let Some((scheme, rest)) = base.split_once("://") else { return Some("AI 服务地址无效") };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || base.contains(['?', '#']) {
        return Some("AI 服务需使用 HTTPS，本机服务可使用 HTTP");
    }
    let ok = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") && on_this_computer(base);
    (!ok).then_some("AI 服务需使用 HTTPS，本机服务可使用 HTTP")
}

impl WaftApp {
    /// `aiConfig`: as last read or saved, else read from the mail core (the defaults without
    /// one).
    pub(crate) fn ai_config(&mut self) -> AiConfig {
        if let Some(cfg) = &self.settings.ai.config {
            return cfg.clone();
        }
        let cfg = self.mailbox.core.as_ref().and_then(|core| core.ai_config().ok()).unwrap_or_default();
        self.settings.ai.config = Some(cfg.clone());
        cfg
    }

    /// The page shown: its fields made from the settings as saved, no test shown and no key
    /// typed; the key field focused when there is no key yet.
    pub(super) fn mount_ai_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.ai.page.is_some() {
            return;
        }
        if let Some(core) = &self.mailbox.core {
            match core.ai_config() {
                Ok(cfg) => self.settings.ai.config = Some(cfg),
                Err(e) => eprintln!("[settings] the AI settings could not be read: {e}"),
            }
        }
        let cfg = self.ai_config();
        let mut provider_configs = cfg.provider_configs.clone();
        provider_configs.insert(cfg.provider_preset.clone(), cfg.provider_config());
        let style = super::view::field_style(self.theme());
        let mut field = |text: &str, placeholder: &str, secure: bool| {
            cx.new(|cx| {
                let mut f = Field::new(placeholder.to_owned(), false, style, window, cx);
                f.tab_stop = true;
                f.secure = secure;
                f.allow_secret_copy = secure;
                // The address and model are MACHINE_TEXT, the key a password.
                f.spellcheck = false;
                f.set_text(text, cx);
                f
            })
        };
        let base_url = field(&cfg.base_url, "https://api.deepseek.com/v1", false);
        let model = field(&cfg.model, "deepseek-flash / gpt-6-luna", false);
        let key = field("", "sk-...", true);
        let extra_body = field(cfg.extra_body.as_deref().unwrap_or(""), r#"{"enable_thinking": false}"#, false);
        let subscriptions = vec![
            cx.subscribe(&base_url, |app, f, event: &FieldEvent, cx| {
                if *event == FieldEvent::Changed {
                    if let Some(page) = app.settings.ai.page.as_mut() {
                        page.invalidate_probe();
                    }
                }
                if *event == FieldEvent::Blurred {
                    let typed = f.read(cx).text().trim().to_owned();
                    if typed != app.ai_config().base_url {
                        app.save_ai(|_| {}, None, After::Nothing, cx);
                    }
                }
                cx.notify();
            }),
            cx.subscribe(&model, |app, f, event: &FieldEvent, cx| {
                if *event == FieldEvent::Changed {
                    if let Some(page) = app.settings.ai.page.as_mut() {
                        page.invalidate_probe();
                    }
                }
                if *event == FieldEvent::Blurred {
                    let typed = f.read(cx).text().trim().to_owned();
                    if typed != app.ai_config().model {
                        app.save_ai(|_| {}, None, After::Nothing, cx);
                    }
                }
                cx.notify();
            }),
            cx.subscribe(&extra_body, |app, f, event: &FieldEvent, cx| {
                if *event == FieldEvent::Changed {
                    if let Some(page) = app.settings.ai.page.as_mut() {
                        page.invalidate_probe();
                    }
                }
                if *event == FieldEvent::Blurred {
                    let typed = f.read(cx).text().trim().to_owned();
                    let saved = app.ai_config().extra_body.unwrap_or_default();
                    if typed != saved.trim() {
                        app.save_ai(|_| {}, None, After::Nothing, cx);
                    }
                }
                cx.notify();
            }),
            cx.subscribe(&key, |app, f, event: &FieldEvent, cx| {
                let typed = f.read(cx).text().trim().to_owned();
                match event {
                    FieldEvent::Pasted if !typed.is_empty() => app.test_ai(Some(typed), cx),
                    FieldEvent::Blurred => {
                        let fresh = app.settings.ai.page.as_ref().is_some_and(|p| typed != p.last_tested_key && !p.testing);
                        if !typed.is_empty() && fresh {
                            app.test_ai(Some(typed), cx);
                        }
                    }
                    FieldEvent::Submitted if !typed.is_empty() => app.test_ai(None, cx),
                    _ => {}
                }
                cx.notify();
            }),
        ];
        // `setAiDetail`: 编辑快捷回复与语气 and the to-do settings open on their page.
        let detail = match self.settings.tab.as_str() {
            "aiReply" => Some(AiDetail::Reply),
            "aiTodos" => Some(AiDetail::Todos),
            _ => None,
        };
        if detail.is_none() && !cfg.has_api_key && cfg.provider_preset != "ollama" {
            window.focus(&key.read(cx).focus_handle(cx), cx);
        }
        // 决策模型's and 待办提取's fields (settings/decision.rs).
        self.mount_decision_page(window, cx);
        self.settings.ai.page = Some(AiPage {
            pane: AiPane::Assistant,
            detail,
            buttons: std::array::from_fn(|_| AiButton { focus: cx.focus_handle(), bounds: Default::default() }),
            arrived: None,
            enabled: cfg.enabled,
            preset: if cfg.provider_preset.is_empty() { "deepseek".into() } else { cfg.provider_preset.clone() },
            auto_phishing: cfg.auto_analyze_phishing,
            base_url,
            model,
            key,
            extra_body,
            thinking_enabled: cfg.thinking_enabled,
            provider_configs,
            saving: 0,
            testing: false,
            probe_id: 0,
            test_result: None,
            pill: Default::default(),
            last_tested_key: String::new(),
            page_scroll: gpui::Point::default(),
            leaving: None,
            _subscriptions: subscriptions,
        });
    }

    pub(super) fn unmount_ai_page(&mut self) {
        self.settings.ai.page = None;
    }

    /// `aiRequest(patch)`: what the page shows, trimmed, with no key.
    fn ai_request(&self, cx: &Context<Self>) -> Option<SaveAiConfigRequest> {
        let page = self.settings.ai.page.as_ref()?;
        let extra = page.extra_body.read(cx).text().trim().to_owned();
        Some(SaveAiConfigRequest {
            enabled: page.enabled,
            provider_preset: page.preset.clone(),
            base_url: page.base_url.read(cx).text().trim().to_owned(),
            model: page.model.read(cx).text().trim().to_owned(),
            auto_analyze_phishing: page.auto_phishing,
            api_key: None,
            extra_body: (!extra.is_empty()).then_some(extra),
            thinking_enabled: Some(page.thinking_enabled),
        })
    }

    /// 启用 AI 智能助手.
    pub(super) fn set_ai_enabled(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(page) = self.settings.ai.page.as_mut() else { return };
        page.enabled = on;
        self.save_ai(|r| r.enabled = on, None, After::Nothing, cx);
        cx.notify();
    }

    /// 打开邮件时自动获取 AI 复核意见.
    pub(super) fn set_ai_auto_phishing(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(page) = self.settings.ai.page.as_mut() else { return };
        page.auto_phishing = on;
        self.save_ai(|r| r.auto_analyze_phishing = on, None, After::Nothing, cx);
        cx.notify();
    }

    /// Keep unsaved edits on this page while switching between providers.
    pub(super) fn choose_ai_preset(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(page) = self.settings.ai.page.as_mut() else { return };
        if page.preset == id { return; }
        page.provider_configs.insert(page.preset.clone(), AiProviderConfig {
            base_url: page.base_url.read(cx).text().trim().to_owned(),
            model: page.model.read(cx).text().trim().to_owned(),
            extra_body: Some(page.extra_body.read(cx).text().trim().to_owned()).filter(|s| !s.is_empty()),
            thinking_enabled: page.thinking_enabled,
        });
        let profile = provider_settings(&id, &page.provider_configs);
        page.preset = id;
        page.thinking_enabled = profile.thinking_enabled;
        page.invalidate_probe();
        page.key.update(cx, |f, cx| f.set_text("", cx));
        page.base_url.update(cx, |f, cx| f.set_text(&profile.base_url, cx));
        page.model.update(cx, |f, cx| f.set_text(&profile.model, cx));
        page.extra_body.update(cx, |f, cx| f.set_text(profile.extra_body.as_deref().unwrap_or_default(), cx));
        self.save_ai(|_| {}, None, After::Nothing, cx);
        cx.notify();
    }

    pub(super) fn set_ai_thinking(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(page) = self.settings.ai.page.as_mut() else { return };
        page.thinking_enabled = on;
        page.invalidate_probe();
        self.save_ai(|r| r.thinking_enabled = Some(on), None, After::Nothing, cx);
        cx.notify();
    }

    /// The pane switch above the page.
    pub(super) fn set_ai_pane(&mut self, pane: AiPane, cx: &mut Context<Self>) {
        if let Some(page) = self.settings.ai.page.as_mut() {
            let shown = page.pane != pane && pane == AiPane::Decision;
            page.pane = pane;
            // DecisionSettings mounting: read afresh (settings/decision.rs).
            if shown {
                self.enter_decision_pane(cx);
            }
            cx.notify();
        }
    }

    /// Keep focus inside Settings during the exit. Keyboard activation also
    /// focuses the destination control without changing the restored scroll.
    pub(super) fn show_ai_detail(&mut self, detail: Option<AiDetail>, keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.ai.page.as_mut() else { return };
        if page.detail == detail {
            return;
        }
        let target = arrival(page.detail, detail, keyboard);
        self.settings.tab_select = None;
        if let Some(focus) = &self.settings.focus {
            window.focus(focus, cx);
        }
        let side = if detail.is_some() { 1. } else { -1. };
        // `AI_PAGE.leave`: the page on screen fades out towards the other side first (120ms),
        // where it is; a page still going goes at once.
        let going = if page.leaving.is_some() { page.leaving.map(|l| l.0) } else { Some(page.detail) };
        page.leaving = going.map(|g| (g, side, std::time::Instant::now()));
        if detail.is_some() && page.detail.is_none() {
            page.page_scroll = self.settings.scroll.offset();
        }
        page.detail = detail;
        let left = page.leaving.map(|l| l.2);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(AI_PAGE_LEAVE).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(page) = app.settings.ai.page.as_mut() else { return };
                if page.leaving.map(|l| l.2) != left {
                    return;
                }
                page.leaving = None;
                let arrivals = page.arrived.map_or(0, |a| a.0) + 1;
                page.arrived = Some((arrivals, side));
                // `PageArrival`: a feature's page from its top, the AI page where it was left.
                let to = if page.detail.is_some() { gpui::Point::default() } else { page.page_scroll };
                app.settings.scroll.set_offset(to);
                if let Some(target) = target {
                    window.focus(&page.button(target).focus, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 清除密钥.
    pub(super) fn clear_ai_key(&mut self, cx: &mut Context<Self>) {
        let lang = self.lang;
        self.save_ai(|r| r.api_key = Some(String::new()), Some(lang.t("已清除 API Key")), After::ClearKeyField, cx);
    }

    /// 仍然保存 (`saveUntestedKey`).
    pub(super) fn keep_untested_ai_key(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings.ai.page.as_ref() else { return };
        let key = page.key.read(cx).text().trim().to_owned();
        if key.is_empty() {
            return;
        }
        let lang = self.lang;
        self.save_ai(
            move |r| {
                r.enabled = true;
                r.api_key = Some(key);
            },
            Some(lang.t("AI 配置已保存")),
            After::KeySaved { drop_result: true },
            cx,
        );
    }

    /// 测试连接 and a key typed (`testAi`): the service asked with the key typed (else the one
    /// saved); a typed key it accepts is saved, with AI turned on.
    pub(super) fn test_ai(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        let Some(mut req) = self.ai_request(cx) else { return };
        let Some(page) = self.settings.ai.page.as_mut() else { return };
        let key = key.unwrap_or_else(|| page.key.read(cx).text().trim().to_owned());
        page.invalidate_probe();
        let probe_id = page.probe_id;
        let field_id = page.key.entity_id();
        page.testing = true;
        page.last_tested_key = key.clone();
        req.enabled = true;
        req.api_key = (!key.is_empty()).then(|| key.clone());
        let test = self.ai_test_request(req);
        let lang = self.lang;
        cx.spawn(async move |this, cx| {
            let result = test.await.unwrap_or_else(|e| AiTestResult { ok: false, message: e, detail: String::new(), latency_ms: 0 });
            let ok = result.ok;
            let _ = this.update(cx, |app, cx| {
                let Some(page) = app.settings.ai.page.as_mut() else { return };
                if page.key.entity_id() != field_id || page.probe_id != probe_id {
                    return;
                }
                page.testing = false;
                if page.key.read(cx).text().trim() != key {
                    cx.notify();
                    return;
                }
                page.test_result = Some(result);
                if ok && !key.is_empty() {
                    let key = key.clone();
                    app.save_ai(
                        move |r| {
                            r.enabled = true;
                            r.api_key = Some(key);
                        },
                        Some(lang.t("AI 已可用")),
                        After::KeySaved { drop_result: false },
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// `saveAi(patch, done)`: queued after the saves before it.
    fn save_ai(&mut self, patch: impl FnOnce(&mut SaveAiConfigRequest), done: Option<String>, after: After, cx: &mut Context<Self>) {
        let Some(mut req) = self.ai_request(cx) else { return };
        patch(&mut req);
        if req.provider_preset == "custom" && req.base_url.is_empty() {
            return;
        }
        if let Some(page) = self.settings.ai.page.as_mut() {
            page.saving += 1;
        }
        let before = self.settings.ai.writes.take();
        let task = cx.spawn(async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            run_save(this, cx, req, done, after).await;
        });
        self.settings.ai.writes = Some(task);
        cx.notify();
    }

    /// `saveAiConfig` (in memory without a core).
    pub(crate) fn ai_save_request(&mut self, req: SaveAiConfigRequest, cx: &mut Context<Self>) -> Task<Result<AiConfig, String>> {
        match self.mailbox.core.clone() {
            Some(core) => cx.background_spawn(crate::app::saves::guarded(async move { core.save_ai_config(req).map_err(|e| e.to_string()) })),
            None => {
                if let Some(e) = endpoint_error(&req.base_url) {
                    return Task::ready(Err(e.to_owned()));
                }
                let id = (req.provider_preset.clone(), req.base_url.trim().trim_end_matches('/').to_owned());
                let keys = &mut self.settings.ai.sample_keys;
                match req.api_key.as_deref().map(str::trim) {
                    Some("") => {
                        keys.remove(&id);
                    }
                    Some(key) => {
                        keys.insert(id.clone(), key.to_owned());
                    }
                    None => {}
                }
                let extra_body = req.extra_body.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
                let mut config = AiConfig {
                    enabled: req.enabled,
                    has_api_key: keys.contains_key(&id),
                    provider_preset: req.provider_preset,
                    base_url: req.base_url,
                    model: req.model,
                    auto_analyze_phishing: req.auto_analyze_phishing,
                    extra_body,
                    thinking_enabled: req.thinking_enabled.unwrap_or(false),
                    provider_configs: self.settings.ai.config.as_ref().map(|cfg| cfg.provider_configs.clone()).unwrap_or_default(),
                };
                config.provider_configs.insert(config.provider_preset.clone(), config.provider_config());
                Task::ready(Ok(config))
            }
        }
    }

    /// `testAiConnection` (without a core: the answer a service gives when it works, asking
    /// nothing).
    pub(crate) fn ai_test_request(&self, req: SaveAiConfigRequest) -> futures::future::BoxFuture<'static, Result<AiTestResult, String>> {
        use futures::FutureExt;
        match &self.mailbox.core {
            Some(core) => core.test_ai_connection(req).map(|r| r.map_err(|e| e.to_string())).boxed(),
            None => {
                let result = match endpoint_error(&req.base_url) {
                    Some(e) => AiTestResult { ok: false, message: e.to_owned(), detail: String::new(), latency_ms: 0 },
                    None if req.model.trim().is_empty() => {
                        AiTestResult { ok: false, message: "还没有选择 AI 模型".into(), detail: String::new(), latency_ms: 0 }
                    }
                    None => AiTestResult {
                        ok: true,
                        message: format!("连接成功（模型：{}）", req.model.trim()),
                        detail: String::new(),
                        latency_ms: 0,
                    },
                };
                futures::future::ready(Ok(result)).boxed()
            }
        }
    }
}

impl WaftApp {
    /// `--demo settings-ai-e2e:<base url>`: AI 模型 used as a person would, through the mail
    /// core and a loopback stand-in model (tests/ai_settings_e2e.rs): 自定义 chosen and its
    /// address and model typed (each saved as the field is left), a key the model refuses
    /// (then 仍然保存), a key it accepts pasted (tested, saved), 测试连接 with the saved key, the
    /// review switch, 清除密钥, 本地 Ollama, an address only HTTPS may use, and AI turned off.
    /// Prints what is saved (read back from the core) and what the page shows after each step
    /// as `settings-ai-e2e:` lines, then quits.
    pub(super) fn run_ai_settings_e2e(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some("ai"), window, cx);
        fn report(app: &mut WaftApp, step: &str, window: &Window, cx: &mut Context<WaftApp>) {
            let cfg = match &app.mailbox.core {
                Some(core) => core.ai_config().unwrap_or_default(),
                None => app.ai_config(),
            };
            let page = app.settings.ai.page.as_ref();
            let test = page.and_then(|p| p.test_result.clone()).map(|r| format!("ok {} {:?}", r.ok, r.message));
            let fields = page.map(|p| {
                let [base, model, key] = p.fields().map(|f| f.read(cx).text().to_owned());
                format!("{base} {model} key {} chars, key focused {}, placeholder {:?}", key.chars().count(), p.key.read(cx).is_focused(window), p.key.read(cx).placeholder())
            });
            println!(
                "settings-ai-e2e: {step}: saved enabled {} preset {} {} {} review {} key {} | page enabled {:?} preset {:?} fields {fields:?} saving {:?} | test {test:?} | toasts {:?}",
                cfg.enabled,
                cfg.provider_preset,
                cfg.base_url,
                cfg.model,
                cfg.auto_analyze_phishing,
                cfg.has_api_key,
                page.map(|p| p.enabled),
                page.map(|p| p.preset.clone()),
                page.map(|p| p.saving),
                app.toast_titles()
            );
        }
        report(self, "opened", window, cx);
        self.choose_setting("ai-preset", "custom".into(), window, cx);
        let Some(page) = self.settings.ai.page.as_ref() else { return };
        let (base, model, key) = (page.base_url.clone(), page.model.clone(), page.key.clone());
        let extra = page.extra_body.clone();
        extra.update(cx, |f, cx| f.set_text(r#"{"enable_thinking":false}"#, cx));
        base.update(cx, |f, cx| f.set_text(&url, cx));
        base.update(cx, |_, cx| cx.emit(FieldEvent::Blurred));
        model.update(cx, |f, cx| f.set_text("mock-chat", cx));
        model.update(cx, |_, cx| cx.emit(FieldEvent::Blurred));
        // The stand-in model refuses any key with "bad" in it.
        key.update(cx, |f, cx| f.set_text("sk-e2e-bad-key", cx));
        key.update(cx, |_, cx| cx.emit(FieldEvent::Submitted));
        let step = |ms: u64| std::time::Duration::from_millis(ms);
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            executor.timer(step(1500)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "a key the model refuses", window, cx);
                app.keep_untested_ai_key(cx);
            });
            executor.timer(step(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "仍然保存", window, cx);
                key.update(cx, |f, cx| f.set_text("sk-e2e-good-key", cx));
                key.update(cx, |_, cx| cx.emit(FieldEvent::Pasted));
            });
            executor.timer(step(1500)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "a key the model accepts, pasted", window, cx);
                app.set_ai_thinking(true, cx);
                app.test_ai(None, cx);
            });
            executor.timer(step(1500)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "测试连接", window, cx);
                app.set_ai_auto_phishing(true, cx);
            });
            executor.timer(step(800)).await;
            // A busy window can resume an 800 ms timer after a toast has already
            // expired. Take one live snapshot on the first idle notification of
            // this save, regardless of its outcome. Keep the timed read as well.
            // No receipt, or the new toast's ID and its lifetime if it closed.
            let receipt = std::rc::Rc::new(std::cell::Cell::new(None::<(u64, Option<std::time::Duration>)>));
            let watch = this.update_in(cx, |app, window, cx| {
                report(app, "AI 复核意见 on", window, cx);
                let started = std::time::Instant::now();
                app.clear_ai_key(cx);
                let observed = cx.entity();
                let toast = receipt.clone();
                let mut sampled = false;
                cx.observe_in(&observed, window, move |app, _, window, cx| {
                    if !sampled {
                        if app.settings.ai.page.as_ref().is_none_or(|p| p.saving != 0) {
                            return;
                        }
                        sampled = true;
                        report(app, "清除密钥", window, cx);
                        if let Some((id, born, None)) = app.success_toast_times("已清除 API Key") {
                            if born >= started {
                                toast.set(Some((id, None)));
                            }
                        }
                    } else if let Some((id, None)) = toast.get() {
                        // Keep the first dismissal. A replacement or a missing
                        // close event cannot prove the original toast's lifetime.
                        match app.success_toast_times("已清除 API Key") {
                            Some((same, born, closing)) if id == same => {
                                toast.set(Some((id, closing.map(|t| t.duration_since(born)))));
                            }
                            _ => toast.set(None),
                        }
                    }
                })
            });
            executor.timer(step(800)).await;
            drop(watch);
            let _ = this.update_in(cx, |app, window, cx| {
                if let Some((_, closed)) = receipt.get() {
                    let state = closed.map_or_else(|| "active".to_owned(), |duration| duration.as_millis().to_string());
                    println!("settings-ai-e2e: clear toast: {state}");
                }
                report(app, "清除后复核", window, cx);
                app.choose_setting("ai-preset", "ollama".into(), window, cx);
            });
            executor.timer(step(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "本地 Ollama", window, cx);
                if let Some(page) = app.settings.ai.page.as_ref() {
                    let base = page.base_url.clone();
                    base.update(cx, |f, cx| f.set_text("http://192.168.1.4:11434/v1", cx));
                    base.update(cx, |_, cx| cx.emit(FieldEvent::Blurred));
                }
            });
            executor.timer(step(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "an address on the network over HTTP", window, cx);
                if let Some(page) = app.settings.ai.page.as_ref() {
                    let base = page.base_url.clone();
                    base.update(cx, |f, cx| f.set_text("http://localhost:11434/v1", cx));
                }
                app.set_ai_enabled(false, cx);
            });
            executor.timer(step(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "AI off", window, cx);
                app.choose_setting("ai-preset", "siliconflow".into(), window, cx);
                let page = app.settings.ai.page.as_ref().unwrap();
                assert!(!page.thinking_enabled && page.extra_body.read(cx).text().is_empty());
                let model = page.model.clone();
                model.update(cx, |f, cx| f.set_text("Qwen/Qwen3.5-27B", cx));
                model.update(cx, |_, cx| cx.emit(FieldEvent::Blurred));
                app.set_ai_thinking(true, cx);
            });
            executor.timer(step(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.choose_setting("ai-preset", "custom".into(), window, cx);
                let page = app.settings.ai.page.as_ref().unwrap();
                assert_eq!(page.model.read(cx).text(), "mock-chat");
                assert_eq!(page.extra_body.read(cx).text(), r#"{"enable_thinking":false}"#);
                assert!(page.thinking_enabled);
            });
            executor.timer(step(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.unmount_ai_page();
                app.mount_ai_page(window, cx);
                app.choose_setting("ai-preset", "siliconflow".into(), window, cx);
            });
            executor.timer(step(800)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let page = app.settings.ai.page.as_ref().unwrap();
                assert!(page.thinking_enabled && page.extra_body.read(cx).text().is_empty());
                assert_eq!(page.model.read(cx).text(), "Qwen/Qwen3.5-27B");
                report(app, "siliconflow restored", window, cx);
                println!("settings-ai-e2e: done");
                cx.quit();
            });
        })
        .detach();
    }
}

async fn run_save(this: WeakEntity<WaftApp>, cx: &mut AsyncApp, req: SaveAiConfigRequest, done: Option<String>, after: After) {
    let Ok(save) = this.update(cx, |app, cx| app.ai_save_request(req, cx)) else { return };
    let result = save.await;
    let _ = this.update(cx, |app, cx| {
        let lang = app.lang;
        let current = result.as_ref().is_ok_and(|cfg| app.settings.ai.page.as_ref().is_some_and(|page| {
            page.preset == cfg.provider_preset && page.base_url.read(cx).text().trim() == cfg.base_url
        }));
        match result {
            Ok(cfg) => {
                if let Some(page) = &app.settings.ai.page {
                    page.sync_key_placeholder(&cfg, lang, cx);
                }
                app.settings.ai.config = Some(cfg);
                if let Some(done) = done {
                    app.toast(ToastKind::Success, done, None, cx);
                }
            }
            Err(e) => app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx),
        }
        if let Some(page) = app.settings.ai.page.as_mut() {
            page.saving = page.saving.saturating_sub(1);
            if current {
                match after {
                    After::Nothing => {}
                    After::ClearKeyField => {
                        let key = page.key.clone();
                        key.update(cx, |f, cx| f.set_text("", cx));
                    }
                    After::KeySaved { drop_result } => {
                        page.enabled = true;
                        if drop_result {
                            page.test_result = None;
                        }
                        let key = page.key.clone();
                        key.update(cx, |f, cx| f.set_text("", cx));
                    }
                }
            }
        }
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_follows_ai_feature_and_back_but_pointer_does_not() {
        for detail in [AiDetail::Reply, AiDetail::Todos] {
            assert_eq!(arrival(None, Some(detail), true), Some(None));
            assert_eq!(arrival(Some(detail), None, true), Some(Some(detail)));
            assert_eq!(arrival(None, Some(detail), false), None);
            assert_eq!(arrival(Some(detail), None, false), None);
        }
    }

    #[test]
    fn local_models_need_no_key_and_only_https_reaches_elsewhere() {
        assert!(on_this_computer("http://localhost:11434/v1"));
        assert!(on_this_computer("http://127.0.0.1:8080/v1"));
        assert!(on_this_computer("http://[::1]:11434/v1"));
        assert!(!on_this_computer("https://api.deepseek.com/v1"));
        assert!(!on_this_computer("http://192.168.1.4:11434/v1"));
        assert_eq!(endpoint_error("https://api.deepseek.com/v1"), None);
        assert_eq!(endpoint_error("http://localhost:11434/v1"), None);
        assert_eq!(endpoint_error("http://192.168.1.4:11434/v1"), Some("AI 服务需使用 HTTPS，本机服务可使用 HTTP"));
        assert_eq!(endpoint_error("api.deepseek.com"), Some("AI 服务地址无效"));
        let ready = AiConfig { enabled: true, has_api_key: false, base_url: "http://127.0.0.1:9/v1".into(), ..Default::default() };
        assert!(ai_ready(&ready));
        assert!(!ai_ready(&AiConfig { base_url: "https://api.openai.com/v1".into(), ..ready.clone() }));
        assert!(!ai_ready(&AiConfig { enabled: false, ..ready }));
    }

    #[test]
    fn presets_are_the_apps() {
        assert_eq!(AI_PRESETS.len(), 8);
        assert_eq!(AI_PRESETS[0], ("deepseek", "DeepSeek", "https://api.deepseek.com/v1", "deepseek-flash"));
        assert!(key_page("ollama").is_none() && key_page("custom").is_none());
        assert_eq!(key_page("gemini").map(|p| p.0), Some("Google AI Studio"));
    }
}
