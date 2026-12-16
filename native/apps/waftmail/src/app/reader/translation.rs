//! Mail translation in the reader, as the WebView reader does it:
//!
//! - the whole conversation (ThreadReader.tsx's `startTranslate` / `showOriginal`, the `T` key
//!   and the toolbar button): every body shown is translated in place, paragraph by paragraph
//!   (SandboxedEmailFrame.tsx's `runLiveTranslation` with `emailTranslator.ts`, ported in
//!   `waftmail_mail_html::document::translation`), in batches of 30 (12 for an AI model, three
//!   at a time), and the subject too. A body shown later (a card expanded, a body made again
//!   for its pictures) is translated when it appears. There is no status bar: the toolbar's
//!   icon turns blue (and pulses while a request runs), and when every request for a mail
//!   failed, an error toast with 翻译设置 says so and the original is shown;
//! - automatic translation (自动翻译外语邮件): a conversation not in spam whose subject and
//!   newest message read as another language is translated as it opens;
//! - the selection's translation panel (MailTextActions.tsx, in `translation_panel.rs`).
//!
//! Requests go to the mail core (`Core::translate_segments`, the desktop's engines and cache).
//! The sample mailbox has no core and no services: there a stand-in translator answers
//! (`waftmail_mail_html::pseudo_translate`, every Latin letter turned into a Chinese one), the
//! one the UI reference (`native/ui-reference/main-window.tsx`) answers with, for screenshots.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;
use futures::FutureExt;
use gpui::{canvas, div, point, prelude::*, px, size, svg, Animation, AnimationExt, AnyElement, Bounds, Context, Pixels, Transformation};
use waftmail_core::models::{TranslateSegmentsRequest, TranslateSegmentsResponse, TranslationConfig};
use waftmail_mail_html::{detect_needs_translation, is_already_in_target};
use waftmail_mail_view::MailBodyState;

use crate::app::toast::ToastKind;
use crate::app::{MenuAction, WaftApp};
use crate::i18n::Lang;
use crate::model::Thread;
use crate::theme::Theme;

#[path = "plain_translation_e2e.rs"]
mod plain_e2e;

/// `TRANSLATION_LANGUAGES`: the code and the Simplified Chinese label of every target offered.
pub(crate) const LANGUAGES: [(&str, &str); 17] = [
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
    ("en", "English（英语）"),
    ("ja", "日本語（日语）"),
    ("ko", "한국어（韩语）"),
    ("fr", "Français（法语）"),
    ("de", "Deutsch（德语）"),
    ("es", "Español（西班牙语）"),
    ("pt", "Português（葡萄牙语）"),
    ("ru", "Русский（俄语）"),
    ("it", "Italiano（意大利语）"),
    ("nl", "Nederlands（荷兰语）"),
    ("pl", "Polski（波兰语）"),
    ("ar", "العربية（阿拉伯语）"),
    ("uk", "Українська（乌克兰语）"),
    ("id", "Bahasa Indonesia（印尼语）"),
    ("ca", "Català（加泰罗尼亚语）"),
];

/// `new Intl.DisplayNames([locale], { type: "language" })` for [`LANGUAGES`] (the Chinese ones
/// by script), as WebKit names them in the other interface languages.
const DISPLAY_NAMES: [(Lang, [&str; 17]); 5] = [
    (Lang::ZhHant, ["簡體中文", "繁體中文", "英文", "日文", "韓文", "法文", "德文", "西班牙文", "葡萄牙文", "俄文", "義大利文", "荷蘭文", "波蘭文", "阿拉伯文", "烏克蘭文", "印尼文", "加泰蘭文"]),
    (Lang::En, ["Chinese, Simplified", "Chinese, Traditional", "English", "Japanese", "Korean", "French", "German", "Spanish", "Portuguese", "Russian", "Italian", "Dutch", "Polish", "Arabic", "Ukrainian", "Indonesian", "Catalan"]),
    (Lang::Ja, ["簡体中国語", "繁体中国語", "英語", "日本語", "韓国語", "フランス語", "ドイツ語", "スペイン語", "ポルトガル語", "ロシア語", "イタリア語", "オランダ語", "ポーランド語", "アラビア語", "ウクライナ語", "インドネシア語", "カタロニア語"]),
    (Lang::Fr, ["chinois simplifié", "chinois traditionnel", "anglais", "japonais", "coréen", "français", "allemand", "espagnol", "portugais", "russe", "italien", "néerlandais", "polonais", "arabe", "ukrainien", "indonésien", "catalan"]),
    (Lang::Es, ["Chino simplificado", "Chino tradicional", "Inglés", "Japonés", "Coreano", "Francés", "Alemán", "Español", "Portugués", "Ruso", "Italiano", "Neerlandés", "Polaco", "Árabe", "Ucraniano", "Indonesio", "Catalán"]),
];

/// `languageLabel(code)` in the interface language.
pub(crate) fn language_label(lang: Lang, code: &str) -> String {
    if code.is_empty() {
        return lang.t("外语");
    }
    if lang != Lang::ZhCn {
        let names = DISPLAY_NAMES.iter().find(|(l, _)| *l == lang).map(|(_, names)| names);
        return LANGUAGES
            .iter()
            .position(|(c, _)| *c == code)
            .and_then(|ix| names.map(|n| n[ix].to_owned()))
            .unwrap_or_else(|| code.to_owned());
    }
    let lower = code.to_lowercase();
    if let Some((_, label)) = LANGUAGES.iter().find(|(c, _)| c.to_lowercase() == lower) {
        return (*label).to_owned();
    }
    let source = if lower.starts_with("zh-tw") || lower.starts_with("zh-hant") {
        "繁體中文"
    } else if lower.starts_with("zh") {
        "中文"
    } else if lower.starts_with("en") {
        "英语"
    } else if lower.starts_with("ja") {
        "日语"
    } else if lower.starts_with("ko") {
        "韩语"
    } else {
        return code.to_owned();
    };
    lang.t(source)
}

/// `interfaceTranslationTarget`: the translation language of an interface language.
pub(crate) fn interface_target(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhCn => "zh-CN",
        Lang::ZhHant => "zh-TW",
        Lang::En => "en",
        Lang::Ja => "ja",
        Lang::Fr => "fr",
        Lang::Es => "es",
    }
}

/// `resolveTranslationTarget`: the chosen target, or the interface's while none is chosen.
pub(crate) fn resolve_target(target: &str, lang: Lang) -> String {
    let chosen = target.trim();
    if !chosen.is_empty() && chosen != "auto" { chosen.to_owned() } else { interface_target(lang).to_owned() }
}

/// JavaScript's `trim()` (white space and line terminators).
pub(crate) fn js_trim(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}')
}

/// A mail's translation state (`EmailTranslationState.status`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Working,
    Done,
    Failed,
}

#[derive(Clone, Debug)]
pub(crate) struct MailState {
    pub status: Status,
    pub error: Option<String>,
}

/// The open conversation's translation (`translation`, `translatedSubject`,
/// `translationStates`).
pub(crate) struct Translation {
    pub thread_id: String,
    pub target: String,
    pub force_refresh: bool,
    /// The subject's translation, once it came.
    pub subject: Option<String>,
    pub states: HashMap<String, MailState>,
    /// The bodies the translation was started in, by message: a body shown later is
    /// translated when it appears.
    bodies: HashMap<String, Weak<RefCell<MailBodyState>>>,
}

#[derive(Default)]
pub(crate) struct TranslationState {
    /// `translationConfig`, read when first needed (the sample mailbox: a fresh database's).
    pub config: Option<TranslationConfig>,
    pub current: Option<Translation>,
    /// The latest run per message (`translationJobRef`): an older run stops at its next step.
    jobs: HashMap<String, u64>,
    job_seq: u64,
    /// `subjectReqRef`.
    subject_req: u64,
    /// `autoCheckedThreadRef`.
    auto_checked: Option<String>,
    /// Counts the icon's swaps, so each change plays its animation once.
    pub icon_turns: u64,
    pub icon_translated: bool,
    /// When the last swap began and where the glyphs were then: a swap that lands mid-swap
    /// starts from where they are (motion's `null` first keyframe).
    icon_swap: Option<(Instant, IconPose)>,
    /// The selection's translation panel (`translation_panel.rs`).
    pub panel: Option<super::translation_panel::Panel>,
    /// The toolbar's translate button, which a press on doesn't close the panel.
    pub button: Rc<Cell<Bounds<Pixels>>>,
    /// Why the panel last closed by itself (the reader scrolled, the window was resized, or a
    /// press landed outside it), so a run that finds it gone can say why.
    pub panel_dismissed: Option<String>,
}

/// One body's run (`runLiveTranslation`): its batches, shared by its lanes.
struct Run {
    message_id: String,
    job: u64,
    body: Weak<RefCell<MailBodyState>>,
    target: String,
    force_refresh: bool,
    batches: Vec<(usize, Vec<String>)>,
    next: Cell<usize>,
    failed: Cell<usize>,
    first_error: RefCell<Option<String>>,
    lanes_left: Cell<usize>,
}

/// The glyphs' places: the CJK mark's x and scale, then the "A"'s (24-unit view box).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct IconPose {
    han_x: f32,
    han_scale: f32,
    latin_x: f32,
    latin_scale: f32,
}

impl IconPose {
    fn at_rest(translated: bool) -> IconPose {
        let (han_x, latin_x) = if translated { (8., -10.) } else { (0., 0.) };
        IconPose { han_x, han_scale: 1., latin_x, latin_scale: 1. }
    }

    /// TranslateToggleIcon's variants `d` (0–1) into a 420ms swap from `from` to the rest
    /// place for `translated`: x eased straight there, the scale through [current, low, 1].
    pub(crate) fn swapping(from: IconPose, translated: bool, d: f32) -> IconPose {
        let to = IconPose::at_rest(translated);
        let ease = |d: f32| cubic_bezier(0.65, 0., 0.35, 1., d);
        let d = d.clamp(0., 1.);
        let dip = |start: f32, low: f32| if d < 0.5 { start + (low - start) * ease(d * 2.) } else { low + (1. - low) * ease((d - 0.5) * 2.) };
        IconPose {
            han_x: from.han_x + (to.han_x - from.han_x) * ease(d),
            han_scale: dip(from.han_scale, 0.62),
            latin_x: from.latin_x + (to.latin_x - from.latin_x) * ease(d),
            latin_scale: dip(from.latin_scale, 0.86),
        }
    }
}

const ICON_SWAP: Duration = Duration::from_millis(420);

/// How far a glyph's layer (the whole 24-unit icon box, scaled by `s` about the box's centre
/// (12, 12), as GPUI scales an image) moves, in view box units, so the glyph lands where motion
/// puts it: moved `x` and scaled by `s` about its own centre (`centre`, `centre`).
fn glyph_layer_shift(x: f32, s: f32, centre: f32) -> (f32, f32) {
    let gap = (1. - s) * (centre - 12.);
    (x + gap, gap)
}

/// `cubic-bezier(x1, y1, x2, y2)` at `x`.
pub(crate) fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    // The curve starts at (0, 0) and ends at (1, 1) exactly.
    if x <= 0. {
        return 0.;
    }
    if x >= 1. {
        return 1.;
    }
    let curve = |a: f32, b: f32, t: f32| 3. * a * t * (1. - t) * (1. - t) + 3. * b * t * t * (1. - t) + t * t * t;
    let (mut lo, mut hi) = (0f32, 1f32);
    for _ in 0..40 {
        let mid = (lo + hi) / 2.;
        if curve(x1, x2, mid) < x { lo = mid } else { hi = mid }
    }
    curve(y1, y2, (lo + hi) / 2.)
}

impl WaftApp {
    /// `translationConfig`.
    pub(crate) fn translation_config(&mut self) -> TranslationConfig {
        if self.reader.translation.config.is_none() {
            let config = match &self.mailbox.core {
                Some(core) => core.translation_config().unwrap_or_else(|e| {
                    eprintln!("[reader] the translation settings could not be read: {e}");
                    TranslationConfig::default()
                }),
                None => TranslationConfig::default(),
            };
            self.reader.translation.config = Some(config);
        }
        self.reader.translation.config.clone().unwrap_or_default()
    }

    /// `defaultTargetLang`.
    pub(crate) fn default_translation_target(&mut self) -> String {
        let config = self.translation_config();
        resolve_target(&config.target_language, self.lang)
    }

    /// A batch for the engine: the core's, or the stand-in translator without one.
    pub(crate) fn translation_request(&self, req: TranslateSegmentsRequest) -> BoxFuture<'static, Result<TranslateSegmentsResponse, String>> {
        match &self.mailbox.core {
            Some(core) => core.translate_segments(req).map(|r| r.map_err(|e| e.to_string())).boxed(),
            None => async move {
                Ok(TranslateSegmentsResponse {
                    translations: req.segments.iter().map(|s| Some(waftmail_mail_html::pseudo_translate(s))).collect(),
                    detected_language: None,
                    provider: "google".into(),
                    provider_label: "Google 翻译".into(),
                    from_cache: false,
                })
            }
            .boxed(),
        }
    }

    /// Whether the open conversation is shown translated (`translationTarget`).
    pub(crate) fn translation_target(&self) -> Option<&str> {
        let current = self.reader.translation.current.as_ref()?;
        (self.selected.as_deref() == Some(current.thread_id.as_str())).then_some(current.target.as_str())
    }

    /// The subject shown (`displaySubject`): its translation while the conversation is shown
    /// translated and one came.
    pub(crate) fn display_subject(&self, th: &Thread) -> String {
        match self.reader.translation.current.as_ref() {
            Some(current) if current.thread_id == th.id => current.subject.clone().unwrap_or_else(|| th.subject.clone()),
            _ => th.subject.clone(),
        }
    }

    /// `translationSummary.status`: working while any mail is, else done when any is, else
    /// failed when any failed.
    pub(crate) fn translation_summary(&self) -> Option<MailState> {
        let current = self.reader.translation.current.as_ref()?;
        let states: Vec<&MailState> = current.states.values().collect();
        let pick = |status| states.iter().find(|s| s.status == status).map(|s| (*s).clone());
        pick(Status::Working).or_else(|| pick(Status::Done)).or_else(|| pick(Status::Failed))
    }

    fn set_icon_translated(&mut self, translated: bool) {
        let tr = &mut self.reader.translation;
        if tr.icon_translated != translated {
            let now = Instant::now();
            let from = match tr.icon_swap {
                Some((since, from)) => IconPose::swapping(from, tr.icon_translated, now.duration_since(since).as_secs_f32() / ICON_SWAP.as_secs_f32()),
                None => IconPose::at_rest(tr.icon_translated),
            };
            tr.icon_translated = translated;
            tr.icon_turns += 1;
            tr.icon_swap = Some((now, from));
        }
    }

    /// ThreadReader's `toggleHandler` for the whole conversation: the original when it is
    /// shown translated, else the translation into the default target.
    pub(crate) fn toggle_mail_translation(&mut self, cx: &mut Context<Self>) {
        if self.translation_target().is_some() {
            self.show_original(cx);
        } else {
            let target = self.default_translation_target();
            self.start_translate(target, false, cx);
        }
    }

    /// `startTranslate`: every body shown into `target` (again, when already translated), and
    /// the subject unless it is already in that language.
    pub(crate) fn start_translate(&mut self, target: String, force_refresh: bool, cx: &mut Context<Self>) {
        let Some(thread) = self.selected_thread().cloned() else { return };
        if self.reader.thread.as_ref().is_none_or(|v| v.thread_id != thread.id) {
            return;
        }
        let tr = &mut self.reader.translation;
        let (subject, states) = match tr.current.take() {
            Some(previous) if previous.thread_id == thread.id => (previous.subject, previous.states),
            _ => (None, HashMap::new()),
        };
        tr.current = Some(Translation {
            thread_id: thread.id.clone(),
            target: target.clone(),
            force_refresh,
            subject,
            states,
            bodies: HashMap::new(),
        });
        tr.subject_req += 1;
        let req_id = tr.subject_req;
        self.set_icon_translated(true);
        if !thread.subject.is_empty() && !is_already_in_target(&thread.subject, &target) {
            let request = self.translation_request(TranslateSegmentsRequest {
                message_id: format!("{}:subject", thread.id),
                target_lang: target,
                segments: vec![thread.subject.clone()],
                force_refresh,
            });
            cx.spawn(async move |this, cx| {
                let Ok(response) = request.await else { return };
                let _ = this.update(cx, |app, cx| {
                    if req_id != app.reader.translation.subject_req {
                        return;
                    }
                    let text = response.translations.first().cloned().flatten();
                    if let (Some(text), Some(current)) = (text, app.reader.translation.current.as_mut()) {
                        if !js_trim(&text).is_empty() {
                            current.subject = Some(js_trim(&text).to_owned());
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
        } else if let Some(current) = self.reader.translation.current.as_mut() {
            current.subject = None;
        }
        self.sync_translation(cx);
        cx.notify();
    }

    /// `showOriginal`: every body back to its original text, the subject too.
    pub(crate) fn show_original(&mut self, cx: &mut Context<Self>) {
        self.reader.translation.subject_req += 1;
        self.reader.translation.current = None;
        self.set_icon_translated(false);
        let bodies: Vec<(String, Rc<RefCell<MailBodyState>>)> = self
            .reader
            .thread
            .iter()
            .flat_map(|v| v.cards.iter())
            .filter_map(|c| Some((c.msg.id.clone(), c.body.clone()?)))
            .collect();
        for (id, body) in bodies {
            self.next_translation_job(&id);
            body.borrow_mut().doc.restore_translation();
        }
        cx.notify();
    }

    fn next_translation_job(&mut self, message_id: &str) -> u64 {
        let tr = &mut self.reader.translation;
        tr.job_seq += 1;
        tr.jobs.insert(message_id.to_owned(), tr.job_seq);
        tr.job_seq
    }

    fn run_is_current(&self, run: &Run) -> bool {
        self.reader.translation.jobs.get(&run.message_id) == Some(&run.job)
    }

    /// Before each frame: a conversation opened (its translation forgotten, automatic
    /// translation checked once), and bodies shown since the translation started translated.
    pub(crate) fn sync_translation(&mut self, cx: &mut Context<Self>) {
        let thread_id = self.reader.thread.as_ref().map(|v| v.thread_id.clone());
        if self.reader.translation.current.as_ref().is_some_and(|c| Some(&c.thread_id) != thread_id.as_ref()) {
            self.reader.translation.current = None;
            self.reader.translation.subject_req += 1;
            self.reader.translation.jobs.clear();
            self.set_icon_translated(false);
        }
        let Some(thread_id) = thread_id else { return };
        if self.reader.translation.auto_checked.as_deref() != Some(thread_id.as_str()) {
            let config = self.translation_config();
            let thread = self.selected_thread().filter(|t| t.id == thread_id).cloned();
            if let Some(thread) = thread.filter(|t| config.auto_translate == "always" && t.folder != "spam") {
                self.reader.translation.auto_checked = Some(thread_id.clone());
                let tail = self.reader.thread.as_ref().and_then(|v| v.cards.last()).map(|c| {
                    if c.msg.text_body.is_empty() { c.msg.snippet.clone() } else { c.msg.text_body.clone() }
                });
                if let Some(tail) = tail {
                    let target = self.default_translation_target();
                    if detect_needs_translation(&format!("{}\n{}", thread.subject, tail), &target) {
                        self.start_translate(target, false, cx);
                        return;
                    }
                }
            }
        }
        let Some(current) = self.reader.translation.current.as_mut() else { return };
        let mut fresh = Vec::new();
        let mut unlaid = false;
        for card in self.reader.thread.iter().flat_map(|v| v.cards.iter()) {
            match &card.body {
                Some(body) => {
                    let known = current.bodies.get(&card.msg.id).and_then(Weak::upgrade);
                    if known.is_some_and(|b| Rc::ptr_eq(&b, body)) {
                        continue;
                    }
                    // As the frame is translated once it has loaded: a body not laid out yet
                    // has no styles, and which elements are blocks (the paragraphs) depends on
                    // them and on its width. It is translated after its first layout.
                    if body.borrow().doc.reader_layout().column_width < 1. {
                        unlaid = true;
                    } else {
                        fresh.push((card.msg.id.clone(), body.clone()));
                    }
                }
                // A folded card's body is gone, and its run with it.
                None => {
                    current.bodies.remove(&card.msg.id);
                    if current.states.get(&card.msg.id).is_some_and(|s| s.status == Status::Working) {
                        current.states.remove(&card.msg.id);
                    }
                }
            }
        }
        for (id, body) in fresh {
            self.start_body_translation(id, &body, cx);
        }
        if unlaid {
            // The next frame lays it out; look again after it.
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(16)).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
    }

    /// `runLiveTranslation` for one body.
    fn start_body_translation(&mut self, message_id: String, body: &Rc<RefCell<MailBodyState>>, cx: &mut Context<Self>) {
        let job = self.next_translation_job(&message_id);
        let provider = self.translation_config().provider;
        let Some(current) = self.reader.translation.current.as_mut() else {
            body.borrow_mut().doc.restore_translation();
            return;
        };
        current.bodies.insert(message_id.clone(), Rc::downgrade(body));
        let segments = body.borrow_mut().doc.begin_translation(&current.target);
        if segments.is_empty() {
            current.states.insert(message_id, MailState { status: Status::Done, error: None });
            cx.notify();
            return;
        }
        current.states.insert(message_id.clone(), MailState { status: Status::Working, error: None });
        // An AI service answers each batch slowly but takes several at once.
        let llm = provider == "ai" || provider == "custom_llm";
        let (batch, lanes) = if llm { (12, 3) } else { (30, 1) };
        let batches: Vec<(usize, Vec<String>)> =
            segments.chunks(batch).enumerate().map(|(i, chunk)| (i * batch, chunk.to_vec())).collect();
        let lanes = lanes.min(batches.len());
        let run = Rc::new(Run {
            message_id,
            job,
            body: Rc::downgrade(body),
            target: current.target.clone(),
            force_refresh: current.force_refresh,
            batches,
            next: Cell::new(0),
            failed: Cell::new(0),
            first_error: RefCell::new(None),
            lanes_left: Cell::new(lanes),
        });
        for _ in 0..lanes {
            let run = run.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    let ix = run.next.get();
                    let Some((start, segments)) = run.batches.get(ix).cloned() else { break };
                    run.next.set(ix + 1);
                    let request = TranslateSegmentsRequest {
                        message_id: run.message_id.clone(),
                        target_lang: run.target.clone(),
                        segments,
                        force_refresh: run.force_refresh,
                    };
                    let Ok(Some(future)) = this.update(cx, |app, _| app.run_is_current(&run).then(|| app.translation_request(request)))
                    else {
                        return;
                    };
                    let result = future.await;
                    let carry_on = this
                        .update(cx, |app, cx| {
                            if !app.run_is_current(&run) {
                                return false;
                            }
                            match result {
                                Ok(response) => {
                                    if let Some(body) = run.body.upgrade() {
                                        let count = run.batches[ix].1.len();
                                        let mut body = body.borrow_mut();
                                        for (i, text) in response.translations.iter().enumerate().take(count) {
                                            if let Some(text) = text.as_deref().filter(|t| !js_trim(t).is_empty()) {
                                                body.doc.apply_translation(start + i, text);
                                            }
                                        }
                                    }
                                    cx.notify();
                                }
                                Err(error) => {
                                    run.failed.set(run.failed.get() + 1);
                                    run.first_error.borrow_mut().get_or_insert(error);
                                }
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !carry_on {
                        return;
                    }
                }
                let _ = this.update(cx, |app, cx| {
                    run.lanes_left.set(run.lanes_left.get() - 1);
                    if run.lanes_left.get() == 0 && app.run_is_current(&run) {
                        app.finish_body_translation(&run, cx);
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// The end of a run: when every batch failed, the original again and the error.
    fn finish_body_translation(&mut self, run: &Run, cx: &mut Context<Self>) {
        let failed = run.failed.get() > 0 && run.failed.get() == run.batches.len();
        if failed {
            if let Some(body) = run.body.upgrade() {
                body.borrow_mut().doc.restore_translation();
            }
        }
        let lang = self.lang;
        let first_error = run.first_error.borrow().clone();
        if let Some(current) = self.reader.translation.current.as_mut() {
            let state = if failed {
                MailState { status: Status::Failed, error: Some(first_error.unwrap_or_else(|| lang.t("翻译失败，请重试"))) }
            } else {
                MailState { status: Status::Done, error: first_error }
            };
            current.states.insert(run.message_id.clone(), state);
        }
        // A failure is reported once, and the original shown.
        if let Some(MailState { status: Status::Failed, error }) = self.translation_summary() {
            let title = error.filter(|e| !e.is_empty()).unwrap_or_else(|| lang.t("翻译失败"));
            self.toast(ToastKind::Error, title, Some((lang.t("翻译设置"), MenuAction::OpenSettings("translation"))), cx);
            self.show_original(cx);
        }
        cx.notify();
    }

    /// The toolbar's translate icon (TranslateToggleIcon.tsx): lucide's `Languages` in two
    /// glyphs that trade places when the mail is shown translated, blue then, pulsing while a
    /// request runs.
    pub(crate) fn translate_toggle_icon(&self, t: &Theme) -> AnyElement {
        self.translate_toggle_icon_at(t, 15., t.ink_2, true)
    }

    /// The same icon `side` px square, `rest` while the mail isn't translated; `toolbar` keeps
    /// the reader toolbar button's bounds (逐封处理's bar draws it at 16px, app/flow.rs).
    pub(crate) fn translate_toggle_icon_at(&self, t: &Theme, side: f32, rest: gpui::Rgba, toolbar: bool) -> AnyElement {
        let tr = &self.reader.translation;
        let translated = tr.icon_translated;
        let color = if self.translation_target().is_some() { t.accent } else { rest };
        // `side` px for the 24-unit view box.
        let unit = side / 24.;
        // Every layer is the whole 24-unit icon box, so the strokes land on the pixels WebKit's
        // one `<svg>` puts them on.
        let layer = |name: &'static str| svg().path(format!("icons/{name}.svg")).absolute().left_0().top_0().size(px(side)).text_color(color);
        // x: 0 → 8 (CJK), 0 → -10 (A); scale through 0.62 and 0.86 on the way. Motion scales
        // each glyph's group about its own centre (its fill box: the CJK mark's (8, 8), the
        // "A"'s (17, 17)); the layer scales about the icon's (12, 12), so it moves by the gap.
        let shift = move |x: f32, s: f32, centre: f32| {
            let (dx, dy) = glyph_layer_shift(x, s, centre);
            Transformation::scale(size(s, s)).with_translation(point(px(dx * unit), px(dy * unit)))
        };
        let turns = tr.icon_turns;
        // Under Reduce Motion the glyphs' `x` and `scale` jump (framer's positional keys).
        let swapping = tr.icon_swap.filter(|(since, _)| since.elapsed() < ICON_SWAP && !crate::motion::reduced_motion());
        let glyphs: Vec<AnyElement> = match swapping {
            // At rest: one icon, as React's `<svg>` with its groups where motion left them.
            None => vec![layer(if translated { "languages-translated" } else { "languages" }).into_any_element()],
            // While they swap, each glyph on a layer of its own (GPUI moves whole images).
            Some((_, from)) => vec![
                layer("languages-han")
                    .with_animation(("translate-han", turns as usize), Animation::new(ICON_SWAP), move |s, d| {
                        let p = IconPose::swapping(from, translated, d);
                        s.with_transformation(shift(p.han_x, p.han_scale, 8.))
                    })
                    .into_any_element(),
                layer("languages-latin")
                    .with_animation(("translate-latin", turns as usize), Animation::new(ICON_SWAP), move |s, d| {
                        let p = IconPose::swapping(from, translated, d);
                        s.with_transformation(shift(p.latin_x, p.latin_scale, 17.))
                    })
                    .into_any_element(),
            ],
        };
        let button = tr.button.clone();
        // The 34 x 31 button around the icon.
        let bounds = canvas(
            move |b, _, _| button.set(Bounds::new(point(b.left() - px(9.5), b.top() - px(8.)), size(px(34.), px(31.)))),
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let icon = div().relative().flex_none().size(px(side)).children(glyphs).when(toolbar, |d| d.child(bounds));
        if !crate::motion::reduced_motion() && self.translation_summary().is_some_and(|s| s.status == Status::Working) {
            // `animate-pulse`: opacity 1 → 0.5 → 1 every 2s (at rest under Reduce Motion).
            icon.with_animation("translate-pulse", Animation::new(Duration::from_secs(2)).repeat(), |d, t| {
                let e = |x: f32| cubic_bezier(0.4, 0., 0.6, 1., x);
                d.opacity(if t < 0.5 { 1. - 0.5 * e(t * 2.) } else { 0.5 + 0.5 * e((t - 0.5) * 2.) })
            })
            .into_any_element()
        } else {
            icon.into_any_element()
        }
    }

    /// `--demo reader-translate`: the toolbar's translate button pressed (with the stand-in
    /// translator in the sample mailbox).
    pub(crate) fn translation_demo(&mut self, cx: &mut Context<Self>) {
        self.toggle_mail_translation(cx);
        // WebKit's reference is captured once the click's swap has finished. The app's
        // `--snapshot` (ui_snapshot.rs) runs this demo's timer on a test clock that falls
        // behind the real one the swap runs on, firing it moments before the capture, so the
        // still shows where the swap ends (the swap itself: the icon's unit tests).
        self.reader.translation.icon_swap = None;
    }

    /// `--demo reader-translate-auto`: 自动翻译外语邮件 chosen (in memory), then the open
    /// conversation looked at again as if just opened; prints whether it was translated.
    pub(crate) fn translation_auto_demo(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let mut config = self.translation_config();
        config.auto_translate = "always".into();
        self.reader.translation.config = Some(config);
        self.reader.translation.auto_checked = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(900)).await;
            let _ = this.update(cx, |app, _| {
                let subject = app.selected_thread().map(|t| app.display_subject(t)).unwrap_or_default();
                let translated = app.reader.thread.iter().flat_map(|v| v.cards.iter()).filter_map(|c| c.body.as_ref()).any(|b| b.borrow().doc.is_translated());
                println!("reader-translate-auto: target {:?} body-translated {translated} subject {subject:?}", app.translation_target());
            });
        })
        .detach();
    }

    /// `--demo reader-translate-e2e[:<base url>]`: the open conversation translated, a folded
    /// message opened while it is (it is translated as it appears), then the original shown
    /// again. Prints, per body shown, its text, frame height and whether its DOM is back
    /// exactly, and the subject, as `reader-translate-e2e:` lines. With a base URL (and the
    /// mail core), the engine is first set, through the core as the settings page sets it, to
    /// a custom OpenAI-compatible model there (scripts/translation-e2e.sh runs a local one).
    pub(crate) fn translation_e2e(&mut self, llm: Option<String>, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(url) = llm else { return self.translation_e2e_run(window, cx) };
        let Some(core) = self.mailbox.core.clone() else {
            println!("reader-translate-e2e: no mail core; the engine stays as it is");
            return self.translation_e2e_run(window, cx);
        };
        let request = waftmail_core::models::SaveTranslationConfigRequest {
            provider: "custom_llm".into(),
            target_language: String::new(),
            auto_translate: "manual".into(),
            deepl_endpoint: String::new(),
            microsoft_region: "global".into(),
            custom_base_url: url,
            custom_model: "mock-translate".into(),
            api_key: None,
        };
        let save = cx.background_spawn(crate::app::saves::guarded(async move { core.save_translation_config(request) }));
        cx.spawn_in(window, async move |this, cx| {
            let saved = save.await;
            let _ = this.update_in(cx, |app, window, cx| match saved {
                Ok(cfg) => {
                    println!("reader-translate-e2e: engine {} at {} ready {}", cfg.provider, cfg.custom_base_url, cfg.has_api_key);
                    app.reader.translation.config = Some(cfg);
                    app.translation_e2e_run(window, cx);
                }
                Err(e) => println!("reader-translate-e2e: the engine could not be saved: {e}"),
            });
        })
        .detach();
    }

    fn translation_e2e_run(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        type Snapshot = Vec<(String, String, String, f32)>;
        fn snapshot(app: &WaftApp) -> Snapshot {
            app.reader
                .thread
                .iter()
                .flat_map(|v| v.cards.iter())
                .filter_map(|c| {
                    let body = c.body.as_ref()?.borrow();
                    Some((c.msg.id.clone(), body.doc.body_fingerprint(), body.doc.body_text_content(), body.doc.reader_layout().frame_height))
                })
                .collect()
        }
        let before = snapshot(self);
        let subject = self.selected_thread().map(|t| t.subject.clone()).unwrap_or_default();
        println!("reader-translate-e2e: bodies {} subject {subject:?}", before.len());
        self.toggle_mail_translation(cx);
        cx.spawn_in(window, async move |this, cx| {
            let executor = cx.background_executor().clone();
            let pause = |ms| executor.timer(Duration::from_millis(ms));
            pause(900).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let shown = app.selected_thread().map(|t| app.display_subject(t)).unwrap_or_default();
                let status = app.translation_summary().map(|s| format!("{:?}", s.status));
                println!(
                    "reader-translate-e2e: translated subject {shown:?} status {status:?} icon-active {} toasts {:?}",
                    app.translation_target().is_some(),
                    app.toast_titles()
                );
                for (id, _, text, height) in snapshot(app) {
                    let was = before.iter().find(|b| b.0 == id);
                    println!(
                        "reader-translate-e2e: translated {id} height {:?} -> {height} text-changed {} sample {:?}",
                        was.map(|b| b.3),
                        was.is_some_and(|b| b.2 != text),
                        text.trim().chars().take(24).collect::<String>()
                    );
                }
                // A folded message opened now is translated as it appears.
                let folded = app.reader.thread.as_ref().and_then(|v| v.cards.iter().position(|c| c.body.is_none()));
                if let Some(ix) = folded {
                    app.toggle_card(ix, window, cx);
                }
            });
            pause(900).await;
            let opened = this
                .update(cx, |app, _| {
                    for (id, _, text, height) in snapshot(app) {
                        if !before.iter().any(|b| b.0 == id) {
                            println!(
                                "reader-translate-e2e: opened-while-translated {id} height {height} translated {} sample {:?}",
                                app.reader.thread.iter().flat_map(|v| v.cards.iter()).any(|c| c.msg.id == id
                                    && c.body.as_ref().is_some_and(|b| b.borrow().doc.is_translated())),
                                text.trim().chars().take(24).collect::<String>()
                            );
                        }
                    }
                    snapshot(app)
                })
                .unwrap_or_default();
            let _ = this.update(cx, |app, cx| app.toggle_mail_translation(cx));
            pause(900).await;
            let _ = this.update(cx, |app, _| {
                let shown = app.selected_thread().map(|t| app.display_subject(t)).unwrap_or_default();
                println!("reader-translate-e2e: original subject {shown:?} icon-active {}", app.translation_target().is_some());
                for (id, fingerprint, text, height) in snapshot(app) {
                    match before.iter().find(|b| b.0 == id) {
                        Some(was) => println!(
                            "reader-translate-e2e: restored {id} dom-identical {} text-identical {} height {} -> {height}",
                            was.1 == fingerprint,
                            was.2 == text,
                            was.3
                        ),
                        None => println!(
                            "reader-translate-e2e: restored {id} (opened while translated) translated-before {} translated-now {}",
                            opened.iter().any(|o| o.0 == id),
                            app.reader.thread.iter().flat_map(|v| v.cards.iter()).any(|c| c.msg.id == id
                                && c.body.as_ref().is_some_and(|b| b.borrow().doc.is_translated()))
                        ),
                    }
                }
                println!("reader-translate-e2e: translating again (the engine's answers are cached)");
            });
            let _ = this.update(cx, |app, cx| app.toggle_mail_translation(cx));
            pause(900).await;
            let _ = this.update(cx, |app, _| {
                let status = app.translation_summary().map(|s| format!("{:?}", s.status));
                let shown = snapshot(app);
                let translated = app.reader.thread.iter().flat_map(|v| v.cards.iter()).filter_map(|c| c.body.as_ref()).filter(|b| b.borrow().doc.is_translated()).count();
                println!("reader-translate-e2e: translated again status {status:?} bodies translated {translated} of {}", shown.len());
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_named_as_the_reader_names_them() {
        assert_eq!(language_label(Lang::ZhCn, "en"), "English（英语）");
        assert_eq!(language_label(Lang::ZhCn, "ZH-cn"), "简体中文");
        assert_eq!(language_label(Lang::ZhCn, "zh-Hant-HK"), "繁體中文");
        assert_eq!(language_label(Lang::ZhCn, "zh-SG"), "中文");
        assert_eq!(language_label(Lang::ZhCn, "en-GB"), "英语");
        assert_eq!(language_label(Lang::ZhCn, "th"), "th");
        assert_eq!(language_label(Lang::ZhCn, ""), "外语");
        assert_eq!(language_label(Lang::En, "zh-CN"), "Chinese, Simplified");
        assert_eq!(language_label(Lang::Fr, "ca"), "catalan");
        assert_eq!(language_label(Lang::ZhHant, "ja"), "日文");
    }

    #[test]
    fn the_default_target_follows_the_interface_until_one_is_chosen() {
        assert_eq!(resolve_target("", Lang::ZhCn), "zh-CN");
        assert_eq!(resolve_target("auto", Lang::ZhHant), "zh-TW");
        assert_eq!(resolve_target(" ja ", Lang::En), "ja");
        assert_eq!(resolve_target("", Lang::Es), "es");
    }

    #[test]
    fn the_icon_eases_as_css_does() {
        let ease = |x| cubic_bezier(0.65, 0., 0.35, 1., x);
        assert_eq!(ease(0.), 0.);
        assert!((ease(1.) - 1.).abs() < 1e-4);
        assert!((ease(0.5) - 0.5).abs() < 1e-3);
        assert!(ease(0.25) < 0.25 && ease(0.75) > 0.75);
    }

    #[test]
    fn a_glyph_layer_lands_where_motion_puts_the_glyph() {
        // Motion: p -> c + s (p - c) + (x, 0). GPUI: p -> 12 + t + s (p - 12).
        for (x, s, c) in [(0., 1., 8.), (8., 1., 8.), (3.2, 0.62, 8.), (-10., 1., 17.), (-4.5, 0.86, 17.)] {
            let (tx, ty) = glyph_layer_shift(x, s, c);
            for (px_, py) in [(2f32, 5f32), (14., 14.), (12., 22.), (22., 12.)] {
                let motion = (c + s * (px_ - c) + x, c + s * (py - c));
                let gpui = (12. + tx + s * (px_ - 12.), 12. + ty + s * (py - 12.));
                assert!((motion.0 - gpui.0).abs() < 1e-4 && (motion.1 - gpui.1).abs() < 1e-4, "{x} {s} {c}: {motion:?} {gpui:?}");
            }
        }
    }

    #[test]
    fn a_toggle_mid_swap_reverses_from_where_the_glyphs_are() {
        let rest = IconPose::at_rest(false);
        let halfway = IconPose::swapping(rest, true, 0.3);
        assert!(halfway.han_x > 0. && halfway.han_x < 8. && halfway.han_scale < 1.);
        // Toggled back there: the reverse starts at the same place, without a jump.
        let back = IconPose::swapping(halfway, false, 0.);
        assert_eq!(back, halfway);
        // It goes on towards the original side, through the dip, and ends at rest.
        assert!(IconPose::swapping(halfway, false, 0.25).han_x < halfway.han_x);
        assert_eq!(IconPose::swapping(halfway, false, 1.), rest);
        assert_eq!(IconPose::swapping(rest, true, 1.), IconPose::at_rest(true));
    }
}
