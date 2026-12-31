//! What the AI features of the reader share (src/lib/aiStream.ts, AiFailureNotice.tsx,
//! AiQuickSetup.tsx, KeyPageLink.tsx): answers that arrive as they are written and the Stop
//! that ends them, a failure said in plain words with the one thing to do next, and setting
//! AI up where it was asked for.
//!
//! Answers come from the mail core (`assistant.rs`, the desktop's `ai.rs`); the sample mailbox
//! has no core and no network, so there a stand-in writes a short answer piece by piece (and
//! stops when told), and setup is kept in memory (settings/ai.rs).

use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::future::Future;
use std::rc::Rc;
use std::sync::Mutex;
use std::time::Duration;

use futures::future::BoxFuture;
use futures::{FutureExt, StreamExt};
use gpui::{
    canvas, div, percentage, prelude::*, px, Animation, AnimationExt, AnyElement, App, BackgroundExecutor, Bounds, Context, Div, Entity,
    Focusable, FontWeight, Global, MouseButton, MouseDownEvent, Pixels, Rgba, Subscription, Task, Transformation, WeakEntity, Window,
};
use waftmail_core::assistant::{AiFailure, AiFailureKind};
use waftmail_core::models::{AiConfig, AiProviderConfig, AiTestResult, SaveAiConfigRequest};

use crate::app::settings::ai::{key_page, on_this_computer, provider_settings, AI_PRESETS};
use crate::app::settings::field::{Field, FieldEvent, FieldStyle};
pub(crate) use crate::app::mail::controls::{press_button, Size, Variant};
use crate::app::WaftApp;
use crate::i18n::Lang;
use crate::theme::{shadows, Theme};
use crate::widgets::icon;

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

/// `bg-[rgba(220,38,38,0.1)]` of failures.
pub const FAILURE_BG: Rgba = rgba(220, 38, 38, 0.1);

/// `needsSetup`: fixed by changing the service, key or model, so offered as setup.
pub fn needs_setup(kind: AiFailureKind) -> bool {
    matches!(kind, AiFailureKind::Setup | AiFailureKind::Key | AiFailureKind::Quota | AiFailureKind::Model | AiFailureKind::Region)
}

/// `worthRetrying`: might work if tried again as it is.
pub fn worth_retrying(kind: AiFailureKind) -> bool {
    matches!(
        kind,
        AiFailureKind::RateLimited
            | AiFailureKind::Timeout
            | AiFailureKind::Network
            | AiFailureKind::Server
            | AiFailureKind::Rejected
            | AiFailureKind::Output
            | AiFailureKind::App
    )
}

/// A fresh id for one request (`requestId`), which Stop names.
pub fn request_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Requests the sample mailbox's stand-in was told to stop.
static SAMPLE_STOPPED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// `stop`: ends the answer `request_id` is writing (the core's, or the stand-in's).
pub fn stop(request_id: &str) {
    if !waftmail_core::Core::ai_cancel(request_id) {
        SAMPLE_STOPPED.lock().unwrap().get_or_insert_with(HashSet::new).insert(request_id.to_owned());
    }
}

/// The sample mailbox's stand-in for a model: `answer` written four characters at a time,
/// 30ms apart, until done or stopped.
pub fn sample_answer(
    executor: BackgroundExecutor,
    request_id: String,
    answer: String,
    on_text: impl Fn(&str) + Send + Sync + 'static,
) -> impl Future<Output = Result<String, AiFailure>> + Send + 'static {
    async move {
        let chars: Vec<char> = answer.chars().collect();
        for piece in chars.chunks(4) {
            executor.timer(Duration::from_millis(30)).await;
            if SAMPLE_STOPPED.lock().unwrap().as_mut().is_some_and(|s| s.remove(&request_id)) {
                return Err(AiFailure { kind: AiFailureKind::Cancelled, message: "已停止".into(), detail: String::new() });
            }
            on_text(&piece.iter().collect::<String>());
        }
        Ok(answer)
    }
}

/// Runs a request that streams its answer (`streamAi`): `on_piece` with each piece as it is
/// written, then `on_done` with the result. Both run on the window's thread; pieces still on
/// their way once the result is in are dropped (the result is what to keep).
pub fn stream<E: 'static, T: Send + 'static, F, S>(
    cx: &mut Context<E>,
    start: S,
    on_piece: impl Fn(&mut E, &str, &mut Context<E>) + 'static,
    on_done: impl FnOnce(&mut E, Result<T, AiFailure>, &mut Context<E>) + 'static,
) where
    F: Future<Output = Result<T, AiFailure>> + Send + 'static,
    S: FnOnce(Box<dyn Fn(&str) + Send + Sync>) -> F,
{
    let (request, rx) = start_stream(start);
    cx.spawn(async move |this, cx| {
        let Some(result) = pump(request, rx, |piece| this.update(cx, |view, cx| on_piece(view, piece, cx)).is_ok()).await else { return };
        let _ = this.update(cx, |view, cx| on_done(view, result, cx));
    })
    .detach();
}

/// [`stream`] for an owner that needs the window when the result is in (to put it in an
/// editor).
pub fn stream_in<E: 'static, T: Send + 'static, F, S>(
    window: &Window,
    cx: &mut Context<E>,
    start: S,
    on_piece: impl Fn(&mut E, &str, &mut Context<E>) + 'static,
    on_done: impl FnOnce(&mut E, Result<T, AiFailure>, &mut Window, &mut Context<E>) + 'static,
) where
    F: Future<Output = Result<T, AiFailure>> + Send + 'static,
    S: FnOnce(Box<dyn Fn(&str) + Send + Sync>) -> F,
{
    let (request, rx) = start_stream(start);
    cx.spawn_in(window, async move |this, cx| {
        let Some(result) = pump(request, rx, |piece| this.update(cx, |view, cx| on_piece(view, piece, cx)).is_ok()).await else { return };
        let _ = this.update_in(cx, |view, window, cx| on_done(view, result, window, cx));
    })
    .detach();
}

fn start_stream<T, F, S>(start: S) -> (F, futures::channel::mpsc::UnboundedReceiver<String>)
where
    F: Future<Output = Result<T, AiFailure>> + Send + 'static,
    S: FnOnce(Box<dyn Fn(&str) + Send + Sync>) -> F,
{
    let (tx, rx) = futures::channel::mpsc::unbounded::<String>();
    let request = start(Box::new(move |piece: &str| {
        let _ = tx.unbounded_send(piece.to_owned());
    }));
    (request, rx)
}

/// The pieces handed to `piece` while the request runs (none once it returns false: the
/// owner is gone), then the result.
async fn pump<T, F: Future<Output = Result<T, AiFailure>>>(
    request: F,
    mut rx: futures::channel::mpsc::UnboundedReceiver<String>,
    mut piece: impl FnMut(&str) -> bool,
) -> Option<Result<T, AiFailure>> {
    let mut request = Box::pin(request.fuse());
    let mut open = true;
    loop {
        if !open {
            return Some(request.await);
        }
        futures::select_biased! {
            result = request => return Some(result),
            next = rx.next() => match next {
                Some(next) => {
                    if !piece(&next) {
                        return None;
                    }
                }
                None => open = false,
            },
        }
    }
}

/// `AiFailureNotice`: the message in plain words, with 更新密钥 / 修改 AI 设置 (`on_setup`) when
/// setup fixes it, else 重试 (`on_retry`) when trying again might. Nothing for a stop.
pub fn failure_notice<E: 'static>(
    t: &Theme,
    lang: Lang,
    id: &'static str,
    failure: &AiFailure,
    on_retry: Option<Box<dyn Fn(&mut E, &mut Window, &mut Context<E>)>>,
    on_setup: Option<Box<dyn Fn(&mut E, &mut Window, &mut Context<E>)>>,
    cx: &mut Context<E>,
) -> Option<AnyElement> {
    if failure.kind == AiFailureKind::Cancelled {
        return None;
    }
    let setup = on_setup.filter(|_| needs_setup(failure.kind));
    let retry = on_retry.filter(|_| setup.is_none() && worth_retrying(failure.kind));
    let action = |id: &'static str, label: String, run: Box<dyn Fn(&mut E, &mut Window, &mut Context<E>)>, cx: &mut Context<E>| {
        div()
            .id(id)
            .flex_none()
            .font_weight(FontWeight::MEDIUM)
            .hover(|s| s.underline())
            .child(label)
            .on_click(cx.listener(move |app, _, window, cx| run(app, window, cx)))
    };
    let setup_label = lang.t(if failure.kind == AiFailureKind::Key { "更新密钥" } else { "修改 AI 设置" });
    Some(
        div()
            .id(id)
            .flex()
            .items_start()
            .gap(px(6.))
            .rounded(px(8.))
            .bg(FAILURE_BG)
            .px(px(10.))
            .py(px(6.))
            .text_size(px(12.))
            .line_height(px(16.5))
            .text_color(t.red)
            .child(div().mt(px(1.)).child(icon("alert-circle", 14., t.red)))
            .child(div().min_w_0().flex_1().break_words().child(lang.diagnostic(&failure.message)))
            .when_some(setup, |d, run| d.child(action("ai-failure-setup", setup_label, run, cx)))
            .when_some(retry, |d, run| d.child(action("ai-failure-retry", lang.t("重试"), run, cx)))
            // `title={failure.detail || undefined}`: the system's tool tip.
            .when(!failure.detail.is_empty(), |d| crate::app::title_tip::title(d, failure.detail.clone().into(), if t.dark { &crate::theme::DARK } else { &crate::theme::LIGHT }))
            .into_any_element(),
    )
}

/// The spinner of a request in progress (`LoaderCircle animate-spin`), still under Reduce
/// Motion (index.css's `prefers-reduced-motion` rule).
pub fn spinner(id: &'static str, size: f32, color: Rgba) -> AnyElement {
    if crate::motion::reduced_motion() {
        return icon("loader-circle", size, color).into_any_element();
    }
    icon("loader-circle", size, color)
        .with_animation(id, Animation::new(Duration::from_secs(1)).repeat(), |svg, d| svg.with_transformation(Transformation::rotate(percentage(d))))
        .into_any_element()
}

/// `KeyPageLink`: where the chosen service's keys are made, opened in the browser.
pub fn key_page_link(t: &Theme, lang: Lang, id: &'static str, service: &str) -> Option<Div> {
    let (name, url) = key_page(service)?;
    // A Chinese name sits in the sentence without spaces around it.
    let han = name.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    let text = if han { lang.tf("前往{0}获取密钥", &[&lang.t(name)]) } else { lang.tf("前往 {0} 获取密钥", &[name]) };
    Some(
        div().flex().child(
            // A `<button>`: text wrapped in a narrow place is centred (`text-align: center`).
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(2.))
                .text_center()
                .text_size(px(12.))
                .line_height(px(17.4545))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.accent_text)
                .hover(|s| s.underline())
                .child(text)
                .child(icon("external-link", 12., t.accent_text))
                .on_click(move |_, _, cx| cx.open_url(url)),
        ),
    )
}

/// A checkbox as WebKit draws one on macOS: a rounded square, the accent with a white tick
/// when checked.
pub fn check_box(t: &Theme, checked: bool) -> Div {
    // WebKit's macOS checkbox: 12px, a grey ring and a shaded line under its top edge.
    let (ring, shade, fill) = if t.dark {
        (gpui::rgb(0x9a9b9e), gpui::rgb(0x5c5c5c), gpui::rgb(0x1e1e1e))
    } else {
        (gpui::rgb(0x808080), gpui::rgb(0xbfbfbf), gpui::rgb(0xffffff))
    };
    div()
        .flex_none()
        .relative()
        .size(px(12.))
        .rounded(px(3.5))
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |d| d.bg(t.accent).child(icon("check", 9., gpui::white().into())))
        .when(!checked, |d| {
            d.border_1()
                .border_color(ring)
                .bg(fill)
                .child(div().absolute().top_0().left(px(2.)).right(px(2.)).h(px(1.)).bg(shade))
        })
}

/// A field's text style at `size`px (`text-xs`, `text-[12px]`): the placeholder in `placeholder`.
pub fn field_style(t: &Theme, size: f32, line_height: f32, placeholder: Rgba) -> FieldStyle {
    let (selection, selection_inactive) = if t.dark {
        (gpui::rgb(0x3f638b).into(), gpui::rgb(0x464646).into())
    } else {
        (gpui::rgb(0xb3d7ff).into(), gpui::rgb(0xdcdcdc).into())
    };
    FieldStyle { size, line_height, color: t.ink, placeholder, selection, selection_inactive }
}

/// Where AI is set up from: the main window, or a compose window, which goes through the
/// main one (so both see the same service).
pub trait AiHost: Sized + 'static {
    fn ai_theme(&self) -> &'static Theme;
    fn ai_lang(&self) -> Lang;
    /// `aiConfig` as last read or saved.
    fn host_ai_config(&mut self, cx: &mut Context<Self>) -> AiConfig;
    /// `testAiConnection`.
    fn host_ai_test(&mut self, req: SaveAiConfigRequest, cx: &mut Context<Self>) -> BoxFuture<'static, Result<AiTestResult, String>>;
    /// `saveAiConfig`.
    fn host_ai_save(&mut self, req: SaveAiConfigRequest, cx: &mut Context<Self>) -> Task<Result<AiConfig, String>>;
    /// The settings as saved, kept as the ones in use.
    fn host_ai_saved(&mut self, cfg: AiConfig, cx: &mut Context<Self>);
}

impl AiHost for WaftApp {
    fn ai_theme(&self) -> &'static Theme {
        self.theme()
    }

    fn ai_lang(&self) -> Lang {
        self.lang
    }

    fn host_ai_config(&mut self, _: &mut Context<Self>) -> AiConfig {
        self.ai_config()
    }

    fn host_ai_test(&mut self, req: SaveAiConfigRequest, _: &mut Context<Self>) -> BoxFuture<'static, Result<AiTestResult, String>> {
        self.ai_test_request(req)
    }

    fn host_ai_save(&mut self, req: SaveAiConfigRequest, cx: &mut Context<Self>) -> Task<Result<AiConfig, String>> {
        self.ai_save_request(req, cx)
    }

    fn host_ai_saved(&mut self, cfg: AiConfig, cx: &mut Context<Self>) {
        self.settings.ai.config = Some(cfg);
        cx.notify();
    }
}

/// The main window's app, for the compose windows' AI (set when a compose window opens).
pub(crate) struct MainAi(pub WeakEntity<WaftApp>);

impl Global for MainAi {}

/// The main window's app, while it is open.
pub(crate) fn main_app(cx: &App) -> Option<Entity<WaftApp>> {
    cx.try_global::<MainAi>().and_then(|main| main.0.upgrade())
}

/// `requestSettings("ai")` from another window: 设置 › AI 与安全 in the main window, brought
/// forward.
pub(crate) fn open_ai_settings(cx: &mut App) {
    let Some(main) = main_app(cx) else { return };
    main.update(cx, |app, cx| {
        app.with_main_window(cx, |app, window, cx| {
            window.activate_window();
            app.open_settings(Some("ai"), window, cx);
        })
    });
}

/// Where a quick setup lives, so its fields and buttons can find it again.
pub type SetupSlot<H = WaftApp> = fn(&mut H) -> Option<&mut QuickSetup<H>>;
/// What to do once AI works (`onReady`).
pub type SetupReady<H = WaftApp> = fn(&mut H, &mut Window, &mut Context<H>);

/// `AiQuickSetup`'s state.
pub struct QuickSetup<H: 'static = WaftApp> {
    pub id: &'static str,
    pub intro: Option<String>,
    pub preset: String,
    pub base_url: Entity<Field>,
    pub model: Entity<Field>,
    provider_configs: BTreeMap<String, AiProviderConfig>,
    extra_body: Option<String>,
    thinking_enabled: bool,
    pub key: Entity<Field>,
    pub more: bool,
    pub busy: bool,
    pub result: Option<AiTestResult>,
    last_tried: String,
    /// The service select's box, and its menu while open (the highlighted row).
    select_bounds: Rc<Cell<Bounds<Pixels>>>,
    pub select_open: Option<usize>,
    ready: SetupReady<H>,
    _subscriptions: Vec<Subscription>,
}

/// AiQuickSetup, for any [`AiHost`].
pub trait QuickSetupHost: AiHost {
    /// A quick setup for `slot`, starting from the saved service; the key field takes the
    /// focus.
    fn new_quick_setup(
        &mut self,
        id: &'static str,
        intro: Option<String>,
        slot: SetupSlot<Self>,
        ready: SetupReady<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> QuickSetup<Self> {
        let cfg = self.host_ai_config(cx);
        let t = self.ai_theme();
        let mut provider_configs = cfg.provider_configs.clone();
        provider_configs.insert(cfg.provider_preset.clone(), cfg.provider_config());
        let style = field_style(&t, 12., 18., t.ink_3);
        let preset = if cfg.provider_preset.is_empty() { "deepseek".to_owned() } else { cfg.provider_preset.clone() };
        let base = if cfg.base_url.is_empty() { AI_PRESETS[0].2.to_owned() } else { cfg.base_url.clone() };
        let model_name = if cfg.model.is_empty() { AI_PRESETS[0].3.to_owned() } else { cfg.model.clone() };
        let mut field = |text: &str, placeholder: &str, secure: bool| {
            cx.new(|cx| {
                let mut f = Field::new(placeholder.to_owned(), false, style, window, cx);
                f.secure = secure;
                // AiQuickSetup's address and model are MACHINE_TEXT, its key a password.
                f.spellcheck = false;
                f.set_text(text, cx);
                f
            })
        };
        let base_url = field(&base, "https://api.example.com/v1", false);
        let model = field(&model_name, "model-name", false);
        let key = field("", "", true);
        let edited = move |app: &mut Self, event: &FieldEvent, cx: &mut Context<Self>| {
            if *event == FieldEvent::Changed {
                if let Some(setup) = slot(app) {
                    setup.result = None;
                }
                cx.notify();
            }
        };
        let subscriptions = vec![
            cx.subscribe(&base_url, move |app, _, event: &FieldEvent, cx| edited(app, event, cx)),
            cx.subscribe(&model, move |app, _, event: &FieldEvent, cx| edited(app, event, cx)),
            cx.subscribe_in(&key, window, move |app, f, event: &FieldEvent, window, cx| {
                let typed = f.read(cx).text().trim().to_owned();
                let Some(setup) = slot(app) else { return };
                let filled = !setup.base_url.read(cx).text().trim().is_empty() && !setup.model.read(cx).text().trim().is_empty();
                let fresh = typed != setup.last_tried;
                match event {
                    FieldEvent::Pasted if !typed.is_empty() && filled => app.connect_quick_setup(slot, Some(typed), window, cx),
                    FieldEvent::Blurred if !typed.is_empty() && fresh && app.quick_setup_can_connect(slot, cx) => {
                        app.connect_quick_setup(slot, Some(typed), window, cx)
                    }
                    FieldEvent::Submitted if app.quick_setup_can_connect(slot, cx) => app.connect_quick_setup(slot, None, window, cx),
                    _ => {}
                }
                cx.notify();
            }),
        ];
        let focus = key.read(cx).focus_handle(cx);
        window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        QuickSetup {
            id,
            intro,
            more: preset == "custom",
            preset,
            base_url,
            model,
            key,
            provider_configs,
            extra_body: cfg.extra_body,
            thinking_enabled: cfg.thinking_enabled,
            busy: false,
            result: None,
            last_tried: String::new(),
            select_bounds: Rc::new(Cell::new(Bounds::default())),
            select_open: None,
            ready,
            _subscriptions: subscriptions,
        }
    }

    /// `savedKey`: the key saved for this service and address can be used again.
    fn quick_setup_saved_key(&mut self, slot: SetupSlot<Self>, cx: &mut Context<Self>) -> bool {
        let cfg = self.host_ai_config(cx);
        let Some(setup) = slot(self) else { return false };
        cfg.has_api_key && cfg.provider_preset == setup.preset && cfg.base_url == setup.base_url.read(cx).text().trim()
    }

    /// `canConnect`.
    fn quick_setup_can_connect(&mut self, slot: SetupSlot<Self>, cx: &mut Context<Self>) -> bool {
        let saved = self.quick_setup_saved_key(slot, cx);
        let Some(setup) = slot(self) else { return false };
        let base = setup.base_url.read(cx).text().trim().to_owned();
        let needs_key = !saved && setup.preset != "ollama" && !on_this_computer(&base);
        !setup.busy && !base.is_empty() && !setup.model.read(cx).text().trim().is_empty() && (!needs_key || !setup.key.read(cx).text().trim().is_empty())
    }

    /// `choose`: a service from the select (its address and model, but for 自定义).
    fn choose_quick_setup_preset(&mut self, slot: SetupSlot<Self>, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = slot(self) else { return };
        setup.select_open = None;
        if setup.busy || setup.preset == id { return; }
        setup.provider_configs.insert(setup.preset.clone(), AiProviderConfig {
            base_url: setup.base_url.read(cx).text().trim().to_owned(),
            model: setup.model.read(cx).text().trim().to_owned(),
            extra_body: setup.extra_body.clone(),
            thinking_enabled: setup.thinking_enabled,
        });
        let profile = provider_settings(&id, &setup.provider_configs);
        setup.base_url.update(cx, |f, cx| f.set_text(&profile.base_url, cx));
        setup.model.update(cx, |f, cx| f.set_text(&profile.model, cx));
        setup.extra_body = profile.extra_body;
        setup.thinking_enabled = profile.thinking_enabled;
        setup.last_tried.clear();
        setup.key.update(cx, |f, cx| f.set_text("", cx));
        if id == "custom" {
            setup.more = true;
        }
        setup.preset = id;
        setup.result = None;
        let focus = setup.key.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// `connect`: tested with the typed key (else the saved one), then saved with AI on, and
    /// `onReady`.
    fn connect_quick_setup(&mut self, slot: SetupSlot<Self>, typed: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let auto = self.host_ai_config(cx).auto_analyze_phishing;
        let Some(setup) = slot(self) else { return };
        if setup.busy {
            return;
        }
        let typed = typed.unwrap_or_else(|| setup.key.read(cx).text().trim().to_owned());
        setup.last_tried = typed.clone();
        let request = SaveAiConfigRequest {
            enabled: true,
            provider_preset: setup.preset.clone(),
            base_url: setup.base_url.read(cx).text().trim().to_owned(),
            model: setup.model.read(cx).text().trim().to_owned(),
            auto_analyze_phishing: auto,
            // Empty would delete a saved key; none keeps it.
            api_key: (!typed.is_empty()).then_some(typed),
            extra_body: setup.extra_body.clone(),
            thinking_enabled: Some(setup.thinking_enabled),
        };
        setup.busy = true;
        setup.result = None;
        let ready = setup.ready;
        let test = self.host_ai_test(request.clone(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let tested = test.await.unwrap_or_else(|e| AiTestResult { ok: false, message: e, detail: String::new(), latency_ms: 0 });
            if !tested.ok {
                let _ = this.update(cx, |app, cx| {
                    if let Some(setup) = slot(app) {
                        setup.busy = false;
                        setup.result = Some(tested);
                    }
                    cx.notify();
                });
                return;
            }
            let Ok(save) = this.update(cx, |app, cx| app.host_ai_save(request, cx)) else { return };
            let saved = save.await;
            let _ = this.update_in(cx, |app, window, cx| {
                match saved {
                    Ok(cfg) => {
                        app.host_ai_saved(cfg, cx);
                        if let Some(setup) = slot(app) {
                            setup.busy = false;
                            let key = setup.key.clone();
                            key.update(cx, |f, cx| f.set_text("", cx));
                        }
                        ready(app, window, cx);
                    }
                    Err(e) => {
                        if let Some(setup) = slot(app) {
                            setup.busy = false;
                            setup.result = Some(AiTestResult { ok: false, message: e, detail: String::new(), latency_ms: 0 });
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// `AiQuickSetup`: the line, the service, the key and 连接, a failed test, the key page
    /// and 地址与模型 (the address and model).
    fn render_quick_setup(&mut self, slot: SetupSlot<Self>, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.ai_theme();
        let lang = self.ai_lang();
        let saved = self.quick_setup_saved_key(slot, cx);
        let can_connect = self.quick_setup_can_connect(slot, cx);
        let setup = slot(self)?;
        let id = setup.id;
        let placeholder = if saved {
            lang.t("••••••••（已保存）")
        } else if setup.preset == "ollama" {
            lang.t("本地 Ollama 可留空")
        } else {
            lang.t("粘贴 API 密钥")
        };
        if setup.key.read(cx).placeholder() != placeholder.as_str() {
            setup.key.update(cx, |f, cx| f.set_placeholder(placeholder, cx));
        }
        let control = if t.dark { rgba(255, 255, 255, 0.085) } else { rgba(15, 18, 28, 0.055) };
        let control_hover = if t.dark { rgba(255, 255, 255, 0.13) } else { rgba(15, 18, 28, 0.09) };
        let field = |f: &Entity<Field>, cx: &mut Context<Self>| {
            let focused = f.read(cx).is_focused(window);
            div()
                .h(px(32.))
                .rounded(px(7.))
                .border_1()
                .border_color(if focused { t.accent } else { t.border })
                .bg(t.paper)
                .px(px(8.))
                .flex()
                .items_center()
                .child(f.clone())
        };
        let label = AI_PRESETS.iter().find(|p| p.0 == setup.preset).map(|p| lang.t(p.1)).unwrap_or_else(|| setup.preset.clone());
        let bounds = setup.select_bounds.clone();
        let select = div()
            .id(("ai-setup-select", id.len()))
            .relative()
            .h(px(32.))
            .w_full()
            .rounded(px(7.))
            .bg(control)
            .hover(|s| s.bg(control_hover))
            .flex()
            .items_center()
            .pl(px(10.))
            .pr(px(28.))
            .text_size(px(13.))
            .text_color(t.ink)
            .child(div().line_height(px(18.)).whitespace_nowrap().child(label))
            .child(div().absolute().right(px(8.)).top(px(9.)).child(icon("chevrons-up-down", 14., t.ink_3)))
            .child(canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .on_click(cx.listener(move |app, _, _, cx| {
                if let Some(setup) = slot(app) {
                    setup.select_open = Some(AI_PRESETS.iter().position(|p| p.0 == setup.preset).unwrap_or(0));
                    cx.notify();
                }
            }));
        let busy = setup.busy;
        let connect_label = lang.t(if busy { "连接中…" } else { "连接" });
        let connect = div()
            .id(("ai-setup-connect", id.len()))
            .flex_none()
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(7.))
            .bg(t.accent)
            .shadow(shadows(&t.shadow_sm))
            .text_color(gpui::white())
            .text_size(px(13.))
            .line_height(px(19.5))
            .font_weight(FontWeight::MEDIUM)
            .when(!can_connect, |d| d.opacity(0.45))
            .when(busy, |d| d.child(spinner("ai-setup-spin", 14., gpui::white().into())))
            .child(connect_label)
            .when(can_connect, |d| d.on_click(cx.listener(move |app, _, window, cx| app.connect_quick_setup(slot, None, window, cx))));
        let failed = setup.result.as_ref().filter(|r| !r.ok).map(|r| {
            div()
                .id(("ai-setup-failure", id.len()))
                // `title={result.detail || undefined}`: the system's tool tip.
                .when(!r.detail.is_empty(), |d| crate::app::title_tip::title(d, r.detail.clone().into(), t))
                .flex()
                .items_start()
                .gap(px(6.))
                .rounded(px(8.))
                .bg(FAILURE_BG)
                .px(px(10.))
                .py(px(6.))
                .text_size(px(12.))
                .line_height(px(16.5))
                .text_color(t.red)
                .child(div().mt(px(1.)).child(icon("alert-circle", 14., t.red)))
                .child(div().min_w_0().break_words().child(lang.diagnostic(&r.message)))
        });
        let more = setup.more;
        let toggle = div()
            .id(("ai-setup-more", id.len()))
            .ml_auto()
            .flex()
            .items_center()
            .gap(px(2.))
            // A `<button>`: "Address and model" wrapped in the popover is centred.
            .text_center()
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(t.ink_3)
            .hover(|s| s.text_color(t.ink))
            .child(lang.t("地址与模型"))
            .child(icon("chevron-down", 12., t.ink_3).with_transformation(Transformation::rotate(percentage(if more { 0.5 } else { 0. }))))
            .on_click(cx.listener(move |app, _, _, cx| {
                if let Some(setup) = slot(app) {
                    setup.more = !setup.more;
                    cx.notify();
                }
            }));
        let links = div().flex().items_center().justify_between().gap(px(8.)).children(key_page_link(&t, lang, "ai-setup-key-page", &setup.preset)).child(toggle);
        let address = more.then(|| div().flex().flex_col().gap(px(6.)).child(field(&setup.base_url, cx)).child(field(&setup.model, cx)));
        let intro = setup.intro.clone().unwrap_or_else(|| lang.t("选一个 AI 服务，粘贴它的密钥就能用。密钥只保存在这台电脑上。"));
        let key = setup.key.clone();
        Some(
            div()
                .relative()
                .rounded(px(12.))
                .bg(t.wash)
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .text_size(px(13.))
                .text_color(t.ink_2)
                .child(div().line_height(px(19.5)).child(intro))
                .child(select)
                .child(div().flex().items_center().gap(px(6.)).child(field(&key, cx).flex_1().min_w_0()).child(connect))
                .children(failed)
                .child(links)
                .children(address)
                .into_any_element(),
        )
    }

    /// The service select's menu while it is open, as WebKit opens a `<select>` (an NSMenu
    /// over the box, the chosen row over it), in window coordinates: the owner puts it in a
    /// layer over the whole window.
    fn render_quick_setup_menu(&mut self, slot: SetupSlot<Self>, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.ai_theme();
        let lang = self.ai_lang();
        const ITEM: f32 = 22.;
        const PAD: f32 = 5.;
        let viewport = window.viewport_size();
        let setup = slot(self)?;
        let highlighted = setup.select_open?;
        let (anchor, current) = (setup.select_bounds.get(), setup.preset.clone());
        let labels: Vec<String> = AI_PRESETS.iter().map(|p| lang.t(p.1)).collect();
        let widest = labels.iter().map(|l| crate::compose::exact::text_width(window, l, 13., FontWeight::NORMAL)).fold(0., f32::max);
        let width = (widest + 22. + 20. + 2. * PAD).max(f32::from(anchor.size.width) + 10.).ceil();
        let height = AI_PRESETS.len() as f32 * ITEM + 2. * PAD;
        let chosen = AI_PRESETS.iter().position(|p| p.0 == current).unwrap_or(0);
        let mut top = f32::from(anchor.top()) + (f32::from(anchor.size.height) - ITEM) / 2. - PAD - chosen as f32 * ITEM;
        top = top.min(f32::from(viewport.height) - height - 6.).max(6.);
        let left = (f32::from(anchor.left()) - 22. + 7. - PAD).max(6.).min(f32::from(viewport.width) - width - 6.);
        let items = AI_PRESETS.iter().zip(labels).enumerate().map(|(ix, (preset, label))| {
            let lit = ix == highlighted;
            let id = preset.0.to_owned();
            div()
                .id(("ai-setup-choice", ix))
                .relative()
                .h(px(ITEM))
                .flex()
                .items_center()
                .pl(px(22.))
                .pr(px(20.))
                .rounded(px(5.))
                .text_size(px(13.))
                .line_height(px(16.))
                .whitespace_nowrap()
                .text_color(if lit { gpui::white().into() } else { t.ink })
                .when(lit, |d| d.bg(t.accent))
                .when(ix == chosen, |d| {
                    d.child(div().absolute().left(px(6.)).top(px(5.)).child(icon("check", 12., if lit { gpui::white().into() } else { t.ink })))
                })
                .child(label)
                .on_mouse_move(cx.listener(move |app, _, _, cx| {
                    if let Some(s) = slot(app) {
                        if s.select_open != Some(ix) {
                            s.select_open = Some(ix);
                            cx.notify();
                        }
                    }
                }))
                .on_click(cx.listener(move |app, _, window, cx| app.choose_quick_setup_preset(slot, id.clone(), window, cx)))
        });
        Some(
            div()
                .id("ai-setup-select-layer")
                .absolute()
                .size_full()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |app, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if let Some(s) = slot(app) {
                            s.select_open = None;
                        }
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(top))
                        .left(px(left))
                        .w(px(width))
                        .p(px(PAD))
                        .rounded(px(10.))
                        .bg(Theme::over(t.menu_bg, if t.dark { gpui::rgb(0x22242b) } else { gpui::rgb(0xffffff) }))
                        .shadow(shadows(&t.menu_shadow))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .children(items),
                )
                .into_any_element(),
        )
    }
}

impl<H: AiHost> QuickSetupHost for H {}

/// What a quick setup or answer needs of a config (`aiReady`).
pub fn ready(cfg: &AiConfig) -> bool {
    crate::app::settings::ai::ai_ready(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AiFailureNotice: 更新密钥 / 修改 AI 设置 for setup, key, quota, model and region; 重试
    /// for the passing troubles; neither for too long and refused (cancelled shows nothing).
    #[test]
    fn failures_offer_what_the_notice_offers() {
        use AiFailureKind::*;
        let all = [Setup, Key, Quota, RateLimited, Model, Region, TooLong, Refused, Timeout, Network, Server, Rejected, Output, Cancelled, App];
        let setup: Vec<_> = all.into_iter().filter(|k| needs_setup(*k)).collect();
        let retry: Vec<_> = all.into_iter().filter(|k| worth_retrying(*k)).collect();
        assert_eq!(setup, [Setup, Key, Quota, Model, Region]);
        assert_eq!(retry, [RateLimited, Timeout, Network, Server, Rejected, Output, App]);
    }
}
