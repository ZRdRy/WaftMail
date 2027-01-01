//! The selection's translation panel (MailTextActions.tsx's `SelectionPanel` for `translate`):
//! opened by `t` in a body with text selected, by the toolbar's translate button while that
//! body keeps the focus, or by 翻译 in the text menu. It sits where the text menu would
//! (Radix Popover: below the selection's end, above when it doesn't fit, inside the reader),
//! 332px wide, and translates the selected text into the default target with the mail's
//! engine; the select in its header changes the language and translates again.
//!
//! Escape and ✕ close it and give the focus back to the reader; a press elsewhere (but on the
//! toolbar's translate button), scrolling the reader or resizing the window closes it.
//!
//! The same panel answers 问 AI from the text menu (`SelectionPanel` for `ai`): 解释这段, 提炼要点
//! or a question typed, about the selected text (and the mail's text with 附上邮件正文), the
//! answer shown as the model writes it with 停止 to end it; a failure says what to do next (重试,
//! or 更新密钥 / 修改 AI 设置, which sets AI up in place and asks again). Without AI set up the
//! panel sets it up first (`AiQuickSetup`). Closing the panel stops the answer.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gpui::{
    canvas, deferred, div, percentage, prelude::*, px, Animation, AnimationExt, AnyElement, Bounds,
    ClipboardItem, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Point,
    Size, Subscription, Transformation, Window,
};
use waftmail_core::assistant::{AiFailure, AiFailureKind};
use waftmail_core::models::TranslateSegmentsRequest;
use waftmail_mail_view::MailBodyState;

use crate::app::ai_ui::{self, QuickSetup, QuickSetupHost};
use crate::app::settings::field::{Field, FieldEvent};

use super::translation::{js_trim, language_label, LANGUAGES};
use super::{place, text_width};
use crate::app::WaftApp;
use crate::theme::{shadows, Theme};
use crate::widgets::icon;

#[path = "ai_e2e.rs"]
mod ai_e2e;

/// `w-[332px]`.
const WIDTH: f32 = 332.;

/// What the panel does (`kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelKind {
    Translate,
    Ai,
}

pub(crate) struct Panel {
    kind: PanelKind,
    text: String,
    message_id: String,
    target: String,
    busy: bool,
    result: String,
    /// The answer, selectable (`waftmail-selectable`).
    result_text: crate::app::selectable::Selectable,
    error: String,
    /// The copy button shows its check until this copy's timer runs out.
    copied: Option<u64>,
    /// Counts requests and copies: an answer or a timer from before a change is dropped.
    generation: u64,
    /// The selection's anchor in the window: x, top, bottom.
    anchor: (f32, f32, f32),
    /// The panel's height at the last frame, which places it.
    height: Rc<Cell<f32>>,
    focus: FocusHandle,
    /// What dismisses it when it changes: the reader's scroll position and the window size.
    scroll: Point<Pixels>,
    viewport: Size<Pixels>,
    /// The language select's box, and its menu when open (the highlighted row).
    select_bounds: Rc<Cell<Bounds<Pixels>>>,
    select_open: Option<usize>,
    /// 问 AI: the question field, 附上邮件正文, the last question asked (`aiRequest`: the
    /// question and the mail sent with it), the answer being written (its request id), why the
    /// last one failed, and AI being set up in place (`fixing`, or because it isn't set up).
    question: Option<Entity<Field>>,
    include_context: bool,
    ai_request: Option<(String, Option<String>)>,
    running: Option<String>,
    ai_failure: Option<AiFailure>,
    fixing: bool,
    setup: Option<QuickSetup>,
    _subscriptions: Vec<Subscription>,
}

impl Panel {
    /// What the panel is, the text it was opened for and its answer so far (keys_e2e.rs).
    pub(super) fn shown(&self) -> (PanelKind, &str, &str) {
        (self.kind, &self.text, &self.result)
    }
}

impl WaftApp {
    /// The text selected in the panel's answer while the panel has focus (⌘C copies it).
    pub(crate) fn selected_window_text(&self, window: &Window, cx: &gpui::App) -> Option<String> {
        let panel = self.reader.translation.panel.as_ref()?;
        if !panel.focus.contains_focused(window, cx) {
            return None;
        }
        panel.result_text.borrow().selected()
    }

    /// Opens the translation panel for `text`, selected in `source` with its anchor in the
    /// window.
    pub(super) fn open_translation_panel(
        &mut self,
        text: String,
        anchor: (f32, f32, f32),
        source: &Weak<RefCell<MailBodyState>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_text_panel(PanelKind::Translate, text, anchor, source, window, cx);
    }

    /// Opens the panel of `kind` for `text`.
    pub(super) fn open_text_panel(
        &mut self,
        kind: PanelKind,
        text: String,
        anchor: (f32, f32, f32),
        source: &Weak<RefCell<MailBodyState>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.reader.translation.panel.take().and_then(|p| p.running) {
            ai_ui::stop(&id);
        }
        self.reader.translation.panel_dismissed = None;
        let source = source.upgrade();
        let message_id = self
            .reader
            .thread
            .iter()
            .flat_map(|v| v.cards.iter())
            .find(|c| c.body.as_ref().zip(source.as_ref()).is_some_and(|(a, b)| Rc::ptr_eq(a, b)))
            .map(|c| c.msg.id.clone())
            .unwrap_or_default();
        let target = self.default_translation_target();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let (question, subscriptions) = match kind {
            PanelKind::Translate => (None, Vec::new()),
            PanelKind::Ai => {
                let t = self.theme();
                let style = ai_ui::field_style(&t, 12., 16., Theme::alpha(t.ink, 0.5));
                let placeholder = self.lang.t("输入问题");
                let field = cx.new(|cx| Field::new(placeholder, false, style, window, cx));
                let sub = cx.subscribe(&field, |app, f, event: &FieldEvent, cx| {
                    if *event == FieldEvent::Submitted {
                        let question = f.read(cx).text().to_owned();
                        app.submit_panel_question(question, cx);
                    }
                    cx.notify();
                });
                (Some(field), vec![sub])
            }
        };
        self.reader.translation.panel = Some(Panel {
            kind,
            text,
            message_id,
            target,
            busy: true,
            result: String::new(),
            result_text: crate::app::selectable::selectable(),
            error: String::new(),
            copied: None,
            generation: 0,
            anchor,
            height: Rc::new(Cell::new(0.)),
            focus,
            scroll: self.reader_scroll.offset(),
            viewport: window.viewport_size(),
            select_bounds: Rc::new(Cell::new(Bounds::default())),
            select_open: None,
            question,
            include_context: false,
            ai_request: None,
            running: None,
            ai_failure: None,
            fixing: false,
            setup: None,
            _subscriptions: subscriptions,
        });
        match kind {
            PanelKind::Translate => self.request_panel_translation(cx),
            PanelKind::Ai => {
                if let Some(panel) = self.reader.translation.panel.as_mut() {
                    panel.busy = false;
                }
                cx.notify();
            }
        }
    }

    /// `resetResult`: a new answer starts.
    fn reset_panel_result(panel: &mut Panel) {
        panel.generation += 1;
        panel.result.clear();
        panel.error.clear();
        panel.ai_failure = None;
        panel.busy = true;
        panel.copied = None;
    }

    /// `submit`: the question (trimmed), with the mail when 附上邮件正文 is ticked.
    fn submit_panel_question(&mut self, question: String, cx: &mut Context<Self>) {
        let Some(panel) = self.reader.translation.panel.as_ref() else { return };
        let context = panel.include_context.then(|| panel.message_id.clone());
        self.ask_panel(question.trim().to_owned(), context, cx);
    }

    /// `ask`: the answer to `question`, written into the panel as it comes.
    fn ask_panel(&mut self, question: String, context: Option<String>, cx: &mut Context<Self>) {
        let core = self.mailbox.core.clone();
        let Some(panel) = self.reader.translation.panel.as_mut() else { return };
        if question.is_empty() || panel.busy {
            return;
        }
        panel.ai_request = Some((question.clone(), context.clone()));
        Self::reset_panel_result(panel);
        let attempt = panel.generation;
        let id = ai_ui::request_id();
        panel.running = Some(id.clone());
        let text = panel.text.clone();
        let executor = cx.background_executor().clone();
        let sample = format!("{}\n\n{}", self.lang.t("（示例邮箱没有连接 AI 服务，这是演示回答。）"), text.trim());
        ai_ui::stream(
            cx,
            move |on_text| -> futures::future::BoxFuture<'static, Result<String, AiFailure>> {
                use futures::FutureExt;
                match core {
                    Some(core) => core.ai_ask_mail_selection(text, question, context, id, move |s| on_text(s)).boxed(),
                    None => ai_ui::sample_answer(executor, id, sample, move |s| on_text(s)).boxed(),
                }
            },
            move |app, piece, cx| {
                if let Some(panel) = app.reader.translation.panel.as_mut().filter(|p| p.generation == attempt) {
                    panel.result.push_str(piece);
                    cx.notify();
                }
            },
            move |app, result, cx| {
                let Some(panel) = app.reader.translation.panel.as_mut().filter(|p| p.generation == attempt) else { return };
                match result {
                    Ok(answer) => panel.result = answer,
                    Err(failure) if failure.kind != AiFailureKind::Cancelled => panel.ai_failure = Some(failure),
                    Err(_) => {}
                }
                panel.running = None;
                panel.busy = false;
                cx.notify();
            },
        );
        cx.notify();
    }

    /// 停止: what was written so far stays; the request ends.
    fn stop_panel_answer(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.reader.translation.panel.as_mut() else { return };
        panel.generation += 1;
        if let Some(id) = panel.running.take() {
            ai_ui::stop(&id);
        }
        panel.busy = false;
        cx.notify();
    }

    /// Asks the last question again (重试, or once AI is set up after a failure).
    fn ask_panel_again(&mut self, cx: &mut Context<Self>) {
        if let Some((question, context)) = self.reader.translation.panel.as_ref().and_then(|p| p.ai_request.clone()) {
            self.ask_panel(question, context, cx);
        }
    }

    /// `resetResult` and the request for the panel's text and target.
    fn request_panel_translation(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.reader.translation.panel.as_mut() else { return };
        panel.generation += 1;
        panel.result.clear();
        panel.error.clear();
        panel.busy = true;
        panel.copied = None;
        let attempt = panel.generation;
        let request = TranslateSegmentsRequest {
            message_id: panel.message_id.clone(),
            target_lang: panel.target.clone(),
            segments: vec![panel.text.clone()],
            force_refresh: false,
        };
        let request = self.translation_request(request);
        cx.spawn(async move |this, cx| {
            let response = request.await;
            let _ = this.update(cx, |app, cx| {
                let lang = app.lang;
                let Some(panel) = app.reader.translation.panel.as_mut().filter(|p| p.generation == attempt) else { return };
                match response {
                    Ok(response) => {
                        let text = response.translations.first().cloned().flatten().unwrap_or_default();
                        let text = js_trim(&text);
                        if text.is_empty() {
                            panel.error = lang.t("翻译失败，请重试");
                        } else {
                            panel.result = text.to_owned();
                        }
                    }
                    Err(e) => panel.error = lang.diagnostic(&e),
                }
                panel.busy = false;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn close_translation_panel(&mut self, refocus: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.reader.translation.panel.take() {
            if let Some(id) = &panel.running {
                ai_ui::stop(id);
            }
            if refocus || panel.focus.is_focused(window) {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    fn choose_panel_target(&mut self, target: String, cx: &mut Context<Self>) {
        let Some(panel) = self.reader.translation.panel.as_mut() else { return };
        panel.select_open = None;
        if panel.target != target {
            panel.target = target;
            self.request_panel_translation(cx);
        }
        cx.notify();
    }

    fn copy_panel_result(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.reader.translation.panel.as_mut() else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(panel.result.clone()));
        panel.generation += 1;
        let attempt = panel.generation;
        panel.copied = Some(attempt);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(1100)).await;
            let _ = this.update(cx, |app, cx| {
                if let Some(panel) = app.reader.translation.panel.as_mut().filter(|p| p.copied == Some(attempt)) {
                    panel.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn panel_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.reader.translation.panel.as_mut() else { return };
        let key = event.keystroke.key.as_str();
        if let Some(highlighted) = panel.select_open {
            let n = LANGUAGES.len() + usize::from(!LANGUAGES.iter().any(|(c, _)| *c == panel.target));
            match key {
                "escape" => panel.select_open = None,
                "up" => panel.select_open = Some(highlighted.saturating_sub(1)),
                "down" => panel.select_open = Some((highlighted + 1).min(n - 1)),
                "enter" | "space" => {
                    let codes = select_codes(&panel.target);
                    if let Some(code) = codes.get(highlighted).cloned() {
                        self.choose_panel_target(code, cx);
                    }
                }
                _ => return,
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "escape" {
            cx.stop_propagation();
            self.close_translation_panel(true, window, cx);
        }
    }

    /// The panel, closed first when what it was opened for changed (the reader's scroll
    /// position or the window size).
    pub(super) fn render_translation_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let panel = self.reader.translation.panel.as_ref()?;
        if self.reader_scroll.offset() != panel.scroll || window.viewport_size() != panel.viewport {
            self.reader.translation.panel_dismissed = Some(format!(
                "the reader moved: scroll {:?} -> {:?}, window {:?} -> {:?}",
                panel.scroll,
                self.reader_scroll.offset(),
                panel.viewport,
                window.viewport_size()
            ));
            self.close_translation_panel(false, window, cx);
            return None;
        }
        let ai_section = self.panel_ai_section(window, cx);
        let setup_menu = self.render_quick_setup_menu(panel_setup, window, cx);
        let panel = self.reader.translation.panel.as_ref()?;
        let translating = panel.kind == PanelKind::Translate;
        let t = self.theme();
        let lang = self.lang;
        let viewport = window.viewport_size();
        let reader = (self.reader_left(), 0., f32::from(viewport.width), f32::from(viewport.height));
        let (x, top, bottom) = panel.anchor;
        let measured = panel.height.get();
        let (left, y) = place(x, top, bottom, (WIDTH.min(reader.2 - reader.0 - 16.), measured), reader, window.scale_factor());
        // `--radix-popover-content-available-height`: the room on the side it is on.
        let max_h = if y >= bottom { reader.3 - 8. - y } else { top - 6. - (reader.1 + 8.) };
        let button = self.reader.translation.button.get();

        let icon_button = |id: &'static str| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(6.))
                .hover(|s| s.bg(t.wash_strong))
        };
        let label = language_label(lang, &panel.target);
        let select_bounds = panel.select_bounds.clone();
        // `max-w-32`: the widest language makes the select its full 128px. WebKit draws the
        // `<select>` 20px tall whatever its padding, with the system's up-down arrows.
        let select = div()
            .id("translation-panel-select")
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .w(px(128.))
            .h(px(20.))
            .pl(px(8.))
            .pr(px(22.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.border)
            .bg(t.wash)
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(t.ink)
            .overflow_hidden()
            // WebKit sets the label a pixel above the box's middle.
            .child(div().relative().top(px(-1.)).whitespace_nowrap().overflow_hidden().child(label))
            .child(div().absolute().right(px(3.)).top(px(2.)).child(icon("chevrons-up-down", 14., t.ink)))
            .child(canvas(move |b, _, _| select_bounds.set(b), |_, _, _, _| {}).absolute().size_full())
            .on_click(cx.listener(|app, _, _, cx| {
                if let Some(panel) = app.reader.translation.panel.as_mut() {
                    let codes = select_codes(&panel.target);
                    panel.select_open = Some(codes.iter().position(|c| *c == panel.target).unwrap_or(0));
                    cx.notify();
                }
            }));
        let copy = (!panel.result.is_empty()).then(|| {
            let copied = panel.copied.is_some();
            icon_button("translation-panel-copy")
                .child(if copied { icon("check", 14., t.green) } else { icon("copy", 14., t.ink_2) })
                .on_click(cx.listener(|app, _, _, cx| app.copy_panel_result(cx)))
        });
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(t.border)
            .px(px(10.))
            .py(px(8.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .rounded(px(6.))
                    .bg(t.accent_soft)
                    .child(icon(if translating { "languages" } else { "sparkles" }, 14., t.accent_text)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(lang.t(if translating { "翻译" } else { "问 AI" })),
            )
            .when(translating, |d| d.child(select))
            .children(copy)
            .child(
                icon_button("translation-panel-close")
                    .child(icon("x", 16., t.ink_2))
                    .on_click(cx.listener(|app, _, window, cx| app.close_translation_panel(true, window, cx))),
            );

        let mut body = div()
            .id("translation-panel-body")
            .flex()
            .flex_col()
            .gap(px(10.))
            .min_h_0()
            .overflow_y_scroll()
            .px(px(14.))
            .py(px(12.))
            .children(ai_section.questions);
        if panel.busy {
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(t.ink_2)
                    // `animate-spin motion-reduce:animate-none`: still under Reduce Motion.
                    .child(if crate::motion::reduced_motion() {
                        icon("loader-circle", 14., t.ink_2).into_any_element()
                    } else {
                        icon("loader-circle", 14., t.ink_2)
                            .with_animation(
                                "translation-panel-spin",
                                Animation::new(Duration::from_secs(1)).repeat(),
                                |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
                            )
                            .into_any_element()
                    })
                    .child(div().flex_1().child(lang.t(if translating { "正在翻译…" } else { "生成中…" })))
                    .when(!translating, |d| {
                        d.child(
                            div()
                                .id("ai-panel-stop")
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_h(px(24.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .bg(t.wash)
                                .hover(|s| s.bg(t.wash_strong))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink)
                                .child(icon("square-fill", 12., t.ink))
                                .child(lang.t("停止"))
                                .on_click(cx.listener(|app, _, _, cx| app.stop_panel_answer(cx))),
                        )
                    }),
            );
        }
        body = body.children(ai_section.failure);
        if !panel.error.is_empty() {
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(t.ink_2)
                    .child(div().break_words().child(panel.error.clone()))
                    .child(
                        div().flex().child(
                            div()
                                .id("translation-panel-retry")
                                .flex()
                                .items_center()
                                .min_h(px(32.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .bg(t.wash)
                                .hover(|s| s.bg(t.wash_strong))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.ink)
                                .child(lang.t("重试"))
                                .on_click(cx.listener(|app, _, _, cx| app.request_panel_translation(cx))),
                        ),
                    ),
            );
        }
        if !panel.result.is_empty() {
            body = body.child(
                div()
                    .text_size(px(14.))
                    .break_words()
                    .line_height(px(22.75))
                    .text_color(t.ink)
                    .when(!translating, |d| d.border_t_1().border_color(t.border).pt(px(10.)))
                    .child(crate::app::selectable::selectable_text(
                    "translation-panel-result",
                    &panel.result_text,
                    panel.result.clone(),
                    &panel.focus,
                    &t,
                    window,
                )),
            );
        }

        let height = panel.height.clone();
        let content = div()
            .id("translation-panel")
            .occlude()
            .track_focus(&panel.focus)
            .key_context("Menu")
            .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.panel_key_down(e, window, cx)))
            // Radix's DismissableLayer, but the toolbar's translate button keeps it open.
            .on_mouse_down_out(cx.listener(move |app, e: &MouseDownEvent, window, cx| {
                if !button.contains(&e.position) {
                    app.reader.translation.panel_dismissed = Some(format!("a press outside it at {:?}", e.position));
                    app.close_translation_panel(false, window, cx);
                }
            }))
            .absolute()
            .left(px(left))
            .top(px(y))
            .w(px(WIDTH))
            .max_w(px(reader.2 - reader.0 - 16.))
            .max_h(px(max_h.max(0.)))
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_1()
            .border_color(t.border)
            .rounded(px(12.))
            .bg(t.surface_elevated)
            .shadow(shadows(&t.menu_shadow))
            .text_color(t.ink)
            .child(header)
            .child(body)
            .child(
                canvas(
                    move |b, window, _| {
                        let h = f32::from(b.size.height);
                        if (height.get() - h).abs() > 0.01 {
                            height.set(h);
                            window.refresh();
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );
        let menu = panel.select_open.map(|highlighted| self.render_panel_select(highlighted, window, cx));
        Some(deferred(div().absolute().size_full().child(content).children(menu).children(setup_menu)).with_priority(3).into_any_element())
    }

    /// 问 AI's own part of the panel: the questions (or setting AI up), and a failure.
    fn panel_ai_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AiSection {
        let mut section = AiSection::default();
        let ready = ai_ui::ready(&self.ai_config());
        let lang = self.lang;
        let shared = self.settings.icloud.on();
        let Some(panel) = self.reader.translation.panel.as_mut().filter(|p| p.kind == PanelKind::Ai) else { return section };
        let setting_up = !ready || panel.fixing;
        if !setting_up {
            panel.setup = None;
        } else if panel.setup.is_none() {
            let failed = panel.ai_failure.as_ref().filter(|_| panel.fixing).map(|f| lang.diagnostic(&f.message));
            let intro = failed.or_else(|| shared.then(|| lang.t("选一个 AI 服务，粘贴它的密钥就能用。密钥会加密后同步到你的其他设备。")));
            let setup = self.new_quick_setup("ai-panel", intro, panel_setup, panel_setup_ready, window, cx);
            if let Some(panel) = self.reader.translation.panel.as_mut() {
                panel.setup = Some(setup);
            }
        }
        if setting_up {
            section.questions.extend(self.render_quick_setup(panel_setup, window, cx));
        }
        let t = self.theme();
        let Some(panel) = self.reader.translation.panel.as_ref() else { return section };
        if !setting_up {
            let busy = panel.busy;
            let action = |id: &'static str, label: String| {
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_h(px(28.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .bg(t.wash)
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink)
                    .when(busy, |d| d.opacity(0.5))
                    .when(!busy, |d| d.hover(|s| s.bg(t.wash_strong)))
                    .child(label)
            };
            let quick = |id: &'static str, source: &'static str, cx: &mut Context<Self>| {
                let question = lang.t(source);
                action(id, question.clone()).when(!busy, |d| {
                    d.on_click(cx.listener(move |app, _, _, cx| app.submit_panel_question(question.clone(), cx)))
                })
            };
            section.questions.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(quick("ai-panel-explain", "解释这段", cx))
                    .child(quick("ai-panel-points", "提炼要点", cx))
                    .into_any_element(),
            );
            if let Some(field) = panel.question.clone() {
                let typed = !field.read(cx).text().trim().is_empty();
                let focused = field.read(cx).is_focused(window);
                let can_send = typed && !busy;
                section.questions.push(
                    div()
                        .flex()
                        .gap(px(6.))
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h(px(32.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(t.border)
                                .bg(t.surface)
                                .px(px(8.))
                                .flex()
                                .items_center()
                                .when(focused, |d| {
                                    d.child(div().absolute().top(px(-3.)).left(px(-3.)).right(px(-3.)).bottom(px(-3.)).rounded(px(8.)).border_2().border_color(t.accent))
                                })
                                .child(field.clone()),
                        )
                        .child(
                            div()
                                .id("ai-panel-send")
                                .flex()
                                .flex_none()
                                .items_center()
                                .min_h(px(32.))
                                .px(px(8.))
                                .rounded(px(6.))
                                .bg(t.accent_soft)
                                .when(!can_send, |d| d.opacity(0.5))
                                .when(can_send, |d| d.hover(|s| s.bg(t.wash_strong)))
                                .child(icon("send", 14., t.accent_text))
                                .when(can_send, |d| {
                                    d.on_click(cx.listener(move |app, _, _, cx| {
                                        let question = field.read(cx).text().to_owned();
                                        app.submit_panel_question(question, cx);
                                    }))
                                }),
                        )
                        .into_any_element(),
                );
            }
            let include = panel.include_context;
            section.questions.push(
                div()
                    .id("ai-panel-context")
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(t.ink_2)
                    .child(ai_ui::check_box(&t, include).when(busy, |d| d.opacity(0.5)))
                    .child(lang.t("附上邮件正文"))
                    .when(!busy, |d| {
                        d.on_click(cx.listener(|app, _, _, cx| {
                            if let Some(panel) = app.reader.translation.panel.as_mut() {
                                panel.include_context = !panel.include_context;
                                cx.notify();
                            }
                        }))
                    })
                    .into_any_element(),
            );
        }
        if let Some(failure) = panel.ai_failure.as_ref().filter(|_| !panel.busy && !panel.fixing) {
            let retry: Box<dyn Fn(&mut WaftApp, &mut Window, &mut Context<WaftApp>)> = Box::new(|app, _, cx| app.ask_panel_again(cx));
            let setup: Box<dyn Fn(&mut WaftApp, &mut Window, &mut Context<WaftApp>)> = Box::new(|app, _, cx| {
                if let Some(panel) = app.reader.translation.panel.as_mut() {
                    panel.fixing = true;
                    panel.setup = None;
                    cx.notify();
                }
            });
            section.failure = ai_ui::failure_notice(&t, lang, "ai-panel-failure", failure, Some(retry), Some(setup), cx);
        }
        section
    }

    /// The select's menu, as WebKit opens a `<select>` (an NSMenu over the box, the chosen row
    /// over it).
    fn render_panel_select(&self, highlighted: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let panel = self.reader.translation.panel.as_ref().expect("the panel is open");
        let codes = select_codes(&panel.target);
        let labels: Vec<String> = codes.iter().map(|c| language_label(lang, c)).collect();
        const ITEM: f32 = 22.;
        const PAD: f32 = 5.;
        let viewport = window.viewport_size();
        let anchor = panel.select_bounds.get();
        let widest = labels.iter().map(|l| text_width(window, l, 13., FontWeight::NORMAL)).fold(0., f32::max);
        let width = (widest + 22. + 20. + 2. * PAD).max(f32::from(anchor.size.width) + 10.).ceil();
        let height = codes.len() as f32 * ITEM + 2. * PAD;
        let chosen = codes.iter().position(|c| *c == panel.target).unwrap_or(0);
        let mut top = f32::from(anchor.top()) + (f32::from(anchor.size.height) - ITEM) / 2. - PAD - chosen as f32 * ITEM;
        top = top.min(f32::from(viewport.height) - height - 6.).max(6.);
        let left = (f32::from(anchor.left()) - 22. + 7. - PAD).max(6.).min(f32::from(viewport.width) - width - 6.);
        let items = codes.into_iter().zip(labels).enumerate().map(|(ix, (code, label))| {
            let lit = ix == highlighted;
            div()
                .id(("translation-panel-choice", ix))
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
                    if let Some(p) = app.reader.translation.panel.as_mut() {
                        if p.select_open != Some(ix) {
                            p.select_open = Some(ix);
                            cx.notify();
                        }
                    }
                }))
                .on_click(cx.listener(move |app, _, _, cx| app.choose_panel_target(code.clone(), cx)))
        });
        div()
            .id("translation-panel-select-layer")
            .absolute()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(p) = app.reader.translation.panel.as_mut() {
                        p.select_open = None;
                    }
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("translation-panel-select-menu")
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
            .into_any_element()
    }

    /// `--demo reader-translate-selection`: the word at a window point selected, then the
    /// toolbar's translate button pressed with the body focused (as `t` in the body does).
    pub(super) fn translate_selection_demo(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((body, focus)) = self.primary_card().and_then(|c| Some((c.body.clone()?, c.focus.clone()?))) else { return };
        window.focus(&focus, cx);
        {
            let mut body = body.borrow_mut();
            let Some((dx, dy)) = body.from_window(at) else { return };
            body.doc.select_at(dx, dy, waftmail_mail_html::Granularity::Word);
        }
        self.toggle_translate(window, cx);
    }
}

impl WaftApp {
    /// `--demo reader-ask-ai…` steps for screenshots (ui-reference's `openAskAiDemo`):
    /// `reader-ask-ai-ready` (AI set up, as the sample mailbox can't save it),
    /// `reader-ask-ai[@x,y]` (the word there selected, the selection menu opened there and
    /// 问 AI chosen), `reader-ask-ai-answer` (解释这段, the sample answer) and
    /// `reader-ask-ai-failure` (解释这段 answered with the key refused; e2e covers the real one).
    pub(super) fn ask_ai_demo(&mut self, step: &str, at: Option<(f32, f32)>, window: &mut Window, cx: &mut Context<Self>) {
        let explain = self.lang.t("解释这段");
        match step {
            "reader-ask-ai-ready" => {
                self.settings.ai.config = Some(waftmail_core::models::AiConfig {
                    enabled: true,
                    provider_preset: "deepseek".into(),
                    base_url: "https://api.deepseek.com/v1".into(),
                    model: "deepseek-flash".into(),
                    auto_analyze_phishing: false,
                    has_api_key: true,
                    ..Default::default()
                });
            }
            "reader-ask-ai-answer" => self.submit_panel_question(explain, cx),
            "reader-ask-ai-failure" => {
                let Some(panel) = self.reader.translation.panel.as_mut() else { return };
                panel.ai_request = Some((explain, None));
                let mut failure = AiFailure::new(AiFailureKind::Key, "AI 服务不认这个密钥，可能填错了或已失效");
                failure.detail = "Incorrect API key provided".into();
                panel.ai_failure = Some(failure);
            }
            _ => {
                let Some((body, focus)) = self.primary_card().and_then(|c| Some((c.body.clone()?, c.focus.clone()?))) else { return };
                let (x, y) = at.unwrap_or((700., 300.));
                let p = gpui::point(gpui::px(x), gpui::px(y));
                window.focus(&focus, cx);
                {
                    let mut body = body.borrow_mut();
                    let Some((dx, dy)) = body.from_window(p) else { return };
                    body.doc.select_at(dx, dy, waftmail_mail_html::Granularity::Word);
                }
                if self.open_text_menu(Some(p), false, window, cx) {
                    self.run_text_action(2, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// `--demo …+reader-translate-result-select`: the panel's whole answer selected, as a
    /// triple click on it does.
    pub(super) fn select_panel_result_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(panel) = self.reader.translation.panel.as_ref() else { return };
        let len = panel.result.len();
        let mut text = panel.result_text.borrow_mut();
        text.set_text(panel.result.clone());
        text.select(0..len);
        drop(text);
        window.focus(&panel.focus.clone(), cx);
        println!("reader-translate-result-select: selected {:?}", panel.result_text.borrow().selected());
        // What ⌘C copies now (`copy`'s first source), without writing the clipboard.
        cx.on_next_frame(window, |app, window, cx| {
            println!("reader-translate-result-select: copy takes {:?}", app.selected_window_text(window, cx));
        });
        cx.notify();
    }
}

/// 问 AI's part of the panel, drawn before the rest borrows it.
#[derive(Default)]
struct AiSection {
    questions: Vec<AnyElement>,
    failure: Option<AnyElement>,
}

/// Where the panel's quick setup lives.
fn panel_setup(app: &mut WaftApp) -> Option<&mut QuickSetup> {
    app.reader.translation.panel.as_mut()?.setup.as_mut()
}

/// AI set up from the panel: the questions back, and the question that needed it asked again.
fn panel_setup_ready(app: &mut WaftApp, _: &mut Window, cx: &mut Context<WaftApp>) {
    let Some(panel) = app.reader.translation.panel.as_mut() else { return };
    panel.fixing = false;
    panel.setup = None;
    let again = panel.ai_failure.is_some();
    cx.notify();
    if again {
        app.ask_panel_again(cx);
    }
}

/// The select's options: the target first when none of the languages is it (as the panel's
/// `<select>` adds it), then the languages.
fn select_codes(target: &str) -> Vec<String> {
    let mut codes: Vec<String> = Vec::new();
    if !LANGUAGES.iter().any(|(c, _)| *c == target) {
        codes.push(target.to_owned());
    }
    codes.extend(LANGUAGES.iter().map(|(c, _)| (*c).to_owned()));
    codes
}
