//! How 翻译 is drawn (`TranslationSettings` in SettingsModal.tsx); what it does is in
//! `settings/translation.rs`.

use gpui::{div, prelude::*, px, AnimationExt, AnyElement, Context, Div, Entity, FontWeight, Rgba, Window};

use super::{card, row_text, Press, LABEL_LINE};
use crate::app::reader::translation::{interface_target, language_label, LANGUAGES};
use crate::app::settings::field::Field;
use crate::app::settings::translation::{NoteState, TrField};
use crate::app::WaftApp;
use crate::compose::exact::exact_box;
use crate::widgets::{icon, tabular_nums};

const ENGINES: [(&str, &str); 6] = [
    ("google", "Google 翻译（免配置 · 免费）"),
    ("bing", "微软翻译（免配置 · 免费）"),
    ("ai", "复用当前「AI 助手」（术语更自然）"),
    ("deepl", "DeepL API（需 API Key）"),
    ("microsoft", "微软翻译 Azure Translator（需密钥）"),
    ("custom_llm", "自定义 OpenAI 兼容模型"),
];

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

impl WaftApp {
    /// A select row whose choices are already in the interface language.
    fn translation_select_row(
        &self,
        id: &'static str,
        title: &str,
        description: &str,
        choices: Vec<(String, String)>,
        current: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(10.))
            .min_h(px(46.))
            .child(div().flex_1().min_w_0().child(row_text(t, lang.t(title), Some(lang.t(description)))))
            .child(self.select_box(id, choices, current, window, cx))
            .into_any_element()
    }

    pub(super) fn translation_page(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let Some(page) = self.settings.translation.page.as_ref() else { return Vec::new() };
        let saved = self.reader.translation.config.clone().unwrap_or_default();

        let follow = lang.tf("跟随界面语言（{0}）", &[&language_label(lang, interface_target(lang))]);
        let targets: Vec<(String, String)> = std::iter::once((String::new(), follow))
            .chain(LANGUAGES.iter().map(|(code, _)| ((*code).to_owned(), language_label(lang, code))))
            .collect();
        let target = if page.target == "auto" { "" } else { page.target.as_str() };
        let autos = vec![("manual".to_owned(), lang.t("仅手动点击翻译")), ("always".to_owned(), lang.t("自动翻译外语邮件"))];
        let engines: Vec<(String, String)> = ENGINES.iter().map(|(v, l)| ((*v).to_owned(), lang.t(l))).collect();

        // `space-y-1`: a label, the field and its status line. A `<label>` on its own sits in a
        // 20px line here (measured in WebKit), its text a pixel higher than in the signature
        // editor's 24px line.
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
        let has_saved_key = saved.provider == page.provider && saved.has_api_key;
        let key_label = |text: String, cx: &mut Context<Self>| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_size(px(11.5)).line_height(px(17.25)).text_color(t.ink_3).child(text))
                .when(has_saved_key, |d| {
                    d.child(
                        div()
                            .id("tr-clear-key")
                            .text_size(px(11.))
                            .line_height(px(16.5))
                            .text_color(t.red)
                            .hover(|s| s.underline())
                            .child(waftmail_mail_view::skip_ink_text(lang.t("清除密钥")))
                            .on_click(cx.listener(|app, _, _, cx| app.clear_translation_key(cx))),
                    )
                })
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
        let status = |which: TrField, cx: &mut Context<Self>| -> Option<Div> {
            let note = page.note.as_ref().filter(|n| n.field == which && n.provider == page.provider)?;
            let color = match note.state {
                NoteState::Ok => t.green,
                NoteState::Error => t.red,
                NoteState::Working => t.ink_3,
            };
            let glyph = match note.state {
                NoteState::Ok => icon("check-circle2", 12., color).into_any_element(),
                NoteState::Error => icon("alert-circle", 12., color).into_any_element(),
                // `animate-spin`, still under Reduce Motion.
                NoteState::Working if crate::motion::reduced_motion() => icon("refresh-cw", 12., color).into_any_element(),
                NoteState::Working => icon("refresh-cw", 12., color)
                    .with_animation(
                        "tr-note-spin",
                        gpui::Animation::new(std::time::Duration::from_secs(1)).repeat(),
                        |s, d| s.with_transformation(gpui::Transformation::rotate(gpui::percentage(d))),
                    )
                    .into_any_element(),
            };
            let keep = note.unverified_key.clone();
            Some(
                div()
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .pt(px(2.))
                    .text_size(px(11.))
                    .line_height(px(15.125))
                    .text_color(color)
                    .child(div().mt(px(1.)).flex_none().child(glyph))
                    .child(div().min_w_0().break_words().child(note.message.clone()))
                    .when_some(note.latency_ms.filter(|ms| *ms > 0), |d, ms| {
                        d.child(div().flex_none().font_features(tabular_nums()).opacity(0.8).child(format!("{ms}ms")))
                    })
                    .when_some(keep, |d, key| {
                        d.child(
                            div()
                                .id("tr-keep-key")
                                .flex_none()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.accent_text)
                                .hover(|s| s.underline())
                                .child(waftmail_mail_view::skip_ink_text(lang.t("仍然保存")))
                                .on_click(cx.listener(move |app, _, _, cx| app.keep_unverified_key(key.clone(), cx))),
                        )
                    }),
            )
        };
        let group = |label: Div, field: &Entity<Field>, which: TrField, cx: &mut Context<Self>| {
            let input = input(field, cx);
            div().flex().flex_col().gap(px(4.)).child(label).child(input).children(status(which, cx))
        };
        let key_placeholder = |empty: &str| if has_saved_key { lang.t("••••••••（已保存）") } else { empty.to_owned() };
        let set_placeholder = |field: &Entity<Field>, text: String, cx: &mut Context<Self>| {
            if field.read(cx).placeholder() != text.as_str() {
                field.update(cx, |f, cx| f.set_placeholder(text, cx));
            }
        };
        let two = |a: Div, b: Div| div().flex().gap(px(12.)).child(a.flex_1().min_w_0()).child(b.flex_1().min_w_0());

        let engine_panel = match page.provider.as_str() {
            "google" => div()
                .rounded(px(10.))
                .bg(p.bg)
                .px(px(12.))
                .py(px(10.))
                .text_size(px(12.))
                .line_height(px(19.5))
                .text_color(t.ink_2)
                .child(lang.t("客户端自动按段落与内联标签占位符切分邮件正文，直连 Google 翻译，翻译后原位还原链接、加粗与图片，无需填写任何密钥。")),
            "bing" => div()
                .rounded(px(10.))
                .bg(p.bg)
                .px(px(12.))
                .py(px(10.))
                .text_size(px(12.))
                .line_height(px(19.5))
                .text_color(t.ink_2)
                .child(lang.t("客户端自动按段落切分邮件正文，直连微软翻译（必应），翻译后原位还原链接、加粗与图片，无需填写任何密钥。")),
            "ai" => div()
                .rounded(px(10.))
                .bg(p.bg)
                .px(px(12.))
                .py(px(10.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .text_size(px(12.))
                .line_height(px(18.))
                .child(if page.ai.enabled {
                    div()
                        .min_w_0()
                        .flex()
                        .text_color(t.ink_2)
                        .child(lang.t("当前复用模型："))
                        .child(div().font_weight(FontWeight::MEDIUM).text_color(t.ink).child(page.ai.model.clone()))
                } else {
                    div().min_w_0().text_color(t.amber).child(lang.t("尚未在「AI 与安全」中启用并配置模型"))
                })
                .child(
                    self.press_button_as("tr-open-ai", lang.t("前往配置 AI"), Press::Ghost, false, window)
                        .on_click(cx.listener(|app, _, window, cx| app.open_ai_settings(window, cx))),
                ),
            "deepl" => {
                set_placeholder(&page.key, key_placeholder(&lang.t("填写 Free (:fx) 或 Pro Auth Key")), cx);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(group(key_label(lang.t("DeepL 认证密钥"), cx), &page.key, TrField::ApiKey, cx))
                    .child(group(plain_label(lang.t("自定义接口地址（可选，留空自动识别 Free / Pro）")), &page.deepl_endpoint, TrField::DeeplEndpoint, cx))
            }
            "microsoft" => {
                set_placeholder(&page.key, key_placeholder("Azure Translator Key"), cx);
                two(
                    group(key_label(lang.t("订阅密钥"), cx), &page.key, TrField::ApiKey, cx),
                    group(plain_label(lang.t("区域 Region（全局填 global）")), &page.ms_region, TrField::MicrosoftRegion, cx),
                )
            }
            "custom_llm" => {
                set_placeholder(&page.key, key_placeholder(&lang.t("本地模型可留空")), cx);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(group(plain_label(lang.t("API Base URL（OpenAI 兼容接口）")), &page.custom_url, TrField::CustomBaseUrl, cx))
                    .child(two(
                        group(plain_label(lang.t("模型名称")), &page.custom_model, TrField::CustomModel, cx),
                        group(key_label(lang.t("API 密钥"), cx), &page.key, TrField::ApiKey, cx),
                    ))
            }
            _ => div(),
        };

        let test_result = page.test_result.as_ref().map(|r| {
            let (bg, color) = if r.ok { (rgba(22, 163, 74, 0.1), t.green) } else { (rgba(220, 38, 38, 0.1), t.red) };
            div()
                .rounded(px(8.))
                .px(px(12.))
                .py(px(8.))
                .bg(bg)
                .text_color(color)
                .text_size(px(11.5))
                .line_height(px(17.25))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(icon(if r.ok { "check-circle2" } else { "alert-circle" }, 14., color))
                        .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(lang.diagnostic(&r.message)))
                        .when(r.latency_ms > 0, |d| {
                            d.child(div().font_features(tabular_nums()).opacity(0.8).child(format!("{}ms", r.latency_ms)))
                        }),
                )
                .when(r.ok && !r.translated_sample.is_empty(), |d| {
                    d.child(div().pl(px(20.)).text_color(t.ink_2).child(lang.tf("试译结果：{0}", &[&r.translated_sample])))
                })
        });
        let test_button = self
            .press_button("tr-test", lang.t(if page.testing { "测试中…" } else { "测试翻译" }), false, page.testing, window)
            .when(!page.testing, |b| b.on_click(cx.listener(|app, _, _, cx| app.test_translation(cx))));
        let engine_body = div()
            .px(px(16.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(engine_panel)
            .children(test_result)
            .child(div().pt(px(2.)).flex().items_center().justify_end().gap(px(8.)).child(test_button))
            .into_any_element();

        let cache = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .px(px(16.))
            .py(px(12.))
            .min_h(px(46.))
            .child(
                div()
                    .min_w_0()
                    .child(div().text_size(px(13.)).line_height(px(19.5)).text_color(t.ink).child(lang.t("本地翻译缓存")))
                    .child(
                        div()
                            .mt(px(2.))
                            .text_size(px(11.))
                            .line_height(px(16.5))
                            .text_color(t.ink_3)
                            .child(lang.t("译文保存在本地 SQLite（30 天自动过期，上限 1 万条），切换回原文零延迟")),
                    ),
            )
            .child(
                self.press_button_as(
                    "tr-clear-cache",
                    lang.t(if page.clearing_cache { "清理中…" } else { "清除缓存" }),
                    Press::Ghost,
                    page.clearing_cache,
                    window,
                )
                .when(!page.clearing_cache, |b| b.on_click(cx.listener(|app, _, _, cx| app.clear_translation_cache(cx)))),
            )
            .into_any_element();

        vec![
            card(
                t,
                p,
                vec![
                    Some(self.translation_select_row(
                        "tr-target",
                        "默认翻译为",
                        "点击工具栏「翻译」按钮或按 T 时使用的默认目标语言",
                        targets,
                        target,
                        window,
                        cx,
                    )),
                    Some(self.translation_select_row(
                        "tr-auto",
                        "自动翻译策略",
                        "仅对非垃圾邮件且正文与目标语言不同的邮件生效",
                        autos,
                        &page.auto,
                        window,
                        cx,
                    )),
                ],
            ),
            card(
                t,
                p,
                vec![
                    Some(self.translation_select_row(
                        "tr-provider",
                        "翻译引擎",
                        "保留邮件原有排版、链接与图片位置；密钥由本机系统加密保存",
                        engines,
                        &page.provider,
                        window,
                        cx,
                    )),
                    Some(engine_body),
                ],
            ),
            card(t, p, vec![Some(cache)]),
        ]
    }
}
