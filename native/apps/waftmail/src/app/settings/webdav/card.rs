//! How the WebDAV 同步 card is drawn: `WebDavSettings`' `SettingsCard` and the parts inside it,
//! at the app's sizes (Tailwind's, with the page's 1.5 line height where a class sets none).

use gpui::{Focusable, div, prelude::*, px, AnyElement, ClickEvent, Context, Div, Entity, FontWeight, Rgba, SharedString, Window};
use waftmail_core::webdav::{WebDavAction, WebDavCertificate, WebDavChoice, WebDavPreviewItem, WebDavVersion};

use super::super::view::Palette;
use super::super::WaftApp;
use super::{dates, LOCAL_NETWORK_DENIED, SERVICES};
use crate::app::mail::controls::{press_button, spinner, Size, Variant};
use crate::compose::exact::{exact_box, text_width};
use crate::compose::input::TextInput;
use crate::theme::{shadows, Shadow, Theme};
use crate::widgets::icon;

/// `text-white`.
const WHITE: gpui::Rgba = gpui::Rgba { r: 1., g: 1., b: 1., a: 1. };

/// `gap-1.5` between a form's buttons.
pub const BUTTONS_GAP: f32 = 6.;
/// The switch's checked colour (`bg-[#007AFF]`).
const SWITCH_ON: Rgba = Rgba { r: 0., g: 122. / 255., b: 1., a: 1. };

/// A field's label (`text-[11.5px] font-medium`).
pub fn label_text(t: &Theme, text: String) -> Div {
    div().text_size(px(11.5)).line_height(px(17.25)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(text)
}

/// A step's explanation (`text-[11.5px] text-[var(--waftmail-ink-2)]`).
pub fn note_text(t: &Theme, text: String) -> Div {
    div().text_size(px(11.5)).line_height(px(17.25)).text_color(t.ink_2).child(text)
}

/// The form's `<input>` (`h-8 rounded-lg border bg-[var(--waftmail-settings-bg)] px-2.5
/// text-[12px]`, the border accent-coloured while it has the focus).
pub fn input_box(t: &Theme, p: &Palette, field: &Entity<TextInput>, measuring: bool, window: &Window, cx: &gpui::App) -> Div {
    let focused = field.focus_handle(cx).is_focused(window);
    div()
        .w_full()
        .min_w_0()
        .h(px(32.))
        .rounded(px(8.))
        .border_1()
        .border_color(if focused { t.accent } else { t.border })
        .bg(p.bg)
        .px(px(10.))
        .flex()
        .items_center()
        .overflow_hidden()
        .when(!measuring, |d| d.child(field.clone()))
}

/// A checkbox as WebKit draws it on macOS with `accent-color`: a rounded square, filled with
/// the accent and a white tick when checked.
pub fn check_box(t: &Theme, checked: bool) -> Div {
    div()
        .flex_none()
        .size(px(14.))
        .rounded(px(3.5))
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |d| d.bg(t.accent).child(icon("check-w3", 10., WHITE)))
        .when(!checked, |d| d.border_1().border_color(Theme::alpha(t.ink, 0.28)).bg(if t.dark { Theme::alpha(WHITE.into(), 0.06) } else { WHITE.into() }))
}

/// A radio button, likewise: a circle, the accent with a white dot when chosen.
pub fn radio(t: &Theme, checked: bool) -> Div {
    div()
        .flex_none()
        .size(px(14.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .when(checked, |d| d.bg(t.accent).child(div().size(px(6.)).rounded_full().bg(WHITE)))
        .when(!checked, |d| d.border_1().border_color(Theme::alpha(t.ink, 0.28)).bg(if t.dark { Theme::alpha(WHITE.into(), 0.06) } else { WHITE.into() }))
}

/// `SettingsToggleRow`, with a switch that does nothing while it is disabled (Radix's
/// `disabled`, which changes nothing in its look).
pub fn switch_row(
    t: &Theme,
    p: &Palette,
    id: &'static str,
    title: String,
    description: String,
    on: bool,
    click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let click = std::rc::Rc::new(click);
    let label_click = click.clone();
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
                .child(super::super::view::row_text(t, title, Some(description)))
                .on_click(move |e, w, cx| label_click(e, w, cx)),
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
                        .bg(WHITE)
                        .shadow(shadows(&[Shadow(0., 1., 3., 0., Rgba { r: 0., g: 0., b: 0., a: 0.28 }, false)])),
                )
                .on_click(move |e, w, cx| click(e, w, cx)),
        )
        .into_any_element()
}

/// `-ml-2 h-6 px-2 text-[11px]` ghost buttons with a trailing glyph (配置指南, 打开隐私与安全性).
fn small_button(t: &'static Theme, id: impl Into<gpui::ElementId>, label: String, variant: Variant, trailing: Option<&str>, disabled: bool) -> gpui::Stateful<Div> {
    press_button(t, id, label, None, variant, Size::Sm, false, Some(8.), disabled)
        .h(px(24.))
        .text_size(px(11.))
        .line_height(px(16.5))
        .when_some(trailing, |d, glyph| d.child(icon(glyph, 12., if variant == Variant::Ghost { t.ink_2 } else { t.ink })))
}

/// The 0.5px line between the card's rows (`mx-4 h-[0.5px] bg-border`), painted as WebKit
/// paints it: both edges rounded to device pixels, so at 1x it is a pixel tall where it starts
/// in the first half of a pixel and nothing otherwise (rows here are often a fractional
/// height: 11.5px text at 1.375). GPUI would fill only the pixel centres inside the half
/// pixel, which differs at whole-pixel positions.
fn hairline(t: &Theme) -> Div {
    let color = t.border;
    div().relative().mx(px(16.)).child(exact_box(0., 0.5)).child(
        gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let scale = window.scale_factor();
                let y = f32::from(bounds.origin.y);
                let (top, bottom) = ((y * scale).round(), ((y + 0.5) * scale).round());
                if bottom > top {
                    window.paint_quad(gpui::fill(
                        gpui::Bounds::new(gpui::point(bounds.origin.x, px(top / scale)), gpui::size(bounds.size.width, px((bottom - top) / scale))),
                        color,
                    ));
                }
            },
        )
        .absolute()
        .size_full(),
    )
}

/// `SettingsCard` (settings/view.rs's `card`, with the snapped line): a row that draws
/// nothing still gets its line (`<div hidden>`).
fn card(t: &Theme, p: &Palette, rows: Vec<Option<AnyElement>>) -> Div {
    let mut d = div().flex().flex_col().rounded(px(14.)).bg(p.card).shadow(shadows(&p.card_shadow)).overflow_hidden();
    for (ix, row) in rows.into_iter().enumerate() {
        if ix > 0 {
            d = d.child(hairline(t));
        }
        if let Some(row) = row {
            d = d.child(row);
        }
    }
    d
}

/// The certificate's SHA-256 as the card prints it: upper case, in pairs.
pub fn fingerprint_pairs(fingerprint: &str) -> String {
    let upper = fingerprint.to_ascii_uppercase();
    upper.as_bytes().chunks(2).map(|pair| String::from_utf8_lossy(pair).into_owned()).collect::<Vec<_>>().join(" ")
}

impl WaftApp {
    /// The card (`WebDavSettings`).
    pub(crate) fn webdav_card(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        if !measuring {
            self.webdav_watch_setup(window, cx);
        }
        let t = self.theme();
        let p = self.settings_palette();
        let state = &self.settings.webdav;
        let connected = state.connected();
        let mut rows: Vec<Option<AnyElement>> = vec![Some(self.webdav_header(window, cx))];
        if connected {
            // `<div hidden={!!preview || disconnecting}>`: hidden, it keeps its line.
            let hidden = state.preview.is_some() || state.disconnecting;
            rows.push((!hidden).then(|| self.credential_section(measuring, window, cx)));
        }
        if state.asking_mac && state.busy {
            rows.push(Some(self.webdav_waiting(cx)));
        }
        let issue_source = state.error.clone().or_else(|| state.preview.is_none().then(|| state.status.as_ref().and_then(|s| s.issue.clone())).flatten());
        if let Some(source) = issue_source.filter(|_| !(state.asking_mac && state.busy)) {
            rows.push(Some(self.webdav_issue(&source, cx)));
        }
        if state.show_setup() {
            rows.push(Some(self.webdav_setup_form(measuring, window, cx)));
        }
        if state.preview.is_some() {
            rows.push(Some(self.webdav_preview(cx)));
        }
        if state.disconnecting {
            rows.push(Some(self.webdav_disconnect_block(cx)));
        }
        card(t, p, rows)
    }

    fn webdav_header(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let state = &self.settings.webdav;
        let connected = state.connected();
        let busy = state.busy;
        let note = match &state.status {
            Some(status) if connected && status.last_synced_at.is_some() => lang.tf(
                "{0} 个邮箱 · 同步于 {1}",
                &[&status.account_count.to_string(), &dates::short(status.last_synced_at.unwrap_or_default(), lang)],
            ),
            _ => lang.t("加密同步邮箱账号配置。"),
        };
        let url = state.status.as_ref().and_then(|s| s.url.clone());
        let text = div()
            .id("webdav-title")
            .min_w_0()
            .flex_1()
            .child(div().text_size(px(13.)).line_height(px(17.875)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(lang.t("WebDAV 同步")))
            .child(div().mt(px(2.)).text_size(px(11.)).line_height(px(15.125)).text_color(t.ink_2).child(note))
            .when_some(url, |d, url| d.tooltip(crate::compose::tooltip::tip(SharedString::from(url), t, t.dark)).tooltip_show_delay(crate::compose::tooltip::DELAY));
        let actions = if connected {
            let off = busy || state.preview.is_some() || state.disconnecting;
            div()
                .ml_auto()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(4.))
                .child(
                    press_button(t, "webdav-disconnect", lang.t("断开连接"), None, Variant::Ghost, Size::Sm, true, None, off)
                        .when(!off, |d| d.on_click(cx.listener(|app, _, _, cx| app.webdav_ask_disconnect(true, cx)))),
                )
                .child(
                    press_button(
                        t,
                        "webdav-sync-now",
                        lang.t("立即同步"),
                        (busy && state.preview.is_none()).then(|| spinner("webdav-sync-spin", 14., t.ink)),
                        Variant::Subtle,
                        Size::Sm,
                        true,
                        None,
                        off,
                    )
                    .when(!off, |d| d.on_click(cx.listener(|app, _, window, cx| app.webdav_sync_now(window, cx)))),
                )
                .into_any_element()
        } else {
            let off = state.status.is_none() || busy || state.preview.is_some();
            let chevron = icon("chevron-down", 12., t.ink);
            let chevron = if state.expanded {
                chevron.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI))).into_any_element()
            } else {
                chevron.into_any_element()
            };
            press_button(
                t,
                "webdav-connect",
                lang.t(if state.expanded { "收起" } else { "连接" }),
                None,
                Variant::Subtle,
                Size::Sm,
                true,
                Some(12.),
                off,
            )
            .ml_auto()
            // React: aria-expanded, aria-label {expanded ? "收起" : "连接 WebDAV"}.
            .aria_expanded(state.expanded)
            .aria_label(lang.t(if state.expanded { "收起" } else { "连接 WebDAV" }))
            .child(chevron)
            .when(!off, |d| d.on_click(cx.listener(|app, _, window, cx| app.webdav_toggle(window, cx))))
            .into_any_element()
        };
        let _ = window;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x(px(12.))
            .gap_y(px(8.))
            .px(px(16.))
            .py(px(12.))
            .child(text)
            .child(actions)
            .into_any_element()
    }

    /// 等待 macOS 允许访问本地网络.
    fn webdav_waiting(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        div()
            .flex()
            .items_start()
            .gap(px(8.))
            .px(px(16.))
            .py(px(10.))
            .child(div().mt(px(1.)).child(spinner("webdav-mac-spin", 14., t.accent)))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(div().text_size(px(11.5)).line_height(px(15.8125)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(lang.t("等待 macOS 允许访问本地网络")))
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(15.125))
                            .text_color(t.ink_2)
                            .child(lang.t("在系统提示中点「允许」，Waft 会接着连接。没看到提示时，到“隐私与安全性 › 本地网络”中打开 Waft。")),
                    )
                    .child(self.webdav_privacy_button("webdav-privacy-waiting", cx)),
            )
            .into_any_element()
    }

    /// `OpenLocalNetworkSettings`: an inline button in a block, so on a line of the page's
    /// 16px text (24px tall): its 11px text's baseline sits on the line's, which puts the
    /// button 1.77px down a 25.77px line (SF's ascent 0.952em, descent 0.241em).
    fn webdav_privacy_button(&self, id: &'static str, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        div().flex().flex_col().child(exact_box(0., 1.77)).child(div().flex().child(
            small_button(t, id, self.lang.t("打开隐私与安全性"), Variant::Ghost, Some("external-link"), false)
                .ml(px(-8.))
                .on_click(cx.listener(|app, _, _, cx| app.webdav_open_privacy(cx))),
        ))
    }

    /// The problem in amber (`role="alert"`), with 打开隐私与安全性 when macOS refused.
    fn webdav_issue(&self, source: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let text = div().break_words().text_size(px(11.5)).line_height(px(17.25)).text_color(t.amber).child(self.lang.diagnostic(source));
        if source == LOCAL_NETWORK_DENIED {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(16.))
                .py(px(10.))
                .child(text)
                .child(self.webdav_privacy_button("webdav-privacy-denied", cx))
                .into_any_element()
        } else {
            text.px(px(16.)).py(px(10.)).into_any_element()
        }
    }

    fn webdav_setup_form(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let state = &self.settings.webdav;
        let busy = state.busy;
        let Some(form) = &state.form else { return div().into_any_element() };
        let typed = !form.username.read(cx).text().is_empty() || !form.password.read(cx).text().is_empty();

        // 常用 WebDAV 服务 (`<details>`).
        let open = state.services_open;
        let chevron = icon("chevron-right", 12., t.ink_2);
        let chevron = if open {
            chevron.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::FRAC_PI_2))).into_any_element()
        } else {
            chevron.into_any_element()
        };
        let mut services = div().rounded(px(8.)).border_1().border_color(t.border_subtle).child(
            div()
                .id("webdav-services")
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .px(px(10.))
                .py(px(6.))
                .text_size(px(11.5))
                .line_height(px(17.25))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.ink_2)
                .hover(|s| s.bg(t.wash))
                .child(chevron)
                .child(lang.t("常用 WebDAV 服务"))
                .on_click(cx.listener(|app, _, _, cx| app.webdav_toggle_services(cx))),
        );
        if open {
            let mut list = div().mt(px(2.)).flex().flex_col();
            for (ix, (name, url, guide, preset)) in SERVICES.iter().enumerate() {
                let shown = lang.t(name);
                let fill_off = busy || typed;
                let mut buttons = div().flex().justify_end().gap(px(2.));
                if *preset {
                    buttons = buttons.child(
                        small_button(t, SharedString::from(format!("webdav-fill-{ix}")), lang.t("填入地址"), Variant::Subtle, None, fill_off)
                            .when(!fill_off, |d| d.on_click(cx.listener(move |app, _, window, cx| app.webdav_fill(url, window, cx)))),
                    );
                }
                buttons = buttons.child(
                    small_button(t, SharedString::from(format!("webdav-guide-{ix}")), lang.t("配置指南"), Variant::Ghost, Some("external-link"), false)
                        .on_click(move |_, _, cx| cx.open_url(guide)),
                );
                list = list.child(
                    div()
                        .when(ix > 0, |d| d.border_t_1().border_color(t.border_subtle))
                        .py(px(6.))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(8.))
                                .child(div().min_w_0().text_size(px(11.5)).line_height(px(17.25)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(shown))
                                .child(buttons),
                        )
                        .child(div().break_words().text_size(px(10.5)).line_height(px(14.4375)).font_family(crate::app::MONO).text_color(t.ink_2).child(url.to_string())),
                );
            }
            services = services.child(
                div()
                    .border_t_1()
                    .border_color(t.border_subtle)
                    .px(px(10.))
                    .pt(px(8.))
                    .pb(px(2.))
                    .child(div().text_size(px(11.)).line_height(px(15.125)).text_color(t.ink_2).child(lang.t("先在网盘创建私有文件夹，例如 WaftMail。")))
                    .child(list),
            );
        }

        let labelled = |label: String, field: &Entity<TextInput>, cx: &mut Context<Self>| {
            // `space-y-1` (Tailwind 4: a bottom margin on all but the last child) leaves the
            // inline label text right above the input.
            div().flex().flex_col().min_w_0().child(label_text(t, label)).child(input_box(t, p, field, measuring, window, cx))
        };
        let actions = match &state.certificate {
            Some(found) => div().flex_1().min_w_0().child(self.webdav_certificate_review(found, window, cx)),
            None => div().child(
                press_button(
                    t,
                    "webdav-preview",
                    lang.t("连接并预览"),
                    Some(if busy { spinner("webdav-preview-spin", 14., WHITE) } else { icon("cloud", 14., WHITE).into_any_element() }),
                    Variant::Primary,
                    Size::Sm,
                    false,
                    None,
                    busy,
                )
                .when(!busy, |d| d.on_click(cx.listener(|app, _, window, cx| app.webdav_connect(false, window, cx)))),
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(16.))
            .py(px(12.))
            .child(services)
            .child(labelled(lang.t("WebDAV 文件夹地址"), &form.url, cx))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(labelled(lang.t("WebDAV 用户名"), &form.username, cx).flex_1())
                    .child(labelled(lang.t("WebDAV 应用密码"), &form.password, cx).flex_1()),
            )
            .child(
                labelled(lang.t("同步密码"), &form.passphrase, cx)
                    // The input's `space-y-1` margin, then the hint.
                    .child(div().mt(px(4.)).text_size(px(11.5)).line_height(px(15.8125)).text_color(t.ink_3).child(lang.t("至少 12 个字符。其他设备用同一个同步密码解密。"))),
            )
            .child(
                // `ref={setupActions}`: where it is drawn is kept for scrolling it into view.
                div().relative().flex().justify_end().child(actions).when(!measuring, |d| {
                    let place = self.settings.webdav.setup_actions.clone();
                    d.child(
                        gpui::canvas(move |bounds, _, _| place.set(Some(bounds)), |_, _, _, _| {})
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                    )
                }),
            )
            .into_any_element()
    }

    /// `useEffect(…, [showSetup])`: when the setup form appears, `requestAnimationFrame` scrolls
    /// its button row into view, in the frame after the one that first draws it (whose layout
    /// says where the row is).
    fn webdav_watch_setup(&self, window: &Window, cx: &mut Context<Self>) {
        let state = &self.settings.webdav;
        let shown = state.show_setup();
        if state.setup_drawn.replace(shown) == shown || !shown {
            return;
        }
        let app = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            let _ = app.update(cx, |app, cx| app.webdav_scroll_setup_into_view(cx));
        });
    }

    /// `CertificateReview`.
    fn webdav_certificate_review(&self, found: &WebDavCertificate, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let busy = self.settings.webdav.busy;
        let mut terms: Vec<(String, AnyElement)> = Vec::new();
        let dd = |text: String| div().min_w_0().break_words().text_color(t.ink).child(text).into_any_element();
        if let Some(name) = &found.name {
            terms.push((lang.t("名称"), dd(name.clone())));
        }
        if let Some(expires) = found.expires {
            terms.push((lang.t("有效期至"), dd(dates::medium_date(expires, lang))));
        }
        terms.push((
            "SHA-256".into(),
            div()
                .min_w_0()
                .font_family(crate::app::MONO)
                .text_size(px(10.5))
                .line_height(px(17.0625))
                .text_color(t.ink_2)
                .child(fingerprint_pairs(&found.fingerprint))
                .into_any_element(),
        ));
        let column = terms.iter().map(|(term, _)| text_width(window, term, 11., FontWeight::NORMAL)).fold(0., f32::max).ceil();
        let mut list = div().flex().flex_col().gap(px(4.)).pl(px(24.)).text_size(px(11.)).line_height(px(15.125));
        for (term, value) in terms {
            list = list.child(
                div().flex().gap(px(12.)).child(div().flex_none().w(px(column)).text_color(t.ink_3).child(term)).child(div().flex_1().min_w_0().child(value)),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(t.border_subtle)
            .bg(t.wash)
            .p(px(12.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.))
                    .child(div().mt(px(1.)).child(icon("shield-check", 16., t.accent)))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().text_size(px(12.)).line_height(px(16.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.ink).child(lang.t("确认这台设备的证书")))
                            .child(div().break_words().text_size(px(11.)).line_height(px(15.125)).text_color(t.ink_2).child(lang.tf(
                                "{0} 使用自己签发的证书，Waft 无法自动核实。如果这是你自己的 NAS，信任后 Waft 只接受这一张证书；证书一变就停止同步。",
                                &[&found.host],
                            ))),
                    ),
            )
            .child(list)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(BUTTONS_GAP))
                    .child(
                        press_button(t, "webdav-cert-cancel", lang.t("取消"), None, Variant::Ghost, Size::Sm, false, None, busy)
                            .when(!busy, |d| d.on_click(cx.listener(|app, _, _, cx| app.webdav_cancel_certificate(cx)))),
                    )
                    .child(
                        press_button(
                            t,
                            "webdav-trust",
                            lang.t("信任并连接"),
                            Some(if busy { spinner("webdav-trust-spin", 14., WHITE) } else { icon("shield-check", 14., WHITE).into_any_element() }),
                            Variant::Primary,
                            Size::Sm,
                            false,
                            None,
                            busy,
                        )
                        .when(!busy, |d| d.on_click(cx.listener(|app, _, window, cx| app.webdav_connect(true, window, cx)))),
                    ),
            )
    }

    /// 同步预览.
    fn webdav_preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let state = &self.settings.webdav;
        let Some(preview) = &state.preview else { return div().into_any_element() };
        let busy = state.busy;
        let body = if preview.items.is_empty() {
            div().text_size(px(11.5)).line_height(px(17.25)).text_color(t.ink_3).child(lang.t("邮箱配置已一致"))
        } else {
            let count = preview.items.len();
            let mut list = div().id("webdav-preview-items").flex().flex_col().max_h(px(240.)).overflow_y_scroll();
            for (ix, item) in preview.items.iter().enumerate() {
                list = list.child(self.webdav_preview_item(item, ix, count, cx));
            }
            div().child(list)
        };
        let connected = state.connected();
        let off = busy || state.waiting_for_choice();
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(16.))
            .py(px(12.))
            .child(div().text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(t.ink).child(lang.t("同步预览")))
            .child(body)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(BUTTONS_GAP))
                    .child(
                        press_button(t, "webdav-preview-cancel", lang.t("取消"), None, Variant::Ghost, Size::Sm, false, None, busy)
                            .when(!busy, |d| d.on_click(cx.listener(|app, _, _, cx| app.webdav_close_preview(cx)))),
                    )
                    .child(
                        press_button(
                            t,
                            "webdav-apply",
                            lang.t(if connected { "应用同步" } else { "开始同步" }),
                            busy.then(|| spinner("webdav-apply-spin", 14., WHITE)),
                            Variant::Primary,
                            Size::Sm,
                            false,
                            None,
                            off,
                        )
                        .when(!off, |d| d.on_click(cx.listener(|app, _, window, cx| app.webdav_confirm(window, cx)))),
                    ),
            )
            .into_any_element()
    }

    fn webdav_preview_item(&self, item: &WebDavPreviewItem, ix: usize, count: usize, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let label = match item.action {
            WebDavAction::Upload => "上传配置",
            WebDavAction::Import => "添加 · 待登录",
            WebDavAction::Update => "更新资料",
            WebDavAction::StopSharing => "停止共享",
            WebDavAction::Conflict => "选择保留的版本",
        };
        let mut li = div()
            .when(ix > 0, |d| d.border_t_1().border_color(t.border_subtle))
            .pt(px(if ix == 0 { 0. } else { 8. }))
            .pb(px(if ix + 1 == count { 0. } else { 8. }))
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .justify_between()
                    .gap_x(px(8.))
                    .child(div().min_w_0().break_all().text_size(px(12.)).line_height(px(18.)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(item.email.clone()))
                    .child(div().text_size(px(11.)).line_height(px(16.5)).text_color(t.ink_3).child(lang.t(label))),
            );
        if item.keep_local_server {
            li = li.child(div().text_size(px(11.)).line_height(px(16.5)).text_color(t.ink_3).child(lang.t("保留本机收发服务器")));
        }
        if item.action == WebDavAction::Conflict {
            let chosen = self.settings.webdav.choices.get(&item.id).copied();
            li = li.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.webdav_version(item, WebDavChoice::Local, item.local.as_ref(), chosen == Some(WebDavChoice::Local), cx))
                    .child(self.webdav_version(item, WebDavChoice::Cloud, item.cloud.as_ref(), chosen == Some(WebDavChoice::Cloud), cx)),
            );
        }
        li
    }

    /// `VersionChoice`.
    fn webdav_version(&self, item: &WebDavPreviewItem, side: WebDavChoice, value: Option<&WebDavVersion>, selected: bool, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme();
        let lang = self.lang;
        let busy = self.settings.webdav.busy;
        let id = item.id.clone();
        let title = lang.t(if side == WebDavChoice::Local { "保留本机" } else { "保留网盘" });
        let summary = match value {
            Some(v) => [&v.display_name, &v.alias, &v.group].into_iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" · "),
            None => lang.t("停止共享此账号"),
        };
        let dot = value.and_then(|v| crate::theme::parse_hex(&v.color));
        let mut choice = div()
            .id(SharedString::from(format!("webdav-choice-{}-{}", item.id, if side == WebDavChoice::Local { "local" } else { "cloud" })))
            .flex_1()
            .min_w_0()
            .rounded(px(8.))
            .border_1()
            .border_color(if selected { t.accent } else { t.border_subtle })
            .when(selected, |d| d.bg(t.wash))
            .p(px(8.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.ink)
                    .child(radio(t, selected).when(busy, |d| d.opacity(0.5)))
                    .child(title),
            )
            .child(
                div()
                    .mt(px(4.))
                    .break_words()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(11.))
                    .line_height(px(16.5))
                    .text_color(t.ink_2)
                    .when_some(dot, |d, color| d.child(div().flex_none().size(px(8.)).rounded_full().bg(color)))
                    .child(div().min_w_0().child(summary)),
            );
        // Under a version, always (empty when it has neither servers nor signature).
        if let Some(v) = value {
            let lines: Vec<String> = [v.incoming.clone(), v.outgoing.clone()].into_iter().flatten().filter(|l| !l.is_empty()).collect();
            choice = choice.child(
                div()
                    .mt(px(2.))
                    .break_all()
                    .flex()
                    .flex_col()
                    .text_size(px(10.5))
                    .line_height(px(15.75))
                    .text_color(t.ink_2)
                    .children(lines.into_iter().map(|l| div().child(l)))
                    .when(!v.signature.is_empty(), |d| d.child(div().mt(px(2.)).truncate().child(v.signature.clone()))),
            );
        }
        choice.when(!busy, |d| d.on_click(cx.listener(move |app, _, _, cx| app.webdav_choose(id.clone(), side, cx))))
    }

    /// 断开后停止同步… with 取消 and 确认断开.
    fn webdav_disconnect_block(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let busy = self.settings.webdav.busy;
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .px(px(16.))
            .py(px(12.))
            .child(note_text(t, lang.t("断开后停止同步，本机邮箱与网盘加密文件会保留。")))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(BUTTONS_GAP))
                    .child(
                        press_button(t, "webdav-disconnect-cancel", lang.t("取消"), None, Variant::Ghost, Size::Sm, false, None, busy)
                            .when(!busy, |d| d.on_click(cx.listener(|app, _, _, cx| app.webdav_ask_disconnect(false, cx)))),
                    )
                    .child(
                        press_button(t, "webdav-disconnect-confirm", lang.t("确认断开"), None, Variant::Danger, Size::Sm, false, None, busy)
                            .when(!busy, |d| d.on_click(cx.listener(|app, _, window, cx| app.webdav_disconnect(window, cx)))),
                    ),
            )
            .into_any_element()
    }
}
