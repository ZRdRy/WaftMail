//! How AI 与安全 is drawn (the AI tab of SettingsModal.tsx, `SlidingTabs`, `SettingsNavRow`,
//! `KeyPageLink`); what it does is in `settings/ai.rs`.

use std::time::{Duration, Instant};


use gpui::{div, prelude::*, px, AnimationExt, AnyElement, Context, Div, Entity, FontWeight, Rgba, Window};

use super::{card, LABEL_LINE};
use crate::app::settings::ai::{key_page, AiDetail, AiPane, AI_PRESETS};
use crate::app::settings::field::Field;
use crate::app::WaftApp;
use crate::compose::exact::{exact_box, text_width};
use crate::motion::{Spring, SpringConfig, EASE_APPLE};
use crate::theme::shadows;
use crate::widgets::{icon, tabular_nums};

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

/// `SlidingTabs`' pill: `{ type: "spring", stiffness: 460, damping: 34 }`.
const PILL_SPRING: SpringConfig = SpringConfig { stiffness: 460., damping: 34., mass: 1. };
/// `text-[#007AFF]` of the feature pages' back button.
const BACK_BLUE: Rgba = rgba(0, 122, 255, 1.);

/// `TODO_SCAN_RANGES` (AiTodoSettings.tsx).
const TODO_SCAN_RANGES: [(u32, &str); 3] = [(24, "近 24 小时"), (48, "近 48 小时"), (168, "近 7 天")];

impl WaftApp {
    /// `replySummary`: how many quick replies, and the tone a reply starts with.
    fn ai_reply_summary(&self) -> String {
        let lang = self.lang;
        let (count, tone) = match &self.settings.values.ai_reply {
            Some(prefs) => {
                let tone = prefs.tones.iter().find(|t| t.id == prefs.default_tone).or(prefs.tones.first());
                (prefs.quick_replies.len(), tone.map(|t| if t.label.is_empty() { lang.t("未命名") } else { t.label.clone() }))
            }
            // `defaultAiReply()`: four quick replies, 专业得体 first.
            None => (4, Some(lang.t("专业得体"))),
        };
        let replies = lang.tf("{0} 个快捷回复", &[&count.to_string()]);
        match tone {
            Some(tone) => format!("{replies} · {}", lang.tf("默认语气：{0}", &[&tone])),
            None => replies,
        }
    }

    /// `todoSummary`: when to-dos are taken out, and by whose rules.
    fn ai_todo_summary(&self) -> String {
        let lang = self.lang;
        let s = &self.settings.values;
        let when = if s.auto_extract_todos {
            let range = TODO_SCAN_RANGES.iter().find(|(h, _)| *h == s.todo_scan_hours).map(|(_, l)| lang.t(l)).unwrap_or_default();
            lang.tf("自动提取{0}的来信", &[&range])
        } else {
            lang.t("只在手动提取时")
        };
        let rules = if s.todo_rules.trim().is_empty() { lang.t("默认规则") } else { lang.t("已自定义规则") };
        format!("{when} · {rules}")
    }

    /// `SlidingTabs`: AI 模型 and 决策模型, each with its dot (on in green), the pill on the
    /// one shown moving across on a spring.
    fn ai_tabs(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let assistant_on = self.settings.ai.page.as_ref().is_some_and(|p| p.enabled);
        let decision_on = self.triage.config.as_ref().is_some_and(|c| c.enabled);
        let current = self.settings.ai.page.as_ref().map_or(AiPane::Assistant, |p| p.pane);
        let tabs = [(AiPane::Assistant, lang.t("AI 模型"), assistant_on), (AiPane::Decision, lang.t("决策模型"), decision_on)];
        // `px-3`, the label, `gap-1.5` and the 6px dot.
        let widths: Vec<f32> = tabs.iter().map(|(_, label, _)| 12. + text_width(window, label, 12., FontWeight::MEDIUM) + 6. + 6. + 12.).collect();
        let index = tabs.iter().position(|(p, _, _)| *p == current).unwrap_or(0);
        let left: f32 = widths[..index].iter().map(|w| w + 2.).sum();
        let width = widths[index];
        let now = Instant::now();
        let (x, w) = match self.settings.ai.page.as_ref() {
            Some(page) => {
                let mut pill = page.pill.get().unwrap_or((Spring::at_rest(PILL_SPRING, left), Spring::at_rest(PILL_SPRING, width)));
                pill.0.retarget(left, now);
                pill.1.retarget(width, now);
                page.pill.set(Some(pill));
                let (x, _, x_rest) = pill.0.sample(now);
                let (w, _, w_rest) = pill.1.sample(now);
                if !(x_rest && w_rest) {
                    window.request_animation_frame();
                }
                (x, w)
            }
            None => (left, width),
        };
        let buttons = tabs.into_iter().zip(widths).map(|((pane, label, on), width)| {
            let active = pane == current;
            div()
                .id(if pane == AiPane::Assistant { "ai-pane-assistant" } else { "ai-pane-decision" })
                .w(px(width))
                .h(px(26.))
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(12.))
                .text_size(px(12.))
                .line_height(px(18.))
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .text_color(if active { t.ink } else { t.ink_2 })
                .when(!active, |d| d.hover(|s| s.text_color(t.ink)))
                .child(label)
                .child(
                    div()
                        .size(px(6.))
                        .flex_none()
                        .rounded_full()
                        .bg(if on { t.green } else { t.ink_3 })
                        .when(!on, |d| d.opacity(0.4)),
                )
                .on_click(cx.listener(move |app, _, _, cx| app.set_ai_pane(pane, cx)))
        });
        div().flex().child(
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(2.))
                .p(px(2.))
                .rounded_full()
                .border_1()
                .border_color(t.border)
                .bg(t.wash)
                .child(
                    div()
                        .absolute()
                        .top(px(2.))
                        .left(px(2. + x))
                        .w(px(w))
                        .h(px(26.))
                        .rounded_full()
                        .border_1()
                        .border_color(t.border)
                        .bg(t.surface)
                        .shadow(shadows(&t.shadow_sm)),
                )
                .children(buttons),
        )
    }

    pub(super) fn ai_page(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(page) = self.settings.ai.page.as_ref() else { return Vec::new() };
        let (pane, arrived, leaving) = (page.pane, page.arrived, page.leaving);
        let detail = leaving.map_or(page.detail, |l| l.0);
        let blocks = match detail {
            Some(detail) => self.ai_detail_page(detail, measuring, window, cx),
            None => {
                let mut blocks = vec![self.ai_tabs(window, cx)];
                match pane {
                    AiPane::Decision => blocks.extend(self.decision_pane(measuring, window, cx)),
                    AiPane::Assistant => blocks.extend(self.ai_assistant_pane(measuring, window, cx)),
                }
                blocks
            }
        };
        // `AI_PAGE.leave`: the page going fades out and moves 14px away from the side the next
        // comes from, in 120ms.
        if let Some((_, to, since)) = leaving.filter(|_| !measuring) {
            let column = div().flex().flex_col().gap(px(20.)).children(blocks);
            let key = super::super::ai::instant_key(since) as usize;
            return vec![div().child(column.with_animation(
                ("ai-page-leaves", key),
                gpui::Animation::new(super::super::ai::AI_PAGE_LEAVE).with_easing(|d| EASE_APPLE.at(d)),
                move |el, d| el.opacity(1. - d).relative().left(px(if crate::motion::reduced_motion() { 0. } else { -to * 14. * d })),
            ))];
        }
        // `AI_PAGE.shown`: the page arriving slides in from the side it comes from and fades in.
        let Some((key, from)) = arrived.filter(|_| !measuring) else { return blocks };
        let column = div().flex().flex_col().gap(px(20.)).children(blocks);
        vec![div().child(column.with_animation(
            ("ai-page-arrives", key),
            gpui::Animation::new(Duration::from_millis(240)).with_easing(|d| EASE_APPLE.at(d)),
            // Under Reduce Motion framer jumps `x`; the opacity still fades in.
            move |el, d| el.opacity(d).relative().left(px(if crate::motion::reduced_motion() { 0. } else { from * 22. * (1. - d) })),
        ))]
    }

    /// A feature page: the way back, its title and line, and its settings.
    fn ai_detail_page(&self, detail: AiDetail, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let (title, line) = match detail {
            AiDetail::Reply => ("AI 回复", "起草回复时可选的快捷回复、语气，以及每次都要遵守的要求"),
            AiDetail::Todos => ("待办提取", "什么时候提取待办，以及按什么规则提取"),
        };
        let Some(page) = self.settings.ai.page.as_ref() else { return Vec::new() };
        let button = page.button(None);
        let bounds = button.bounds.clone();
        let back = div()
            .id("ai-detail-back")
            .track_focus(&button.focus)
            .focus_visible(|s| s.bg(t.wash))
            .relative()
            .child(gpui::canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {}).absolute().size_full())
            .ml(px(-6.))
            .h(px(28.))
            .flex()
            .items_center()
            .gap(px(2.))
            .pl(px(4.))
            .pr(px(8.))
            .rounded(px(7.))
            .text_size(px(12.5))
            .line_height(px(18.75))
            .text_color(BACK_BLUE)
            .hover(|s| s.bg(p.control))
            .child(icon("chevron-left", 16., BACK_BLUE))
            .child(lang.t("AI 模型"))
            .on_click(cx.listener(|app, event: &gpui::ClickEvent, window, cx| {
                app.show_ai_detail(None, matches!(event, gpui::ClickEvent::Keyboard(_)), window, cx)
            }));
        let head = div()
            .mt(px(-4.))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().flex().child(back))
            .child(
                div()
                    .child(
                        div()
                            .text_size(px(17.))
                            .line_height(px(25.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.ink)
                            .child(lang.t(title)),
                    )
                    .child(div().mt(px(2.)).text_size(px(11.5)).line_height(px(17.25)).text_color(t.ink_3).child(lang.t(line))),
            );
        match detail {
            AiDetail::Reply => std::iter::once(head).chain(self.ai_reply_blocks(measuring, window, cx)).collect(),
            // AiTodoSettings (decision_page.rs).
            AiDetail::Todos => std::iter::once(head).chain(self.todo_settings_blocks(measuring, window, cx)).collect(),
        }
    }

    fn ai_assistant_pane(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let saved = self.settings.ai.config.clone().unwrap_or_default();
        let Some(page) = self.settings.ai.page.as_ref() else { return Vec::new() };

        let toggles = card(
            t,
            p,
            vec![
                Some(self.toggle_row(
                    "ai-enabled",
                    "启用 AI 智能助手",
                    Some("支持钓鱼语义深检、一键智能回复与协同润色"),
                    page.enabled,
                    |app, on, cx| app.set_ai_enabled(on, cx),
                    cx,
                )),
                Some(self.toggle_row(
                    "ai-auto-phishing",
                    "打开邮件时自动获取 AI 复核意见",
                    Some("向所选服务发送发件域名、脱敏摘录和链接域名。风险等级由本地规则判断。"),
                    page.auto_phishing,
                    |app, on, cx| app.set_ai_auto_phishing(on, cx),
                    cx,
                )),
            ],
        );

        let presets: Vec<(String, String)> = AI_PRESETS.iter().map(|(id, label, _, _)| ((*id).to_owned(), (*label).to_owned())).collect();
        let preset_row = self.select_row("ai-preset", "服务商预设", None, presets, &page.preset, window, cx);

        // A `<label>` on its own line (see translation_page.rs: a 20px line in WebKit).
        let plain_label = |text: String| {
            div().relative().child(exact_box(0., 20.)).child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .whitespace_nowrap()
                    .text_size(px(11.5))
                    .line_height(px(LABEL_LINE - 2.))
                    .text_color(t.ink_3)
                    .child(text),
            )
        };
        let input = |field: &Entity<Field>, cx: &mut Context<Self>| {
            let focused = field.read(cx).is_focused(window);
            div()
                .h(px(32.))
                .rounded(px(8.))
                .border_1()
                .border_color(if focused { t.accent } else { t.border })
                .bg(p.bg)
                .px(px(10.))
                .flex()
                .items_center()
                .when(!measuring, |d| d.child(field.clone()))
        };
        let preset = page.preset.as_str();
        let base_typed = page.base_url.read(cx).text().to_owned();
        let local_hint = matches!(preset, "custom" | "ollama").then(|| {
            div()
                .text_size(px(11.))
                .line_height(px(15.125))
                .text_color(t.ink_3)
                .child(lang.tf("本机模型可用 HTTP（例如 {0}），局域网和远程模型需用 HTTPS。", &["http://localhost:11434/v1"]))
        });
        let address = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(plain_label(lang.t("API 基础地址")))
            .child(input(&page.base_url, cx))
            .children(local_hint);
        let model = div().flex().flex_col().gap(px(4.)).child(plain_label(lang.t("模型名称 Model"))).child(input(&page.model, cx));

        let placeholder = if saved.has_api_key && saved.provider_preset == page.preset && saved.base_url == base_typed {
            lang.t("••••••••（已保存）")
        } else if page.preset == "ollama" {
            lang.t("本地 Ollama 可留空")
        } else {
            "sk-...".to_owned()
        };
        if page.key.read(cx).placeholder() != placeholder.as_str() {
            page.key.update(cx, |f, cx| f.set_placeholder(placeholder, cx));
        }
        let key_label = div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_size(px(11.5)).line_height(px(17.25)).text_color(t.ink_3).child(lang.t("API 密钥")))
            .when(saved.has_api_key, |d| {
                d.child(
                    div()
                        .id("ai-clear-key")
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .text_color(t.red)
                        .hover(|s| s.underline())
                        .child(lang.t("清除密钥"))
                        .on_click(cx.listener(|app, _, _, cx| app.clear_ai_key(cx))),
                )
            });
        let key_link = key_page(preset).map(|(name, url)| {
            // A Chinese name sits in the sentence without spaces around it.
            let han = name.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
            let text = if han { lang.tf("前往{0}获取密钥", &[&lang.t(name)]) } else { lang.tf("前往 {0} 获取密钥", &[name]) };
            div().flex().child(
                div()
                    .id("ai-key-page")
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .text_center()
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.accent_text)
                    .hover(|s| s.underline())
                    .child(text)
                    .child(icon("external-link", 12., t.accent_text))
                    .on_click(move |_, _, cx| cx.open_url(url)),
            )
        });
        let key = div().flex().flex_col().gap(px(4.)).child(key_label).child(input(&page.key, cx)).children(key_link);
        // `grid sm:grid-cols-2 gap-3`: the window is always wider than `sm`.
        let pair = div().flex().items_start().gap(px(12.)).child(model.flex_1().min_w_0()).child(key.flex_1().min_w_0());

        let typed_key = !page.key.read(cx).text().trim().is_empty();
        let test_result = page.test_result.as_ref().map(|r| {
            let (bg, color) = if r.ok { (rgba(22, 163, 74, 0.1), t.green) } else { (rgba(220, 38, 38, 0.1), t.red) };
            div()
                .id("ai-test-result")
                .rounded(px(8.))
                .px(px(12.))
                .py(px(8.))
                .bg(bg)
                .text_color(color)
                .text_size(px(11.5))
                .line_height(px(17.25))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(icon(if r.ok { "check-circle2" } else { "alert-circle" }, 14., color))
                .child(div().flex_1().min_w_0().truncate().child(lang.diagnostic(&r.message)))
                .when(r.latency_ms > 0, |d| d.child(div().font_features(tabular_nums()).opacity(0.8).child(format!("{}ms", r.latency_ms))))
                .when(!r.ok && typed_key, |d| {
                    d.child(
                        div()
                            .id("ai-keep-key")
                            .flex_none()
                            .font_weight(FontWeight::MEDIUM)
                            .hover(|s| s.underline())
                            .when(page.saving > 0, |d| d.opacity(0.5))
                            .child(lang.t("仍然保存"))
                            .when(page.saving == 0, |d| d.on_click(cx.listener(|app, _, _, cx| app.keep_untested_ai_key(cx)))),
                    )
                })
        });
        // `PressButton variant="subtle" size="sm"`, which here may shrink as a flex item does:
        // English's line and label are too long for one row, so both give way and the label
        // breaks onto two lines (the box stays 28px tall), as in WebKit.
        let test_label = lang.t(if page.testing { "测试中…" } else { "测试连接" });
        let test_button = div()
            .id("ai-test")
            .min_w_0()
            .flex_basis(px(text_width(window, &test_label, 12., FontWeight::MEDIUM) + 22.))
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.wash)
            .text_color(t.ink)
            .hover(|s| s.bg(t.wash_strong))
            .when(page.testing, |d| d.opacity(0.45))
            .child(div().min_w_0().text_center().text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).child(test_label))
            .when(!page.testing, |b| b.on_click(cx.listener(|app, _, _, cx| app.test_ai(None, cx))));
        let footer = div()
            .pt(px(2.))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .text_size(px(11.))
                    .line_height(px(16.5))
                    .text_color(t.ink_3)
                    .child(lang.t(if page.saving > 0 { "保存中…" } else { "粘贴密钥后会自动测试并保存，修改即生效" })),
            )
            .child(test_button);
        let body = div()
            .px(px(16.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(address)
            .child(pair)
            .children(test_result)
            .child(footer)
            .into_any_element();
        let service = card(t, p, vec![Some(preset_row), Some(body)]);

        let nav_row = |id: &'static str, detail: AiDetail, title: String, summary: String, cx: &mut Context<Self>| -> AnyElement {
            let button = page.button(Some(detail));
            let bounds = button.bounds.clone();
            div()
                .id(id)
                .track_focus(&button.focus)
                .focus_visible(|s| s.bg(p.control))
                .relative()
                .child(gpui::canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {}).absolute().size_full())
                .group(id)
                .flex()
                .items_center()
                .gap(px(12.))
                .min_h(px(52.))
                .px(px(16.))
                .py(px(10.))
                .hover(|s| s.bg(t.wash))
                .active(|s| s.bg(p.control))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(px(13.)).line_height(px(17.875)).text_color(t.ink).child(title))
                        .child(div().mt(px(2.)).truncate().text_size(px(11.)).line_height(px(15.125)).text_color(t.ink_3).child(summary)),
                )
                .child(
                    div()
                        .flex_none()
                        .group_hover(id, |s| s.ml(px(2.)).mr(px(-2.)))
                        .child(icon("chevron-right", 14., t.ink_3)),
                )
                .on_click(cx.listener(move |app, event: &gpui::ClickEvent, window, cx| {
                    app.show_ai_detail(Some(detail), matches!(event, gpui::ClickEvent::Keyboard(_)), window, cx)
                }))
                .into_any_element()
        };
        let features_head = div()
            .px(px(16.))
            .pt(px(12.))
            .pb(px(8.))
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(19.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink)
                    .child(lang.t("AI 功能")),
            )
            .child(div().mt(px(2.)).text_size(px(11.)).line_height(px(16.5)).text_color(t.ink_3).child(lang.t("点进去设置每项功能怎么做")))
            .into_any_element();
        let (reply_summary, todo_summary) = (self.ai_reply_summary(), self.ai_todo_summary());
        let features = card(
            t,
            p,
            vec![
                Some(features_head),
                Some(nav_row("ai-feature-reply", AiDetail::Reply, lang.t("AI 回复"), reply_summary, cx)),
                Some(nav_row("ai-feature-todos", AiDetail::Todos, lang.t("待办提取"), todo_summary, cx)),
            ],
        );
        vec![toggles, service, features]
    }
}
