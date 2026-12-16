//! How 决策模型 (DecisionSettings.tsx) and 待办提取 (AiTodoSettings.tsx) are drawn; what they
//! do is `settings/decision.rs`.

use std::time::{Duration, Instant};

use gpui::{
    canvas, div, prelude::*, px, Animation, AnimationExt, AnyElement, Context, Div, Entity, FontWeight, HighlightStyle, Rgba,
    SharedString, StyledText, Transformation, Window,
};

use super::{card, row_text, shadows, Shadow, SWITCH_ON};
use crate::app::settings::decision::{
    clock, rule_lines, service, Seen, Swap, Tone, SERVICES, TODO_EXAMPLES, TODO_SCAN_RANGES,
};
use crate::app::settings::field::Field;
use crate::app::WaftApp;
use crate::compose::exact::text_width;
use crate::motion::{Spring, EASE_APPLE, SPRING_TACTILE};
use crate::widgets::{icon, tabular_nums};

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

/// `text-[#007AFF]` of the banner's 去设置.
const SYSTEM_BLUE: Rgba = rgba(0, 122, 255, 1.);
const RED_SOFT: Rgba = rgba(220, 38, 38, 0.1);
const GREEN_SOFT: Rgba = rgba(22, 163, 74, 0.1);
/// `LABEL`: `block text-[11.5px] leading-4`.
const LABEL_H: f32 = 16.;
/// `HINT`: `text-[11px] leading-snug`.
const HINT_LINE: f32 = 15.125;
/// `waftmail-ai-breathe`: 1.6 s, ease-in-out, for ever.
const BREATHE: Duration = Duration::from_millis(1600);
const SPRING_TIME: Duration = Duration::from_millis(500);

/// `KEY_PAGES` for the decision services: who issues the key (source text) and where.
fn key_page(service: &str) -> Option<(&'static str, &'static str)> {
    Some(match service {
        "jev" => ("TypeSafe", "https://console.typesafe.ai/"),
        "aliyun" => ("阿里云百炼", "https://bailian.console.aliyun.com/cn-beijing/model/settings/api-key"),
        "tencent" => ("腾讯云", "https://console.cloud.tencent.com/tokenhub/apikey"),
        _ => return None,
    })
}

/// `SPRING_TACTILE` from 0 to 1, `secs` after it set off. It keeps moving under Reduce
/// Motion (it drives opacities too); the scales and turns it drives jump then.
fn spring_at(secs: f32) -> f32 {
    let start = Instant::now();
    let mut spring = Spring::at_rest(SPRING_TACTILE, 0.).fading();
    spring.retarget(1., start);
    spring.sample(start + Duration::from_secs_f32(secs.max(0.))).0
}

/// CSS `ease-in-out`.
fn ease_in_out(t: f32) -> f32 {
    crate::motion::CubicBezier(0.42, 0., 0.58, 1.).at(t)
}

impl WaftApp {
    /// `SettingsToggleRow` whose change may move the focus (the window is passed on).
    fn decision_switch_row(
        &self,
        id: &'static str,
        title: &str,
        description: &str,
        on: bool,
        change: impl Fn(&mut WaftApp, bool, &mut Window, &mut Context<WaftApp>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let flip = change.clone();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(12.))
            .min_h(px(46.))
            .child(
                div()
                    .id(SharedString::from(format!("{id}-label")))
                    .min_w_0()
                    .child(row_text(t, lang.t(title), Some(lang.t(description))))
                    .on_click(cx.listener(move |app, _, window, cx| flip(app, !on, window, cx))),
            )
            .child(
                div()
                    .id(id)
                    .relative()
                    .flex_none()
                    .w(px(38.))
                    .h(px(22.))
                    .rounded_full()
                    .bg(if on { SWITCH_ON } else { p.control_hover })
                    .child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .left(px(if on { 18. } else { 2. }))
                            .size(px(18.))
                            .rounded_full()
                            .bg(gpui::white())
                            .shadow(shadows(&[Shadow(0., 1., 3., 0., rgba(0, 0, 0, 0.28), false)])),
                    )
                    .on_click(cx.listener(move |app, _, window, cx| change(app, !on, window, cx))),
            )
            .into_any_element()
    }

    /// The decision pane: the switch and 补分拣, the service and its settings, the features,
    /// and what is sent.
    pub(super) fn decision_pane(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let Some(page) = self.settings.decision.page.as_ref() else { return Vec::new() };
        let gap = self.decision_page_gap();
        let saving = page.saving > 0;
        let backfilling = self.triage.backfilling;

        // 启用决策模型 and 补分拣已有邮件.
        let enabled = self.decision_switch_row(
            "decision-enabled",
            "启用决策模型",
            "用一个又快又省的小模型分拣收件箱。它和 AI 模型各自独立，可以只开其中一个。",
            page.enabled,
            |app, on, window, cx| app.change_decision(move |p| p.enabled = on, window, cx),
            cx,
        );
        let features = page.reply || page.categories || page.phishing;
        let backfill_disabled = page.stopping || (!backfilling && (saving || !page.enabled || gap.is_some() || !features));
        let backfill_label = lang.t(if page.stopping {
            "正在停止…"
        } else if backfilling {
            "停止补分拣"
        } else {
            "开始补分拣"
        });
        let backfill_button = self
            .press_button("decision-backfill", backfill_label, false, backfill_disabled, window)
            .when(!backfill_disabled, |b| b.on_click(cx.listener(|app, _, _, cx| app.toggle_backfill(cx))));
        let backfill = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(px(12.))
            .gap_y(px(6.))
            .border_t_1()
            .border_color(t.border_subtle)
            .px(px(16.))
            .py(px(12.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex_basis(px(192.))
                    .child(div().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink).child(lang.t("补分拣已有邮件")))
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(px(11.))
                            .line_height(px(16.5))
                            .text_color(t.ink_3)
                            .child(lang.t("处理最近 300 个收件箱会话中的未分拣邮件。")),
                    ),
            )
            .child(backfill_button)
            .into_any_element();
        let switch_card = card(t, p, vec![Some(enabled), Some(backfill)]);

        // 服务: the four services.
        let dpr = window.scale_factor();
        let ring = (1.5 * dpr).round() / dpr;
        let tiles = SERVICES.iter().map(|(id, name, note, _, _)| {
            let chosen = page.provider == *id;
            let name = if *id == "jev" { (*name).to_owned() } else { lang.t(name) };
            let id = *id;
            div()
                .id(SharedString::from(format!("decision-service-{id}")))
                .relative()
                .flex_1()
                .min_w_0()
                .min_h(px(54.))
                .flex()
                .flex_col()
                .rounded(px(10.))
                .px(px(10.))
                .py(px(8.))
                // `shadow-[inset_0_0_0_1.5px]`, its edge on whole device pixels as WebKit draws it
                // (two pixels at 1x, three at 2x).
                .when(chosen, |d| d.bg(p.bg).shadow(shadows(&[Shadow(0., 0., 0., ring, t.accent, true)])))
                .when(!chosen, |d| d.bg(p.control).hover(|s| s.bg(p.control_hover)))
                .child(
                    div()
                        .pr(px(16.))
                        .text_size(px(12.5))
                        .line_height(px(17.1875))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.ink)
                        .child(name),
                )
                .child(div().mt(px(2.)).text_size(px(11.)).line_height(px(HINT_LINE)).text_color(t.ink_3).child(lang.t(note)))
                .when(chosen, |d| d.child(div().absolute().right(px(8.)).top(px(8.)).child(icon("check-w2_4", 14., t.accent))))
                .on_click(cx.listener(move |app, _, _, cx| app.choose_decision_service(id, cx)))
        });
        let services = div()
            .px(px(16.))
            .pt(px(12.))
            .pb(px(14.))
            .child(div().mb(px(8.)).text_size(px(13.)).line_height(px(19.5)).text_color(t.ink).child(lang.t("服务")))
            .child(div().flex().gap(px(8.)).children(tiles))
            .when(page.provider == "tencent", |d| {
                d.child(
                    div()
                        .mt(px(10.))
                        .text_size(px(11.))
                        .line_height(px(HINT_LINE))
                        .text_color(t.ink_3)
                        .child(lang.t("腾讯云目前没有专门的决策模型，这里由混元的快速对话模型回答同样的判断题。")),
                )
            })
            .into_any_element();
        let protocol = (page.provider == "custom").then(|| {
            let description =
                if page.protocol == "chat" { "任何兼容 OpenAI 的小模型都可以，比如各家的 flash、mini 型号" } else { "服务本身提供决策模型接口（System One）" };
            self.select_row(
                "decision-protocol",
                "接口类型",
                Some(description),
                vec![("chat".into(), "对话模型".into()), ("systemone".into(), "决策模型接口".into())],
                &page.protocol,
                window,
                cx,
            )
        });

        // The fields.
        let label = |text: String| div().h(px(LABEL_H)).text_size(px(11.5)).line_height(px(LABEL_H)).text_color(t.ink_3).child(text);
        let hint = |text: String| div().text_size(px(11.)).line_height(px(HINT_LINE)).text_color(t.ink_3).child(text);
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
        let provider = page.provider.as_str();
        let local = self.decision_local(cx);
        let has_key = self.decision_stored().is_some_and(|s| s.has_api_key);
        let placeholders = [
            (
                &page.address,
                match provider {
                    "aliyun" => "llm-xxxx.cn-beijing.maas.aliyuncs.com".to_owned(),
                    _ if page.protocol == "chat" => "https://api.example.com/v1".to_owned(),
                    _ => "https://api.example.com/v1/systemone".to_owned(),
                },
            ),
            (&page.model, Some(service(provider).3).filter(|m| !m.is_empty()).unwrap_or("gemini-flash / gpt-mini").to_owned()),
            (
                &page.key,
                if has_key {
                    lang.t("••••••••（已保存）")
                } else if local {
                    lang.t("本机服务可留空")
                } else {
                    "sk-...".to_owned()
                },
            ),
        ];
        for (field, text) in placeholders {
            if field.read(cx).placeholder() != text.as_str() {
                field.update(cx, |f, cx| f.set_placeholder(text, cx));
            }
        }
        let address = matches!(provider, "aliyun" | "custom").then(|| {
            let title = if provider == "aliyun" { "API Host".to_owned() } else { lang.t("API 基础地址") };
            let note = match provider {
                "custom" => lang.tf("本机模型可用 HTTP（例如 {0}），局域网和远程模型需用 HTTPS。", &["http://localhost:11434/v1"]),
                _ => lang.t("在百炼控制台的业务空间页复制 API Host，也可以只填业务空间 ID（llm- 开头）。"),
            };
            div().flex().flex_col().gap(px(4.)).child(label(title)).child(input(&page.address, cx)).child(hint(note))
        });
        let model = div().flex().flex_col().gap(px(4.)).child(label(lang.t("模型名称 Model"))).child(input(&page.model, cx));
        let key_label = div()
            .h(px(LABEL_H))
            .flex()
            .items_center()
            .justify_between()
            .child(label(lang.t("API 密钥")))
            .when(has_key, |d| {
                d.child(
                    div()
                        .id("decision-clear-key")
                        .text_size(px(11.))
                        .line_height(px(16.5))
                        .text_color(t.red)
                        .hover(|s| s.underline())
                        .child(lang.t("清除密钥"))
                        .on_click(cx.listener(|app, _, _, cx| app.clear_decision_key(cx))),
                )
            });
        let key_link = key_page(provider).map(|(name, url)| {
            // A Chinese name sits in the sentence without spaces around it.
            let han = name.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
            let text = if han { lang.tf("前往{0}获取密钥", &[&lang.t(name)]) } else { lang.tf("前往 {0} 获取密钥", &[name]) };
            div().flex().child(
                div()
                    .id("decision-key-page")
                    .flex()
                    .items_center()
                    .gap(px(2.))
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
            let (bg, color) = if r.ok { (GREEN_SOFT, t.green) } else { (RED_SOFT, t.red) };
            div()
                .id("decision-test-result")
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
                            .id("decision-keep-key")
                            .flex_none()
                            .font_weight(FontWeight::MEDIUM)
                            .hover(|s| s.underline())
                            .when(saving, |d| d.opacity(0.5))
                            .child(lang.t("仍然保存"))
                            .when(!saving, |d| d.on_click(cx.listener(|app, _, _, cx| app.keep_untested_decision_key(cx)))),
                    )
                })
        });
        let failure = self.decision_failure_banner(window, cx);
        let status = self.decision_status_row(window, cx);
        let mut body = div().px(px(16.)).py(px(14.)).flex().flex_col();
        let mut blocks: Vec<AnyElement> = Vec::new();
        blocks.extend(address.map(IntoElement::into_any_element));
        blocks.push(pair.into_any_element());
        blocks.extend(test_result.map(IntoElement::into_any_element));
        // `space-y-3`: the banner brings its own 12px while it shows (or leaves).
        for (ix, block) in blocks.into_iter().enumerate() {
            body = body.child(div().when(ix > 0, |d| d.mt(px(12.))).child(block));
        }
        body = body.children(failure).child(div().mt(px(12.)).child(status));
        // `{provider === "custom" && <SettingsSelectRow …/>}`: a `false` child, which
        // SettingsCard leaves out, line and all.
        let rows = std::iter::once(services).chain(protocol).chain([body.into_any_element()]);
        let service_card = card(t, p, rows.map(Some).collect());

        // The features.
        let feature = |id: &'static str, title: &'static str, description: &'static str, on: bool, set: fn(&mut crate::app::settings::decision::DecisionPage, bool), cx: &mut Context<Self>| {
            Some(self.decision_switch_row(id, title, description, on, move |app, on, window, cx| app.change_decision(move |p| set(p, on), window, cx), cx))
        };
        let features_card = card(
            t,
            p,
            vec![
                feature("decision-reply", "待回复", "在收件箱筛选出对方等你答复的邮件", page.reply, |p, on| p.reply = on, cx),
                feature(
                    "decision-categories",
                    "邮件分类",
                    "按往来邮件、通知、订阅、账单、验证码、推广归类，可在收件箱按类查看",
                    page.categories,
                    |p, on| p.categories = on,
                    cx,
                ),
                feature(
                    "decision-send-check",
                    "发送前检查附件",
                    "正文提到附件却没有添加时提醒一次。会把草稿的主题和正文发给决策模型",
                    page.send_check,
                    |p, on| p.send_check = on,
                    cx,
                ),
                feature(
                    "decision-phishing",
                    "可疑邮件提示",
                    "在安全卡片里补充提示。风险等级仍由本地规则判断，不会把邮件标为安全",
                    page.phishing,
                    |p, on| p.phishing = on,
                    cx,
                ),
            ],
        );
        let footnote = div().px(px(4.)).text_size(px(11.)).line_height(px(HINT_LINE)).text_color(t.ink_3).child(lang.t(
            "收到的邮件只发送发件人名称和域名、脱敏后的主题与正文摘录、链接域名，范围是收件箱最新的 300 个会话；本地规则能判断的邮件不会发送。服务出错或超时时这些功能会跳过，不影响收发邮件。",
        ));
        vec![switch_card, service_card, features_card, footnote]
    }

    /// Why sorting stopped, with 重试: it opens (`gridTemplateRows` 0fr → 1fr) and closes in
    /// 0.2 s, fading as it does.
    fn decision_failure_banner(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme();
        let lang = self.lang;
        let page = self.settings.decision.page.as_ref()?;
        let failure = self.decision_failure();
        let (on, text, change) = Seen::update(&page.failure_seen, failure.is_some(), failure.as_deref().unwrap_or_default(), || {
            self.settings.decision.next_change()
        });
        let length = Duration::from_millis(200);
        let progress = match change {
            Some((at, _)) => (at.elapsed().as_secs_f32() / length.as_secs_f32()).min(1.),
            None => 1.,
        };
        if !on && progress >= 1. {
            return None;
        }
        if progress < 1. {
            window.request_animation_frame();
        }
        let retrying = page.retrying;
        let status = self.triage.status.as_ref();
        let when = status.and_then(|s| s.failed_at).map(|at| clock(at, lang));
        let banner = div()
            .id("decision-failure")
            .flex()
            .items_start()
            .gap(px(8.))
            .rounded(px(8.))
            .bg(RED_SOFT)
            .px(px(12.))
            .py(px(8.))
            .text_size(px(11.5))
            .line_height(px(15.8125))
            .text_color(t.red)
            .child(div().mt(px(1.)).child(icon("alert-circle", 14., t.red)))
            .child({
                // The time runs on in the same line (`<span className="ml-1.5 opacity-70">`): an
                // en space (5.75px at 11.5px) for the margin, the time faded to 70%.
                let said = lang.diagnostic(&text);
                let line = match when {
                    Some(when) => {
                        let start = said.len();
                        let line = format!("{said}\u{2002}{when}");
                        let faded = HighlightStyle { fade_out: Some(0.3), ..Default::default() };
                        StyledText::new(line.clone()).with_highlights([(start..line.len(), faded)])
                    }
                    None => StyledText::new(said),
                };
                div().min_w_0().flex_1().child(line)
            })
            .child({
                // `animate-spin`, still under Reduce Motion.
                let spin = (retrying && !crate::motion::reduced_motion()).then(|| {
                    icon("rotate-cw", 12., t.red).with_animation(
                        "decision-retry-spin",
                        Animation::new(Duration::from_secs(1)).repeat(),
                        |svg, d| svg.with_transformation(Transformation::rotate(gpui::radians(d * std::f32::consts::TAU))),
                    )
                });
                div()
                    .id("decision-retry")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .font_weight(FontWeight::MEDIUM)
                    .hover(|s| s.underline())
                    .when(retrying, |d| d.opacity(0.6))
                    .map(|d| match spin {
                        Some(spin) => d.child(spin),
                        None => d.child(icon("rotate-cw", 12., t.red)),
                    })
                    .child(lang.t(if retrying { "重试中…" } else { "重试" }))
                    .when(!retrying, |d| d.on_click(cx.listener(|app, _, _, cx| app.retry_sorting(cx))))
            });
        // The banner's own height (`grid-template-rows: 0fr → 1fr`), measured as it is drawn:
        // it keeps its height inside the clipped row.
        let height = self.settings.decision.banner_height.clone();
        let measured = height.get();
        let banner = banner.relative().child(
            canvas(move |b, _, _| height.set(f32::from(b.size.height)), |_, _, _, _| {}).absolute().top_0().left_0().size_full(),
        );
        let shown = if on { EASE_APPLE.at(progress) } else { 1. - EASE_APPLE.at(progress) };
        let full = progress >= 1. && on;
        Some(
            div()
                .mt(px(12.))
                .relative()
                .when(!full, |d| d.h(px(measured * shown)).overflow_hidden())
                .opacity(shown)
                .child(banner)
                .into_any_element(),
        )
    }

    /// The status line (its dot breathing while sorting runs; the text swaps with a fade) and
    /// 测试连接.
    fn decision_status_row(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let Some(page) = self.settings.decision.page.as_ref() else { return div() };
        let (tone, text) = self.decision_status_line();
        let color = match tone {
            Tone::Ready => t.green,
            Tone::Todo => t.amber,
            Tone::Error => t.red,
            Tone::Working => t.accent_text,
            Tone::Quiet => t.ink_3,
        };
        let dot = (tone != Tone::Quiet).then(|| {
            let dot = div().size(px(6.)).flex_none().rounded_full().bg(color);
            if tone == Tone::Working && !crate::motion::reduced_motion() {
                div()
                    .size(px(6.))
                    .flex_none()
                    .child(dot.with_animation("decision-breathe", Animation::new(BREATHE).repeat(), |el, d| {
                        // 1 → 0.55 and 0.88 at the middle → 1.
                        let k = if d < 0.5 { ease_in_out(d * 2.) } else { 1. - ease_in_out((d - 0.5) * 2.) };
                        let scale = 1. - 0.12 * k;
                        let inset = 3. * (1. - scale);
                        el.opacity(1. - 0.45 * k).size(px(6. * scale)).relative().left(px(inset)).top(px(inset))
                    }))
                    .into_any_element()
            } else {
                dot.into_any_element()
            }
        });
        // `AnimatePresence mode="wait"`: the old text leaves (up 2px) in 0.12 s, then the new
        // one comes (from 2px down) in 0.12 s.
        let (shown, prev, change) = Swap::update(&page.status_seen, &text, || self.settings.decision.next_change());
        let step = Duration::from_millis(120);
        let label = |text: String| div().min_w_0().child(text);
        let words: AnyElement = match change {
            Some((at, n)) if at.elapsed() < step * 2 => {
                window.request_animation_frame();
                let elapsed = at.elapsed();
                if elapsed < step {
                    let d = EASE_APPLE.at(elapsed.as_secs_f32() / step.as_secs_f32());
                    // Under Reduce Motion `y` jumps; the opacity still moves.
                    let y = if crate::motion::reduced_motion() { -2. } else { -2. * d };
                    label(prev.unwrap_or_default()).opacity(1. - d).relative().top(px(y)).into_any_element()
                } else {
                    label(shown)
                        .with_animation(
                            SharedString::from(format!("decision-status-{n}")),
                            Animation::new(step).with_easing(|d| EASE_APPLE.at(d)),
                            |el, d| el.opacity(d).relative().top(px(if crate::motion::reduced_motion() { 0. } else { 2. * (1. - d) })),
                        )
                        .into_any_element()
                }
            }
            _ => label(shown).into_any_element(),
        };
        let status = div()
            .id("decision-status")
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .text_size(px(11.))
            .line_height(px(16.5))
            .text_color(color)
            .children(dot)
            .child(words);
        // `PressButton variant="subtle" size="sm"` (it may shrink, as on AI 模型).
        let testing = page.testing;
        let test_label = lang.t(if testing { "测试中…" } else { "测试连接" });
        let test_button = div()
            .id("decision-test")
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
            .when(testing, |d| d.opacity(0.45))
            .child(div().min_w_0().text_center().text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).child(test_label))
            .when(!testing, |b| b.on_click(cx.listener(|app, _, window, cx| app.test_decision(None, window, cx))));
        div().pt(px(2.)).flex().items_center().justify_between().gap(px(8.)).child(status).child(test_button)
    }

    /// 待办提取's settings, under its heading: the banner while AI isn't ready, the switch and
    /// the range, the rules with the examples, and the line with 恢复默认.
    pub(super) fn todo_settings_blocks(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let v = &self.settings.values;
        let Some(page) = self.settings.decision.todos.as_ref() else { return Vec::new() };
        let mut blocks = Vec::new();

        // `aiReady`: AI on, with a key or a model on this computer.
        let ready = self.settings.ai.config.as_ref().is_some_and(crate::app::settings::ai::ai_ready);
        let (on, _, change) = Seen::update(&page.banner_seen, !ready, "", || self.settings.decision.next_change());
        let length = Duration::from_millis(180);
        let progress = change.map_or(1., |(at, _)| (at.elapsed().as_secs_f32() / length.as_secs_f32()).min(1.));
        if progress < 1. {
            window.request_animation_frame();
        }
        if on || progress < 1. {
            let shown = if on { EASE_APPLE.at(progress) } else { 1. - EASE_APPLE.at(progress) };
            blocks.push(
                div().opacity(shown).relative().top(px(match (crate::motion::reduced_motion(), on) {
                    // `y` jumps under Reduce Motion; the opacity still moves.
                    (true, true) => 0.,
                    (true, false) => -4.,
                    _ => -4. * (1. - shown),
                })).child(
                    div()
                        .id("todo-ai-banner")
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(12.))
                        .rounded(px(10.))
                        .bg(p.control)
                        .px(px(14.))
                        .py(px(10.))
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(t.ink_2)
                        .child(div().min_w_0().child(lang.t("提取待办要用到 AI 模型，先在上一页开启并设置好。")))
                        .child(
                            div()
                                .id("todo-ai-set-up")
                                .flex_none()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(SYSTEM_BLUE)
                                .hover(|s| s.underline())
                                .child(lang.t("去设置"))
                                .on_click(cx.listener(|app, _, window, cx| app.todo_rules_set_up_ai(window, cx))),
                        ),
                ),
            );
        }

        let ranges: Vec<(String, String)> = TODO_SCAN_RANGES.iter().map(|(h, l)| (h.to_string(), (*l).to_owned())).collect();
        blocks.push(card(
            t,
            p,
            vec![
                Some(self.toggle_row(
                    "todo-auto",
                    "自动提取待办事项",
                    Some("开启后，所有邮箱中符合范围的未读来信主题和正文片段会发给你配置的 AI 服务。"),
                    v.auto_extract_todos,
                    |app, on, cx| app.change_setting(crate::app::settings::values::Change::AutoExtractTodos(on), cx),
                    cx,
                )),
                Some(self.select_row("todo-scan", "待办扫描范围", None, ranges, &v.todo_scan_hours.to_string(), window, cx)),
            ],
        ));

        // 提取规则: the field and the examples.
        let rules = page.rules.read(cx).text().to_owned();
        let chosen = rule_lines(&rules);
        let focused = page.rules.read(cx).is_focused(window);
        // `rows={4}` of 12.5px at `leading-relaxed`, `py-2` and the border.
        let field_h = 4. * 12.5 * 1.625 + 16. + 2.;
        let field = div()
            .id("todo-rules")
            .h(px(field_h))
            .rounded(px(8.))
            .border_1()
            .border_color(if focused { t.accent } else { t.border })
            .bg(p.bg)
            .px(px(10.))
            .py(px(8.))
            .when(!measuring, |d| d.child(page.rules.clone()));
        let examples = TODO_EXAMPLES.iter().enumerate().map(|(i, example)| {
            let on = chosen.contains(&lang.t(example));
            let n = {
                let mut seen = page.examples.borrow_mut();
                if seen[i].0 != on {
                    seen[i] = (on, self.settings.decision.next_change());
                }
                seen[i].1
            };
            let color = if on { t.accent } else { t.ink_2 };
            let glyph = |on: bool| icon(if on { "check-w2_5" } else { "plus" }, 12., if on { t.accent } else { t.ink_2 });
            // `AnimatePresence mode="popLayout"`: the new icon springs in (from 0.4, turned
            // 45° the other way), the old one shrinks away.
            let cell = div().relative().size(px(12.)).flex_none();
            let cell = if n == 0 {
                cell.child(glyph(on))
            } else {
                let turn = if on { -45. } else { 45. };
                cell.child(
                    div().absolute().inset_0().child(glyph(!on).with_animation(
                        SharedString::from(format!("todo-example-out-{n}")),
                        Animation::new(SPRING_TIME),
                        |svg, d| {
                            let v = spring_at(d * SPRING_TIME.as_secs_f32());
                            let s = if crate::motion::reduced_motion() { 0.4 } else { 1. - 0.6 * v };
                            svg.with_transformation(Transformation::scale(gpui::size(s, s))).opacity((1. - v).clamp(0., 1.))
                        },
                    )),
                )
                .child(div().absolute().inset_0().child(glyph(on).with_animation(
                    SharedString::from(format!("todo-example-in-{n}")),
                    Animation::new(SPRING_TIME),
                    move |svg, d| {
                        let v = spring_at(d * SPRING_TIME.as_secs_f32());
                        let reduce = crate::motion::reduced_motion();
                        let s = if reduce { 1. } else { 0.4 + 0.6 * v };
                        let angle = if reduce { 0. } else { turn * (1. - v) };
                        svg.with_transformation(
                            Transformation::scale(gpui::size(s, s)).with_rotation(gpui::radians(angle.to_radians())),
                        )
                        .opacity(v.clamp(0., 1.))
                    },
                )))
            };
            let example = *example;
            div()
                .id(SharedString::from(format!("todo-example-{i}")))
                .h(px(26.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded_full()
                .border_1()
                .px(px(10.))
                .text_size(px(11.5))
                .line_height(px(17.25))
                .when(on, |d| d.border_color(t.accent).text_color(color))
                .when(!on, |d| d.border_color(t.border).text_color(t.ink_2).hover(|s| s.border_color(t.border_strong).text_color(t.ink)))
                .child(cell)
                .child(lang.t(example))
                .on_click(cx.listener(move |app, _, _, cx| app.toggle_todo_example(example, cx)))
        });
        let rules_card = card(
            t,
            p,
            vec![Some(
                div()
                    .child(
                        div()
                            .px(px(16.))
                            .pt(px(12.))
                            .pb(px(4.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(19.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink)
                                    .child(lang.t("提取规则")),
                            )
                            .child(
                                div()
                                    .mt(px(2.))
                                    .text_size(px(11.))
                                    .line_height(px(HINT_LINE))
                                    .text_color(t.ink_3)
                                    .child(lang.t("AI 判断哪些算待办、怎么写标题时会照这里做，自动和手动提取都一样。")),
                            ),
                    )
                    .child(
                        div()
                            .px(px(16.))
                            .pb(px(14.))
                            .pt(px(6.))
                            .child(field)
                            // `mt-2`, after the line the `<textarea>` sits on: an inline block on
                            // its baseline (its bottom edge), so the line's descent, 6 px in
                            // WebKit, goes on below it (as in ai_reply_page.rs).
                            .child(div().mt(px(8. + 6.)).flex().flex_wrap().gap(px(6.)).children(examples)),
                    )
                    .into_any_element(),
            )],
        );
        blocks.push(rules_card);

        // 改完后… and 恢复默认 (fading in and out in 0.15 s).
        let restorable = !rules.trim().is_empty();
        let (on, _, change) = Seen::update(&page.restore_seen, restorable, "", || self.settings.decision.next_change());
        let length = Duration::from_millis(150);
        let progress = change.map_or(1., |(at, _)| (at.elapsed().as_secs_f32() / length.as_secs_f32()).min(1.));
        if progress < 1. {
            window.request_animation_frame();
        }
        let restore = (on || progress < 1.).then(|| {
            let shown = if on { EASE_APPLE.at(progress) } else { 1. - EASE_APPLE.at(progress) };
            div()
                .id("todo-rules-restore")
                .flex_none()
                .text_size(px(12.))
                .line_height(px(18.))
                .opacity(shown)
                .hover(|s| s.text_color(t.ink))
                .child(lang.t("恢复默认"))
                .when(on, |d| d.on_click(cx.listener(|app, _, _, cx| app.restore_todo_rules(cx))))
        });
        blocks.push(
            div()
                .min_h(px(18.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .px(px(4.))
                .text_size(px(11.))
                .line_height(px(16.5))
                .text_color(t.ink_3)
                .child(div().min_w_0().child(lang.t("改完后，之后提取的待办都会按这里来。")))
                .children(restore),
        );
        blocks
    }
}
