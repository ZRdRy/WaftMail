//! 服务器与网络 (Settings › 账号): the SMTP server a mailbox signed in with a password sends
//! through. A mailbox added 仅收信 is turned into one that sends here, one that sends moves to
//! another SMTP server or stops sending, and its mail and drafts stay (`update_account_outgoing`).
//! The saved password is tried against the server before anything is saved.
//!
//! Opened from the mailbox's row (the server button, or 开启发信 beside 仅收信) and from a
//! compose window whose sender only receives (去开启发信), which comes back to the front once
//! sending is on. The incoming server is shown and stays as it was added: the mail here belongs
//! to it.
//!
//! 网络连接 is here too, and is all there is for a mailbox signed in through the browser: the
//! mailbox goes as 网络代理 in 通用 says, or always directly (a company's, over its VPN), or
//! always through the computer's proxy. It is used and saved as it is chosen, as settings are,
//! and the mailbox syncs that way at once, so what is wrong with it shows.

use std::time::Duration;

use gpui::{div, prelude::*, px, AnyElement, AnyWindowHandle, Bounds, Context, Div, Entity, Focusable, Pixels, SharedString, Subscription, Window};
use waftmail_core::models::{Account, OutgoingServer, ProviderPreset};
use waftmail_core::SystemProxy;

use super::field::{Field, FieldEvent, FieldStyle};
use super::values::Change;
use super::WaftApp;
use crate::app::mail::add_account::valid_port;
use crate::app::mail::controls::{press_button, spinner, text_link, Reveal, Size, Variant};
use crate::app::mail::probe::probe;
use crate::app::mail::{details_of, AccountDetails};
use crate::app::toast::ToastKind;
use crate::app::MenuAction;

/// How long the panel takes to open or close, as the row's other panels do.
const REVEAL: Duration = Duration::from_millis(150);
/// What is drawn under the SMTP host in the panel: brought into view with it.
const BELOW_HOST: f32 = 64.;

pub(crate) const TLS_SELECT: &str = "server-smtp-security";
pub(crate) const NETWORK_SELECT: &str = "account-network";

/// 网络连接's choices, as `AppSettings::account_network` names them; empty for none of its own.
pub(crate) const NETWORKS: [(&str, &str); 3] = [("", "跟随通用设置"), ("direct", "直接连接"), ("system", "跟随系统代理")];

/// What a mailbox with a choice of its own is marked with.
pub(crate) fn own_network(choice: &str) -> Option<&'static str> {
    NETWORKS.iter().find(|(value, _)| !value.is_empty() && *value == choice).map(|(_, label)| *label)
}

/// 服务器与网络's fields for one mailbox.
pub(crate) struct ServerForm {
    pub account: String,
    /// 用这个邮箱发信.
    pub sending: bool,
    pub host: Entity<Field>,
    pub port: Entity<Field>,
    /// `tls` or `starttls`.
    pub tls: String,
    pub saving: bool,
    pub error: Option<String>,
    pub closing: bool,
    /// The compose window 去开启发信 was pressed in.
    back_to: Option<AnyWindowHandle>,
    _events: Vec<Subscription>,
}

/// The SMTP server filled in when sending is turned on: the provider's own where the incoming
/// server is one of a known provider, otherwise the usual name beside the incoming server's
/// (`imap.example.com` → `smtp.example.com`). Only a start: it is tried before it is saved.
pub(crate) fn suggested_outgoing(incoming_host: &str, presets: &[ProviderPreset]) -> OutgoingServer {
    let incoming = incoming_host.trim();
    let known = presets.iter().find(|p| !p.smtp_host.is_empty() && !incoming.is_empty() && p.imap_host.eq_ignore_ascii_case(incoming));
    if let Some(p) = known {
        return OutgoingServer { host: p.smtp_host.clone(), port: p.smtp_port, tls: p.smtp_tls.clone() };
    }
    let lower = incoming.to_ascii_lowercase();
    let host = ["imap.", "pop.", "pop3."].iter().find_map(|prefix| lower.strip_prefix(prefix)).map_or_else(|| incoming.to_owned(), |rest| format!("smtp.{rest}"));
    OutgoingServer { host, port: 465, tls: "tls".into() }
}

/// The port that goes with an encryption, when the field still holds the other one's usual port.
pub(crate) fn port_for(tls: &str, port: &str) -> Option<&'static str> {
    match (tls, port.trim()) {
        ("starttls", "465") => Some("587"),
        ("tls", "587") => Some("465"),
        _ => None,
    }
}

impl ServerForm {
    /// What the fields hold, or `None` for a mailbox that only receives.
    fn outgoing(&self, cx: &gpui::App) -> Option<OutgoingServer> {
        self.sending.then(|| OutgoingServer {
            host: self.host.read(cx).text().trim().to_owned(),
            port: self.port.read(cx).text().trim().parse().unwrap_or(0),
            tls: self.tls.clone(),
        })
    }

    /// Whether the fields can be saved and differ from what the mailbox has.
    fn ready(&self, account: &AccountDetails, cx: &gpui::App) -> bool {
        let outgoing = self.outgoing(cx);
        let complete = outgoing.as_ref().is_none_or(|s| !s.host.is_empty() && s.port != 0);
        !self.saving && complete && outgoing != account.outgoing
    }
}

impl WaftApp {
    fn servers_form_mut(&mut self) -> Option<&mut ServerForm> {
        self.mail.accounts_page.servers.as_mut().filter(|f| !f.closing)
    }

    /// The server button: the mailbox's servers as they are, or closed.
    pub(super) fn toggle_servers_form(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.mail.accounts_page.servers.as_ref().is_some_and(|f| f.account == id && !f.closing) {
            return self.close_servers_form(cx);
        }
        self.open_servers_form(id, false, None, window, cx);
    }

    /// 服务器与网络 for `id`; `enable`: with 用这个邮箱发信 already on.
    pub(crate) fn open_servers_form(&mut self, id: &str, enable: bool, back_to: Option<AnyWindowHandle>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.mail.details.iter().find(|a| a.id == id && a.connects()).cloned() else { return };
        self.settings.proxy.system = waftmail_core::system_proxy();
        let server = account
            .outgoing
            .clone()
            .unwrap_or_else(|| suggested_outgoing(&account.incoming_host, &waftmail_core::Core::provider_presets()));
        let style = FieldStyle { size: 12., line_height: 18., ..super::view::field_style(self.theme()) };
        let make = |text: &str, placeholder: &str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut f = Field::new(placeholder.to_owned(), false, style, window, cx);
                f.tab_stop = true;
                f.spellcheck = false;
                f.set_text(text, cx);
                f
            })
        };
        let host = make(&server.host, "smtp.example.com", window, cx);
        let port = make(&server.port.to_string(), "465", window, cx);
        port.update(cx, |f, _| f.max_len = Some(5));
        let events = [&host, &port]
            .map(|field| {
                cx.subscribe_in(field, window, |app, _, event: &FieldEvent, window, cx| match event {
                    FieldEvent::Submitted => app.submit_servers_form(window, cx),
                    FieldEvent::Changed | FieldEvent::Pasted => {
                        if let Some(form) = app.servers_form_mut() {
                            form.error = None;
                        }
                        cx.notify();
                    }
                    FieldEvent::Blurred => cx.notify(),
                })
            })
            .into();
        let sending = account.sets_servers() && (enable || account.outgoing.is_some());
        if enable {
            window.focus(&host.focus_handle(cx), cx);
            host.update(cx, |f, cx| f.select_all(cx));
        }
        let page = &mut self.mail.accounts_page;
        page.servers =
            Some(ServerForm { account: account.id, sending, host, port, tls: server.tls, saving: false, error: None, closing: false, back_to, _events: events });
        let mut reveal = Reveal::new(false);
        reveal.set(true);
        page.servers_reveal = Some(reveal);
        self.show_servers_form(cx);
        cx.notify();
    }

    /// Once the panel is open, the page scrolls as little as it takes to show it.
    fn show_servers_form(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REVEAL * 2).await;
            let _ = this.update(cx, |app, cx| {
                let Some(form) = app.mail.accounts_page.servers.as_ref().filter(|f| !f.closing) else { return };
                let drawn = if form.sending {
                    form.host.read(cx).drawn_bounds()
                } else {
                    app.settings.select_bounds.borrow().get(NETWORK_SELECT).copied()
                };
                if let Some(host) = drawn {
                    let size = gpui::size(host.size.width, host.size.height + px(BELOW_HOST));
                    app.scroll_settings_to(Bounds::<Pixels>::new(host.origin, size));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn close_servers_form(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.servers_form_mut() else { return };
        form.closing = true;
        let host = form.host.clone();
        if let Some(reveal) = self.mail.accounts_page.servers_reveal.as_mut() {
            reveal.set(false);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REVEAL).await;
            let _ = this.update(cx, |app, cx| {
                let page = &mut app.mail.accounts_page;
                if page.servers.as_ref().is_some_and(|f| f.closing && f.host == host) {
                    page.servers = None;
                    page.servers_reveal = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// 去开启发信 in the compose window `from`: Settings › 账号 with the sender's 收发服务器
    /// open and sending already on.
    pub(crate) fn enable_sending(&mut self, account: &str, from: AnyWindowHandle, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some("accounts"), window, cx);
        self.open_servers_form(account, true, Some(from), window, cx);
    }

    /// 用这个邮箱发信 switched.
    pub(crate) fn set_servers_sending(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(form) = self.servers_form_mut().filter(|f| !f.saving) else { return };
        form.sending = on;
        form.error = None;
        if on {
            self.show_servers_form(cx);
        }
        cx.notify();
    }

    /// The way the mailbox `id` is reached when it isn't the one in 通用, else empty.
    pub(crate) fn account_network(&self, id: &str) -> &str {
        self.settings.values.account_network.get(id).map_or("", String::as_str)
    }

    /// The mailbox added just now, or removed, may have had a choice of its own.
    pub(crate) fn read_account_networks(&mut self) {
        if let Some(Ok(saved)) = self.mailbox.core.as_ref().map(|core| core.settings()) {
            self.settings.values.account_network = saved.account_network;
        }
    }

    /// 网络连接 chosen for the mailbox whose panel is open.
    pub(crate) fn choose_account_network(&mut self, network: String, cx: &mut Context<Self>) {
        let Some(id) = self.servers_form_mut().map(|f| f.account.clone()) else { return };
        self.settings.proxy.system = waftmail_core::system_proxy();
        if self.account_network(&id) == network {
            return cx.notify();
        }
        self.change_setting(Change::AccountNetwork(id.clone(), network.clone()), cx);
        // It could not be saved, which was said.
        if self.account_network(&id) != network {
            return;
        }
        // What was refused may have been for the way it went.
        if let Some(form) = self.servers_form_mut() {
            form.error = None;
        }
        let lang = self.lang;
        let account = self.mail.details.iter().find(|a| a.id == id);
        let (email, signed_in) = account.map(|a| (a.email.clone(), !a.needs_reauth)).unwrap_or_default();
        let label = NETWORKS.iter().find(|(value, _)| *value == network).map_or("", |(_, label)| *label);
        self.toast(ToastKind::Success, lang.tf("{0} 的网络连接已改为“{1}”", &[&email, &lang.t(label)]), None, cx);
        if signed_in {
            if let Some(core) = self.mail_running() {
                let task = core.sync_account(Some(&id));
                cx.background_spawn(async move {
                    let _ = task.await;
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// What 网络连接's choice means for the mailbox, and the computer's proxy when it is that.
    pub(crate) fn network_note(&self, network: &str) -> String {
        let lang = self.lang;
        let system = || match &self.settings.proxy.system {
            SystemProxy::Address(address) => lang.tf("当前系统代理：{0}", &[address]),
            SystemProxy::None => lang.t("这台电脑没有设置系统代理"),
            SystemProxy::Script => lang.t("系统代理使用的是自动配置脚本（PAC）"),
        };
        match network {
            "direct" => lang.t("始终不走代理。适合连着公司 VPN 或在内网才能访问的邮箱"),
            "system" => format!("{}\n{}", lang.t("始终使用这台电脑的系统代理。适合要开代理才能连上的邮箱"), system()),
            _ => {
                let general = match self.settings.values.network_proxy.mode.as_str() {
                    "manual" => "手动设置",
                    "system" => "跟随系统代理",
                    _ => "直接连接",
                };
                lang.tf("使用“通用”里的网络代理设置，现在是：{0}", &[&lang.t(general)])
            }
        }
    }

    /// SMTP 加密 chosen; the port follows when it was the other encryption's usual one.
    pub(super) fn choose_servers_tls(&mut self, tls: String, cx: &mut Context<Self>) {
        let Some(form) = self.servers_form_mut().filter(|f| !f.saving) else { return };
        let port = form.port.clone();
        form.error = None;
        form.tls = tls.clone();
        if let Some(usual) = port_for(&tls, port.read(cx).text()) {
            port.update(cx, |f, cx| f.set_text(usual, cx));
        }
        cx.notify();
    }

    /// 验证并保存 (保存 when sending is turned off).
    pub(crate) fn submit_servers_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.mail.accounts_page.servers.as_ref().filter(|f| !f.closing) else { return };
        let Some(account) = self.mail.details.iter().find(|a| a.id == form.account).cloned() else { return };
        if !form.ready(&account, cx) {
            return;
        }
        let outgoing = form.outgoing(cx);
        let Some(core) = self.mail_running() else {
            return self.run_menu_action(MenuAction::Pending("update-account-servers (sample mailbox)"), window, cx);
        };
        if let Some(form) = self.servers_form_mut() {
            form.saving = true;
            form.error = None;
        }
        cx.notify();
        let task = core.update_account_outgoing(&account.id, outgoing);
        cx.spawn_in(window, async move |this, cx| {
            let saved = task.await.map_err(|e| e.message().to_owned());
            let _ = this.update_in(cx, |app, _, cx| app.servers_saved(&account, saved, cx));
        })
        .detach();
    }

    fn servers_saved(&mut self, before: &AccountDetails, saved: Result<Account, String>, cx: &mut Context<Self>) {
        let lang = self.lang;
        let open = self.mail.accounts_page.servers.as_ref().is_some_and(|f| f.account == before.id && !f.closing);
        match saved {
            Ok(account) => {
                let now = details_of(account);
                let text = match (&before.outgoing, &now.outgoing) {
                    (None, Some(_)) => "已开启 {0} 的发信",
                    (_, None) => "{0} 已改为仅收信",
                    _ => "已更新 {0} 的发信服务器",
                };
                self.toast(ToastKind::Success, lang.tf(text, &[&before.email]), None, cx);
                let sends = now.outgoing.is_some();
                if let Some(details) = self.mail.details.iter_mut().find(|a| a.id == before.id) {
                    *details = now;
                }
                self.refresh_compose_accounts(cx);
                if open {
                    let back_to = self.servers_form_mut().and_then(|f| f.back_to.take());
                    self.close_servers_form(cx);
                    // Back to the draft that asked for it, now that it can be sent.
                    if let Some(compose) = back_to.filter(|_| sends) {
                        cx.defer(move |cx| {
                            let _ = compose.update(cx, |_, window, _| window.activate_window());
                        });
                    }
                }
            }
            Err(message) => {
                let text = lang.diagnostic(&message);
                match self.servers_form_mut().filter(|f| f.account == before.id) {
                    Some(form) => {
                        form.saving = false;
                        form.error = Some(text);
                    }
                    // Settings was closed meanwhile.
                    None => self.toast(ToastKind::Error, text, None, cx),
                }
            }
        }
        cx.notify();
    }

    /// 开启发信 beside a mailbox's 仅收信.
    pub(super) fn enable_sending_link(&self, account: &AccountDetails, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.mail.accounts_page.servers.as_ref().is_some_and(|f| f.account == account.id && !f.closing);
        if !account.sets_servers() || account.outgoing.is_some() || open {
            return None;
        }
        let id = account.id.clone();
        Some(
            text_link(self.theme(), SharedString::from(format!("enable-sending-{id}")), self.lang.t("开启发信"))
                .relative()
                .text_size(px(11.))
                .line_height(px(16.5))
                .children(probe(format!("enable-sending-{id}")))
                .on_click(cx.listener(move |app, _, window, cx| app.open_servers_form(&id, true, None, window, cx)))
                .into_any_element(),
        )
    }

    /// The panel under the mailbox's row. `measuring`: laid out for its height only.
    pub(super) fn servers_form(&self, account: &AccountDetails, measuring: bool, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let page = &self.mail.accounts_page;
        let form = page.servers.as_ref().filter(|f| f.account == account.id)?;
        let reveal = page.servers_reveal.as_ref()?;
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let label = |text: String| div().text_size(px(11.)).line_height(px(16.5)).text_color(t.ink_3).child(text);
        let boxed = |field: &Entity<Field>, invalid: bool, cx: &mut Context<Self>| {
            let focused = field.read(cx).is_focused(window);
            div()
                .w_full()
                .h(px(28.))
                .rounded(px(8.))
                .border_1()
                .border_color(if invalid { t.red } else if focused { t.accent } else { t.border })
                .bg(p.bg)
                .px(px(10.))
                .flex()
                .items_center()
                .when(form.saving, |d| d.opacity(0.6))
                .when(!measuring, |d| d.child(div().w_full().child(field.clone())))
        };
        let small = |text: String, color| div().text_size(px(11.)).line_height(px(16.5)).text_color(color).child(text);
        let description = if form.sending {
            "通过下面的 SMTP 服务器发信，使用这个邮箱已保存的密码登录。"
        } else {
            "这个邮箱只收信，不能用来发邮件。已收到的邮件和草稿都会保留。"
        };
        // The settings' own switch row, without the card's side padding.
        let switch = div().relative().mx(px(-16.)).my(px(-12.)).child(self.toggle_row(
            "server-sending",
            "用这个邮箱发信",
            Some(description),
            form.sending,
            |app, on, cx| app.set_servers_sending(on, cx),
            cx,
        ));
        let port = form.port.read(cx).text().to_owned();
        let invalid_port = !port.trim().is_empty() && !valid_port(&port);
        let fields = form.sending.then(|| {
            let choices = vec![("tls".to_owned(), "SSL / TLS".to_owned()), ("starttls".to_owned(), "STARTTLS".to_owned())];
            let security = self.select_box(super::servers::TLS_SELECT, choices, &form.tls, window, cx);
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div().relative().flex_1().min_w_0().flex().flex_col().gap(px(4.)).child(label(lang.t("SMTP 主机"))).child(boxed(&form.host, false, cx)).children(probe("server-smtp-host")),
                        )
                        .child(div().w(px(76.)).flex_none().flex().flex_col().gap(px(4.)).child(label(lang.t("SMTP 端口"))).child(boxed(&form.port, invalid_port, cx)))
                        .child(div().flex_none().flex().flex_col().gap(px(4.)).child(label(lang.t("SMTP 加密"))).child(security)),
                )
                .when(invalid_port, |d| d.child(small(lang.t("请输入 1 到 65535 之间的整数。"), t.red)))
        });
        let ready = form.ready(account, cx);
        let saving = form.saving;
        let choices = NETWORKS.map(|(value, label)| (value.to_owned(), lang.t(label))).into();
        let network = self.account_network(&account.id);
        let network = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(16.))
            .child(super::view::row_text(t, lang.t("网络连接"), Some(self.network_note(network))).flex_1())
            .child(self.select_box(NETWORK_SELECT, choices, network, window, cx));
        let own_servers = account.sets_servers();
        let submit = if form.sending {
            if saving { "验证中…" } else { "验证并保存" }
        } else if saving {
            "保存中…"
        } else {
            "保存"
        };
        let leading = saving.then(|| spinner("servers-spin", 14., gpui::white().into()));
        let content: Div = div()
            .pt(px(10.))
            .border_t_1()
            .border_color(t.border_subtle)
            .flex()
            .flex_col()
            .gap(px(10.))
            // Used as it is chosen; what is under the line waits for 验证并保存.
            .child(network)
            .when(own_servers, |d| {
                d.child(div().h(px(0.5)).bg(t.border)).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .child(super::view::row_text(t, lang.t("收信服务器"), None).flex_none())
                        .child(div().min_w_0().truncate().text_size(px(12.)).line_height(px(18.)).text_color(t.ink_3).child(account.incoming_server.clone())),
                )
            })
            .when(own_servers, |d| d.child(switch))
            .children(fields)
            .children(form.error.clone().map(|e| small(e, t.red).break_words()))
            .when(own_servers, |d| d.child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(6.))
                    .child(
                        press_button(t, "servers-cancel", lang.t("取消"), None, Variant::Ghost, Size::Sm, false, None, saving)
                            .when(!saving, |d| d.on_click(cx.listener(|app, _, _, cx| app.close_servers_form(cx)))),
                    )
                    .child(
                        press_button(t, "servers-save", lang.t(submit), leading, Variant::Primary, Size::Sm, false, None, !ready)
                            .relative()
                            .children(probe("servers-save"))
                            .when(ready, |d| d.on_click(cx.listener(|app, _, window, cx| app.submit_servers_form(window, cx)))),
                    ),
            ));
        let content = content.into_any_element();
        if measuring {
            return reveal.shown.then_some(content);
        }
        reveal.render(&format!("servers-form-{}", account.id), content, REVEAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sending_starts_from_the_providers_server_or_the_name_beside_the_incoming_one() {
        let presets = waftmail_core::Core::provider_presets();
        let host = |incoming: &str| {
            let server = suggested_outgoing(incoming, &presets);
            (server.host, server.port, server.tls)
        };
        // A provider's own mailbox, or its server typed into 自定义邮箱.
        for preset in presets.iter().filter(|p| !p.imap_host.is_empty() && !p.smtp_host.is_empty()) {
            let first = presets.iter().find(|p| p.imap_host == preset.imap_host).unwrap();
            assert_eq!(host(&preset.imap_host.to_uppercase()), (first.smtp_host.clone(), first.smtp_port, first.smtp_tls.clone()));
        }
        let usual = |host: &str| (host.to_owned(), 465, "tls".to_owned());
        assert_eq!(host("imap.corp.example.test"), usual("smtp.corp.example.test"));
        assert_eq!(host("POP3.example.test"), usual("smtp.example.test"));
        assert_eq!(host("pop.example.test"), usual("smtp.example.test"));
        assert_eq!(host("mail.example.test"), usual("mail.example.test"));
        assert_eq!(host("192.0.2.7"), usual("192.0.2.7"));
        assert_eq!(host(""), usual(""));
    }

    #[test]
    fn the_port_follows_the_encryption_only_from_the_usual_ones() {
        assert_eq!(port_for("starttls", " 465 "), Some("587"));
        assert_eq!(port_for("tls", "587"), Some("465"));
        assert_eq!(port_for("tls", "465"), None);
        assert_eq!(port_for("starttls", "2525"), None);
        assert_eq!(port_for("tls", ""), None);
    }
}
