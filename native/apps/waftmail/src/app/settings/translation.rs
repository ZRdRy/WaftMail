//! 翻译 (`SettingsModal.tsx`'s `TranslationSettings`): the default target and automatic
//! translation, the engine with its fields and key, the engine test, and the local cache.
//!
//! As in the app, every choice saves when it changes, a typed field when it loses the focus or
//! on Return, and a key (on Return, on leaving the field or right after a paste) only once the
//! engine accepted it, unless 仍然保存 keeps it anyway; leaving the page or closing the dialog
//! saves what was typed and not yet saved. Saves run one after another, each on top of the
//! configuration the one before saved. Keys go to the mail core's credential store (see
//! `crates/waftmail-core/README.md` "Credentials"); the page never shows one back.
//!
//! The configuration is the reader's (`translationConfig`, `reader/translation.rs`), so the next
//! translation uses what was saved. The sample mailbox has no mail core and no network: there
//! the configuration lives in memory, keys too, and 测试翻译 answers with the stand-in
//! translator the reader uses.

use std::collections::HashMap;

use gpui::{prelude::*, AsyncApp, Context, Entity, Subscription, Task, WeakEntity, Window};
use waftmail_core::models::{AiConfig, SaveTranslationConfigRequest, TranslationConfig, TranslationTestResult};

use super::field::{Field, FieldEvent};
use crate::app::toast::ToastKind;
use crate::app::{MenuAction, WaftApp};

/// A typed field of the page (`TranslationField`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrField {
    DeeplEndpoint,
    MicrosoftRegion,
    CustomBaseUrl,
    CustomModel,
    ApiKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteState {
    Working,
    Ok,
    Error,
}

/// The line under a field (`TranslationFieldNote`).
#[derive(Clone, Debug)]
pub struct Note {
    pub field: TrField,
    pub provider: String,
    pub state: NoteState,
    pub message: String,
    pub latency_ms: Option<u64>,
    /// A key the engine refused; 仍然保存 keeps it.
    pub unverified_key: Option<String>,
}

/// The page while it is shown (the component's state).
pub struct TranslationPage {
    pub provider: String,
    pub target: String,
    pub auto: String,
    pub deepl_endpoint: Entity<Field>,
    pub ms_region: Entity<Field>,
    pub custom_url: Entity<Field>,
    pub custom_model: Entity<Field>,
    pub key: Entity<Field>,
    pub note: Option<Note>,
    pub testing: bool,
    pub test_result: Option<TranslationTestResult>,
    pub clearing_cache: bool,
    /// `aiConfig`, for 复用当前「AI 助手」.
    pub ai: AiConfig,
    last_key: String,
    _subscriptions: Vec<Subscription>,
}

impl TranslationPage {
    pub fn fields(&self) -> [&Entity<Field>; 5] {
        [&self.deepl_endpoint, &self.ms_region, &self.custom_url, &self.custom_model, &self.key]
    }
}

/// What a save in the queue does.
enum Write {
    /// A select's change.
    Choose(Change),
    /// A typed field, as typed, for the engine it was typed for.
    Field(TrField, String, String),
    /// A key: checked first unless kept as is.
    Key(String, bool, String),
    ClearKey,
    /// 测试翻译, with the key typed (not saved) if any.
    Test(Option<String>),
}

#[derive(Clone)]
enum Change {
    Target(String),
    Auto(String),
    Provider(String),
}

#[derive(Default)]
pub struct TranslationSettings {
    /// The page's state while it is shown.
    pub page: Option<TranslationPage>,
    /// The last save queued; each waits for the one before.
    writes: Option<Task<()>>,
    /// The sample mailbox's keys, by engine.
    sample_keys: HashMap<String, String>,
}

/// `translationConfigRequest(config, change)`.
fn request(cfg: &TranslationConfig) -> SaveTranslationConfigRequest {
    SaveTranslationConfigRequest {
        provider: cfg.provider.clone(),
        target_language: cfg.target_language.clone(),
        auto_translate: cfg.auto_translate.clone(),
        deepl_endpoint: cfg.deepl_endpoint.clone(),
        microsoft_region: if cfg.microsoft_region.is_empty() { "global".into() } else { cfg.microsoft_region.clone() },
        custom_base_url: cfg.custom_base_url.clone(),
        custom_model: cfg.custom_model.clone(),
        api_key: None,
    }
}

fn field_value(cfg: &TranslationConfig, field: TrField) -> &str {
    match field {
        TrField::DeeplEndpoint => &cfg.deepl_endpoint,
        TrField::MicrosoftRegion => &cfg.microsoft_region,
        TrField::CustomBaseUrl => &cfg.custom_base_url,
        TrField::CustomModel => &cfg.custom_model,
        TrField::ApiKey => "",
    }
}

fn set_field(req: &mut SaveTranslationConfigRequest, field: TrField, value: String) {
    match field {
        TrField::DeeplEndpoint => req.deepl_endpoint = value,
        TrField::MicrosoftRegion => req.microsoft_region = value,
        TrField::CustomBaseUrl => req.custom_base_url = value,
        TrField::CustomModel => req.custom_model = value,
        TrField::ApiKey => req.api_key = Some(value),
    }
}

/// `local_ai`'s loopback check, for the sample mailbox's `hasApiKey`.
fn loopback(url: &str) -> bool {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let host = rest.split(['/', ':']).next().unwrap_or_default().to_ascii_lowercase();
    host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host.ends_with(".local")
}

impl WaftApp {
    /// The page shown: its fields made from the configuration as saved.
    pub(super) fn mount_translation_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.translation.page.is_some() {
            return;
        }
        if let Some(core) = &self.mailbox.core {
            match core.translation_config() {
                Ok(cfg) => self.reader.translation.config = Some(cfg),
                Err(e) => eprintln!("[settings] the translation settings could not be read: {e}"),
            }
        }
        let cfg = self.translation_config();
        let ai = self.mailbox.core.as_ref().and_then(|core| core.ai_config().ok()).unwrap_or_default();
        let style = super::view::field_style(self.theme());
        let lang = self.lang;
        let mut field = |text: &str, placeholder: &str, secure: bool| {
            cx.new(|cx| {
                let mut f = Field::new(placeholder.to_owned(), false, style, window, cx);
                f.tab_stop = true;
                f.secure = secure;
                // The endpoints, region and model are MACHINE_TEXT, the key `spellCheck: false`.
                f.spellcheck = false;
                f.set_text(text, cx);
                f
            })
        };
        let deepl_endpoint = field(&cfg.deepl_endpoint, "https://api-free.deepl.com/v2/translate", false);
        let region = if cfg.microsoft_region.is_empty() { "global" } else { cfg.microsoft_region.as_str() };
        let ms_region = field(region, "global / eastasia", false);
        let custom_url = field(&cfg.custom_base_url, "https://api.deepseek.com/v1", false);
        let custom_model = field(&cfg.custom_model, "deepseek-flash / qwen3.5:9b", false);
        let key = field("", &lang.t("填写 Free (:fx) 或 Pro Auth Key"), true);
        let watch = |cx: &mut Context<Self>, entity: &Entity<Field>, which: TrField| {
            cx.subscribe(entity, move |app, f, event: &FieldEvent, cx| {
                match event {
                    FieldEvent::Changed => {}
                    FieldEvent::Submitted | FieldEvent::Blurred => {
                        let value = f.read(cx).text().to_owned();
                        app.commit_translation_field(which, value, None, cx);
                    }
                    FieldEvent::Pasted if which == TrField::ApiKey => {
                        let value = f.read(cx).text().to_owned();
                        app.commit_translation_field(which, value, None, cx);
                    }
                    FieldEvent::Pasted => {}
                }
                cx.notify();
            })
        };
        let subscriptions = vec![
            watch(cx, &deepl_endpoint, TrField::DeeplEndpoint),
            watch(cx, &ms_region, TrField::MicrosoftRegion),
            watch(cx, &custom_url, TrField::CustomBaseUrl),
            watch(cx, &custom_model, TrField::CustomModel),
            watch(cx, &key, TrField::ApiKey),
        ];
        self.settings.translation.page = Some(TranslationPage {
            provider: if cfg.provider.is_empty() { "google".into() } else { cfg.provider.clone() },
            target: cfg.target_language.clone(),
            auto: if cfg.auto_translate.is_empty() { "manual".into() } else { cfg.auto_translate.clone() },
            deepl_endpoint,
            ms_region,
            custom_url,
            custom_model,
            key,
            note: None,
            testing: false,
            test_result: None,
            clearing_cache: false,
            ai,
            last_key: String::new(),
            _subscriptions: subscriptions,
        });
    }

    /// The page left (another page, or the dialog closed): what was typed and not saved is
    /// saved (`flush`).
    pub(super) fn unmount_translation_page(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings.translation.page.take() else { return };
        let provider = page.provider.clone();
        let typed = [
            (TrField::DeeplEndpoint, &page.deepl_endpoint),
            (TrField::MicrosoftRegion, &page.ms_region),
            (TrField::CustomBaseUrl, &page.custom_url),
            (TrField::CustomModel, &page.custom_model),
        ]
        .map(|(f, e)| (f, e.read(cx).text().to_owned()));
        for (field, value) in typed {
            self.queue_translation_write(Write::Field(field, value, provider.clone()), cx);
        }
        let key = page.key.read(cx).text().trim().to_owned();
        if !key.is_empty() {
            self.queue_translation_write(Write::Key(key, false, provider), cx);
        }
    }

    /// A select of the page (`choose_setting`'s `tr-*` ids).
    pub(super) fn choose_translation_setting(&mut self, id: &str, value: String, cx: &mut Context<Self>) {
        let Some(page) = self.settings.translation.page.as_mut() else { return };
        let change = match id {
            "tr-target" => {
                page.target = value.clone();
                Change::Target(value)
            }
            "tr-auto" => {
                page.auto = value.clone();
                Change::Auto(value)
            }
            "tr-provider" => {
                page.provider = value.clone();
                page.test_result = None;
                page.note = None;
                page.last_key.clear();
                let key = page.key.clone();
                key.update(cx, |f, cx| f.set_text("", cx));
                Change::Provider(value)
            }
            _ => return,
        };
        self.queue_translation_write(Write::Choose(change), cx);
        cx.notify();
    }

    /// `commitField` / `commitKey` (with `keep`: 仍然保存). `shown_for`: the engine the note
    /// is about (the page's engine unless given).
    fn commit_translation_field(&mut self, field: TrField, raw: String, keep: Option<bool>, cx: &mut Context<Self>) {
        let Some(page) = self.settings.translation.page.as_mut() else { return };
        let provider = page.provider.clone();
        if field == TrField::ApiKey {
            let key = raw.trim().to_owned();
            let keep = keep.unwrap_or(false);
            if key.is_empty() || (!keep && key == page.last_key) {
                return;
            }
            page.last_key = key.clone();
            self.queue_translation_write(Write::Key(key, keep, provider), cx);
        } else {
            self.queue_translation_write(Write::Field(field, raw, provider), cx);
        }
    }

    /// 仍然保存.
    pub(super) fn keep_unverified_key(&mut self, key: String, cx: &mut Context<Self>) {
        self.commit_translation_field(TrField::ApiKey, key, Some(true), cx);
    }

    /// 清除密钥.
    pub(super) fn clear_translation_key(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.settings.translation.page.as_mut() {
            page.last_key.clear();
            page.note = None;
            let key = page.key.clone();
            key.update(cx, |f, cx| f.set_text("", cx));
        }
        self.queue_translation_write(Write::ClearKey, cx);
    }

    /// 测试翻译.
    pub(super) fn test_translation(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings.translation.page.as_mut() else { return };
        page.testing = true;
        page.test_result = None;
        let key = page.key.read(cx).text().trim().to_owned();
        self.queue_translation_write(Write::Test((!key.is_empty()).then_some(key)), cx);
        cx.notify();
    }

    /// 清除缓存.
    pub(super) fn clear_translation_cache(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.settings.translation.page.as_mut() else { return };
        if page.clearing_cache {
            return;
        }
        page.clearing_cache = true;
        cx.notify();
        let core = self.mailbox.core.clone();
        let work = cx.background_spawn(crate::app::saves::guarded(async move {
            match core {
                Some(core) => core.clear_translation_cache().map_err(|e| e.to_string()),
                None => Ok(0),
            }
        }));
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |app, cx| {
                if let Some(page) = app.settings.translation.page.as_mut() {
                    page.clearing_cache = false;
                }
                let lang = app.lang;
                match result {
                    Ok(0) => app.toast(ToastKind::Success, lang.t("暂无本地翻译缓存"), None, cx),
                    Ok(n) => app.toast(ToastKind::Success, lang.tf("已清除 {0} 条翻译缓存", &[&n.to_string()]), None, cx),
                    Err(e) => app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 前往配置 AI.
    pub(super) fn open_ai_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_settings_page(super::values::Page::for_tab("ai"), window, cx);
    }

    fn show_translation_note(&mut self, note: Option<Note>) {
        if let Some(page) = self.settings.translation.page.as_mut() {
            page.note = note;
        }
    }

    fn queue_translation_write(&mut self, write: Write, cx: &mut Context<Self>) {
        let before = self.settings.translation.writes.take();
        let task = cx.spawn(async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            run_write(this, cx, write).await;
        });
        self.settings.translation.writes = Some(task);
    }

    /// `save`: the request saved, the configuration as saved back (in memory without a core).
    fn save_translation_request(&mut self, req: SaveTranslationConfigRequest, cx: &mut Context<Self>) -> Task<Result<TranslationConfig, String>> {
        match self.mailbox.core.clone() {
            Some(core) => cx.background_spawn(crate::app::saves::guarded(async move { core.save_translation_config(req).map_err(|e| e.to_string()) })),
            None => {
                let keys = &mut self.settings.translation.sample_keys;
                if let Some(key) = req.api_key.as_deref().map(str::trim) {
                    if matches!(req.provider.as_str(), "deepl" | "microsoft" | "custom_llm") {
                        if key.is_empty() {
                            keys.remove(&req.provider);
                        } else {
                            keys.insert(req.provider.clone(), key.to_owned());
                        }
                    }
                }
                let has_api_key = match req.provider.as_str() {
                    "google" | "bing" => true,
                    "ai" => false,
                    "custom_llm" => keys.contains_key("custom_llm") || loopback(&req.custom_base_url),
                    other => keys.contains_key(other),
                };
                let region = req.microsoft_region.trim();
                Task::ready(Ok(TranslationConfig {
                    provider: req.provider,
                    target_language: req.target_language.trim().to_owned(),
                    auto_translate: req.auto_translate,
                    deepl_endpoint: req.deepl_endpoint.trim().to_owned(),
                    microsoft_region: if region.is_empty() { "global".into() } else { region.to_owned() },
                    custom_base_url: req.custom_base_url.trim().to_owned(),
                    custom_model: req.custom_model.trim().to_owned(),
                    has_api_key,
                }))
            }
        }
    }

    /// `testTranslationConfig` (the stand-in translator without a core).
    fn test_translation_request(&self, req: SaveTranslationConfigRequest) -> futures::future::BoxFuture<'static, Result<TranslationTestResult, String>> {
        use futures::FutureExt;
        match &self.mailbox.core {
            Some(core) => core.test_translation_config(req).map(|r| r.map_err(|e| e.to_string())).boxed(),
            None => {
                let label = waftmail_core::provider_display_name(&req.provider);
                let sample = waftmail_mail_html::pseudo_translate("Hello, your monthly invoice is ready to review.");
                futures::future::ready(Ok(TranslationTestResult {
                    ok: true,
                    translated_sample: sample,
                    detected_language: None,
                    message: format!("{label} 连接成功"),
                    latency_ms: 0,
                }))
                .boxed()
            }
        }
    }
}

impl WaftApp {
    /// `--demo settings-translation-e2e:<base url>`: 翻译 used as a person would, through the
    /// mail core and a local stand-in model (scripts/translation-e2e.sh): the target and policy
    /// chosen, the custom engine chosen and its address and model typed (each saved as the field
    /// is left), a key the model refuses (then 仍然保存), a key it accepts (checked, then saved),
    /// 测试翻译, 清除缓存, 清除密钥, and a model typed but not left before the window closes
    /// (saved as the page goes). Prints what is saved (read back from the core) and what the
    /// page shows after each step as `settings-translation-e2e:` lines.
    pub(super) fn run_translation_settings_e2e(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some("translation"), window, cx);
        self.choose_setting("tr-target", "ja".into(), window, cx);
        self.choose_setting("tr-auto", "always".into(), window, cx);
        self.choose_setting("tr-provider", "custom_llm".into(), window, cx);
        let Some(page) = self.settings.translation.page.as_ref() else { return };
        let key = page.key.clone();
        let model = page.custom_model.clone();
        let typed = [(page.custom_url.clone(), TrField::CustomBaseUrl, url), (model.clone(), TrField::CustomModel, "mock-translate".to_owned())];
        for (field, which, text) in typed {
            field.update(cx, |f, cx| f.set_text(&text, cx));
            self.commit_translation_field(which, text, None, cx);
        }
        // The stand-in model refuses any key with "bad" in it.
        key.update(cx, |f, cx| f.set_text("sk-e2e-bad-key", cx));
        self.commit_translation_field(TrField::ApiKey, "sk-e2e-bad-key".into(), None, cx);
        fn report(app: &mut WaftApp, step: &str, cx: &mut Context<WaftApp>) {
            let cfg = match &app.mailbox.core {
                Some(core) => core.translation_config().unwrap_or_default(),
                None => app.translation_config(),
            };
            let page = app.settings.translation.page.as_ref();
            let note = page.and_then(|p| p.note.clone()).map(|n| format!("{:?} {:?} {:?} unverified {:?}", n.field, n.state, n.message, n.unverified_key));
            let test = page.and_then(|p| p.test_result.clone()).map(|r| format!("ok {} {:?} sample {:?}", r.ok, r.message, r.translated_sample));
            let key_field = page.map(|p| p.key.read(cx).text().len());
            println!(
                "settings-translation-e2e: {step}: saved target {:?} auto {} engine {} {} {} ready {} | page open {} | note {note:?} | test {test:?} | key field {key_field:?} | toasts {:?}",
                cfg.target_language,
                cfg.auto_translate,
                cfg.provider,
                cfg.custom_base_url,
                cfg.custom_model,
                cfg.has_api_key,
                page.is_some(),
                app.toast_titles()
            );
        }
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let pause = |ms| executor.timer(std::time::Duration::from_millis(ms));
            pause(1500).await;
            let _ = this.update(cx, |app, cx| {
                report(app, "a key the model refuses", cx);
                app.keep_unverified_key("sk-e2e-bad-key".into(), cx);
            });
            pause(700).await;
            let _ = this.update(cx, |app, cx| {
                report(app, "仍然保存", cx);
                key.update(cx, |f, cx| f.set_text("sk-e2e-good-key", cx));
                app.commit_translation_field(TrField::ApiKey, "sk-e2e-good-key".into(), None, cx);
            });
            pause(1000).await;
            let _ = this.update(cx, |app, cx| {
                report(app, "a key the model accepts", cx);
                app.test_translation(cx);
            });
            pause(1000).await;
            let _ = this.update(cx, |app, cx| {
                report(app, "测试翻译", cx);
                app.clear_translation_cache(cx);
            });
            pause(700).await;
            let _ = this.update(cx, |app, cx| {
                report(app, "清除缓存", cx);
                app.clear_translation_key(cx);
            });
            pause(700).await;
            let _ = this.update_in(cx, |app, window, cx| {
                report(app, "清除密钥", cx);
                model.update(cx, |f, cx| f.set_text("mock-translate-typed", cx));
                app.close_settings(window, cx);
            });
            pause(900).await;
            let _ = this.update(cx, |app, cx| report(app, "typed, then the window closed", cx));
        })
        .detach();
    }
}

/// One save of the queue, on top of the configuration the last one saved.
async fn run_write(this: WeakEntity<WaftApp>, cx: &mut AsyncApp, write: Write) {
    let lang = match this.update(cx, |app, _| app.lang) {
        Ok(lang) => lang,
        Err(_) => return,
    };
    let saved = |cx: &mut AsyncApp| this.update(cx, |app, _| app.translation_config()).ok();
    let Some(cfg) = saved(cx) else { return };
    match write {
        Write::Choose(change) => {
            let mut req = request(&cfg);
            match change {
                Change::Target(v) => req.target_language = v,
                Change::Auto(v) => req.auto_translate = v,
                Change::Provider(v) => req.provider = v,
            }
            let Ok(save) = this.update(cx, |app, cx| app.save_translation_request(req, cx)) else { return };
            let result = save.await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(cfg) => app.reader.translation.config = Some(cfg),
                    Err(e) => {
                        app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx);
                        // `showChoices`: the selects back to what is saved.
                        let cfg = app.translation_config();
                        if let Some(page) = app.settings.translation.page.as_mut() {
                            page.provider = if cfg.provider.is_empty() { "google".into() } else { cfg.provider };
                            page.target = cfg.target_language;
                            page.auto = if cfg.auto_translate.is_empty() { "manual".into() } else { cfg.auto_translate };
                        }
                    }
                }
                cx.notify();
            });
        }
        Write::Field(field, raw, shown_for) => {
            let value = if field == TrField::MicrosoftRegion && raw.trim().is_empty() { "global".to_owned() } else { raw.trim().to_owned() };
            if field_value(&cfg, field) == value {
                return;
            }
            let note = |state, message: String| Note { field, provider: shown_for.clone(), state, message, latency_ms: None, unverified_key: None };
            let mut req = request(&cfg);
            set_field(&mut req, field, value);
            let working = note(NoteState::Working, lang.t("正在保存…"));
            let Ok(save) = this.update(cx, |app, cx| {
                app.show_translation_note(Some(working));
                cx.notify();
                app.save_translation_request(req, cx)
            }) else {
                return;
            };
            let result = save.await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(cfg) => {
                        app.reader.translation.config = Some(cfg);
                        app.show_translation_note(Some(note(NoteState::Ok, lang.t("已保存"))));
                    }
                    Err(e) if app.settings.translation.page.is_some() => {
                        app.show_translation_note(Some(note(NoteState::Error, lang.diagnostic(&e))));
                    }
                    Err(e) => app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx),
                }
                cx.notify();
            });
        }
        Write::Key(key, keep, shown_for) => {
            let note = |state, message: String, latency_ms, unverified_key| Note {
                field: TrField::ApiKey,
                provider: shown_for.clone(),
                state,
                message,
                latency_ms,
                unverified_key,
            };
            let working = note(NoteState::Working, lang.t(if keep { "正在保存…" } else { "正在验证密钥…" }), None, None);
            let _ = this.update(cx, |app, cx| {
                app.show_translation_note(Some(working));
                cx.notify();
            });
            let mut req = request(&cfg);
            req.api_key = Some(key.clone());
            let checkable = cfg.provider != "custom_llm" || (!cfg.custom_base_url.trim().is_empty() && !cfg.custom_model.trim().is_empty());
            let reject = |message: String, cx: &mut AsyncApp| {
                let _ = this.update(cx, |app, cx| {
                    if app.settings.translation.page.is_some() {
                        app.show_translation_note(Some(note(NoteState::Error, message, None, Some(key.clone()))));
                    } else {
                        let action = Some((lang.t("翻译设置"), MenuAction::OpenSettings("translation")));
                        app.toast(ToastKind::Error, message, action, cx);
                    }
                    cx.notify();
                });
            };
            let mut checked = None;
            if !keep && checkable {
                let Ok(test) = this.update(cx, |app, _| app.test_translation_request(req.clone())) else { return };
                match test.await {
                    Ok(result) if result.ok => checked = Some(result),
                    Ok(result) => return reject(lang.diagnostic(&result.message), cx),
                    Err(e) => return reject(lang.diagnostic(&e), cx),
                }
            }
            let Ok(save) = this.update(cx, |app, cx| app.save_translation_request(req, cx)) else { return };
            match save.await {
                Ok(cfg) => {
                    let _ = this.update(cx, |app, cx| {
                        app.reader.translation.config = Some(cfg);
                        if let Some(page) = app.settings.translation.page.as_ref() {
                            let field = page.key.clone();
                            if field.read(cx).text().trim() == key {
                                field.update(cx, |f, cx| f.set_text("", cx));
                            }
                        }
                        let shown = match &checked {
                            None => note(NoteState::Ok, lang.t("密钥已保存"), None, None),
                            Some(result) => note(NoteState::Ok, lang.t("密钥有效，已保存"), Some(result.latency_ms), None),
                        };
                        app.show_translation_note(Some(shown));
                        cx.notify();
                    });
                }
                Err(e) => reject(lang.diagnostic(&e), cx),
            }
        }
        Write::ClearKey => {
            let mut req = request(&cfg);
            req.api_key = Some(String::new());
            let Ok(save) = this.update(cx, |app, cx| app.save_translation_request(req, cx)) else { return };
            let result = save.await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(cfg) => {
                        app.reader.translation.config = Some(cfg);
                        app.toast(ToastKind::Success, lang.t("已清除翻译服务 API Key"), None, cx);
                    }
                    Err(e) => app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx),
                }
                cx.notify();
            });
        }
        Write::Test(key) => {
            let mut req = request(&cfg);
            req.api_key = key;
            let Ok(test) = this.update(cx, |app, _| app.test_translation_request(req)) else { return };
            let result = test.await.unwrap_or_else(|e| TranslationTestResult {
                ok: false,
                translated_sample: String::new(),
                detected_language: None,
                message: e,
                latency_ms: 0,
            });
            let _ = this.update(cx, |app, cx| {
                if let Some(page) = app.settings.translation.page.as_mut() {
                    page.test_result = Some(result);
                    page.testing = false;
                }
                cx.notify();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_start_from_what_is_saved() {
        let cfg = TranslationConfig { microsoft_region: String::new(), ..Default::default() };
        let req = request(&cfg);
        assert_eq!(req.microsoft_region, "global");
        assert_eq!(req.api_key, None);
        assert_eq!(req.provider, cfg.provider);
    }

    #[test]
    fn loopback_addresses_need_no_key() {
        assert!(loopback("http://localhost:11434/v1"));
        assert!(loopback("http://127.0.0.1:8080"));
        assert!(!loopback("https://api.deepseek.com/v1"));
    }
}
