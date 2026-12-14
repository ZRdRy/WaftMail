//! How SecurityCard.tsx draws: the card (安全核验中…, 风险检查暂不可用, the quiet pill, the
//! alert bar, then the AI's status and 这封移回收件箱), the details dialog over a blurred
//! backdrop, and the risk shield of a list row (MessageList.tsx `ThreadRow`).

use std::time::{Duration, Instant};

use gpui::{
    deferred, div, percentage, prelude::*, px, Animation, AnimationExt, AnyElement, Context, Div, FontWeight, KeyDownEvent,
    MouseButton, MouseDownEvent, Rgba, Stateful, Transformation, Window,
};
use waftmail_core::models::SenderDomainAuth;

use super::text::{self, Auth, Look, Tone};
use super::{CardModel, WaftApp};
use crate::app::mail::controls::{press_button, Size, Variant};
use crate::motion::{Spring, Transition, SPRING_GENTLE, TRANSITION_FAST};
use crate::scrollbar::{gutter_px, scrollbar, Source};
use crate::theme::{shadows, Theme};
use crate::widgets::{icon, tabular_nums};

/// `rgba(r, g, b, a)` of the alert colours SecurityCard writes out.
const fn tint(r: f32, g: f32, b: f32, a: f32) -> Rgba {
    Rgba { r: r / 255., g: g / 255., b: b / 255., a }
}
const RED: (f32, f32, f32) = (220., 38., 38.);
const AMBER: (f32, f32, f32) = (217., 119., 6.);
const GREEN: (f32, f32, f32) = (22., 163., 74.);
/// ModalDialog's backdrop here: `bg-black/40` over `backdrop-blur-xs`.
const SCRIM: Rgba = Rgba { r: 0., g: 0., b: 0., a: 0.4 };

/// Keeps a press to the button, so the card under it doesn't fold.
fn keep_press(_: &MouseDownEvent, _: &mut Window, cx: &mut gpui::App) {
    cx.stop_propagation()
}

/// `inline-flex max-w-full items-center gap-1.5 rounded-full border border-subtle bg-wash
/// px-2.5 py-1 text-[11px]`.
fn pill(t: &Theme) -> Div {
    div()
        .flex()
        .max_w_full()
        .min_w_0()
        .items_center()
        .gap(px(6.))
        .rounded(px(9999.))
        .border_1()
        .border_color(t.border_subtle)
        .bg(t.wash)
        .px(px(10.))
        .py(px(4.))
        .text_size(px(11.))
        .line_height(px(16.5))
}

/// A `text-xs` span on the line of the 16px/24px block it sits in (1.51px below where its own
/// box would put it, as the reader's measurement found).
fn line_text(content: Stateful<Div>) -> Div {
    div().h(px(24.)).pt(px(1.512)).flex().child(content.text_size(px(12.)).line_height(px(24.)))
}

/// `animate-pulse` on 安全核验中…'s shield (at rest under Reduce Motion, index.css's rule).
fn pulsing_shield(color: Rgba) -> AnyElement {
    if crate::motion::reduced_motion() {
        return icon("shield-check", 14., color).into_any_element();
    }
    icon("shield-check", 14., color)
        .with_animation(
            "security-checking",
            Animation::new(Duration::from_secs(2)).repeat(),
            |svg, delta| svg.opacity(crate::app::list_view::pulse_opacity(1., Duration::ZERO, Duration::from_secs_f32(delta * 2.))),
        )
        .into_any_element()
}

/// The modal's entrance (ModalDialog): the backdrop fades in over `TRANSITION_FAST`, the panel
/// comes in on `SPRING_GENTLE` (opacity 0 → 1, 8px up; its scale 0.96 → 1 is `motion::modal_scale`). Whether it is still moving. Under
/// Reduce Motion the rise jumps (a positional spring) and the opacities still move, as framer
/// keeps animating opacity then.
fn entrance(opened: Instant, now: Instant) -> (f32, f32, f32, bool) {
    let mut fade = Transition::at_rest(TRANSITION_FAST, 0.);
    fade.animate(1., opened);
    let (backdrop, faded) = fade.sample(now);
    let mut opacity = Spring::at_rest(SPRING_GENTLE, 0.).fading();
    opacity.retarget(1., opened);
    let mut rise = Spring::at_rest(SPRING_GENTLE, 8.);
    rise.retarget(0., opened);
    let (o, _, o_done) = opacity.sample(now);
    let (y, _, y_done) = rise.sample(now);
    (backdrop, o.clamp(0., 1.), y, !(faded && o_done && y_done))
}

/// PressButton's `focus-visible:outline-2 outline-offset-[-2px] outline-[var(--waftmail-accent)]`:
/// a 2px outline just inside the button's rounded edge.
fn press_ring(t: &Theme) -> Div {
    div().absolute().inset_0().rounded(px(8.)).border_2().border_color(t.accent)
}

/// WebKit's own ring on a focused `<button>` (`outline: auto` in its UA stylesheet): about 3px
/// outside the text, in the accent colour, half see-through. Read from the stylesheet, not
/// measured against a capture.
fn button_ring(t: &Theme) -> Div {
    div().absolute().top(px(-3.)).left(px(-3.)).right(px(-3.)).bottom(px(-3.)).rounded(px(4.)).border(px(3.)).border_color(Rgba { a: 0.5, ..t.accent })
}

impl WaftApp {
    /// The card as SecurityCard draws it for its state.
    pub(super) fn render_security_card(&self, m: CardModel, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let blocked = text::blocked_label(lang, m.mount.blocked, &m.mount.vendors);
        let vendor_title = text::vendor_title(lang, m.mount.blocked, &m.mount.vendors);
        let tip = |d: Stateful<Div>, title: Option<String>| match title {
            Some(title) => d.tooltip(crate::compose::tooltip::tip(title, t, t.dark)).tooltip_show_delay(crate::compose::tooltip::DELAY),
            None => d,
        };
        let id = m.mount.id.clone();
        let look = m.look();
        let card = match look {
            Look::Checking => div()
                .flex()
                .child(tip(
                    pill(t)
                        .id("security-checking")
                        .text_color(t.ink_3)
                        .child(pulsing_shield(t.ink_3))
                        .child(div().flex_none().child(lang.t("安全核验中…")))
                        .when_some(blocked.clone(), |d, label| {
                            d.child(div().flex_none().opacity(0.5).child("·")).child(div().min_w_0().truncate().child(label))
                        }),
                    vendor_title.clone(),
                ))
                .into_any_element(),
            Look::Unavailable => match blocked.clone() {
                None => line_text(div().id("security-unavailable").text_color(t.ink_3).child(lang.t("本封邮件的风险检查暂不可用")))
                    .into_any_element(),
                Some(label) => div()
                    .flex()
                    .child(tip(
                        pill(t)
                            .id("security-unavailable")
                            .text_color(t.ink_3)
                            .child(icon("shield-check", 14., t.green))
                            .child(div().min_w_0().truncate().child(lang.tf("本封邮件的风险检查暂不可用 · {0}", &[&label]))),
                        vendor_title.clone(),
                    ))
                    .into_any_element(),
            },
            Look::Pill => self.security_pill(&m, blocked.clone(), vendor_title.clone(), cx),
            Look::Caution | Look::Danger => self.security_bar(&m, blocked.clone(), cx),
        };
        // 安全核验中… and 风险检查暂不可用 are all there is (the component returns early).
        if matches!(look, Look::Checking | Look::Unavailable) {
            return card;
        }
        let status = if m.ai_loading {
            Some(lang.t("AI 复核中…"))
        } else if m.ai_error {
            Some(lang.t("AI 复核暂不可用"))
        } else {
            None
        };
        let unspam = m.mount.is_spam.then(|| {
            let mount = m.mount.clone();
            let moving = m.moving;
            div()
                .id("security-unspam")
                .ml(px(8.))
                .underline()
                .text_color(t.accent_text)
                .child(lang.t("这封移回收件箱"))
                .on_mouse_down(MouseButton::Left, keep_press)
                .on_click(cx.listener(move |app, _, window, cx| {
                    if !moving {
                        app.handle_spam(&mount, false, window, cx)
                    }
                }))
        });
        let status = status.map(|s| div().id("security-ai-status").ml(px(8.)).text_color(t.ink_3).child(s));
        if look == Look::Pill {
            // Inline after the pill, on its line.
            return div()
                .flex()
                .items_center()
                .child(card)
                .children(status.map(|s| s.text_size(px(12.)).line_height(px(16.))))
                .children(unspam.map(|s| s.text_size(px(12.)).line_height(px(16.))))
                .into_any_element();
        }
        // On a line of their own below the bar.
        let after = (status.is_some() || unspam.is_some()).then(|| {
            div()
                .h(px(24.))
                .pt(px(1.512))
                .flex()
                .children(status.map(|s| s.text_size(px(12.)).line_height(px(24.))))
                .children(unspam.map(|s| s.text_size(px(12.)).line_height(px(24.))))
        });
        div().flex().flex_col().child(card).children(after).into_any_element()
    }

    /// The quiet pill of an ordinary mail, or of one only the decision model or a failed
    /// sender check questions; it opens the details.
    fn security_pill(&self, m: &CardModel, blocked: Option<String>, title: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let failed = m.auth == Some(Auth::Done(SenderDomainAuth::ProviderDmarcFail));
        let hinted = !m.hints.is_empty();
        let (glyph, color) = if failed || hinted { ("shield-alert", t.amber) } else { ("shield-check", t.green) };
        let label = lang.t(if failed {
            "发件域验证失败"
        } else if hinted {
            "模型提示需核实"
        } else {
            "未发现明显风险"
        });
        let detail = if failed { lang.t("请核对发件地址") } else { text::auth_label(lang, m.auth) };
        let strong = t.wash_strong;
        let mount = m.mount.clone();
        let button = pill(t)
            .id("security-pill")
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.ink_2)
            .hover(move |s| s.bg(strong))
            .child(icon(glyph, 14., color))
            .child(div().flex_none().child(label))
            .child(div().min_w_0().truncate().text_color(t.ink_3).child(format!("· {detail}")))
            .when_some(blocked, |d, label| {
                d.child(div().flex_none().text_color(Theme::alpha(t.ink_3, 0.5)).child("·"))
                    .child(div().min_w_0().truncate().font_weight(FontWeight::NORMAL).text_color(t.ink_3).child(label))
            })
            .child(icon("chevron-right", 12., t.ink_3))
            .on_mouse_down(MouseButton::Left, keep_press)
            .on_click(cx.listener(move |app, _, window, cx| app.open_security_modal(mount.clone(), window, cx)));
        let button = match title {
            Some(title) => button.tooltip(crate::compose::tooltip::tip(title, t, t.dark)).tooltip_show_delay(crate::compose::tooltip::DELAY),
            None => button,
        };
        div().flex().child(button).into_any_element()
    }

    /// The alert bar (`rounded-xl border px-3.5 py-2`): 需谨慎核实 or 高危钓鱼风险, the reasons,
    /// and 查看详情, AI 复核, 这封移入垃圾.
    fn security_bar(&self, m: &CardModel, blocked: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let Some(analysis) = m.analysis.as_ref() else { return div().into_any_element() };
        let danger = analysis.risk_level == "danger";
        let (tone, line) = if danger { (t.red, RED) } else { (t.amber, AMBER) };
        let rgba = |a: f32| tint(line.0, line.1, line.2, a);
        let mut reasons = text::summarize_reasons(lang, analysis);
        if let Some(note) = text::auth_note(lang, m.auth, &m.mount.from_email) {
            reasons.push_str(&format!(" · {note}"));
        }
        if let Some(label) = &blocked {
            reasons.push_str(&format!(" · {label}"));
        }
        let ai_review = text::ai_review_note(lang, Some(analysis)).is_some();
        let action = |id: &'static str, color: Rgba, hover: Rgba| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(6.))
                .px(px(8.))
                .py(px(4.))
                .text_size(px(11.5))
                .line_height(px(17.25))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .hover(move |s| s.bg(hover))
                .on_mouse_down(MouseButton::Left, keep_press)
        };
        let (details, review, spam) = (m.mount.clone(), m.mount.id.clone(), m.mount.clone());
        let (ai_loading, moving) = (m.ai_loading, m.moving);
        div()
            .rounded(px(12.))
            .border_1()
            .border_color(rgba(0.22))
            .bg(rgba(0.06))
            .px(px(14.))
            .py(px(8.))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(icon(if danger { "shield-alert" } else { "alert-triangle" }, 16., tone))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.5))
                            .line_height(px(18.75))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tone)
                            .child(lang.t(if danger { "高危钓鱼风险" } else { "需谨慎核实" })),
                    )
                    .child(div().min_w_0().truncate().text_size(px(12.)).line_height(px(18.)).text_color(t.ink_2).child(reasons)),
            )
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        action("security-details", t.ink, t.wash_strong)
                            .child(lang.t("查看详情"))
                            .on_click(cx.listener(move |app, _, window, cx| app.open_security_modal(details.clone(), window, cx))),
                    )
                    .when(!ai_review, |d| {
                        d.child(
                            action("security-ai", t.accent_text, t.accent_soft)
                                .when(ai_loading, |d| d.opacity(0.5))
                                .child(icon("sparkles", 12., t.accent_text))
                                .child(lang.t(if ai_loading { "分析中…" } else { "AI 复核" }))
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    if !ai_loading {
                                        app.review_with_ai(&review, window, cx)
                                    }
                                })),
                        )
                    })
                    .when(!m.mount.is_spam && !m.mount.is_draft, |d| {
                        d.child(
                            action("security-spam", t.red, rgba_red(0.12)).child(lang.t("这封移入垃圾")).on_click(cx.listener(
                                move |app, _, window, cx| {
                                    if !moving {
                                        app.handle_spam(&spam, true, window, cx)
                                    }
                                },
                            )),
                        )
                    }),
            )
            .into_any_element()
    }

    /// The details dialog (`ModalDialog label="邮件安全详情"`), when open.
    pub(crate) fn render_security_modal(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let modal = self.security.modal.as_ref()?;
        let t = self.theme();
        let lang = self.lang;
        let mount = self.mount_of(&modal.id).unwrap_or_else(|| modal.mount.clone());
        let m = self.card_model(mount);
        // The button Tab put the focus on shows its outline (`:focus-visible`).
        let ringed = |c: text::Control| modal.keyboard && modal.focused == c;
        let now = Instant::now();
        let (backdrop, opacity, rise, moving) = entrance(modal.opened, now);
        let (scale, scaling) = crate::motion::modal_scale(modal.opened, now);
        let moving = moving || scaling;
        if moving {
            window.request_animation_frame();
        }
        // Back to the dialog once a question asked over it has gone.
        if self.confirm.is_none() && !modal.focus.contains_focused(window, cx) && !modal.focus.is_focused(window) {
            let focus = modal.focus.clone();
            window.on_next_frame(move |window, cx| window.focus(&focus, cx));
        }
        let viewport = window.viewport_size();
        let width = (f32::from(viewport.width) - 32.).min(468.);
        let max_height = f32::from(viewport.height) - 32.;
        let analysis = m.analysis.as_ref();
        let danger = analysis.is_some_and(|a| a.risk_level == "danger");
        let caution = analysis.is_some_and(|a| a.risk_level == "caution");
        let advisory = text::show_advisory(analysis, !m.hints.is_empty(), m.auth);

        // Header: the verdict, its score, what it is based on, and 关闭.
        let (glyph, glyph_color) = if danger {
            ("shield-alert", t.red)
        } else if caution || advisory {
            ("alert-triangle", t.amber)
        } else {
            ("shield-check", t.green)
        };
        let title = lang.t(if danger {
            "高危钓鱼警报"
        } else if caution {
            "发件来源需谨慎核实"
        } else if advisory {
            "邮件安全详情"
        } else {
            "本封邮件未发现明显风险"
        });
        let badge = analysis.map(|a| {
            let (bg, fg) = if danger {
                (tint(RED.0, RED.1, RED.2, 0.12), t.red)
            } else if caution {
                (tint(AMBER.0, AMBER.1, AMBER.2, 0.12), t.amber)
            } else if advisory {
                (t.wash, t.ink_2)
            } else {
                (tint(GREEN.0, GREEN.1, GREEN.2, 0.12), t.green)
            };
            let score = a.score.to_string();
            div()
                .flex_none()
                .rounded(px(9999.))
                .px(px(8.))
                .py(px(2.))
                .text_size(px(10.5))
                .line_height(px(15.75))
                .font_weight(FontWeight::MEDIUM)
                .font_features(tabular_nums())
                .bg(bg)
                .text_color(fg)
                .child(if advisory { lang.tf("本地风险分 {0}/100", &[&score]) } else { lang.tf("风险分 {0}/100", &[&score]) })
        });
        let summary = match analysis {
            None => lang.t(if m.loading { "安全核验中…" } else { "本封邮件的风险检查暂不可用" }),
            Some(_) if advisory => lang.t("本地规则未发现明显风险"),
            Some(a) => text::security_summary(lang, a),
        };
        let ink = t.ink;
        let wash = t.wash;
        let header = div()
            .flex_none()
            .px(px(20.))
            .pt(px(16.))
            .pb(px(14.))
            .border_b_1()
            .border_color(t.border_subtle)
            .flex()
            .items_start()
            .justify_between()
            .gap(px(12.))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.))
                            .child(icon(glyph, 16., glyph_color))
                            .child(div().text_size(px(14.)).line_height(px(21.)).font_weight(FontWeight::SEMIBOLD).text_color(ink).child(title))
                            .children(badge),
                    )
                    .child(div().text_size(px(12.)).line_height(px(19.5)).text_color(t.ink_2).child(summary)),
            )
            .child(
                // Shrinks as the app's does (flex-shrink 1 beside a long summary: 16.84px wide in
                // WebKit for the danger fixture), which moves its ✕ to where the app draws it.
                div()
                    .id("security-modal-close")
                    .relative()
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .hover(move |s| s.bg(wash))
                    .child(icon("x", 16., t.ink_2))
                    .when(ringed(text::Control::Close), |d| d.child(press_ring(t)))
                    .on_click(cx.listener(|app, _, window, cx| app.press_modal_control(text::Control::Close, window, cx))),
            );

        // Body: the model's hints, the sender's domain and authentication, the trackers blocked,
        // the findings, the advice and the AI's opinion.
        let mut sections: Vec<AnyElement> = Vec::new();
        if !m.hints.is_empty() {
            sections.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(icon("sparkles", 14., t.amber))
                            .child(lang.t("决策模型提示")),
                    )
                    .child(div().flex().flex_col().gap(px(4.)).pl(px(20.)).text_color(t.ink_2).children(m.hints.iter().map(|hint| {
                        // `list-disc`'s marker as WebKit draws it at 12px: a 4.32px disc
                        // centred 12.81px before the text and 8.91px below the item's top.
                        let disc = div().absolute().left(px(-14.97)).top(px(6.75)).size(px(4.32)).rounded_full().bg(t.ink_2);
                        div().relative().child(disc).child(lang.t(hint))
                    })))
                    // `text-xs`'s line height is a ratio (Tailwind 4: 1rem / 0.75rem), so this
                    // 11px note is 14.67px tall in the app, not 16.
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(11. * 4. / 3.))
                            .text_color(t.ink_2)
                            .child(lang.t("仅供参考，风险等级仍由本地规则判断。")),
                    )
                    .into_any_element(),
            );
        }
        if let Some(a) = analysis {
            let health = &a.domain_health;
            let homoglyph = a.findings.iter().any(|f| f.category == "homoglyph" && f.severity != "info");
            let domain = if health.domain.is_empty() { lang.t("未知") } else { health.domain.clone() };
            let failed = m.auth == Some(Auth::Done(SenderDomainAuth::ProviderDmarcFail));
            let pending = m.auth == Some(Auth::Pending);
            let verify_ring = ringed(text::Control::Verify);
            let cells = text::domain_cells(lang, Some(a));
            sections.push(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(11.))
                            .line_height(px(16.5))
                            .text_color(t.ink_3)
                            .child(format!("{} {domain}", lang.t("发件域名探测 ·")))
                            .when_some(health.punycode.clone(), |d, code| {
                                d.child(
                                    div()
                                        .font_family(crate::app::MONO)
                                        .text_size(px(10.5))
                                        .line_height(px(15.75))
                                        .text_color(if homoglyph { t.red } else { t.ink_3 })
                                        .child(code),
                                )
                            }),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .mb(px(12.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(t.ink_2)
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .when(failed, |d| d.text_color(t.amber))
                                    .child(text::auth_label(lang, m.auth)),
                            )
                            .child(div().child(text::auth_detail(lang, m.auth)))
                            .when(m.can_verify, |d| {
                                d.child(div().child(lang.t("从邮箱读取原件在本机验签，通过加密 DNS 查询签名公钥。"))).child(
                                    div().flex().child(
                                        div()
                                            .id("security-verify")
                                            .relative()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.accent_text)
                                            .underline()
                                            .child(lang.t(if pending { "正在核验…" } else { "核验这封邮件的发件域" }))
                                            .when(verify_ring, |d| d.child(button_ring(t)))
                                            .on_click(cx.listener(|app, _, window, cx| app.press_modal_control(text::Control::Verify, window, cx))),
                                    ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(3)
                            .rounded(px(12.))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.list_bg)
                            .children(cells.into_iter().enumerate().map(|(ix, (label, value, tone))| {
                                div()
                                    .px(px(10.))
                                    .py(px(8.))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .when(ix < 2, |d| d.border_r_1().border_color(t.border_subtle))
                                    .child(div().text_size(px(10.5)).line_height(px(15.75)).text_color(t.ink_3).child(label))
                                    .child(
                                        div()
                                            .mt(px(2.))
                                            .text_size(px(11.5))
                                            .line_height(px(17.25))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(match tone {
                                                Tone::Ok => t.green,
                                                Tone::Bad => t.red,
                                                Tone::Muted => t.ink_3,
                                            })
                                            .child(value),
                                    )
                            })),
                    )
                    .into_any_element(),
            );
        }
        if let Some(label) = text::blocked_label(lang, m.mount.blocked, &m.mount.vendors) {
            let names = text::vendor_names(lang, &m.mount.vendors);
            let right = if names.is_empty() { label } else { format!("{label}（{names}）") };
            sections.push(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.list_bg)
                    .px(px(14.))
                    .py(px(8.))
                    .text_size(px(11.5))
                    .line_height(px(17.25))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(icon("shield-check", 14., t.green))
                            .child(lang.t("隐私追踪拦截")),
                    )
                    .child(div().min_w_0().truncate().text_color(t.ink_2).child(right))
                    .into_any_element(),
            );
        }
        if let Some(a) = analysis.filter(|a| !a.findings.is_empty()) {
            let n = a.findings.len();
            sections.push(
                div()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(t.border)
                    .bg(t.paper)
                    .flex()
                    .flex_col()
                    .children(a.findings.iter().enumerate().map(|(ix, f)| {
                        let dot = match f.severity.as_str() {
                            "danger" => t.red,
                            "warn" => t.amber,
                            _ => t.green,
                        };
                        div()
                            .px(px(14.))
                            .py(px(10.))
                            .flex()
                            .gap(px(10.))
                            .when(ix + 1 < n, |d| d.border_b_1().border_color(t.border_subtle))
                            .child(div().mt(px(6.)).size(px(6.)).flex_none().rounded(px(9999.)).bg(dot))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .line_height(px(18.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(ink)
                                            .child(lang.diagnostic(&f.title)),
                                    )
                                    .child(
                                        div()
                                            .mt(px(2.))
                                            .text_size(px(11.5))
                                            .line_height(px(18.6875))
                                            .text_color(t.ink_2)
                                            .child(text::finding_detail(lang, f)),
                                    ),
                            )
                    }))
                    .into_any_element(),
            );
        }
        if let Some(advice) = analysis.map(|a| a.recommendation.as_str()).filter(|r| !r.is_empty()) {
            sections.push(
                div()
                    .rounded(px(8.))
                    .bg(t.wash)
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(px(11.5))
                    .line_height(px(17.25))
                    .text_color(t.ink_2)
                    .child(lang.tf("建议：{0}", &[&lang.diagnostic(advice)]))
                    .into_any_element(),
            );
        }
        if let Some(note) = text::ai_review_note(lang, analysis) {
            sections.push(
                div()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.border_subtle)
                    .px(px(12.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .child(div().mb(px(4.)).font_weight(FontWeight::MEDIUM).text_color(ink).child(lang.t("AI 辅助意见")))
                    .child(div().text_color(t.ink_2).child(note))
                    .into_any_element(),
            );
        }
        // `waftmail-scroll min-h-0 overflow-y-auto`: taller than the window allows, it scrolls
        // with the app's scrollbar (its 10px gutter taken off the width while it overflows).
        let scroll = Source::Div(&modal.scroll);
        let gutter = gutter_px(&scroll);
        let bar = scrollbar(t, Source::Div(&modal.scroll), 0.);
        let body = div()
            .relative()
            .min_h_0()
            .flex_shrink(1.)
            .flex()
            .flex_col()
            .child(
                div()
                    .id("security-modal-body")
                    .min_h_0()
                    .flex_shrink(1.)
                    .overflow_y_scroll()
                    .track_scroll(&modal.scroll)
                    .mr(gutter)
                    .p(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .children(sections),
            )
            .children(bar);

        // Footer: 查询域名记录, 配置 AI; AI 深度复核, 将这封邮件移入垃圾邮件.
        let refresh = icon("refresh-cw", 12., t.ink_2);
        // `animate-spin`, still under Reduce Motion.
        let refresh = if m.loading && !crate::motion::reduced_motion() {
            refresh
                .with_animation(
                    "security-lookup-spin",
                    Animation::new(Duration::from_secs(1)).repeat(),
                    |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
                )
                .into_any_element()
        } else {
            refresh.into_any_element()
        };
        let lookup = press_button(t, "security-lookup", lang.t("查询域名记录"), Some(refresh), Variant::Ghost, Size::Sm, false, None, m.loading)
            .relative()
            .when(ringed(text::Control::Lookup), |d| d.child(press_ring(t)))
            .tooltip(crate::compose::tooltip::tip(lang.t("通过公共 DNS 解析器查询发件域名的 MX、SPF 和 DMARC 记录"), t, t.dark))
            .tooltip_show_delay(crate::compose::tooltip::DELAY)
            .on_click(cx.listener(|app, _, window, cx| app.press_modal_control(text::Control::Lookup, window, cx)));
        let configure = (!m.ai_enabled).then(|| {
            press_button(
                t,
                "security-configure-ai",
                lang.t("配置 AI"),
                Some(icon("settings2", 12., t.ink_2).into_any_element()),
                Variant::Ghost,
                Size::Sm,
                false,
                None,
                false,
            )
            .relative()
            .when(ringed(text::Control::ConfigureAi), |d| d.child(press_ring(t)))
            .on_click(cx.listener(|app, _, window, cx| app.press_modal_control(text::Control::ConfigureAi, window, cx)))
        });
        let ai_loading = m.ai_loading;
        let review = press_button(
            t,
            "security-deep-review",
            lang.t(if ai_loading { "AI 复核中…" } else { "AI 深度复核" }),
            Some(icon("sparkles", 12., t.accent).into_any_element()),
            Variant::Subtle,
            Size::Sm,
            false,
            None,
            ai_loading,
        )
        .relative()
        .when(ringed(text::Control::Review), |d| d.child(press_ring(t)))
        .on_click(cx.listener(|app, _, window, cx| app.press_modal_control(text::Control::Review, window, cx)));
        let spam = ((danger || caution) && !m.mount.is_spam && !m.mount.is_draft).then(|| {
            let moving = m.moving;
            press_button(
                t,
                "security-modal-spam",
                lang.t("将这封邮件移入垃圾邮件"),
                Some(icon("ban", 12., t.red).into_any_element()),
                Variant::Danger,
                Size::Sm,
                false,
                None,
                moving,
            )
            .relative()
            .when(ringed(text::Control::Spam), |d| d.child(press_ring(t)))
            .on_click(cx.listener(|app, _, window, cx| app.press_modal_control(text::Control::Spam, window, cx)))
        });
        let footer = div()
            .flex_none()
            .px(px(20.))
            .py(px(12.))
            .border_t_1()
            .border_color(t.border_subtle)
            .bg(t.list_bg)
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(div().flex().items_center().gap(px(4.)).child(lookup).children(configure))
            .child(div().flex().items_center().gap(px(6.)).child(review).children(spam));

        let panel = div()
            .id("security-modal")
            .relative()
            .top(px(rise))
            .opacity(opacity)
            .w(px(width))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .shadow(shadows(&t.modal_shadow))
            .text_color(ink)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(body)
            .child(footer);
        Some(
            deferred(
                div()
                    .id("security-modal-layer")
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(16.))
                    .opacity(backdrop)
                    .bg(SCRIM)
                    .backdrop_blur(px(4.))
                    .occlude()
                    .track_focus(&modal.focus)
                    .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.security_modal_key_down(e, window, cx)))
                    // A press beside the dialog closes it (Radix's outside press).
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _: &MouseDownEvent, window, cx| app.close_security_modal(Some(window), cx)))
                    .child(gpui::scaled(scale, panel)),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

fn rgba_red(a: f32) -> Rgba {
    tint(RED.0, RED.1, RED.2, a)
}

/// The list row's shield (`ShieldAlert w-3.5 h-3.5`): a conversation with a dangerous message
/// in red, one with a message to verify in amber.
pub(crate) fn row_shield(t: &Theme, risk: Option<&str>) -> Option<AnyElement> {
    let color = match risk? {
        "danger" => t.red,
        "caution" => t.amber,
        _ => return None,
    };
    Some(icon("shield-alert", 14., color).into_any_element())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_reduce_motion_the_panel_fades_in_without_rising() {
        // ModalDialog under `reducedMotion="user"`: `y` and `scale` jump; the backdrop's and the
        // panel's opacities still run.
        crate::motion::with_reduced_motion(true, || {
            let opened = Instant::now();
            let (backdrop, opacity, rise, moving) = entrance(opened, opened + Duration::from_millis(60));
            assert!(backdrop > 0. && backdrop < 1., "{backdrop}");
            assert!(opacity > 0. && opacity < 1., "{opacity}");
            assert_eq!(rise, 0.);
            assert!(moving);
            let (backdrop, opacity, rise, moving) = entrance(opened, opened + Duration::from_secs(3));
            assert_eq!((backdrop, opacity, rise, moving), (1., 1., 0., false));
        });
        crate::motion::with_reduced_motion(false, || {
            let opened = Instant::now();
            let (_, _, rise, _) = entrance(opened, opened + Duration::from_millis(60));
            assert!(rise > 0., "{rise}");
        });
    }
}
