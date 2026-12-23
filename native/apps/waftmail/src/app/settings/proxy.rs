//! 网络代理 in 通用: how mail is sent and received. 直接连接 as it always was, 跟随系统代理, or
//! 手动设置 with an address of its own. Checking for updates, translation and AI follow the
//! computer's proxy whichever of the first two is chosen; an address typed here is for them too
//! (`src-tauri/src/net_proxy.rs`).
//!
//! The first two are saved as they are chosen. 手动设置 is saved once there is an address: until
//! then, and while a changed one isn't saved, the choice before it goes on being used. 测试连接
//! asks every mailbox's server for an answer under what the card shows, saved or not.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{canvas, div, prelude::*, px, AnyElement, Bounds, Context, Div, Entity, Focusable, FontWeight, Pixels, Subscription, Window};
use waftmail_core::models::NetworkProxy;
use waftmail_core::{ProxyCheck, SystemProxy};

use super::field::{Field, FieldEvent, FieldStyle};
use super::values::Change;
use super::view::{card, field_style, row_text, Press};
use super::WaftApp;
use crate::app::mail::add_account::valid_port;
use crate::app::mail::controls::spinner;
use crate::app::mail::probe::probe;
use crate::app::toast::ToastKind;
use crate::app::MenuAction;
use crate::theme::Theme;
use crate::widgets::{icon, labels_width};

pub(super) const MODE_SELECT: &str = "proxy-mode";
pub(super) const KIND_SELECT: &str = "proxy-kind";
/// By when the rows that a choice adds have been drawn, and can be scrolled to.
const DRAWN: Duration = Duration::from_millis(60);

/// What 测试连接 found.
pub(crate) enum Tried {
    /// It is asking.
    Asking,
    Answers(Vec<ProxyCheck>),
    Failed(String),
}

/// 手动设置's fields.
pub(crate) struct ProxyForm {
    /// `socks5` or `http`.
    pub kind: String,
    pub host: Entity<Field>,
    pub port: Entity<Field>,
    _events: Vec<Subscription>,
}

pub struct ProxyCard {
    /// The computer's proxy, as read when the page opened or the choice was made.
    pub(crate) system: SystemProxy,
    /// While 手动设置 is chosen, saved or not.
    pub(crate) form: Option<ProxyForm>,
    pub(crate) tried: Option<Tried>,
    /// Which 测试连接 is waited for: an answer to one before it is dropped.
    asked: u64,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Default for ProxyCard {
    fn default() -> Self {
        Self { system: SystemProxy::None, form: None, tried: None, asked: 0, bounds: Default::default() }
    }
}

impl ProxyCard {
    /// The answers are about a choice that has changed since.
    fn forget_answers(&mut self) {
        self.asked += 1;
        self.tried = None;
    }
}

fn kinds() -> Vec<(String, String)> {
    vec![("socks5".to_owned(), "SOCKS5".to_owned()), ("http".to_owned(), "HTTP".to_owned())]
}

fn modes() -> Vec<(String, String)> {
    [("direct", "直接连接"), ("system", "跟随系统代理"), ("manual", "手动设置")].map(|(v, l)| (v.to_owned(), l.to_owned())).into()
}

fn style(t: &Theme) -> FieldStyle {
    FieldStyle { size: 12., line_height: 18., ..field_style(t) }
}

impl WaftApp {
    /// 通用 opens (or the dialog does): the computer's proxy read again, and the saved address in
    /// its fields. What wasn't saved before is gone.
    pub(super) fn mount_proxy_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unmount_proxy_card();
        self.settings.proxy.system = waftmail_core::system_proxy();
        if self.settings.values.network_proxy.mode == "manual" {
            self.settings.proxy.form = Some(self.proxy_form(window, cx));
        }
    }

    pub(super) fn unmount_proxy_card(&mut self) {
        self.settings.proxy.form = None;
        self.settings.proxy.forget_answers();
    }

    fn proxy_form(&self, window: &mut Window, cx: &mut Context<Self>) -> ProxyForm {
        let saved = &self.settings.values.network_proxy;
        let style = style(self.theme());
        let make = |text: &str, placeholder: &str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut f = Field::new(placeholder.to_owned(), false, style, window, cx);
                f.tab_stop = true;
                f.spellcheck = false;
                f.set_text(text, cx);
                f
            })
        };
        let host = make(&saved.host, "127.0.0.1", window, cx);
        let port = make(&if saved.port == 0 { String::new() } else { saved.port.to_string() }, "7890", window, cx);
        port.update(cx, |f, _| f.max_len = Some(5));
        let events = [&host, &port]
            .map(|field| {
                cx.subscribe_in(field, window, |app, _, event: &FieldEvent, _, cx| match event {
                    FieldEvent::Submitted => app.save_proxy(cx),
                    FieldEvent::Changed | FieldEvent::Pasted => {
                        app.settings.proxy.forget_answers();
                        cx.notify();
                    }
                    FieldEvent::Blurred => cx.notify(),
                })
            })
            .into();
        ProxyForm { kind: if saved.kind == "http" { "http" } else { "socks5" }.to_owned(), host, port, _events: events }
    }

    /// The fields' colours follow the theme, which is chosen on the same page.
    pub(super) fn style_proxy_fields(&self, cx: &mut Context<Self>) {
        let Some(form) = &self.settings.proxy.form else { return };
        let style = style(self.theme());
        for field in [&form.host, &form.port] {
            if field.read(cx).style != style {
                field.update(cx, |f, _| f.style = style);
            }
        }
    }

    /// What 手动设置's fields say, once they are an address and a port.
    fn typed_proxy(&self, cx: &gpui::App) -> Option<NetworkProxy> {
        let form = self.settings.proxy.form.as_ref()?;
        waftmail_core::typed_proxy(&form.kind, form.host.read(cx).text(), form.port.read(cx).text())
    }

    /// The choice the card shows, saved or not; `None` while its address isn't complete.
    fn shown_proxy(&self, cx: &gpui::App) -> Option<NetworkProxy> {
        match self.settings.proxy.form {
            Some(_) => self.typed_proxy(cx),
            None => Some(self.settings.values.network_proxy.clone()),
        }
    }

    pub(super) fn choose_proxy_mode(&mut self, mode: String, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.proxy.forget_answers();
        self.settings.proxy.system = waftmail_core::system_proxy();
        let mut choice = self.settings.values.network_proxy.clone();
        if mode == "manual" {
            if self.settings.proxy.form.is_none() {
                self.settings.proxy.form = Some(self.proxy_form(window, cx));
            }
            // The address used before is used again at once; a new one is typed first.
            match self.typed_proxy(cx) {
                Some(saved) => choice = saved,
                None => {
                    if let Some(form) = &self.settings.proxy.form {
                        window.focus(&form.host.focus_handle(cx), cx);
                    }
                }
            }
        } else {
            self.settings.proxy.form = None;
            choice.mode = mode;
        }
        if choice != self.settings.values.network_proxy {
            self.change_setting(Change::NetworkProxy(choice), cx);
        }
        self.show_proxy_card(cx);
        cx.notify();
    }

    pub(super) fn choose_proxy_kind(&mut self, kind: String, cx: &mut Context<Self>) {
        self.settings.proxy.forget_answers();
        if let Some(form) = self.settings.proxy.form.as_mut() {
            form.kind = kind;
        }
        cx.notify();
    }

    /// 保存: the address is used from now on, and the connections that wait for mail are made
    /// again through it.
    pub(crate) fn save_proxy(&mut self, cx: &mut Context<Self>) {
        let Some(typed) = self.typed_proxy(cx) else { return };
        // An address pasted whole goes to the fields it belongs in.
        if let Some(form) = self.settings.proxy.form.as_mut() {
            form.kind = typed.kind.clone();
            let (host, port) = (form.host.clone(), form.port.clone());
            for (field, text) in [(host, typed.host.clone()), (port, typed.port.to_string())] {
                if field.read(cx).text() != text {
                    field.update(cx, |f, cx| f.set_text(&text, cx));
                }
            }
        }
        if typed == self.settings.values.network_proxy {
            return cx.notify();
        }
        self.change_setting(Change::NetworkProxy(typed.clone()), cx);
        if self.settings.values.network_proxy == typed {
            let text = self.lang.t("网络代理已保存");
            self.toast(ToastKind::Success, text, None, cx);
        }
    }

    /// 测试连接.
    pub(crate) fn try_proxy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self.shown_proxy(cx) else { return };
        if matches!(self.settings.proxy.tried, Some(Tried::Asking)) {
            return;
        }
        let Some(core) = self.mailbox.core.clone() else {
            return self.run_menu_action(MenuAction::Pending("try-proxy (sample mailbox)"), window, cx);
        };
        self.settings.proxy.system = waftmail_core::system_proxy();
        self.settings.proxy.forget_answers();
        self.settings.proxy.tried = Some(Tried::Asking);
        let asked = self.settings.proxy.asked;
        let task = core.try_proxy(choice);
        cx.spawn(async move |this, cx| {
            let answers = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.settings.proxy.asked != asked {
                    return;
                }
                app.settings.proxy.tried = Some(match answers {
                    Ok(answers) => Tried::Answers(answers),
                    Err(e) => Tried::Failed(e.message().to_owned()),
                });
                app.show_proxy_card(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Once the card's new rows are drawn, the page scrolls as little as it takes to show them.
    pub(crate) fn show_proxy_card(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DRAWN).await;
            let _ = this.update(cx, |app, cx| {
                if app.settings.open && app.settings.page == super::Page::General {
                    // With the space the page ends with.
                    let mut card = app.settings.proxy.bounds.get();
                    card.size.height += px(28.);
                    app.scroll_settings_to(card);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// `measuring`: laid out for its height only.
    pub(super) fn proxy_card(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let state = &self.settings.proxy;
        let mode = if state.form.is_some() { "manual" } else { self.settings.values.network_proxy.mode.as_str() };
        let row = || div().px(px(16.)).py(px(10.));
        let small = |text: String, color| div().text_size(px(11.)).line_height(px(16.5)).text_color(color).child(text);
        let mut rows = vec![Some(self.select_row(
            MODE_SELECT,
            "网络代理",
            Some(match mode {
                "manual" => "收发邮件、检查更新、翻译和 AI 都通过下面的代理连接",
                "system" => "收发邮件也使用这台电脑的系统代理",
                _ => "收发邮件直接连接邮箱服务器；检查更新、翻译和 AI 跟随系统代理",
            }),
            modes(),
            mode,
            window,
            cx,
        ))];
        let shown = self.shown_proxy(cx);
        let asking = matches!(state.tried, Some(Tried::Asking));
        // As wide as 保存 beside it, whatever it says.
        let widest = labels_width(window, &[&lang.t("测试连接"), &lang.t("测试中…"), &lang.t("保存")], 12., FontWeight::MEDIUM);
        let test = |cx: &mut Context<Self>| {
            let ready = shown.is_some() && !asking;
            self.press_button_wide("proxy-test", lang.t(if asking { "测试中…" } else { "测试连接" }), Press::Subtle, !ready, widest, window)
                .children(probe("proxy-test"))
                .when(ready, |d| d.on_click(cx.listener(|app, _, window, cx| app.try_proxy(window, cx))))
        };
        if mode == "system" {
            let (title, note) = match &state.system {
                SystemProxy::Address(address) => (lang.tf("当前系统代理：{0}", &[address]), None),
                SystemProxy::None => (lang.t("这台电脑没有设置系统代理"), Some(lang.t("收发邮件目前直接连接。系统代理打开后会自动使用"))),
                SystemProxy::Script => {
                    (lang.t("系统代理使用的是自动配置脚本（PAC）"), Some(lang.t("Waft 读不了这种脚本，收发邮件目前直接连接。请改用“手动设置”填写代理地址")))
                }
            };
            rows.push(Some(
                row().flex().items_center().justify_between().gap(px(16.)).child(row_text(t, title, note).flex_1()).child(test(cx)).into_any_element(),
            ));
        }
        if let Some(form) = &state.form {
            rows.push(Some(self.proxy_fields(form, test(cx), widest, measuring, window, cx)));
        }
        if let Some(tried) = &state.tried {
            let found = match tried {
                Tried::Asking => vec![div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(spinner("proxy-spin", 13., t.ink_3))
                    .child(small(lang.t("正在通过这个设置连接各个邮箱的服务器…"), t.ink_3))],
                Tried::Failed(message) => vec![small(lang.diagnostic(message), t.red)],
                Tried::Answers(answers) if answers.is_empty() => {
                    let own = !self.settings.values.account_network.is_empty();
                    let text = if own { "每个邮箱都单独设置了网络连接，没有使用这里的设置" } else { "还没有添加邮箱，添加后就能在这里测试" };
                    vec![small(lang.t(text), t.ink_3)]
                }
                Tried::Answers(answers) => answers
                    .iter()
                    .map(|answer| {
                        let (name, color, text) = match &answer.answered {
                            Ok(took) => ("check", t.green, lang.tf("{0} 已连上，用时 {1} 毫秒", &[&answer.host, &took.as_millis().to_string()])),
                            Err(e) => ("alert-circle", t.red, format!("{}: {}", answer.host, lang.diagnostic(e))),
                        };
                        let ink = if answer.answered.is_ok() { t.ink_2 } else { t.red };
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(div().flex_none().pt(px(2.)).child(icon(name, 13., color)))
                            .child(small(text, ink).flex_1().min_w_0())
                    })
                    .collect(),
            };
            rows.push(Some(row().flex().flex_col().gap(px(6.)).children(found).into_any_element()));
        }
        rows.push(Some(
            row()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(small(lang.t("每个邮箱可以在“账号”里单独选择网络连接，例如公司邮箱直接连接，其他邮箱走代理。"), t.ink_3))
                .when(mode != "direct", |d| {
                    d.child(small(lang.t("局域网里的服务器始终直接连接。邮件里的远程图片、退订请求和 WebDAV 同步不使用这里的代理。"), t.ink_3))
                })
                .into_any_element(),
        ));
        let drawn = state.bounds.clone();
        card(t, p, rows).relative().when(!measuring, |d| {
            d.child(canvas(move |bounds, _, _| drawn.set(bounds), |_, _, _, _| {}).absolute().top_0().left_0().size_full())
        })
    }

    fn proxy_fields(&self, form: &ProxyForm, test: impl IntoElement, widest: f32, measuring: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let label = |text: String| div().text_size(px(11.)).line_height(px(16.5)).text_color(t.ink_3).child(text);
        let small = |text: String, color| div().text_size(px(11.)).line_height(px(16.5)).text_color(color).child(text);
        let boxed = |field: &Entity<Field>, name: &'static str, invalid: bool, cx: &mut Context<Self>| {
            let focused = field.read(cx).is_focused(window);
            div()
                .relative()
                .w_full()
                .h(px(28.))
                .rounded(px(8.))
                .border_1()
                .border_color(if invalid { t.red } else if focused { t.accent } else { t.border })
                .bg(p.bg)
                .px(px(10.))
                .flex()
                .items_center()
                .when(!measuring, |d| d.child(div().w_full().child(field.clone())).children(probe(name)))
        };
        let (host, port) = (form.host.read(cx).text().trim().to_owned(), form.port.read(cx).text().trim().to_owned());
        let typed = self.typed_proxy(cx);
        let bad_port = !port.is_empty() && !valid_port(&port);
        // An address that can't be one is said once there is a port to go with it.
        let bad_host = !host.is_empty() && !port.is_empty() && !bad_port && typed.is_none();
        let changed = typed.as_ref().is_some_and(|typed| *typed != self.settings.values.network_proxy);
        let fields = div()
            .flex()
            .gap(px(8.))
            .child(div().flex_none().flex().flex_col().gap(px(4.)).child(label(lang.t("代理类型"))).child(self.select_box(KIND_SELECT, kinds(), &form.kind, window, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(label(lang.t("代理地址")))
                    .child(boxed(&form.host, "proxy-host", bad_host, cx)),
            )
            .child(
                div()
                    .w(px(76.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(label(lang.t("代理端口")))
                    .child(boxed(&form.port, "proxy-port", bad_port, cx)),
            );
        let note = if bad_port {
            small(lang.t("请输入 1 到 65535 之间的整数。"), t.red)
        } else if bad_host {
            small(lang.t("请填写代理地址，例如 127.0.0.1"), t.red)
        } else if changed || typed.is_none() {
            small(lang.t("填好并保存后生效"), t.ink_3)
        } else {
            small(lang.t("支持 SOCKS5 和 HTTP 代理，暂不支持需要用户名和密码的代理"), t.ink_3)
        };
        div()
            .px(px(16.))
            .py(px(10.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(fields)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(note.flex_1().min_w_0())
                    .child(test)
                    .child(
                        self.press_button_wide("proxy-save", lang.t("保存"), Press::Primary, !changed, widest, window)
                            .children(probe("proxy-save"))
                            .when(changed, |d| d.on_click(cx.listener(|app, _, _, cx| app.save_proxy(cx)))),
                    ),
            )
            .into_any_element()
    }

    /// `settings-proxy-<state>`: the card in one of its states, for screenshots.
    pub(super) fn proxy_demo(&mut self, state: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some("general"), window, cx);
        let address = "127.0.0.1:7890".to_owned();
        match state {
            "direct" => {}
            "system" | "none" | "script" => {
                self.choose_proxy_mode("system".into(), window, cx);
                self.settings.proxy.system = match state {
                    "system" => SystemProxy::Address(address),
                    "script" => SystemProxy::Script,
                    _ => SystemProxy::None,
                };
            }
            _ => {
                self.settings.values.network_proxy = NetworkProxy { host: "127.0.0.1".into(), port: 7890, ..Default::default() };
                self.choose_proxy_mode("manual".into(), window, cx);
                let check = |host: &str, answered| ProxyCheck { host: host.into(), answered };
                match state {
                    "asking" => self.settings.proxy.tried = Some(Tried::Asking),
                    "answers" => {
                        self.settings.proxy.tried = Some(Tried::Answers(vec![
                            check("imap.example.com", Ok(Duration::from_millis(186))),
                            check("imap.example.org", Ok(Duration::from_millis(243))),
                        ]));
                    }
                    "errors" => {
                        self.settings.proxy.tried = Some(Tried::Answers(vec![
                            check("imap.example.com", Err(format!("无法连接代理 {address}，请确认代理软件正在运行，地址和端口正确"))),
                        ]));
                    }
                    _ => {}
                }
            }
        }
        self.show_proxy_card(cx);
    }
}
