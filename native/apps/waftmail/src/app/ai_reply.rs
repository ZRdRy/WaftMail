//! AiReplyPopover (src/components/AiReplyPopover.tsx, src/lib/aiReplyPresets.ts): the
//! reader toolbar's AI button (and the I key) opens a popover under it that drafts a reply to
//! the open conversation's latest message with a quick reply or the user's own points, in the
//! tone chosen, to the sender or to everyone. The model's words show as they are written, 停止
//! ends them, and the finished draft opens in a compose window as a reply.
//!
//! The popover's state lives on while it is closed (a reply being written still opens), as the
//! React component's does; it starts again for another conversation.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    actions, canvas, div, prelude::*, px, AnimationExt, AnyElement, Bounds, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, ScrollHandle, Subscription, Window,
};
use waftmail_core::assistant::{AiFailure, AiFailureKind};
use waftmail_core::models::{AiReplyPreset, AiReplyRequest, AiReplyResponse, AiReplySettings, MessageDetail};

use super::ai_ui::{self, QuickSetup, QuickSetupHost};
use super::settings::field::{Field, FieldEvent};
use super::settings::values::Change;
use super::toast::ToastKind;
use super::WaftApp;
use crate::compose::{reply, ComposePartial, ReplyMode};
use crate::i18n::Lang;
use crate::theme::{shadows, Theme};
use crate::widgets::{icon, seg};

actions!(ai_reply, [AiReply]);

/// `w-80`.
const WIDTH: f32 = 320.;

/// What the toolbar's button and the popover keep (on the reader's state).
#[derive(Default)]
pub(crate) struct AiReplyState {
    /// The toolbar button's bounds, which the popover hangs from.
    pub button: Rc<Cell<Bounds<Pixels>>>,
    pub popover: Option<ReplyPopover>,
}

pub(crate) struct ReplyPopover {
    pub open: bool,
    /// The conversation it answers, its latest message and the address it was received at.
    thread_id: String,
    msg: MessageDetail,
    own: String,
    /// `replyFields(…, "reply")`'s recipients, and everyone `replyAll` reaches.
    reply_to: Vec<String>,
    everyone: Vec<String>,
    pub to_all: bool,
    /// Null follows the default tone.
    pub tone_id: Option<String>,
    pub prompt: Entity<Field>,
    /// The request on screen (its number and id); pieces and results of any other are ignored.
    running: Option<(usize, String)>,
    jobs: usize,
    pub written: String,
    pub failure: Option<AiFailure>,
    pub fixing: bool,
    setup: Option<QuickSetup>,
    last_ask: Option<(Option<AiReplyPreset>, String)>,
    focus: FocusHandle,
    written_scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl ReplyPopover {
    pub fn generating(&self) -> bool {
        self.running.is_some()
    }

    /// AiQuickSetup is shown in place of the choices.
    pub fn setting_up(&self) -> bool {
        self.setup.is_some()
    }

    fn can_reply_all(&self) -> bool {
        self.everyone.len() > self.reply_to.len()
    }

    fn mode(&self) -> ReplyMode {
        if self.to_all && self.can_reply_all() {
            ReplyMode::ReplyAll
        } else {
            ReplyMode::Reply
        }
    }
}

/// `defaultAiReply()`: the choices every new install starts with, in the interface language.
pub fn default_ai_reply(lang: Lang) -> AiReplySettings {
    let preset = |id: &str, label: &str, prompt: &str| AiReplyPreset { id: id.into(), label: lang.t(label), prompt: lang.t(prompt) };
    AiReplySettings {
        quick_replies: vec![
            preset("confirm", "礼貌确认", "礼貌确认收到并同意/配合推进"),
            preset("followup", "追问细节", "礼貌追问关键细节、时间节点或下一步行动"),
            preset("thanks", "真诚致谢", "真诚致谢并简洁收尾"),
            preset("decline", "委婉拒绝", "温和得体地婉拒或暂缓"),
        ],
        tones: vec![
            preset("professional", "专业得体", "专业、克制、礼貌"),
            preset("concise", "简明扼要", "简明扼要、直接切入重点"),
            preset("friendly", "亲切自然", "温暖自然、有人情味但保持得体"),
        ],
        default_tone: "professional".into(),
        guidance: String::new(),
    }
}

/// `startingTone`: the default if it still exists, else the first one.
fn starting_tone(prefs: &AiReplySettings) -> Option<&AiReplyPreset> {
    prefs.tones.iter().find(|t| t.id == prefs.default_tone).or(prefs.tones.first())
}

/// `audienceOf`: "Name <address>" for each address, using the names the message gives.
pub fn audience_of(msg: &MessageDetail, addresses: &[String]) -> Vec<String> {
    let people: Vec<_> = std::iter::once(&msg.from).chain(msg.reply_to.iter().flatten()).chain(&msg.to).chain(&msg.cc).collect();
    addresses
        .iter()
        .map(|address| {
            let key = address.trim().to_lowercase();
            let name = people.iter().find(|p| p.email.trim().to_lowercase() == key).map(|p| p.name.trim().to_owned());
            match name {
                Some(name) if !name.is_empty() && name.to_lowercase() != key => format!("{name} <{address}>"),
                _ => address.clone(),
            }
        })
        .collect()
}

/// `addressSeparator`: the Chinese and Japanese comma, a comma elsewhere.
fn address_separator(lang: Lang) -> &'static str {
    if matches!(lang, Lang::ZhCn | Lang::ZhHant | Lang::Ja) {
        "、"
    } else {
        ", "
    }
}

/// `addressLine`: up to three addresses, then a count.
pub fn address_line(addresses: &[String], lang: Lang) -> String {
    let sep = address_separator(lang);
    if addresses.len() <= 3 {
        return addresses.join(sep);
    }
    lang.tf("{0} 等 {1} 人", &[&addresses[..2].join(sep), &addresses.len().to_string()])
}

/// Where the popover's quick setup lives.
fn popover_setup(app: &mut WaftApp) -> Option<&mut QuickSetup> {
    app.reader.ai_reply.popover.as_mut()?.setup.as_mut()
}

/// `setUp`: once AI works, whatever was asked before setup is asked again.
fn popover_setup_ready(app: &mut WaftApp, _: &mut Window, cx: &mut Context<WaftApp>) {
    let Some(p) = app.reader.ai_reply.popover.as_mut() else { return };
    p.fixing = false;
    p.setup = None;
    let again = p.failure.is_some();
    cx.notify();
    if again {
        app.retry_ai_reply(cx);
    }
}

impl WaftApp {
    /// The reply settings (`aiReplyOf`).
    pub(crate) fn ai_reply_prefs(&self) -> AiReplySettings {
        self.settings.values.ai_reply.clone().unwrap_or_else(|| default_ai_reply(self.lang))
    }

    /// The toolbar's AI button (`PressButton size="icon"` in `waftmail-liquid-seg`), which
    /// records where it is for the popover.
    pub(crate) fn ai_reply_button(&self, t: &'static Theme, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let button = self.reader.ai_reply.button.clone();
        let bounds = canvas(move |b, _, _| button.set(b), |_, _, _, _| {}).absolute().size_full();
        seg(t, "ai", div().relative().flex().child(icon("sparkles", 15., t.ink_2)))
            .relative()
            .w(px(34.))
            .px(px(0.))
            .child(bounds)
            .tooltip(super::batch_bar::key_tip(self.lang.t("AI 智能回复"), Some("I"), t))
            .tooltip_show_delay(crate::compose::tooltip::DELAY)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|app, _, window, cx| app.toggle_ai_reply(window, cx)))
    }

    pub(super) fn with_ai_reply_actions(root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(cx.listener(|app, _: &AiReply, window, cx| {
            // The I key, for the conversation on screen (`activeDetail` is the selected one).
            if app.reader.thread.is_some() && !app.reader_waits() && !app.reader.ai_reply.popover.as_ref().is_some_and(|p| p.open) {
                app.toggle_ai_reply(window, cx);
            }
        }))
    }

    /// Opens or closes the popover; each opening starts from the default tone, answering the
    /// sender only.
    pub(crate) fn toggle_ai_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.reader.ai_reply.popover.as_mut().filter(|p| p.open) {
            p.open = false;
            window.focus(&self.focus.clone(), cx);
            cx.notify();
            return;
        }
        let Some(thread) = self.selected_thread().cloned() else { return };
        let same = self.reader.ai_reply.popover.as_ref().is_some_and(|p| p.thread_id == thread.id);
        if !same {
            let Ok((msg, own)) = self.reply_source(&thread) else { return };
            if let Some((_, id)) = self.reader.ai_reply.popover.take().and_then(|p| p.running) {
                ai_ui::stop(&id);
            }
            let lang = self.lang;
            let reply = reply::reply_fields(&msg, ReplyMode::Reply, &own, false, lang, &reply::local_time);
            let all = reply::reply_fields(&msg, ReplyMode::ReplyAll, &own, false, lang, &reply::local_time);
            let t = self.theme();
            let style = ai_ui::field_style(&t, 12., 16., t.ink_3);
            let placeholder = lang.t("输入你的回复要点…");
            let prompt = cx.new(|cx| Field::new(placeholder, false, style, window, cx));
            let sub = cx.subscribe(&prompt, |app, f, event: &FieldEvent, cx| {
                if *event == FieldEvent::Submitted {
                    let typed = f.read(cx).text().trim().to_owned();
                    if !typed.is_empty() && !app.reader.ai_reply.popover.as_ref().is_some_and(|p| p.generating()) {
                        app.run_ai_reply(None, typed, cx);
                    }
                }
                cx.notify();
            });
            self.reader.ai_reply.popover = Some(ReplyPopover {
                open: false,
                thread_id: thread.id.clone(),
                msg,
                own,
                everyone: all.to.iter().chain(&all.cc).cloned().collect(),
                reply_to: reply.to,
                to_all: false,
                tone_id: None,
                prompt,
                running: None,
                jobs: 0,
                written: String::new(),
                failure: None,
                fixing: false,
                setup: None,
                last_ask: None,
                focus: cx.focus_handle(),
                written_scroll: ScrollHandle::new(),
                _subscriptions: vec![sub],
            });
        }
        let Some(p) = self.reader.ai_reply.popover.as_mut() else { return };
        p.open = true;
        p.tone_id = None;
        p.to_all = false;
        let focus = p.focus.clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_ai_reply(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.reader.ai_reply.popover.as_mut() {
            p.open = false;
            p.select_menu_closed();
        }
        if refocus {
            window.focus(&self.focus.clone(), cx);
        }
        cx.notify();
    }

    /// `pickTone`: the tone picked last is the one offered next time.
    fn pick_ai_reply_tone(&mut self, id: String, cx: &mut Context<Self>) {
        let prefs = self.ai_reply_prefs();
        if let Some(p) = self.reader.ai_reply.popover.as_mut() {
            p.tone_id = Some(id.clone());
        }
        if id != prefs.default_tone {
            self.change_setting(Change::AiReply(Some(AiReplySettings { default_tone: id, ..prefs })), cx);
        }
        cx.notify();
    }

    /// `runGenerate`: the reply written for `choice` (a quick reply) or the typed points.
    pub(crate) fn run_ai_reply(&mut self, choice: Option<AiReplyPreset>, instruction: String, cx: &mut Context<Self>) {
        let prefs = self.ai_reply_prefs();
        let core = self.mailbox.core.clone();
        let lang = self.lang;
        let Some(p) = self.reader.ai_reply.popover.as_mut() else { return };
        p.last_ask = Some((choice.clone(), instruction.clone()));
        p.failure = None;
        p.written.clear();
        p.jobs += 1;
        let job = p.jobs;
        let id = ai_ui::request_id();
        p.running = Some((job, id.clone()));
        let mode = p.mode();
        let tone = p.tone_id.as_ref().and_then(|id| prefs.tones.iter().find(|t| &t.id == id)).or(starting_tone(&prefs)).cloned();
        let request = AiReplyRequest {
            thread_id: p.msg.thread_id.clone(),
            intent: choice.as_ref().map_or("custom".into(), |c| c.id.clone()),
            tone: tone.as_ref().map(|t| t.id.clone()).unwrap_or_default(),
            custom_instruction: instruction,
            intent_prompt: choice.as_ref().map(|c| c.prompt.clone()).unwrap_or_default(),
            tone_prompt: tone.as_ref().map(|t| t.prompt.clone()).unwrap_or_default(),
            guidance: prefs.guidance.clone(),
            audience: if mode == ReplyMode::ReplyAll { audience_of(&p.msg, &p.everyone) } else { Vec::new() },
            previous_version: String::new(),
            revision: String::new(),
        };
        let executor = cx.background_executor().clone();
        let sample = lang.t("（示例邮箱没有连接 AI 服务，这是演示草稿。）");
        let subject = reply::reply_fields(&p.msg, mode, &p.own, false, lang, &reply::local_time).subject;
        let sent = request.clone();
        ai_ui::stream(
            cx,
            move |on_text| -> futures::future::BoxFuture<'static, Result<AiReplyResponse, AiFailure>> {
                use futures::FutureExt;
                match core {
                    Some(core) => core.ai_generate_reply(sent, id, move |s| on_text(s)).boxed(),
                    None => ai_ui::sample_answer(executor, id, sample, move |s| on_text(s))
                        .map(move |done| {
                            done.map(|text| AiReplyResponse { subject, html_body: format!("<p>{text}</p>"), text_body: text })
                        })
                        .boxed(),
                }
            },
            move |app, piece, cx| {
                let Some(p) = app.reader.ai_reply.popover.as_mut().filter(|p| p.running.as_ref().is_some_and(|r| r.0 == job)) else { return };
                p.written.push_str(piece);
                // The newest words stay in view.
                p.written_scroll.scroll_to_bottom();
                cx.notify();
            },
            move |app, result, cx| {
                let Some(p) = app.reader.ai_reply.popover.as_mut().filter(|p| p.running.as_ref().is_some_and(|r| r.0 == job)) else { return };
                p.running = None;
                p.written.clear();
                match result {
                    Ok(done) => {
                        let (msg, own, mode) = (p.msg.clone(), p.own.clone(), mode);
                        p.open = false;
                        let prompt = p.prompt.clone();
                        prompt.update(cx, |f, cx| f.set_text("", cx));
                        let lang = app.lang;
                        let full = reply::reply_fields(&msg, mode, &own, true, lang, &reply::local_time);
                        let mut partial = ComposePartial::from_reply(full, Vec::new());
                        partial.subject = Some(done.subject);
                        partial.html_body = Some(done.html_body);
                        partial.ai_reply = Some(request);
                        app.with_main_window(cx, move |app, window, cx| app.open_compose(partial, None, window, cx));
                        let text = lang.t("AI 已生成回复草稿，可继续微调或润色");
                        app.toast(ToastKind::Success, text, None, cx);
                    }
                    Err(failure) if failure.kind != AiFailureKind::Cancelled => p.failure = Some(failure),
                    Err(_) => {}
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    /// 停止: the request ends and what was written goes.
    pub(crate) fn stop_ai_reply(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.reader.ai_reply.popover.as_mut() else { return };
        if let Some((_, id)) = p.running.take() {
            ai_ui::stop(&id);
        }
        p.written.clear();
        cx.notify();
    }

    /// `retry`: the last request again.
    pub(crate) fn retry_ai_reply(&mut self, cx: &mut Context<Self>) {
        let Some((choice, instruction)) = self.reader.ai_reply.popover.as_ref().and_then(|p| p.last_ask.clone()) else { return };
        self.run_ai_reply(choice, instruction, cx);
    }

    /// The popover, under the toolbar's button (`side="bottom" align="center" sideOffset={8}`).
    pub(crate) fn render_ai_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.reader.ai_reply.popover.as_ref().is_some_and(|p| p.open) {
            return None;
        }
        // Only while its conversation is the one open.
        if self.selected.as_deref() != self.reader.ai_reply.popover.as_ref().map(|p| p.thread_id.as_str()) {
            if let Some(p) = self.reader.ai_reply.popover.as_mut() {
                p.open = false;
            }
            return None;
        }
        let ready = ai_ui::ready(&self.ai_config());
        let lang = self.lang;
        let t = self.theme();
        let prefs = self.ai_reply_prefs();
        // AiQuickSetup when AI isn't set up, or the last request needs it.
        let setting_up = {
            let p = self.reader.ai_reply.popover.as_mut()?;
            let setting_up = !ready || p.fixing;
            if !setting_up {
                p.setup = None;
            }
            setting_up
        };
        if setting_up && self.reader.ai_reply.popover.as_ref()?.setup.is_none() {
            let p = self.reader.ai_reply.popover.as_ref()?;
            let intro = match &p.failure {
                Some(f) if p.fixing => lang.diagnostic(&f.message),
                _ => lang.t("选一个 AI 服务，粘贴它的密钥，就能结合往来邮件一键起草回复。"),
            };
            let setup = self.new_quick_setup("ai-reply", Some(intro), popover_setup, popover_setup_ready, window, cx);
            self.reader.ai_reply.popover.as_mut()?.setup = Some(setup);
        }
        let setup_view = if setting_up { self.render_quick_setup(popover_setup, window, cx) } else { None };
        let setup_menu = self.render_quick_setup_menu(popover_setup, window, cx);
        let model = self.ai_config();
        let failure = {
            let p = self.reader.ai_reply.popover.as_ref()?;
            p.failure.as_ref().filter(|_| !p.generating() && !setting_up).and_then(|failure| {
                let retry: Box<dyn Fn(&mut WaftApp, &mut Window, &mut Context<WaftApp>)> = Box::new(|app, _, cx| app.retry_ai_reply(cx));
                let setup: Box<dyn Fn(&mut WaftApp, &mut Window, &mut Context<WaftApp>)> = Box::new(|app, _, cx| {
                    if let Some(p) = app.reader.ai_reply.popover.as_mut() {
                        p.fixing = true;
                        p.setup = None;
                        cx.notify();
                    }
                });
                ai_ui::failure_notice(&t, lang, "ai-reply-failure", failure, Some(retry), Some(setup), cx)
            })
        };
        let p = self.reader.ai_reply.popover.as_ref()?;
        let generating = p.generating();
        let tone = p.tone_id.as_ref().and_then(|id| prefs.tones.iter().find(|t| &t.id == id)).or(starting_tone(&prefs)).map(|t| t.id.clone());

        // The header: the title, the model (or 未配置) that opens AI settings, and who the reply goes to.
        let settings_link = div()
            .id("ai-reply-settings")
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(11.))
            .line_height(px(16.5))
            .text_color(t.ink_3)
            .hover(|s| s.text_color(t.ink))
            .child(icon("settings2", 12., t.ink_3))
            .child(if model.enabled { model.model.clone() } else { lang.t("未配置") })
            .on_click(cx.listener(|app, _, window, cx| {
                app.close_ai_reply(false, window, cx);
                app.open_settings(Some("ai"), window, cx);
            }));
        let recipients = if p.mode() == ReplyMode::ReplyAll { &p.everyone } else { &p.reply_to };
        let to_line = (!p.reply_to.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .text_color(t.ink_3)
                        .child(lang.tf("回复给 {0}", &[&address_line(recipients, lang)])),
                )
                .when(p.can_reply_all(), |d| {
                    let on = p.to_all;
                    d.child(
                        div()
                            .id("ai-reply-all")
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_size(px(11.))
                            .line_height(px(16.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(if on { t.accent_text } else { t.ink_3 })
                            .when(generating, |d| d.opacity(0.5))
                            .when(!generating && !on, |d| d.hover(|s| s.text_color(t.ink)))
                            .child(icon("reply-all", 12., if on { t.accent_text } else { t.ink_3 }))
                            .child(lang.t("回复全部"))
                            .when(!generating, |d| {
                                d.on_click(cx.listener(|app, _, _, cx| {
                                    if let Some(p) = app.reader.ai_reply.popover.as_mut() {
                                        p.to_all = !p.to_all;
                                    }
                                    cx.notify();
                                }))
                            }),
                    )
                })
        });
        let header = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .text_size(px(12.5))
                            .line_height(px(18.75))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child(icon("sparkles", 14., t.accent))
                            .child(lang.t("AI 智能起草回复")),
                    )
                    .child(settings_link),
            )
            .children(to_line);

        let mut body: Vec<AnyElement> = Vec::new();
        if let Some(setup) = setup_view {
            body.push(setup);
        } else {
            if !prefs.tones.is_empty() {
                let tones = prefs.tones.iter().enumerate().map(|(i, tn)| {
                    let chosen = tone.as_deref() == Some(tn.id.as_str());
                    let id = tn.id.clone();
                    div()
                        .id(("ai-reply-tone", i))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_center()
                        .rounded(px(8.))
                        .px(px(4.))
                        .py(px(4.))
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .font_weight(FontWeight::MEDIUM)
                        .map(|d| if chosen { d.bg(t.wash_strong).text_color(t.ink) } else { d.text_color(t.ink_3).hover(|s| s.bg(t.wash)) })
                        .child(tn.label.clone())
                        .on_click(cx.listener(move |app, _, _, cx| app.pick_ai_reply_tone(id.clone(), cx)))
                });
                body.push(div().flex().items_center().gap(px(4.)).children(tones).into_any_element());
            }
            if !prefs.quick_replies.is_empty() {
                let items: Vec<_> = prefs
                    .quick_replies
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let choice = item.clone();
                        div()
                            .id(("ai-reply-quick", i))
                            .min_w_0()
                            .truncate()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(t.border_subtle)
                            .bg(t.wash)
                            .px(px(10.))
                            .py(px(8.))
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink)
                            .when(generating, |d| d.opacity(0.5))
                            .when(!generating, |d| {
                                d.hover(|s| s.bg(t.wash_strong)).on_click(cx.listener(move |app, _, _, cx| app.run_ai_reply(Some(choice.clone()), String::new(), cx)))
                            })
                            .child(item.label.clone())
                    })
                    .collect();
                // `grid grid-cols-2 gap-1.5`.
                let mut rows = Vec::new();
                let mut items = items.into_iter();
                while let Some(first) = items.next() {
                    let second = items.next();
                    rows.push(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(div().flex_1().min_w_0().flex().flex_col().child(first))
                            .child(div().flex_1().min_w_0().flex().flex_col().children(second)),
                    );
                }
                body.push(div().flex().flex_col().gap(px(6.)).children(rows).into_any_element());
            }
            let field = p.prompt.clone();
            let typed = !field.read(cx).text().trim().is_empty();
            let can_send = typed && !generating;
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.paper)
                    .px(px(10.))
                    .py(px(6.))
                    .child(div().flex_1().min_w_0().when(generating, |d| d.opacity(0.5)).child(field.clone()))
                    .child(
                        div()
                            .id("ai-reply-send")
                            .flex_none()
                            .size(px(24.))
                            .rounded(px(8.))
                            .bg(t.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(!can_send, |d| d.opacity(0.4))
                            .child(icon("send", 12., gpui::white().into()))
                            .when(can_send, |d| {
                                d.on_click(cx.listener(move |app, _, _, cx| {
                                    let typed = field.read(cx).text().trim().to_owned();
                                    app.run_ai_reply(None, typed, cx);
                                }))
                            }),
                    )
                    .into_any_element(),
            );
            body.extend(failure);
            if generating {
                let written = (!p.written.is_empty()).then(|| p.written.clone());
                body.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .child(
                            div()
                                .id("ai-reply-written")
                                .break_words()
                                .max_h(px(160.))
                                .overflow_y_scroll()
                                .track_scroll(&p.written_scroll)
                                .rounded(px(12.))
                                .bg(t.wash)
                                .px(px(10.))
                                .py(px(8.))
                                .text_size(px(12.))
                                .line_height(px(19.5))
                                .text_color(t.ink)
                                .map(|d| match written {
                                    Some(text) => d.child(text),
                                    // `animate-pulse`, at rest under Reduce Motion.
                                    None if crate::motion::reduced_motion() => d.child(
                                        div().text_size(px(11.)).text_color(t.accent_text).child(lang.t("AI 正在结合往来邮件上下文撰写草稿…")),
                                    ),
                                    None => d.child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(t.accent_text)
                                            .child(lang.t("AI 正在结合往来邮件上下文撰写草稿…"))
                                            .with_animation(
                                                "ai-reply-pulse",
                                                gpui::Animation::new(std::time::Duration::from_secs(2)).repeat(),
                                                |d, x| d.opacity(if x < 0.5 { 1. - x } else { x }),
                                            ),
                                    ),
                                }),
                        )
                        .child(
                            div().flex().justify_end().child(
                                div()
                                    .id("ai-reply-stop")
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .h(px(28.))
                                    .px(px(10.))
                                    .rounded(px(8.))
                                    .border_1()
                                    .border_color(t.border_subtle)
                                    .bg(t.wash)
                                    .hover(|s| s.bg(t.wash_strong))
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child(icon("square-fill", 12., t.ink))
                                    .child(lang.t("停止"))
                                    .on_click(cx.listener(|app, _, _, cx| app.stop_ai_reply(cx))),
                            ),
                        )
                        .into_any_element(),
                );
            } else {
                body.push(
                    div()
                        .id("ai-reply-edit")
                        .w_full()
                        .text_center()
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .text_color(t.ink_3)
                        .hover(|s| s.text_color(t.ink))
                        .child(lang.t("编辑快捷回复与语气"))
                        .on_click(cx.listener(|app, _, window, cx| {
                            app.close_ai_reply(false, window, cx);
                            app.open_settings(Some("aiReply"), window, cx);
                        }))
                        .into_any_element(),
                );
            }
        }

        let button = self.reader.ai_reply.button.get();
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let center = f32::from(button.center().x);
        let left = (center - WIDTH / 2.).min(vw - WIDTH).max(0.);
        let top = f32::from(button.bottom()) + 8.;
        // 逐封处理's AI 回复 button opens it above itself (FlowView: `side="top"`, 10px away).
        let above = self.flow.active;
        let bottom = vh - f32::from(button.top()) + 10.;
        let focus = p.focus.clone();
        let popover = div()
            .id("ai-reply-popover")
            .occlude()
            .track_focus(&focus)
            .key_context("Menu")
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" {
                    if app.reader.ai_reply.popover.as_ref().is_some_and(|p| p.setup.as_ref().is_some_and(|s| s.select_open.is_some())) {
                        return;
                    }
                    app.close_ai_reply(true, window, cx);
                    cx.stop_propagation();
                }
            }))
            // Radix's DismissableLayer; the button toggles it itself.
            .on_mouse_down_out(cx.listener(move |app, e: &MouseDownEvent, window, cx| {
                if app.reader.ai_reply.popover.as_ref().is_some_and(|p| p.setup.as_ref().is_some_and(|s| s.select_open.is_some())) {
                    return;
                }
                if !button.contains(&e.position) {
                    app.close_ai_reply(false, window, cx);
                }
            }))
            .absolute()
            .left(px(left))
            .map(|d| if above { d.bottom(px(bottom)) } else { d.top(px(top)) })
            .w(px(WIDTH))
            .rounded(px(16.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .shadow(shadows(&t.modal_shadow))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_color(t.ink)
            .child(header)
            .children(body);
        Some(div().absolute().inset_0().child(popover).children(setup_menu).into_any_element())
    }
}

impl ReplyPopover {
    fn select_menu_closed(&mut self) {
        if let Some(setup) = self.setup.as_mut() {
            setup.select_open = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use waftmail_core::models::Participant;

    fn msg() -> MessageDetail {
        let p = |name: &str, email: &str| Participant { name: name.into(), email: email.into() };
        let mut m: MessageDetail = serde_json::from_value(serde_json::json!({
            "id": "m", "threadId": "t", "accountId": "a", "rfcMessageId": "r", "subject": "s", "snippet": "",
            "from": {"name": "Bob", "email": "bob@example.test"}, "to": [], "cc": [], "bcc": [], "date": 0,
            "isUnread": false, "isStarred": false, "isAnswered": false, "isDraft": false, "isSpam": false,
            "htmlBody": "", "textBody": "", "trackerCount": 0, "trackerVendors": [], "attachments": []
        }))
        .unwrap();
        m.to = vec![p("Alex", "alex@example.test"), p("carol@example.test", "carol@example.test")];
        m.cc = vec![p("Dan", "DAN@example.test")];
        m
    }

    #[test]
    fn the_audience_is_named_as_the_message_names_it() {
        let m = msg();
        let got = audience_of(&m, &["bob@example.test".into(), "carol@example.test".into(), "dan@example.test".into(), "eve@example.test".into()]);
        assert_eq!(got, ["Bob <bob@example.test>", "carol@example.test", "Dan <dan@example.test>", "eve@example.test"]);
    }

    #[test]
    fn address_lines_list_three_then_count() {
        let a: Vec<String> = ["a@x", "b@x", "c@x", "d@x"].iter().map(|s| s.to_string()).collect();
        assert_eq!(address_line(&a[..3], Lang::ZhCn), "a@x、b@x、c@x");
        assert_eq!(address_line(&a[..2], Lang::En), "a@x, b@x");
        assert_eq!(address_line(&a, Lang::ZhCn), "a@x、b@x 等 4 人");
    }

    #[test]
    fn the_starting_tone_is_the_default_while_it_exists() {
        let mut prefs = default_ai_reply(Lang::ZhCn);
        assert_eq!(starting_tone(&prefs).map(|t| t.id.as_str()), Some("professional"));
        prefs.default_tone = "gone".into();
        assert_eq!(starting_tone(&prefs).map(|t| t.id.as_str()), Some("professional"));
        prefs.default_tone = "friendly".into();
        assert_eq!(starting_tone(&prefs).map(|t| t.label.as_str()), Some("亲切自然"));
        assert_eq!(default_ai_reply(Lang::En).quick_replies[0].label, "Confirm politely");
    }
}
