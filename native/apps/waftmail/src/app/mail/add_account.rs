//! 添加邮箱账号 (`AddAccountModal.tsx`): the providers to choose from, then the form for one.
//!
//! - The gallery: Gmail and Outlook first, the other presets as tiles, then 自定义邮箱.
//! - A password provider's form: the address (a provider with its own domains takes just the
//!   name, its domain chosen from a menu), the password or authorization code (the eye shows
//!   it), the servers (filled from the preset; 自定义邮箱 finds them with 探测, or when the
//!   address field is left), IMAP or POP3, 测试收发连接 and 添加邮箱. Nothing is saved until
//!   both servers accept the password (`add_password_account`); the mailbox then syncs in the
//!   background and appears in the window.
//! - Outlook: 继续使用 Microsoft 登录 in the default browser (`start_oauth_account`), when this
//!   build has a Microsoft client id; otherwise the app's 当前版本未启用 Microsoft 登录。.
//! - Gmail: Google sign-in when configured, or an app password with Google's guide.
//!
//! Opened from the sidebar's account menu and footer, the palette's 添加新邮箱账号, Settings ›
//! 账号, and once as the window opens on a data directory without a mailbox.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    canvas, deferred, div, prelude::*, px, Animation, AnimationExt, AnyElement, Bounds, Context, Div, ElementId, Entity,
    FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Rgba, ScrollHandle, SharedString,
    Subscription, Window,
};
use waftmail_core::models::{
    AddPasswordAccountRequest, AutoconfigResult, Pop3Config, Pop3Security, ProviderKind, ProviderPreset, ServerConfig,
};

use super::controls::{ease_apple, field_style, icon_button, press_button, spinner, Reveal, Size, Variant};
use super::probe::probe;
use super::provider_id;
use crate::app::settings::servers::NETWORKS;
use crate::app::toast::ToastKind;
use crate::app::{MenuAction, WaftApp};
use crate::compose::input::{InputEvent, TextInput};
use crate::theme::{shadows, Shadow, Theme};
use crate::widgets::icon;

/// `SHORT_LABELS`: the gallery's names (and the featured cards' second line).
fn short_label(id: &str) -> Option<(&'static str, Option<&'static str>)> {
    Some(match id {
        "gmail" => ("Gmail", Some("应用专用密码")),
        "outlook" => ("Outlook", Some("Microsoft 365")),
        "icloud" => ("iCloud", None),
        "qq" => ("QQ 邮箱", None),
        "netease163" => ("网易 163", None),
        "netease126" => ("网易 126", None),
        "fastmail" => ("Fastmail", None),
        "yahoo" => ("Yahoo", None),
        "zoho" => ("Zoho", None),
        "exmailQq" => ("腾讯企业邮", None),
        "aliyunQiye" => ("阿里企业邮", None),
        "feishu" => ("飞书邮箱", None),
        _ => return None,
    })
}

/// `PROVIDER_HELP_URLS`: where a provider's app password or authorization code is made.
pub(crate) fn provider_help_url(provider: &str) -> Option<&'static str> {
    Some(match provider {
        "icloud" => "https://account.apple.com/account/manage",
        "qq" => "https://wx.mail.qq.com/account",
        "netease163" => "https://mail.163.com",
        "netease126" => "https://mail.126.com",
        "fastmail" => "https://app.fastmail.com/settings/security/integrations",
        "yahoo" => "https://login.yahoo.com/account/security",
        "zoho" => "https://www.zoho.com/mail/help/imap-access.html",
        "exmailQq" => "https://exmail.qq.com",
        _ => return None,
    })
}

/// `PROVIDER_DOMAINS`: the domains a personal-mail provider hands out, the usual one first.
pub(crate) fn provider_domains(provider: &str) -> Option<&'static [&'static str]> {
    Some(match provider {
        "qq" => &["qq.com", "foxmail.com", "vip.qq.com"],
        "netease163" => &["163.com"],
        "netease126" => &["126.com", "yeah.net"],
        "icloud" => &["icloud.com", "me.com", "mac.com"],
        "gmail" => &["gmail.com", "googlemail.com"],
        "yahoo" => &["yahoo.com", "ymail.com", "rocketmail.com"],
        _ => return None,
    })
}

/// `addressParts`: a whole address split at one of the provider's own domains.
pub(crate) fn address_parts(address: &str, domains: Option<&[&str]>) -> Option<(String, String)> {
    let domains = domains.filter(|d| !d.is_empty())?;
    let at = address.rfind('@')?;
    let local = address[..at].trim();
    let domain = address[at + 1..].trim().to_lowercase();
    if local.is_empty() || local.contains('@') || !domains.contains(&domain.as_str()) {
        return None;
    }
    Some((local.to_owned(), domain))
}

/// `joinAddress`: the address from the name typed before a fixed domain.
pub(crate) fn join_address(local: &str, domain: &str) -> String {
    let name = local.trim();
    if name.is_empty() { String::new() } else { format!("{name}@{domain}") }
}

/// `mailDomain`: an address's domain, lower-case, when it has a dot.
pub(crate) fn mail_domain(email: &str) -> Option<String> {
    let at = email.rfind('@')?;
    let domain = email[at + 1..].trim().to_lowercase();
    let domain = domain.strip_suffix('.').unwrap_or(&domain).to_owned();
    domain.contains('.').then_some(domain)
}

/// `/^[^\s@<>]+@[^\s@<>]+$/`.
pub(crate) fn valid_email(email: &str) -> bool {
    let bad = |c: char| c.is_whitespace() || c == '@' || c == '<' || c == '>';
    match email.split_once('@') {
        Some((local, domain)) => !local.is_empty() && !domain.is_empty() && !local.chars().any(bad) && !domain.chars().any(bad),
        None => false,
    }
}

/// `validPort`: a whole number from 1 to 65535.
pub(crate) fn valid_port(value: &str) -> bool {
    // `Number("")` is 0 and `Number(" 993 ")` is 993, as the field reads it.
    let trimmed = value.trim();
    !trimmed.is_empty() && trimmed.parse::<f64>().is_ok_and(|n| n.fract() == 0. && (1. ..=65535.).contains(&n))
}

/// `passwordServerConfig` with 仅收信 ticked: `receiveOnly`, and no outgoing server (the
/// desktop's `valid_outgoing_server` takes nothing else for such a mailbox).
fn receiving_only(on: bool, config: ServerConfig) -> ServerConfig {
    if !on {
        return config;
    }
    ServerConfig { receive_only: true, smtp_host: String::new(), smtp_port: 0, smtp_tls: String::new(), ..config }
}

fn port_number(value: &str) -> u16 {
    value.trim().parse::<f64>().ok().filter(|n| n.fract() == 0. && (0. ..=65535.).contains(n)).map_or(0, |n| n as u16)
}

/// The fields of the form.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub(crate) enum Field {
    Email,
    Password,
    ImapHost,
    ImapPort,
    Pop3Host,
    Pop3Port,
    SmtpHost,
    SmtpPort,
    /// 登录用户名: what signs in when the servers don't take the address (自定义邮箱 only).
    LoginName,
}

/// A `<select>`'s list (the system pop-up menu), or the address domain menu.
struct Popup {
    id: &'static str,
    choices: Vec<(String, String)>,
    current: String,
    highlighted: usize,
    anchor: Bounds<Pixels>,
    /// The address domain menu (Radix's dropdown) rather than a select's list.
    menu: bool,
}

/// A detection notice's colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tone {
    Success,
    Warning,
    Neutral,
}

pub(crate) struct AddAccount {
    preset: Option<ProviderPreset>,
    /// Each step shown counts, for its entrance; and the way it moved (1 forward, -1 back).
    step: u64,
    step_dir: f32,
    /// The whole address (`email`); with a fixed domain, the field shows the name only.
    email: String,
    fixed_domain: Option<String>,
    local_part: String,
    email_touched: bool,
    show_password: bool,
    gmail_app_password: bool,
    zoho_server: String,
    imap_tls: bool,
    /// `incomingProtocol`: POP3 rather than IMAP (自定义邮箱 only).
    pop3: bool,
    pop3_security: Pop3Security,
    smtp_tls: String,
    needs_imap_id: bool,
    /// 仅收信，不配置 SMTP (`receiveOnly`): the mailbox is added without an outgoing server.
    receive_only: bool,
    /// 网络连接 (`settings::servers::NETWORKS`): how its servers are reached, from the first
    /// connection on; empty for as 网络代理 says.
    network: String,
    advanced: Reveal,
    color: String,
    testing: bool,
    submitting: bool,
    detecting: bool,
    detection_request: u64,
    detection: Option<(String, AutoconfigResult)>,
    test_result: Option<(bool, String)>,
    test_reveal: Reveal,
    inputs: Vec<(Field, Entity<TextInput>)>,
    focused: Option<Field>,
    /// A screenshot: the steps shown without their entrance.
    still: bool,
    /// The close button has the focus, as Radix's dialog gives it on opening (its first
    /// tabbable element), until a field takes it or the pointer goes down.
    close_focused: bool,
    /// Its tooltip, 关闭添加邮箱, which Radix opens as the button takes that focus; the
    /// pointer going down anywhere or Escape closes it (Escape then goes no further).
    close_tip: bool,
    popup: Option<Popup>,
    scroll: ScrollHandle,
    focus: FocusHandle,
    webdav_focus: FocusHandle,
    google_method_focus: FocusHandle,
    imap_method_focus: FocusHandle,
    google_sign_in_focus: FocusHandle,
    bounds: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    _events: Vec<Subscription>,
}

/// `--waftmail-modal-bg`.
fn modal_bg(t: &Theme) -> Rgba {
    if t.dark { gpui::rgb(0x181a1f) } else { gpui::rgb(0xf8f9fb) }
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

/// `--waftmail-card-raised` and its hover.
fn card_raised(t: &Theme) -> (Rgba, Rgba) {
    if t.dark { (rgba(255, 255, 255, 0.048), rgba(255, 255, 255, 0.088)) } else { (rgba(255, 255, 255, 1.), rgba(252, 252, 253, 1.)) }
}

/// `--waftmail-card-raised-shadow`.
fn card_raised_shadow(t: &Theme) -> [Shadow; 2] {
    if t.dark {
        [Shadow(0., 1., 0., 0., rgba(255, 255, 255, 0.075), true), Shadow(0., 1., 2., 0., rgba(0, 0, 0, 0.24), false)]
    } else {
        [Shadow(0., 1., 2., 0., rgba(15, 18, 28, 0.045), false), Shadow(0., 0., 0., 0.5, rgba(15, 18, 28, 0.075), false)]
    }
}

/// `ProviderIcon`: the provider's artwork, or for the custom mailbox the Mail glyph in ink-2.
pub(crate) fn provider_icon(provider: &str, size: f32, t: &Theme) -> AnyElement {
    if provider == "customImap" {
        return div().size(px(size)).flex_none().child(icon("mail-w1_75", size, t.ink_2)).into_any_element();
    }
    crate::compose::mailbox_icon(provider, "", "", size, t)
}

/// `syncRangeOptions`: the ranges offered, a saved one not offered kept as a choice.
pub(crate) fn sync_range_choices(saved: Option<u32>) -> Vec<(String, String)> {
    let mut days: Vec<u32> = vec![30, 90, 365];
    if let Some(saved) = saved.filter(|d| *d > 0 && !days.contains(d)) {
        days.push(saved);
    }
    days.sort_unstable();
    let mut choices: Vec<(String, String)> = days
        .into_iter()
        .map(|d| {
            let label = match d {
                30 => "最近 30 天".to_owned(),
                90 => "最近 3 个月".to_owned(),
                365 => "最近 1 年".to_owned(),
                other => format!("最近 {{0}} 天\u{0}{other}"),
            };
            (d.to_string(), label)
        })
        .collect();
    choices.push(("all".into(), "全部邮件".into()));
    choices
}

/// A sync range choice's label in the interface language.
pub(crate) fn sync_range_label(lang: crate::i18n::Lang, label: &str) -> String {
    match label.split_once('\u{0}') {
        Some((source, days)) => lang.tf(source, &[days]),
        None => lang.t(label),
    }
}

/// `syncRangeValue`.
pub(crate) fn sync_range_value(days: Option<u32>) -> String {
    days.filter(|d| *d > 0).map_or_else(|| "all".to_owned(), |d| d.to_string())
}

/// `syncRangeDays`.
pub(crate) fn sync_range_days(value: &str) -> Option<u32> {
    value.parse::<u32>().ok().filter(|d| *d > 0)
}

// Outlook only supports the browser. A configured Gmail preset also offers IMAP
// as an explicit alternative, and unconfigured builds go straight to IMAP.
fn uses_browser(preset: &ProviderPreset, gmail_app_password: bool) -> bool {
    preset.id == ProviderKind::Outlook
        || (preset.id == ProviderKind::Gmail && preset.oauth_configured && !gmail_app_password)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GmailFocus {
    Google,
    Imap,
    SignIn,
    Email,
    Password,
}

fn gmail_tab(current: Option<GmailFocus>, app_password: bool, back: bool) -> GmailFocus {
    use GmailFocus::*;
    let order: &[GmailFocus] = if app_password { &[Google, Imap, Email, Password] } else { &[Google, Imap, SignIn] };
    let index = order.iter().position(|item| Some(*item) == current);
    if back {
        order[(index.unwrap_or(0) + order.len() - 1) % order.len()]
    } else {
        order[index.map_or(0, |i| (i + 1) % order.len())]
    }
}

impl AddAccount {
    fn gmail_methods(&self) -> bool {
        self.preset.as_ref().is_some_and(|p| p.id == ProviderKind::Gmail && p.oauth_configured)
    }

    fn focus_gmail(&self, next: GmailFocus, window: &mut Window, cx: &mut Context<WaftApp>) {
        match next {
            GmailFocus::Google => window.focus(&self.google_method_focus, cx),
            GmailFocus::Imap => window.focus(&self.imap_method_focus, cx),
            GmailFocus::SignIn => window.focus(&self.google_sign_in_focus, cx),
            GmailFocus::Email | GmailFocus::Password => {
                let input = self.input(if next == GmailFocus::Email { Field::Email } else { Field::Password });
                window.focus(&input.read(cx).focus_handle(cx), cx);
                input.update(cx, |input, cx| input.select_all(cx));
            }
        }
        cx.notify();
    }

    fn browser_form(&self) -> bool {
        self.preset.as_ref().is_some_and(|p| uses_browser(p, self.gmail_app_password))
    }

    fn sign_in_provider(&self) -> Option<ProviderKind> {
        let preset = self.preset.as_ref()?;
        (self.browser_form() && preset.oauth_configured && !self.submitting && !self.testing)
            .then(|| preset.id.clone())
    }

    fn input(&self, field: Field) -> &Entity<TextInput> {
        &self.inputs.iter().find(|(f, _)| *f == field).expect("every field has an input").1
    }

    fn text(&self, field: Field, cx: &gpui::App) -> String {
        self.input(field).read(cx).text().to_owned()
    }

    fn preset_id(&self) -> String {
        self.preset.as_ref().map(|p| provider_id(&p.id)).unwrap_or_default()
    }

    fn is(&self, id: &str) -> bool {
        self.preset_id() == id
    }

    fn is_pop3(&self) -> bool {
        self.is("customImap") && self.pop3
    }

    fn incoming_host(&self, cx: &gpui::App) -> String {
        self.text(if self.is_pop3() { Field::Pop3Host } else { Field::ImapHost }, cx)
    }

    fn incoming_port(&self, cx: &gpui::App) -> String {
        self.text(if self.is_pop3() { Field::Pop3Port } else { Field::ImapPort }, cx)
    }

    /// `connectionPassword`: Gmail's app password without its spaces, others trimmed.
    fn connection_password(&self, cx: &gpui::App) -> String {
        let password = self.text(Field::Password, cx);
        if self.is("gmail") { password.chars().filter(|c| !c.is_whitespace()).collect() } else { password.trim().to_owned() }
    }

    /// `passwordServerConfig`: Gmail's preset servers, or what the fields hold.
    fn server_config(&self, cx: &gpui::App) -> ServerConfig {
        if let Some(p) = self.preset.as_ref().filter(|_| self.is("gmail")) {
            return receiving_only(self.receive_only, ServerConfig {
                imap_host: p.imap_host.clone(),
                imap_port: p.imap_port,
                imap_tls: p.imap_tls,
                pop3: None,
                receive_only: false,
                smtp_host: p.smtp_host.clone(),
                smtp_port: p.smtp_port,
                smtp_tls: p.smtp_tls.clone(),
                needs_imap_id: p.needs_imap_id,
                oauth_client_id: None,
                login_name: None,
            });
        }
        receiving_only(self.receive_only, ServerConfig {
            imap_host: self.text(Field::ImapHost, cx).trim().to_owned(),
            imap_port: port_number(&self.text(Field::ImapPort, cx)),
            imap_tls: self.imap_tls,
            pop3: self.is_pop3().then(|| Pop3Config {
                host: self.text(Field::Pop3Host, cx).trim().to_owned(),
                port: port_number(&self.text(Field::Pop3Port, cx)),
                security: self.pop3_security,
            }),
            receive_only: false,
            smtp_host: self.text(Field::SmtpHost, cx).trim().to_owned(),
            smtp_port: port_number(&self.text(Field::SmtpPort, cx)),
            smtp_tls: self.smtp_tls.clone(),
            needs_imap_id: self.needs_imap_id,
            oauth_client_id: None,
            login_name: self.login_name(cx),
        })
    }

    /// 登录用户名 as it is saved: only 自定义邮箱 has the field, and a name that is empty or
    /// the address itself is no name (`ServerConfig::set_login_name`).
    fn login_name(&self, cx: &gpui::App) -> Option<String> {
        if !self.is("customImap") {
            return None;
        }
        let mut config = ServerConfig::default();
        config.set_login_name(&self.text(Field::LoginName, cx), &self.email);
        config.login_name
    }

    fn valid_email(&self) -> bool {
        valid_email(self.email.trim())
    }

    fn ports_valid(&self, cx: &gpui::App) -> bool {
        self.is("gmail") || (valid_port(&self.incoming_port(cx)) && (self.receive_only || valid_port(&self.text(Field::SmtpPort, cx))))
    }

    /// `canAddPassword`.
    fn can_add_password(&self, cx: &gpui::App) -> bool {
        if self.preset.is_none() || self.browser_form() {
            return false;
        }
        let config = self.server_config(cx);
        let incoming = config.pop3.as_ref().map_or(config.imap_host.as_str(), |p| p.host.as_str());
        !self.submitting
            && !self.testing
            && !self.detecting
            && self.valid_email()
            && self.ports_valid(cx)
            && !self.connection_password(cx).is_empty()
            && !incoming.is_empty()
            && (self.receive_only || !config.smtp_host.is_empty())
    }

    /// `detected`: the detection, while the fields still hold what it filled in.
    fn detected(&self, cx: &gpui::App) -> Option<&AutoconfigResult> {
        let (email, result) = self.detection.as_ref()?;
        let incoming = if self.is_pop3() {
            result.pop3_host.as_deref() == Some(self.text(Field::Pop3Host, cx).as_str())
                && result.pop3_port == Some(port_number(&self.text(Field::Pop3Port, cx)))
                && valid_port(&self.text(Field::Pop3Port, cx))
        } else {
            result.imap_host == self.text(Field::ImapHost, cx) && result.imap_port == port_number(&self.text(Field::ImapPort, cx))
        };
        (email == self.email.trim()
            && incoming
            && result.smtp_host == self.text(Field::SmtpHost, cx)
            && result.smtp_port == port_number(&self.text(Field::SmtpPort, cx)))
        .then_some(result)
    }

    /// `detectionNotice`: what the detection found, in its tone.
    fn detection_notice(&self, lang: crate::i18n::Lang, cx: &gpui::App) -> Option<(Tone, String)> {
        let detected = self.detected(cx)?;
        let domain = self.detection.as_ref().and_then(|(e, _)| mail_domain(e)).unwrap_or_default();
        let imap = format!("{}:{}", detected.imap_host, detected.imap_port);
        let smtp = format!("{}:{}", detected.smtp_host, detected.smtp_port);
        Some(match (detected.unsupported.as_deref(), detected.tls_problem.as_deref()) {
            (Some("proton"), _) => (
                Tone::Warning,
                lang.tf("{0} 的邮箱由 Proton Mail 托管，它不直接提供 IMAP。请先安装 Proton Mail Bridge，再填写 Bridge 给出的地址和密码。", &[&domain]),
            ),
            (Some("tuta"), _) => (Tone::Warning, lang.tf("{0} 的邮箱由 Tuta 托管，Tuta 不支持 IMAP，暂时无法在 Waft 中添加。", &[&domain])),
            (_, Some("certificate")) => (
                Tone::Warning,
                lang.tf("{0} 回应了 IMAP，但它的证书无法验证（可能是自签名或已过期），Waft 无法安全连接。请联系邮箱管理员更换证书。", &[&imap]),
            ),
            (_, Some("outdated")) => (
                Tone::Warning,
                lang.tf("{0} 回应了 IMAP，但只支持过时的加密方式，Waft 无法安全连接。请联系邮箱管理员升级服务器的 TLS 设置。", &[&imap]),
            ),
            _ if detected.pop3_only && detected.pop3_host.is_some() && detected.pop3_port.is_some() => (
                Tone::Neutral,
                lang.tf(
                    "检测到 POP3 收信服务器（{0}）",
                    &[&format!("{}:{}", detected.pop3_host.clone().unwrap_or_default(), detected.pop3_port.unwrap_or_default())],
                ),
            ),
            _ if self.receive_only && detected.imap_verified => (Tone::Success, lang.tf("已确认收信服务器 {0}", &[&imap])),
            _ if detected.imap_verified && detected.smtp_verified => (
                Tone::Success,
                if detected.source == "hint" {
                    lang.tf("根据域名的 DNS 记录推断，并已确认能连上：收信 {0}，发信 {1}", &[&imap, &smtp])
                } else {
                    lang.tf("已确认能连上：收信 {0}，发信 {1}", &[&imap, &smtp])
                },
            ),
            _ if detected.imap_verified => {
                (Tone::Warning, lang.tf("已确认收信 {0}；发信服务器 {1} 没有连上，请向邮箱管理员核对", &[&imap, &smtp]))
            }
            _ if detected.source == "builtin" => (Tone::Success, lang.tf("已填入 {0} 的服务器设置", &[&domain])),
            _ if detected.found => {
                (Tone::Neutral, lang.tf("已找到 {0} 公布的服务器设置，但暂时连不上，请检查网络后测试连接", &[&domain]))
            }
            _ => (Tone::Neutral, lang.t("没有找到能连上的服务器，已填入常见地址，请向邮箱管理员确认")),
        })
    }

    /// 服务器高级设置's button: the servers as filled in (only the incoming one for 仅收信).
    fn advanced_summary(&self, lang: crate::i18n::Lang, cx: &gpui::App) -> String {
        let pop3 = self.is_pop3();
        let unfilled = lang.t("未填");
        let incoming_host = self.incoming_host(cx);
        let incoming_host = if incoming_host.is_empty() { unfilled.clone() } else { incoming_host };
        let incoming_port = self.incoming_port(cx);
        if self.receive_only {
            return lang.tf("服务器高级设置（{0} {1}:{2}）", &[if pop3 { "POP3" } else { "IMAP" }, &incoming_host, &incoming_port]);
        }
        let smtp_host = self.text(Field::SmtpHost, cx);
        lang.tf(
            if pop3 { "服务器高级设置（POP3 {0}:{1} · SMTP {2}:{3}）" } else { "服务器高级设置（IMAP {0}:{1} · SMTP {2}:{3}）" },
            &[&incoming_host, &incoming_port, if smtp_host.is_empty() { &unfilled } else { &smtp_host }, &self.text(Field::SmtpPort, cx)],
        )
    }

    /// 测试收发连接's text (测试收信连接 for 仅收信), and while it runs.
    fn test_label(&self, lang: crate::i18n::Lang) -> String {
        if self.receive_only {
            lang.t(if self.testing { "正在检测收信连接…" } else { "测试收信连接" })
        } else if self.testing {
            lang.t("正在检测收发连接…")
        } else {
            lang.t(if self.is_pop3() { "测试收发连接 (POP3 + SMTP)" } else { "测试收发连接 (IMAP + SMTP)" })
        }
    }

    /// The fields on screen, in the order Tab moves through them.
    fn visible_fields(&self) -> Vec<Field> {
        if self.preset.is_none() || self.browser_form() {
            return Vec::new();
        }
        let mut fields = vec![Field::Email, Field::Password];
        if self.advanced.shown && !self.is("gmail") {
            if self.is_pop3() {
                fields.extend([Field::Pop3Host, Field::Pop3Port]);
            } else {
                fields.extend([Field::ImapHost, Field::ImapPort]);
            }
            if !self.receive_only {
                fields.extend([Field::SmtpHost, Field::SmtpPort]);
            }
            if self.is("customImap") {
                fields.push(Field::LoginName);
            }
        }
        fields
    }
}

impl WaftApp {
    // ------------------------------------------------------------------ opening and closing

    /// `setAddAccountOpen(true)`: the gallery, everything as new.
    pub(crate) fn open_add_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mail.add_account.is_some() {
            return;
        }
        // Settings closes first (its 添加邮箱账号 button), as do the menus and the palette.
        self.close_settings(window, cx);
        let t = self.theme();
        let lang = self.lang;
        let mut inputs = Vec::new();
        let mut events = Vec::new();
        for (field, placeholder, size, line) in [
            (Field::Email, "name@example.com".to_owned(), 13., 19.5),
            (Field::Password, "•••• •••• •••• ••••".to_owned(), 13., 19.5),
            (Field::ImapHost, String::new(), 12., 18.),
            (Field::ImapPort, String::new(), 12., 18.),
            (Field::Pop3Host, String::new(), 12., 18.),
            (Field::Pop3Port, String::new(), 12., 18.),
            (Field::SmtpHost, String::new(), 12., 18.),
            (Field::SmtpPort, String::new(), 12., 18.),
            (Field::LoginName, lang.t("留空则使用邮箱地址"), 12., 18.),
        ] {
            let style = field_style(t, size, line);
            let input = cx.new(|cx| {
                let mut input = TextInput::new(placeholder, style, window, cx);
                input.secret = field == Field::Password;
                // The address is `type="email"` with `spellCheck={false}`, the servers
                // MACHINE_TEXT, the ports `type="number"`: WebKit checks none of them.
                input.spellcheck = false;
                input
            });
            events.push(cx.subscribe_in(&input, window, move |app, _, event: &InputEvent, window, cx| {
                app.add_account_input(field, event, window, cx)
            }));
            inputs.push((field, input));
        }
        let _ = lang;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.mail.presets = waftmail_core::Core::provider_presets();
        self.mail.add_account = Some(AddAccount {
            preset: None,
            step: 0,
            step_dir: 1.,
            email: String::new(),
            fixed_domain: None,
            local_part: String::new(),
            email_touched: false,
            show_password: false,
            gmail_app_password: false,
            receive_only: false,
            network: String::new(),
            zoho_server: "standard".into(),
            imap_tls: true,
            pop3: false,
            pop3_security: Pop3Security::Tls,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            advanced: Reveal::new(false),
            color: "#0088FF".into(),
            testing: false,
            submitting: false,
            detecting: false,
            detection_request: 0,
            detection: None,
            test_result: None,
            test_reveal: Reveal::new(false),
            inputs,
            focused: None,
            still: false,
            close_focused: true,
            close_tip: true,
            popup: None,
            scroll: ScrollHandle::new(),
            focus,
            webdav_focus: cx.focus_handle(),
            google_method_focus: cx.focus_handle(),
            imap_method_focus: cx.focus_handle(),
            google_sign_in_focus: cx.focus_handle(),
            bounds: Default::default(),
            _events: events,
        });
        cx.notify();
    }

    /// `setAddAccountOpen(false)`: closed, and everything typed forgotten. A detection or an
    /// addition under way finishes on its own; what it reports then is dropped.
    pub(crate) fn close_add_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mail.add_account.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(crate) fn add_account_open(&self) -> bool {
        self.mail.add_account.is_some()
    }

    fn add_account_input(&mut self, field: Field, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        match event {
            InputEvent::Changed => {
                match field {
                    Field::Email => {
                        let value = state.input(Field::Email).read(cx).text().to_owned();
                        self.type_address(value, cx);
                    }
                    // A change of protocol or servers clears the last test.
                    _ => {}
                }
                cx.notify();
            }
            InputEvent::Focused => {
                state.focused = Some(field);
                state.close_focused = false;
                state.close_tip = false;
                cx.notify();
            }
            InputEvent::Blurred => {
                if state.focused == Some(field) {
                    state.focused = None;
                }
                if field == Field::Email {
                    self.email_blurred(window, cx);
                }
                cx.notify();
            }
            InputEvent::Enter if field == Field::Password => {
                if self.mail.add_account.as_ref().is_some_and(|s| s.can_add_password(cx)) {
                    self.add_password_account(window, cx);
                }
            }
            InputEvent::Escape => self.close_add_account(window, cx),
            InputEvent::Tab(back) => {
                if state.gmail_methods() && state.gmail_app_password && matches!(field, Field::Email | Field::Password) {
                    let current = if field == Field::Email { GmailFocus::Email } else { GmailFocus::Password };
                    state.focus_gmail(gmail_tab(Some(current), true, *back), window, cx);
                    return;
                }
                let fields = state.visible_fields();
                if let Some(ix) = fields.iter().position(|f| *f == field) {
                    let next = if *back { (ix + fields.len() - 1) % fields.len() } else { (ix + 1) % fields.len() };
                    let input = state.input(fields[next]).clone();
                    window.focus(&input.read(cx).focus_handle(cx), cx);
                    input.update(cx, |input, cx| input.select_all(cx));
                }
            }
            _ => cx.notify(),
        }
    }

    fn set_field(&mut self, field: Field, text: &str, cx: &mut Context<Self>) {
        if let Some(state) = self.mail.add_account.as_ref() {
            let input = state.input(field).clone();
            if input.read(cx).text() != text {
                input.update(cx, |input, cx| input.set_text(text, cx));
            }
        }
    }

    // ------------------------------------------------------------------ the gallery

    /// `choosePreset`: the form for `id`, filled from its preset.
    pub(crate) fn choose_preset(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preset) = self.mail.presets.iter().find(|p| provider_id(&p.id) == id).cloned() else { return };
        let Some(state) = self.mail.add_account.as_mut() else { return };
        state.detection_request += 1;
        state.detecting = false;
        state.step += 1;
        state.step_dir = 1.;
        state.email_touched = false;
        let offered = provider_domains(id);
        let parts = address_parts(&state.email, offered);
        let (fixed, local) = match (offered, parts) {
            (Some(_), Some((local, domain))) => (Some(domain), Some(local)),
            (Some(domains), None) if state.email.trim().is_empty() => (Some(domains[0].to_owned()), Some(String::new())),
            _ => (None, None),
        };
        state.fixed_domain = fixed;
        if let Some(local) = local {
            state.local_part = local;
        }
        state.show_password = false;
        state.gmail_app_password = false;
        state.receive_only = false;
        state.zoho_server = "standard".into();
        state.imap_tls = preset.imap_tls;
        state.pop3 = false;
        state.pop3_security = Pop3Security::Tls;
        state.smtp_tls = preset.smtp_tls.clone();
        state.needs_imap_id = preset.needs_imap_id;
        state.advanced = Reveal::new(id == "customImap");
        state.color = preset.accent_color.clone();
        state.test_result = None;
        state.test_reveal = Reveal::new(false);
        state.detection = None;
        state.popup = None;
        state.scroll.set_offset(gpui::point(px(0.), px(0.)));
        state.preset = Some(preset.clone());
        let (email_shown, secret) = (if state.fixed_domain.is_some() { state.local_part.clone() } else { state.email.clone() }, true);
        let password = state.input(Field::Password).clone();
        password.update(cx, |input, cx| {
            input.secret = secret;
            input.set_text("", cx);
        });
        self.set_field(Field::Email, &email_shown, cx);
        self.set_field(Field::ImapHost, &preset.imap_host, cx);
        self.set_field(Field::ImapPort, &preset.imap_port.to_string(), cx);
        self.set_field(Field::Pop3Host, "", cx);
        self.set_field(Field::Pop3Port, "995", cx);
        self.set_field(Field::SmtpHost, &preset.smtp_host, cx);
        self.set_field(Field::SmtpPort, &preset.smtp_port.to_string(), cx);
        self.set_field(Field::LoginName, "", cx);
        self.update_email_placeholder(cx);
        self.netease_hosts(cx);
        // The form takes the keys; the dialog keeps the focus until a field is clicked, as
        // the app's focus stays on the chosen card.
        if let Some(state) = self.mail.add_account.as_ref() {
            window.focus(&state.focus, cx);
        }
        cx.notify();
    }

    /// `goBack`: the gallery again, what was typed kept.
    fn add_account_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        state.detection_request += 1;
        state.detecting = false;
        state.step += 1;
        state.step_dir = -1.;
        state.preset = None;
        state.popup = None;
        state.scroll.set_offset(gpui::point(px(0.), px(0.)));
        window.focus(&state.focus, cx);
        cx.notify();
    }

    fn update_email_placeholder(&mut self, cx: &mut Context<Self>) {
        let lang = self.lang;
        let Some(state) = self.mail.add_account.as_ref() else { return };
        let fixed = provider_domains(&state.preset_id()).is_some() && state.fixed_domain.is_some();
        let placeholder = if fixed { lang.t("用户名") } else { "name@example.com".to_owned() };
        state.input(Field::Email).update(cx, |input, cx| {
            input.set_placeholder(placeholder);
            cx.notify();
        });
    }

    /// 网易 126: the yeah.net servers for a yeah.net address, and back.
    fn netease_hosts(&mut self, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_ref() else { return };
        if !state.is("netease126") {
            return;
        }
        let yeah = state.email.trim().to_lowercase().ends_with("@yeah.net");
        let imap = state.text(Field::ImapHost, cx);
        let smtp = state.text(Field::SmtpHost, cx);
        if imap == "imap.126.com" || imap == "imap.yeah.net" {
            self.set_field(Field::ImapHost, if yeah { "imap.yeah.net" } else { "imap.126.com" }, cx);
        }
        if smtp == "smtp.126.com" || smtp == "smtp.yeah.net" {
            self.set_field(Field::SmtpHost, if yeah { "smtp.yeah.net" } else { "smtp.126.com" }, cx);
        }
    }

    // ------------------------------------------------------------------ the address

    /// `handleEmailChange`: a new address; on another domain than the detection's, the
    /// servers it filled in and the password are cleared.
    fn email_changed(&mut self, address: String, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        if state.detecting {
            state.detection_request += 1;
            state.detecting = false;
        }
        state.email = address.clone();
        let stale = state.detection.as_ref().is_some_and(|(email, _)| mail_domain(&address) != mail_domain(email));
        if stale {
            let (_, result) = state.detection.take().expect("checked");
            state.test_result = None;
            state.test_reveal.set(false);
            let imap = state.text(Field::ImapHost, cx);
            let pop3 = state.text(Field::Pop3Host, cx);
            let smtp = state.text(Field::SmtpHost, cx);
            if imap.trim() == result.imap_host {
                state.imap_tls = true;
                state.needs_imap_id = false;
            }
            let reset_pop3 = result.pop3_host.as_deref() == Some(pop3.trim());
            if reset_pop3 {
                state.pop3 = false;
                state.pop3_security = Pop3Security::Tls;
            }
            if smtp.trim() == result.smtp_host {
                state.smtp_tls = "tls".into();
            }
            let password = state.input(Field::Password).clone();
            password.update(cx, |input, cx| input.set_text("", cx));
            if imap.trim() == result.imap_host {
                self.set_field(Field::ImapHost, "", cx);
                self.set_field(Field::ImapPort, "993", cx);
            }
            if reset_pop3 {
                self.set_field(Field::Pop3Host, "", cx);
                self.set_field(Field::Pop3Port, "995", cx);
            }
            if smtp.trim() == result.smtp_host {
                self.set_field(Field::SmtpHost, "", cx);
                self.set_field(Field::SmtpPort, "465", cx);
            }
        }
        self.netease_hosts(cx);
    }

    /// `typeAddress`: what the address field holds, split at a provider's own domain.
    fn type_address(&mut self, value: String, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        let own = provider_domains(&state.preset_id());
        let Some(fixed) = state.fixed_domain.clone().filter(|_| own.is_some()) else {
            return self.email_changed(value, cx);
        };
        if value.contains('@') {
            // A pasted address on one of the provider's domains keeps the split; any other
            // "@" means the whole address is being written.
            match address_parts(&value, own) {
                Some((local, domain)) => {
                    state.fixed_domain = Some(domain.clone());
                    state.local_part = local.clone();
                    self.set_field(Field::Email, &local, cx);
                    self.email_changed(join_address(&local, &domain), cx);
                }
                None => {
                    state.fixed_domain = None;
                    self.update_email_placeholder(cx);
                    self.email_changed(value, cx);
                }
            }
            return;
        }
        state.local_part = value.clone();
        self.email_changed(join_address(&value, &fixed), cx);
    }

    /// The domain menu: one of the provider's domains.
    fn choose_domain(&mut self, domain: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        state.fixed_domain = Some(domain.clone());
        let local = state.local_part.clone();
        let input = state.input(Field::Email).clone();
        self.email_changed(join_address(&local, &domain), cx);
        window.focus(&input.read(cx).focus_handle(cx), cx);
    }

    /// 其他域名…: the whole address is written out.
    fn write_own_domain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        state.fixed_domain = None;
        let local = state.local_part.trim().to_owned();
        let address = if local.is_empty() { String::new() } else { format!("{local}@") };
        let input = state.input(Field::Email).clone();
        self.set_field(Field::Email, &address, cx);
        self.update_email_placeholder(cx);
        self.email_changed(address, cx);
        window.focus(&input.read(cx).focus_handle(cx), cx);
    }

    /// Leaving the address field: back to the split address on the provider's domains
    /// (`settleAddress`), and 自定义邮箱 looks for its servers when none is filled in.
    fn email_blurred(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        state.email_touched = true;
        let own = provider_domains(&state.preset_id());
        if let (Some(own), None) = (own, state.fixed_domain.as_ref()) {
            if let Some((local, domain)) = address_parts(&state.email, Some(own)) {
                state.fixed_domain = Some(domain);
                state.local_part = local.clone();
                self.set_field(Field::Email, &local, cx);
                self.update_email_placeholder(cx);
            } else if state.email.trim().is_empty() {
                state.fixed_domain = Some(own[0].to_owned());
                state.local_part = String::new();
                self.update_email_placeholder(cx);
            }
        }
        let Some(state) = self.mail.add_account.as_ref() else { return };
        if state.is("customImap") && state.email.contains('@') && state.incoming_host(cx).is_empty() {
            self.autoconfig(window, cx);
        }
    }

    // ------------------------------------------------------------------ the servers

    /// 探测 (`handleAutoconfig`): the domain's servers, filled in when found. Reaches the
    /// network (DNS, the domain's autoconfig, the servers themselves).
    fn autoconfig(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        let address = state.email.trim().to_owned();
        if !valid_email(&address) || mail_domain(&address).is_none() || state.detecting {
            return;
        }
        let Some(core) = self.mailbox.core.clone().filter(|c| c.mail_started()) else {
            return self.run_menu_action(MenuAction::Pending("server detection (sample mailbox)"), window, cx);
        };
        let Some(state) = self.mail.add_account.as_mut() else { return };
        state.detection_request += 1;
        let request = state.detection_request;
        let network = state.network.clone();
        state.detecting = true;
        state.test_result = None;
        state.test_reveal.set(false);
        cx.notify();
        // The website icon loads alongside detection and appears in the header when ready.
        crate::domain_icon::load(&address, Some(&core), cx);
        let task = core.discover_autoconfig(&network, &address);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, _, cx| app.autoconfig_found(request, address, result, cx));
        })
        .detach();
    }

    fn autoconfig_found(&mut self, request: u64, address: String, result: waftmail_core::Result<AutoconfigResult>, cx: &mut Context<Self>) {
        let lang = self.lang;
        let Some(state) = self.mail.add_account.as_mut().filter(|s| s.detection_request == request) else { return };
        state.detecting = false;
        match result {
            Ok(res) => {
                state.imap_tls = res.imap_tls;
                let previous_pop3 = state.detection.as_ref().and_then(|(_, r)| r.pop3_host.clone());
                let pop3_host = state.text(Field::Pop3Host, cx);
                let found_pop3 = res.pop3_host.clone().zip(res.pop3_port);
                if let Some((_, port)) = &found_pop3 {
                    state.pop3_security = res.pop3_security.unwrap_or(if *port == 110 { Pop3Security::StartTls } else { Pop3Security::Tls });
                } else if previous_pop3.as_deref() == Some(pop3_host.trim()) {
                    state.pop3 = false;
                    state.pop3_security = Pop3Security::Tls;
                }
                state.smtp_tls = res.smtp_tls.clone();
                state.needs_imap_id = res.needs_imap_id;
                if !res.imap_verified || !res.smtp_verified {
                    state.advanced.set(true);
                }
                state.detection = Some((address, res.clone()));
                self.set_field(Field::ImapHost, &res.imap_host, cx);
                self.set_field(Field::ImapPort, &res.imap_port.to_string(), cx);
                match found_pop3 {
                    Some((host, port)) => {
                        self.set_field(Field::Pop3Host, &host, cx);
                        self.set_field(Field::Pop3Port, &port.to_string(), cx);
                    }
                    None if previous_pop3.as_deref() == Some(pop3_host.trim()) => {
                        self.set_field(Field::Pop3Host, "", cx);
                        self.set_field(Field::Pop3Port, "995", cx);
                    }
                    None => {}
                }
                self.set_field(Field::SmtpHost, &res.smtp_host, cx);
                self.set_field(Field::SmtpPort, &res.smtp_port.to_string(), cx);
            }
            Err(e) => self.toast(ToastKind::Error, lang.diagnostic(e.message()), None, cx),
        }
        cx.notify();
    }

    /// `chooseZohoServer`.
    fn choose_zoho_server(&mut self, server: String, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        let (imap, smtp) = match server.as_str() {
            "custom" => ("", ""),
            "organization" => ("imappro.zoho.com", "smtppro.zoho.com"),
            _ => ("imap.zoho.com", "smtp.zoho.com"),
        };
        state.imap_tls = true;
        state.smtp_tls = "tls".into();
        let custom = server == "custom";
        if custom {
            state.advanced.set(true);
        } else {
            state.advanced.set(false);
        }
        state.zoho_server = server;
        state.test_result = None;
        state.test_reveal.set(false);
        self.set_field(Field::ImapHost, imap, cx);
        self.set_field(Field::SmtpHost, smtp, cx);
        self.set_field(Field::ImapPort, "993", cx);
        self.set_field(Field::SmtpPort, "465", cx);
    }

    /// A choice made in one of the form's lists.
    fn choose_in_add_account(&mut self, id: &'static str, value: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        state.popup = None;
        match id {
            "zoho-server" => self.choose_zoho_server(value, cx),
            "incoming-protocol" => {
                state.pop3 = value == "pop3";
                state.test_result = None;
                state.test_reveal.set(false);
            }
            "incoming-security" => {
                let tls = value == "tls";
                if state.is_pop3() {
                    state.pop3_security = if tls { Pop3Security::Tls } else { Pop3Security::StartTls };
                    let port = state.text(Field::Pop3Port, cx);
                    if port == "995" || port == "110" {
                        self.set_field(Field::Pop3Port, if tls { "995" } else { "110" }, cx);
                    }
                } else {
                    state.imap_tls = tls;
                }
            }
            "smtp-security" => state.smtp_tls = value,
            "sync-range" => {
                let days = sync_range_days(&value);
                self.change_sync_range(days, cx);
            }
            "network" => {
                state.network = value;
                // What was found was found the other way.
                state.test_result = None;
                state.test_reveal.set(false);
            }
            "address-domain" => {
                if value == "\u{0}other" {
                    self.write_own_domain(window, cx);
                } else {
                    self.choose_domain(value, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// `updateSettings({ syncWindowDays })` (`SyncRangeField`).
    fn change_sync_range(&mut self, days: Option<u32>, cx: &mut Context<Self>) {
        self.change_setting(crate::app::settings::values::Change::SyncWindowDays(days), cx);
    }

    // ------------------------------------------------------------------ connecting

    /// 测试收发连接 (`handleTest`): both servers tried with the password; nothing is saved.
    fn test_add_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_ref() else { return };
        if !state.can_add_password(cx) {
            return;
        }
        let Some(core) = self.mail_running() else {
            return self.run_menu_action(MenuAction::Pending("connection test (sample mailbox)"), window, cx);
        };
        let Some(state) = self.mail.add_account.as_mut() else { return };
        let config = state.server_config(cx);
        let email = state.email.trim().to_owned();
        let password = state.connection_password(cx);
        let provider = state.preset.as_ref().map(|p| p.id.clone());
        state.testing = true;
        state.test_result = None;
        state.test_reveal.set(false);
        cx.notify();
        let task = core.test_connection_over(&state.network, config, &email, &password, provider);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, _, cx| {
                if let Some(state) = app.mail.add_account.as_mut() {
                    state.testing = false;
                    state.test_result = Some(match result {
                        Ok(res) => (res.ok, res.message),
                        Err(e) => (false, e.message().to_owned()),
                    });
                    state.test_reveal.set(true);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 添加邮箱 (`handleAddPassword`): the servers check the password, then the mailbox is
    /// saved and syncs in the background; the window lists it.
    pub(crate) fn add_password_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_ref() else { return };
        if !state.can_add_password(cx) {
            return;
        }
        let Some(core) = self.mail_running() else {
            return self.run_menu_action(MenuAction::Pending("add-account (sample mailbox)"), window, cx);
        };
        let Some(state) = self.mail.add_account.as_mut() else { return };
        let email = state.email.trim().to_owned();
        let request = AddPasswordAccountRequest {
            provider: state.preset.as_ref().map(|p| p.id.clone()).unwrap_or(ProviderKind::CustomImap),
            email: email.clone(),
            display_name: None,
            password: state.connection_password(cx),
            color: Some(state.color.clone()),
            server_config: state.server_config(cx),
        };
        let network = state.network.clone();
        state.submitting = true;
        state.test_result = None;
        state.test_reveal.set(false);
        cx.notify();
        let task = core.add_password_account_over(&network, request);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let lang = app.lang;
                match result {
                    Ok(_) => {
                        app.read_account_networks();
                        app.refresh_mailbox(None, window, cx);
                        app.toast(ToastKind::Success, lang.tf("已添加邮箱 {0}，正在后台同步", &[&email]), None, cx);
                        app.close_add_account(window, cx);
                    }
                    Err(e) => {
                        let message = e.message().to_owned();
                        if let Some(state) = app.mail.add_account.as_mut() {
                            state.submitting = false;
                            state.test_result = Some((false, message.clone()));
                            state.test_reveal.set(true);
                        }
                        app.toast(ToastKind::Error, message, None, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn switch_gmail_method(&mut self, app_password: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        if !state.gmail_methods() || state.testing || state.submitting || state.gmail_app_password == app_password {
            return;
        }
        state.gmail_app_password = app_password;
        state.test_result = None;
        state.test_reveal = Reveal::new(false);
        state.popup = None;
        state.show_password = false;
        state.input(Field::Password).update(cx, |input, cx| {
            input.secret = true;
            input.set_text("", cx);
        });
        state.scroll.set_offset(gpui::point(px(0.), px(0.)));
        state.focus_gmail(if app_password { GmailFocus::Imap } else { GmailFocus::Google }, window, cx);
    }

    pub(crate) fn outlook_sign_in_available(&self) -> bool {
        self.mail.add_account.as_ref().and_then(AddAccount::sign_in_provider) == Some(ProviderKind::Outlook)
    }

    pub(crate) fn add_oauth_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(provider) = self.mail.add_account.as_ref().and_then(AddAccount::sign_in_provider) else { return };
        let Some(core) = self.mail_running() else {
            return self.run_menu_action(MenuAction::Pending("OAuth sign-in (sample mailbox)"), window, cx);
        };
        let Some(state) = self.mail.add_account.as_mut() else { return };
        state.submitting = true;
        let color = state.color.clone();
        let network = state.network.clone();
        cx.notify();
        let task = core.start_oauth_account(provider, Some(color), None, &network);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let lang = app.lang;
                if let Some(state) = app.mail.add_account.as_mut() {
                    state.submitting = false;
                }
                match result {
                    Ok(account) => {
                        app.read_account_networks();
                        app.refresh_mailbox(None, window, cx);
                        app.toast(ToastKind::Success, lang.tf("OAuth2 授权成功：{0}", &[&account.email]), None, cx);
                        app.close_add_account(window, cx);
                    }
                    Err(e) => app.toast(ToastKind::Error, lang.diagnostic(e.message()), None, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ keys

    fn add_account_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let Some(state) = self.mail.add_account.as_mut() else { return };
        if let Some(popup) = state.popup.as_mut() {
            match key {
                "escape" => state.popup = None,
                "up" => popup.highlighted = popup.highlighted.saturating_sub(1),
                "down" => popup.highlighted = (popup.highlighted + 1).min(popup.choices.len().saturating_sub(1)),
                "enter" | "space" => {
                    let (id, value) = (popup.id, popup.choices.get(popup.highlighted).map(|(v, _)| v.clone()));
                    match value {
                        Some(value) => self.choose_in_add_account(id, value, window, cx),
                        None => state.popup = None,
                    }
                }
                _ => {}
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "escape" {
            cx.stop_propagation();
            // The tooltip is the topmost layer: Escape closes only it.
            if state.close_tip {
                state.close_tip = false;
                cx.notify();
                return;
            }
            self.close_add_account(window, cx);
            return;
        }
        let mods = event.keystroke.modifiers;
        if state.gmail_methods() && !(mods.control || mods.platform || mods.alt) {
            // Text inputs consume Tab themselves. Only handle buttons and the dialog here.
            let current = if state.google_method_focus.is_focused(window) {
                Some(GmailFocus::Google)
            } else if state.imap_method_focus.is_focused(window) {
                Some(GmailFocus::Imap)
            } else if state.google_sign_in_focus.is_focused(window) {
                Some(GmailFocus::SignIn)
            } else {
                None
            };
            if key == "tab" && (current.is_some() || state.focus.is_focused(window)) {
                cx.stop_propagation();
                window.prevent_default();
                state.close_focused = false;
                state.close_tip = false;
                state.focus_gmail(gmail_tab(current, state.gmail_app_password, mods.shift), window, cx);
                return;
            }
            if let Some(button) = current.filter(|_| matches!(key, "enter" | "space")) {
                cx.stop_propagation();
                window.prevent_default();
                if !event.is_held && !state.submitting && !state.testing {
                    match button {
                        GmailFocus::Google => self.switch_gmail_method(false, window, cx),
                        GmailFocus::Imap => self.switch_gmail_method(true, window, cx),
                        GmailFocus::SignIn => self.add_oauth_account(window, cx),
                        _ => {}
                    }
                }
                return;
            }
        }
        if state.preset.is_none() && !(mods.control || mods.platform || mods.alt) {
            let webdav = state.webdav_focus.is_focused(window);
            if key == "tab" && (webdav || state.focus.is_focused(window)) {
                cx.stop_propagation();
                window.prevent_default();
                state.close_tip = false;
                state.close_focused = webdav;
                window.focus(if webdav { &state.focus } else { &state.webdav_focus }, cx);
                cx.notify();
                return;
            }
            if webdav && matches!(key, "enter" | "space") {
                cx.stop_propagation();
                window.prevent_default();
                if !event.is_held {
                    self.open_webdav_from_gallery(window, cx);
                }
                return;
            }
        }
        // The focused close button takes Return and Space as a button does.
        if state.close_focused && matches!(key, "enter" | "space") && state.focus.is_focused(window) {
            cx.stop_propagation();
            self.close_add_account(window, cx);
        }
    }

    /// Whether 关闭添加邮箱's tooltip shows (the close button focused as the dialog opened).
    pub(crate) fn add_account_close_tip(&self) -> bool {
        self.mail.add_account.as_ref().is_some_and(|s| s.close_tip)
    }

    fn open_add_account_popup(&mut self, id: &'static str, choices: Vec<(String, String)>, current: String, menu: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        let anchor = state.bounds.borrow().get(id).copied().unwrap_or_default();
        let highlighted = if menu { usize::MAX } else { choices.iter().position(|(v, _)| *v == current).unwrap_or(0) };
        state.popup = Some(Popup { id, choices, current, highlighted, anchor, menu });
        window.focus(&state.focus, cx);
        cx.notify();
    }

    // ------------------------------------------------------------------ drawing

    pub(crate) fn render_add_account(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.mail.add_account.as_ref()?;
        let t = self.theme();
        let viewport = window.viewport_size();
        let gmail = state.is("gmail") && !state.browser_form();
        // `w-full max-w-[540px]` (Gmail's form `max-w-[720px]`) inside `p-4`, `max-h-[86vh]`.
        let width = (f32::from(viewport.width) - 32.).min(if gmail { 720. } else { 540. });
        let max_height = f32::from(viewport.height) * 0.86;
        let header = self.add_account_header(cx);
        let step: AnyElement = match &state.preset {
            None => self.add_account_gallery(window, cx).into_any_element(),
            Some(_) => self.add_account_form(window, cx).into_any_element(),
        };
        let state = self.mail.add_account.as_ref()?;
        // The step's entrance: from 22px aside, faded (`stepVariants`, 0.18 s).
        let dir = state.step_dir;
        let step: AnyElement = if state.still {
            div().relative().child(step).into_any_element()
        } else {
            div()
                .relative()
                .child(step)
                .with_animation(
                    ElementId::Name(SharedString::from(format!("add-account-step-{}", state.step))),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_apple),
                    // Under Reduce Motion framer jumps `x`; the opacity still fades in.
                    move |d, delta| d.left(px(if crate::motion::reduced_motion() { 0. } else { 22. * dir * (1. - delta) })).opacity(delta),
                )
                .into_any_element()
        };
        let body = div()
            .id("add-account-body")
            .flex_shrink(1.)
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .p(px(20.))
            .child(step);
        let panel = div()
            .id("add-account-panel")
            .w(px(width))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(16.))
            .border_1()
            .border_color(t.border)
            .bg(modal_bg(t))
            .shadow(shadows(&t.modal_shadow))
            .text_color(t.ink)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(body);
        let popup = self.render_add_account_popup(window, cx);
        let close_tip = self.render_close_tip();
        // The button's place is known once it has been drawn: draw again for the tooltip.
        if close_tip.is_none() && self.mail.add_account.as_ref().is_some_and(|s| s.close_tip) {
            window.request_animation_frame();
        }
        let focus = state.focus.clone();
        Some(
            deferred(
                div()
                    .id("add-account-layer")
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(16.))
                    // `bg-black/35` over `backdrop-blur-xs`.
                    .bg(rgba(0, 0, 0, 0.35))
                    .backdrop_blur(px(4.))
                    .occlude()
                    .key_context("AddAccount")
                    .track_focus(&focus)
                    .on_key_down(cx.listener(|app, e: &KeyDownEvent, window, cx| app.add_account_key_down(e, window, cx)))
                    // The pointer going down anywhere closes the close button's tooltip (its
                    // trigger's `onPointerDown`, or the layer's outside press) and, as WebKit
                    // gives the focus to no button on a click, takes the focus off the button.
                    .capture_any_mouse_down(cx.listener(|app, _: &MouseDownEvent, _, cx| {
                        if let Some(state) = app.mail.add_account.as_mut() {
                            if state.close_tip || state.close_focused {
                                state.close_tip = false;
                                state.close_focused = false;
                                cx.notify();
                            }
                        }
                    }))
                    // A press beside the dialog closes it (Radix's outside press).
                    .on_mouse_down(MouseButton::Left, cx.listener(|app, _: &MouseDownEvent, window, cx| app.close_add_account(window, cx)))
                    .child(panel)
                    .children(close_tip)
                    .children(popup),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    /// 关闭添加邮箱 over the focused close button: PressButton's Radix tooltip (`side="top"`,
    /// `sideOffset={6}`, centred; `rounded-md border border-strong surface-elevated px-2 py-1
    /// text-[11px] font-medium shadow-md`), drawn as the compose tooltips are.
    fn render_close_tip(&self) -> Option<AnyElement> {
        let state = self.mail.add_account.as_ref()?;
        if !state.close_tip {
            return None;
        }
        let button = state.bounds.borrow().get("close").copied()?;
        let t = self.theme();
        let shadow = if t.dark {
            [Shadow(0., 10., 28., 0., rgba(0, 0, 0, 0.40), false), Shadow(0., 0., 0., 0.5, rgba(255, 255, 255, 0.08), true)]
        } else {
            [Shadow(0., 8., 24., 0., rgba(15, 18, 28, 0.08), false), Shadow(0., 0., 0., 0.5, rgba(15, 18, 28, 0.06), false)]
        };
        // 16.5px of text, 4px above and below it and a 1px border: 26.5px tall.
        let height = 26.5;
        let center = f32::from(button.center().x);
        let tip = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_elevated)
            .px(px(8.))
            .py(px(4.))
            .text_size(px(11.))
            .line_height(px(16.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.ink)
            .shadow(shadows(&shadow))
            .child(self.lang.t("关闭添加邮箱"));
        Some(
            div()
                .absolute()
                .left(px(center - 200.))
                .top(px(f32::from(button.top()) - 6. - height))
                .w(px(400.))
                .flex()
                .justify_center()
                .child(tip)
                .into_any_element(),
        )
    }

    fn add_account_header(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let state = self.mail.add_account.as_ref().expect("open");
        let title = |text: String| {
            div()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
                .line_height(px(21.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.ink)
                .child(text)
        };
        let left = match &state.preset {
            Some(preset) => div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .child(
                    icon_button(t, "add-account-back", "arrow-left", 16., lang.t("返回服务商列表"), false, None, false)
                        .on_click(cx.listener(|app, _, window, cx| app.add_account_back(window, cx))),
                )
                // The detected domain's website icon once it has come (`detectedIcon`).
                .child(match state.detection.as_ref().map(|(email, _)| email) {
                    Some(email) if provider_id(&preset.id) == "customImap" && crate::domain_icon::icon(email).is_some() => {
                        crate::compose::domain_icon(email, "", 20., t)
                    }
                    _ => provider_icon(&provider_id(&preset.id), 20., t),
                })
                .child(title(lang.tf("连接 {0}", &[&lang.t(&preset.name)]))),
            None => div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .child(provider_icon("demo", 20., t))
                .child(title(lang.t("添加邮箱账号"))),
        };
        div()
            .h(px(48.))
            .flex_none()
            .px(px(16.))
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(t.border_subtle)
            .child(left)
            .when(state.preset.is_none(), |header| {
                let label = if self.mailbox.accounts.iter().any(|a| a.provider != "demo") {
                    lang.t("WebDAV 同步")
                } else {
                    lang.t("从 WebDAV 恢复")
                };
                header.child(
                    press_button(t, "add-account-webdav", label, None, Variant::Ghost, Size::Sm, false, None, false)
                        .ml_auto()
                        .mr(px(4.))
                        .track_focus(&state.webdav_focus)
                        .focus_visible(|s| s.bg(t.wash).text_color(t.accent_text))
                        .on_click(cx.listener(|app, _, window, cx| app.open_webdav_from_gallery(window, cx))),
                )
            })
            .child(
                icon_button(t, "add-account-close", "x", 16., lang.t("关闭添加邮箱"), false, None, false)
                    .child({
                        let bounds = state.bounds.clone();
                        canvas(move |b, _, _| { bounds.borrow_mut().insert("close", b); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full()
                    })
                    .on_click(cx.listener(|app, _, window, cx| app.close_add_account(window, cx))),
            )
    }

    fn add_account_gallery(&self, _window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let (raised, raised_hover) = card_raised(t);
        let raised_shadow = card_raised_shadow(t);
        let presets = &self.mail.presets;
        let featured: Vec<&ProviderPreset> =
            presets.iter().filter(|p| matches!(provider_id(&p.id).as_str(), "gmail" | "outlook")).collect();
        let grid: Vec<&ProviderPreset> = presets
            .iter()
            .filter(|p| !matches!(provider_id(&p.id).as_str(), "gmail" | "outlook" | "customImap"))
            .collect();
        let custom = presets.iter().find(|p| provider_id(&p.id) == "customImap");
        let card = |id: String| {
            div()
                .id(SharedString::from(id))
                .rounded(px(12.))
                .bg(raised)
                .hover(move |s| s.bg(raised_hover))
                .shadow(shadows(&raised_shadow))
        };
        let chevron = || icon("chevron-right", 16., Theme::alpha(t.ink_3, 0.6));
        let featured_cards = featured.into_iter().map(|p| {
            let id = provider_id(&p.id);
            let (title, sub) = short_label(&id).map_or((p.name.clone(), None), |(t, s)| (t.to_owned(), s));
            let sub = if p.id == ProviderKind::Gmail && p.oauth_configured { Some("Google 浏览器登录") } else { sub };
            let choose = id.clone();
            card(format!("preset-{id}"))
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .px(px(14.))
                .py(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .min_w_0()
                        .child(
                            div().size(px(36.)).flex_none().rounded(px(8.)).bg(t.wash).flex().items_center().justify_center().child(provider_icon(&id, 22., t)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.5))
                                        .line_height(px(16.875))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.ink)
                                        .child(lang.t(&title)),
                                )
                                .child(
                                    div()
                                        .mt(px(2.))
                                        .truncate()
                                        .text_size(px(11.))
                                        .line_height(px(16.5))
                                        .text_color(t.ink_3)
                                        .child(sub.map_or_else(|| "OAuth 2.0".to_owned(), |s| lang.t(s))),
                                ),
                        ),
                )
                .child(chevron())
                .on_click(cx.listener(move |app, _, window, cx| app.choose_preset(&choose, window, cx)))
        });
        let tiles = grid.into_iter().map(|p| {
            let id = provider_id(&p.id);
            let title = short_label(&id).map_or(p.name.clone(), |(t, _)| t.to_owned());
            let choose = id.clone();
            card(format!("preset-{id}"))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .px(px(8.))
                .py(px(12.))
                .child(provider_icon(&id, 24., t))
                .child(
                    div()
                        .text_size(px(11.5))
                        .line_height(px(14.375))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.ink)
                        .whitespace_nowrap()
                        .child(lang.t(&title)),
                )
                .on_click(cx.listener(move |app, _, window, cx| app.choose_preset(&choose, window, cx)))
        });
        let custom_card = custom.map(|p| {
            card("preset-customImap".into())
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .px(px(14.))
                .py(px(10.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            div()
                                .size(px(32.))
                                .flex_none()
                                .rounded(px(8.))
                                .bg(t.wash)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(provider_icon("customImap", 17., t)),
                        )
                        .child(
                            div()
                                .child(div().text_size(px(13.)).line_height(px(19.5)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(lang.t(&p.name)))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .line_height(px(16.5))
                                        .text_color(t.ink_3)
                                        .child(lang.t("自动查找服务器，并实际连接确认收发地址")),
                                ),
                        ),
                )
                .child(chevron())
                .on_click(cx.listener(|app, _, window, cx| app.choose_preset("customImap", window, cx)))
        });
        // `grid-cols-5 gap-2`: rows of five equal tiles.
        let tiles: Vec<_> = tiles.collect();
        let mut rows = Vec::new();
        let mut tiles = tiles.into_iter().peekable();
        while tiles.peek().is_some() {
            let row: Vec<_> = tiles.by_ref().take(5).collect();
            let missing = 5 - row.len();
            rows.push(
                div()
                    .flex()
                    .gap(px(8.))
                    .children(row.into_iter().map(|tile| div().flex_1().min_w_0().flex().child(tile.flex_1())))
                    .children((0..missing).map(|_| div().flex_1())),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .text_color(t.ink_3)
                    .child(lang.t("选择邮箱服务商，密码与令牌由本机系统加密保存")),
            )
            .child(div().flex().gap(px(10.)).children(featured_cards))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .line_height(px(16.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.ink_3)
                            .child(lang.t("常用邮箱与企业邮")),
                    )
                    .child(div().flex().flex_col().gap(px(8.)).children(rows)),
            )
            .children(custom_card)
    }

    /// A `<select>` as WebKit draws one with the form's border and background: the chosen
    /// label and the system's arrows, as wide as its widest choice. Its list opens over it.
    #[allow(clippy::too_many_arguments)]
    fn form_select(
        &self,
        id: &'static str,
        choices: Vec<(String, String)>,
        current: &str,
        height: f32,
        text_size: f32,
        full: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.theme();
        let state = self.mail.add_account.as_ref().expect("open");
        let index = choices.iter().position(|(v, _)| v == current).unwrap_or(0);
        let shown = choices.get(index).map(|(_, l)| l.clone()).unwrap_or_default();
        let bounds = state.bounds.clone();
        let current = current.to_owned();
        // Every label, without height, so the box takes the widest one's width.
        let widths: Vec<Div> = choices
            .iter()
            .map(|(_, label)| div().h(px(0.)).overflow_hidden().whitespace_nowrap().child(label.clone()))
            .collect();
        div().when(full, |d| d.w_full()).child(
            div()
                .id(id)
                .relative()
                .when(full, |d| d.w_full())
                .h(px(height))
                .rounded(px(8.))
                .border_1()
                .border_color(t.border)
                .bg(t.surface)
                .flex()
                .items_center()
                .pl(px(8.))
                .pr(px(24.))
                .text_size(px(text_size))
                .text_color(t.ink)
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().line_height(px(text_size * 1.5)).whitespace_nowrap().truncate().child(shown))
                        .when(!full, |d| d.children(widths)),
                )
                .child(div().absolute().right(px(6.)).top(px((height - 2. - 12.) / 2.)).child(icon("chevrons-up-down", 12., t.ink_2)))
                .child(canvas(move |b, _, _| { bounds.borrow_mut().insert(id, b); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.open_add_account_popup(id, choices.clone(), current.clone(), false, window, cx)
                })),
        )
    }

    /// A text box around one of the form's fields: `h-9` (`h-8` for the servers), the
    /// accent border while it has the focus, red when its value is wrong.
    fn form_box(&self, field: Field, height: f32, pad_left: f32, pad_right: f32, invalid: bool) -> Div {
        let t = self.theme();
        let state = self.mail.add_account.as_ref().expect("open");
        let focused = state.focused == Some(field);
        div()
            .relative()
            .h(px(height))
            .rounded(px(8.))
            .border_1()
            .border_color(if focused { t.accent } else if invalid { t.red } else { t.border })
            .bg(t.surface)
            .pl(px(pad_left))
            .pr(px(pad_right))
            .flex()
            .items_center()
            .child(div().flex_1().min_w_0().child(state.input(field).clone()))
    }

    /// 仅收信，不配置 SMTP: a checkbox in its label (`text-[12px]`, `ink-2`, `gap-2`), taken
    /// with a click anywhere on it; it can't change while the servers are being tried
    /// (`disabled={testing || submitting}`), and changing it drops the last test's answer.
    fn receive_only_box(&self, cx: &Context<Self>) -> gpui::Stateful<Div> {
        let t = self.theme();
        let state = self.mail.add_account.as_ref().expect("open");
        let disabled = state.testing || state.submitting;
        div()
            .id("add-account-receive-only")
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .line_height(px(18.))
            .text_color(t.ink_2)
            .child(crate::app::ai_ui::check_box(t, state.receive_only).when(disabled, |d| d.opacity(0.5)))
            .child(self.lang.t("仅收信，不配置 SMTP"))
            .children(probe("add-account-receive-only"))
            // A press on it takes the keyboard from the field that had it, as in WebKit (a
            // checkbox doesn't take the focus on macOS): the address field's blur still runs.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _: &MouseDownEvent, window, cx| {
                    if let Some(focus) = app.mail.add_account.as_ref().map(|s| s.focus.clone()) {
                        window.focus(&focus, cx);
                    }
                }),
            )
            .when(!disabled, |d| {
                d.on_click(cx.listener(|app, _, _, cx| {
                    app.set_add_account_receive_only(None, cx);
                }))
            })
    }

    /// Ticks or clears 仅收信 (`None`: the other way round), as a click on it does: the last
    /// test's answer goes (`setTestResult(null)`).
    pub(crate) fn set_add_account_receive_only(&mut self, on: Option<bool>, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_mut() else { return };
        if state.testing || state.submitting {
            return;
        }
        state.receive_only = on.unwrap_or(!state.receive_only);
        state.test_result = None;
        state.test_reveal.set(false);
        cx.notify();
    }

    /// Whether 仅收信 is ticked, 服务器高级设置's text and the test button's, for the
    /// end-to-end run.
    pub(crate) fn add_account_receive_only(&self, cx: &gpui::App) -> Option<(bool, String, String)> {
        let state = self.mail.add_account.as_ref()?;
        Some((state.receive_only, state.advanced_summary(self.lang, cx), state.test_label(self.lang)))
    }

    /// The arrows WebKit draws in a `type="number"` field on macOS (a light box 11 × 14,
    /// 10px from the right): the upper half adds one, the lower half takes one away, within
    /// 1–65535 (the field's `min` and `max`).
    fn port_stepper(&self, field: Field, cx: &Context<Self>) -> Div {
        let t = self.theme();
        let step = |delta: i64| {
            cx.listener(move |app: &mut Self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>| {
                cx.stop_propagation();
                app.step_port(field, delta, window, cx);
            })
        };
        let chevron = |up: bool| {
            let glyph = icon("chevron-down", 12., if t.dark { t.ink_2 } else { t.ink_3 });
            div()
                .absolute()
                .left(px(-0.5))
                .top(px(if up { -2.5 } else { 4.5 }))
                .size(px(12.))
                .child(if up { glyph.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI))) } else { glyph })
        };
        div()
            .absolute()
            .right(px(10.))
            .top(px((32. - 2. - 14.) / 2.))
            .w(px(11.))
            .h(px(14.))
            .rounded(px(3.))
            .bg(if t.dark { rgba(255, 255, 255, 0.08) } else { rgba(0, 0, 0, 0.04) })
            .child(chevron(true))
            .child(chevron(false))
            .child(div().absolute().top_0().left_0().w_full().h(px(7.)).on_mouse_down(MouseButton::Left, step(1)))
            .child(div().absolute().top(px(7.)).left_0().w_full().h(px(7.)).on_mouse_down(MouseButton::Left, step(-1)))
    }

    fn step_port(&mut self, field: Field, delta: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.mail.add_account.as_ref() else { return };
        let input = state.input(field).clone();
        let next = match state.text(field, cx).trim().parse::<i64>() {
            Ok(n) => (n + delta).clamp(1, 65535),
            Err(_) => 1,
        };
        input.update(cx, |input, cx| input.set_text(&next.to_string(), cx));
        window.focus(&input.read(cx).focus_handle(cx), cx);
        self.add_account_input(field, &InputEvent::Changed, window, cx);
    }

    fn add_account_form(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let state = self.mail.add_account.as_ref().expect("open");
        let preset = state.preset.clone().expect("a form has its preset");
        let id = provider_id(&preset.id);
        let gmail = id == "gmail";
        let browser = state.browser_form();
        let custom = id == "customImap";
        let pop3 = state.is_pop3();
        let label = |text: String| {
            div().mb(px(4.)).text_size(px(11.5)).line_height(px(17.25)).text_color(t.ink_2).child(text)
        };
        let small_label = |text: String| {
            div().mb(px(4.)).text_size(px(10.5)).line_height(px(15.75)).text_color(t.ink_3).child(text)
        };
        // The provider's hint, with its help page.
        let help = provider_help_url(&id);
        let info = div()
            .rounded(px(12.))
            .bg(t.wash)
            .px(px(14.))
            .py(px(10.))
            .flex()
            .items_start()
            .gap(px(10.))
            .text_size(px(12.))
            .line_height(px(19.5))
            .text_color(t.ink_2)
            .child(div().mt(px(2.)).child(icon("shield", 16., t.accent)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(lang.t(if gmail && browser {
                        "推荐使用 Google OAuth2 授权登录；也可在开启两步验证后使用 16 位应用专用密码走 IMAP。"
                    } else {
                        &preset.auth_hint
                    }))
                    .when_some(help, |d, url| {
                        d.child(
                            div().flex().child(
                                div()
                                    .id("add-account-help")
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(11.5))
                                    .line_height(px(18.6875))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.accent_text)
                                    .hover(|s| s.underline())
                                    .child(waftmail_mail_view::skip_ink_text(lang.t(if id == "zoho" { "查看 Zoho 官方服务器配置" } else { "查看官方授权码获取入口" })))
                                    .child(icon("external-link", 12., t.accent_text))
                                    .on_click(move |_, _, cx| cx.open_url(url)),
                            ),
                        )
                    }),
            );
        // The two beside each other, or one under the other where their words are long: the
        // buttons under them stay in sight.
        let labelled = |text: &str, choice: Div| {
            div()
                .flex_grow(1.)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .child(div().text_size(px(11.5)).line_height(px(17.25)).text_color(t.ink_2).child(lang.t(text)))
                .child(choice)
        };
        let sync_range = {
            let saved = self.settings.values.sync_window_days;
            let choices: Vec<(String, String)> =
                sync_range_choices(saved).into_iter().map(|(v, l)| (v, sync_range_label(lang, &l))).collect();
            let networks = NETWORKS.map(|(v, l)| (v.to_owned(), lang.t(l))).into();
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(px(24.))
                .gap_y(px(8.))
                .child(labelled("同步邮件范围", self.form_select("sync-range", choices, &sync_range_value(saved), 32., 12.5, false, cx)))
                .child(labelled("网络连接", self.form_select("network", networks, &state.network, 32., 12.5, false, cx)))
        };
        let mut column = div().min_w_0().flex().flex_col().gap(px(12.));
        if browser {
            let busy = state.submitting;
            let enabled = state.sign_in_provider().is_some();
            let leading = busy.then(|| spinner("oauth-spin", 14., gpui::white().into()));
            column = column
                .when(!preset.oauth_configured, |d| {
                    d.child(div().text_size(px(12.)).line_height(px(19.5)).text_color(t.ink_2).child(lang.t("当前版本未启用 Microsoft 登录。")))
                })
                .child(sync_range)
                .child(
                    div().flex().flex_wrap().items_center().justify_end().gap(px(8.)).child(
                        press_button(
                            t,
                            "add-account-oauth",
                            lang.t(if busy { "等待浏览器完成授权…" } else if gmail { "继续使用 Google 登录" } else { "继续使用 Microsoft 登录" }),
                            leading,
                            Variant::Primary,
                            Size::Md,
                            true,
                            Some(20.),
                            !enabled,
                        )
                        .when(gmail, |d| d.track_focus(&state.google_sign_in_focus).focus_visible(|s| s.border_2().border_color(t.ink)))
                        .when(enabled, |d| d.on_click(cx.listener(|app, _, window, cx| app.add_oauth_account(window, cx)))),
                    ),
                );
        } else {
            // Zoho's data centres.
            if id == "zoho" {
                let choices = vec![
                    ("standard".to_owned(), lang.t("标准 .com 服务器")),
                    ("organization".to_owned(), lang.t("付费组织 .com 服务器")),
                    ("custom".to_owned(), lang.t("其他数据中心 · 手动填写")),
                ];
                column = column.child(
                    div().child(label(lang.t("Zoho 服务器配置"))).child(self.form_select("zoho-server", choices, &state.zoho_server, 36., 13., true, cx)),
                );
            }
            // The address.
            let own = provider_domains(&id);
            let domain_fixed = own.is_some() && state.fixed_domain.is_some();
            let email_error = state.email_touched && !state.email.trim().is_empty() && !state.valid_email();
            let domain_button = state.fixed_domain.clone().filter(|_| domain_fixed).map(|domain| {
                let bounds = state.bounds.clone();
                let own: Vec<String> = own.unwrap_or_default().iter().map(|d| d.to_string()).collect();
                let open = state.popup.as_ref().is_some_and(|p| p.id == "address-domain");
                let current = domain.clone();
                div()
                    .id("address-domain")
                    .relative()
                    .mr(px(4.))
                    .h(px(28.))
                    .flex_none()
                    .max_w(relative_width(0.55))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .rounded(px(6.))
                    .pl(px(6.))
                    .pr(px(4.))
                    .text_color(if open { t.ink } else { t.ink_2 })
                    .when(open, |d| d.bg(t.wash))
                    .hover(|s| s.bg(t.wash).text_color(t.ink))
                    .child(div().min_w_0().truncate().child(format!("@{domain}")))
                    // `group-data-[state=open]/domain:rotate-180`.
                    .child(icon("chevron-down", 12., t.ink_3).when(open, |i| i.with_transformation(gpui::Transformation::rotate(gpui::radians(std::f32::consts::PI)))))
                    .child(canvas(move |b, _, _| { bounds.borrow_mut().insert("address-domain", b); }, |_, _, _, _| {}).absolute().top_0().left_0().size_full())
                    .on_click(cx.listener(move |app, _, window, cx| {
                        let mut choices: Vec<(String, String)> = own.iter().map(|d| (d.clone(), format!("@{d}"))).collect();
                        choices.push(("\u{0}other".into(), app.lang.t("其他域名…")));
                        app.open_add_account_popup("address-domain", choices, current.clone(), true, window, cx)
                    }))
            });
            let focused_email = state.focused == Some(Field::Email);
            let email_box = div()
                .flex_1()
                .min_w_0()
                .h(px(36.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .border_1()
                .border_color(if focused_email { t.accent } else { t.border })
                .bg(t.surface)
                .child(div().flex_1().min_w_0().px(px(12.)).child(state.input(Field::Email).clone()))
                .children(domain_button);
            let detect = custom.then(|| {
                let enabled = !state.detecting && state.valid_email() && mail_domain(&state.email).is_some();
                let leading = if state.detecting {
                    spinner("detect-spin", 14., t.ink)
                } else {
                    icon("sparkles", 14., t.ink).into_any_element()
                };
                press_button(
                    t,
                    "add-account-detect",
                    lang.t(if state.detecting { "探测中…" } else { "探测" }),
                    Some(leading),
                    Variant::Subtle,
                    Size::Md,
                    false,
                    None,
                    !enabled,
                )
                .when(enabled, |d| d.on_click(cx.listener(|app, _, window, cx| app.autoconfig(window, cx))))
            });
            let notice = custom.then(|| state.detection_notice(lang, cx)).flatten().map(|(tone, text)| {
                let color = match tone {
                    Tone::Success => t.green,
                    Tone::Warning => t.amber,
                    Tone::Neutral => t.ink_3,
                };
                div()
                    .mt(px(6.))
                    .flex()
                    .items_start()
                    .gap(px(6.))
                    .text_size(px(11.5))
                    .line_height(px(16.675))
                    .text_color(color)
                    .child(div().mt(px(1.)).child(icon(if tone == Tone::Success { "check-circle2" } else { "alert-circle" }, 14., color)))
                    .child(div().min_w_0().break_words().child(text))
            });
            let detected = state.detected(cx).cloned();
            let use_pop3 = (custom && !pop3)
                .then_some(())
                .and(detected.as_ref().filter(|d| d.pop3_only && d.pop3_host.is_some() && d.pop3_port.is_some()))
                .map(|_| {
                    div().mt(px(6.)).flex().child(
                        div()
                            .id("use-pop3")
                            .text_size(px(11.5))
                            .line_height(px(17.25))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.accent)
                            .hover(|s| s.underline())
                            .child(waftmail_mail_view::skip_ink_text(lang.t("使用 POP3 继续")))
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(state) = app.mail.add_account.as_mut() {
                                    state.pop3 = true;
                                    state.advanced.set(true);
                                    state.test_result = None;
                                    state.test_reveal.set(false);
                                }
                                cx.notify();
                            })),
                    )
                });
            let switch = custom
                .then(|| {
                    detected.as_ref().and_then(|d| d.provider.clone()).filter(|p| matches!(p, ProviderKind::Outlook | ProviderKind::Gmail))
                })
                .flatten()
                .and_then(|kind| self.mail.presets.iter().find(|p| p.id == kind).cloned())
                .map(|other| {
                    let other_id = provider_id(&other.id);
                    let domain = state.detection.as_ref().and_then(|(e, _)| mail_domain(e)).unwrap_or_default();
                    let text = if other_id == "outlook" {
                        lang.tf("{0} 的邮箱由 Microsoft 365 托管，通常需要用浏览器登录。", &[&domain])
                    } else if other.oauth_configured {
                        lang.tf("{0} 的邮箱由 Google Workspace 托管，建议用浏览器登录。", &[&domain])
                    } else {
                        lang.tf("{0} 的邮箱由 Google 托管，可以尝试使用 Gmail 应用专用密码。", &[&domain])
                    };
                    let choose = other_id.clone();
                    div()
                        .mt(px(6.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_x(px(8.))
                        .gap_y(px(4.))
                        .text_size(px(11.5))
                        .line_height(px(16.675))
                        .text_color(t.ink_2)
                        .child(text)
                        .child(
                            div()
                                .id("switch-provider")
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(t.accent_text)
                                .hover(|s| s.underline())
                                .child(provider_icon(&other_id, 13., t))
                                .child(waftmail_mail_view::skip_ink_text(lang.tf("改用 {0} 登录", &[&lang.t(&other.name)])))
                                .on_click(cx.listener(move |app, _, window, cx| app.choose_preset(&choose, window, cx))),
                        )
                });
            column = column.child(
                div()
                    .child(label(lang.t("邮箱地址")))
                    .child(div().flex().gap(px(6.)).child(email_box).children(detect))
                    .when(email_error, |d| {
                        d.child(div().mt(px(4.)).text_size(px(12.)).line_height(px(16.)).text_color(t.red).child(lang.t("请输入完整的邮箱地址。")))
                    })
                    .children(notice)
                    .children(use_pop3)
                    .children(switch),
            );
            // The password.
            let visible = state.show_password;
            let password_box = self.form_box(Field::Password, 36., 12., 40., false).children(probe("add-account-password")).child(
                div()
                    .id("add-account-eye")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(if visible { "eye-off" } else { "eye" }, 16., t.ink_3))
                    .tooltip(crate::compose::tooltip::tip(lang.t(if visible { "隐藏密码" } else { "显示密码" }), t, t.dark))
                    .tooltip_show_delay(crate::compose::tooltip::DELAY)
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(state) = app.mail.add_account.as_mut() {
                            state.show_password = !state.show_password;
                            let secret = !state.show_password;
                            state.input(Field::Password).update(cx, |input, cx| {
                                input.secret = secret;
                                cx.notify();
                            });
                        }
                        cx.notify();
                    })),
            );
            column = column.child(
                div()
                    .child(label(lang.t(if gmail { "应用专用密码" } else { "密码 / 授权码 / App 专用密码" })))
                    .child(password_box)
                    .child(
                        div().mt(px(6.)).text_size(px(11.)).line_height(px(16.5)).text_color(t.ink_3).child(lang.t(if pop3 {
                            "POP3 收件保留服务器副本，已读、归档和删除只在本机生效。"
                        } else {
                            "连接并同步后会自动从邮箱读取您的发件人显示名称，也可随时在设置中修改"
                        })),
                    ),
            );
            column = column.child(self.receive_only_box(cx));
            // The servers.
            if !gmail {
                let receive_only = state.receive_only;
                let summary = state.advanced_summary(lang, cx);
                let open = state.advanced.shown;
                let ports_valid = state.ports_valid(cx);
                let incoming_security = if pop3 {
                    if state.pop3_security == Pop3Security::Tls { "tls" } else { "starttls" }
                } else if state.imap_tls {
                    "tls"
                } else {
                    "starttls"
                };
                let security = |id: &'static str, value: &str, pop: bool, cx: &mut Context<Self>| {
                    let choices = vec![
                        ("tls".to_owned(), "SSL / TLS".to_owned()),
                        ("starttls".to_owned(), if pop { "STLS".to_owned() } else { "STARTTLS".to_owned() }),
                    ];
                    self.form_select(id, choices, value, 32., 12., true, cx)
                };
                let incoming_security = security("incoming-security", incoming_security, pop3, cx);
                let smtp_security = security("smtp-security", &state.smtp_tls.clone(), false, cx);
                let port_field = |field: Field, title: String| {
                    let value = state.text(field, cx);
                    let invalid = !valid_port(&value);
                    div()
                        .min_w_0()
                        .child(small_label(title))
                        .child(self.form_box(field, 32., 10., 10., invalid).child(self.port_stepper(field, cx)))
                        .when(invalid, |d| {
                            d.child(
                                div().mt(px(4.)).text_size(px(12.)).line_height(px(16.)).text_color(t.red).child(lang.t("请输入 1 到 65535 之间的整数。")),
                            )
                        })
                };
                let cell = |child: Div| div().flex_1().min_w_0().child(child);
                let grid = div()
                    .pt(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(8.))
                            .child(cell(
                                div()
                                    .child(small_label(lang.t(if pop3 { "POP3 主机" } else { "IMAP 主机" })))
                                    .child(self.form_box(if pop3 { Field::Pop3Host } else { Field::ImapHost }, 32., 10., 10., false)),
                            ))
                            .child(cell(port_field(
                                if pop3 { Field::Pop3Port } else { Field::ImapPort },
                                lang.t(if pop3 { "POP3 端口" } else { "IMAP 端口" }),
                            )))
                            .child(cell(div().child(small_label(lang.t(if pop3 { "POP3 加密" } else { "IMAP 加密" }))).child(incoming_security))),
                    )
                    // 仅收信: no outgoing server to fill in.
                    .when(!receive_only, |grid| {
                        grid.child(
                            div()
                                .flex()
                                .items_start()
                                .gap(px(8.))
                                .child(cell(
                                    div()
                                        .child(small_label(lang.t("SMTP 主机")))
                                        .child(self.form_box(Field::SmtpHost, 32., 10., 10., false).children(probe("add-account-smtp-host"))),
                                ))
                                .child(cell(port_field(Field::SmtpPort, lang.t("SMTP 端口"))))
                                .child(cell(div().child(small_label(lang.t("SMTP 加密"))).child(smtp_security))),
                        )
                    })
                    // 登录用户名: for servers that sign their users in by a directory name
                    // (an Exchange `域\用户名`) while mail is sent from the address. It signs
                    // in for receiving too, so it stays with 仅收信.
                    .when(custom, |grid| {
                        grid.child(
                            div()
                                .child(small_label(lang.t("登录用户名（可选）")))
                                .child(self.form_box(Field::LoginName, 32., 10., 10., false).children(probe("add-account-login-name")))
                                .child(
                                    div()
                                        .mt(px(4.))
                                        .text_size(px(10.5))
                                        .line_height(px(15.75))
                                        .text_color(t.ink_3)
                                        .child(lang.t("服务器的登录名与邮箱地址不同时填写，例如 域\\用户名。发件人仍是邮箱地址。")),
                                ),
                        )
                    });
                let protocol = custom.then(|| {
                    let choices = vec![("imap".to_owned(), "IMAP".to_owned()), ("pop3".to_owned(), "POP3".to_owned())];
                    div()
                        .pt(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_size(px(10.5))
                        .line_height(px(15.75))
                        .text_color(t.ink_3)
                        .child(lang.t("收信协议"))
                        .child(self.form_select("incoming-protocol", choices, if pop3 { "pop3" } else { "imap" }, 28., 12., false, cx))
                });
                let panel = div().children(protocol).child(grid).into_any_element();
                let advanced = state.advanced.render("add-account-advanced", panel, Duration::from_millis(160));
                column = column.child(
                    div()
                        .pt(px(4.))
                        .child(
                            // The inline-flex button sits on a line of the page's 16px / 1.5
                            // text, which is 4px taller than the button.
                            div().flex().pb(px(4.)).child(
                                div()
                                    .id("add-account-advanced")
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(11.5))
                                    .line_height(px(17.25))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.ink_3)
                                    .hover(|s| s.text_color(t.ink))
                                    .child(icon(if open { "chevron-down" } else { "chevron-right" }, 14., t.ink_3))
                                    .child(summary)
                                    .on_click(cx.listener(|app, _, _, cx| {
                                        if let Some(state) = app.mail.add_account.as_mut() {
                                            let shown = !state.advanced.shown;
                                            state.advanced.set(shown);
                                        }
                                        cx.notify();
                                    })),
                            ),
                        )
                        .when(!open && !ports_valid, |d| {
                            d.child(div().mt(px(4.)).text_size(px(12.)).line_height(px(16.)).text_color(t.red).child(lang.t("请展开服务器设置并检查端口。")))
                        })
                        .children(advanced),
                );
            }
            // What the test or the addition found.
            if let Some((ok, message)) = state.test_result.clone() {
                let (bg, color) = if ok { (rgba(22, 163, 74, 0.1), t.green) } else { (rgba(229, 72, 77, 0.1), t.red) };
                let result = div()
                    .rounded(px(12.))
                    .px(px(12.))
                    .py(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .bg(bg)
                    .text_color(color)
                    .child(icon(if ok { "check-circle2" } else { "alert-circle" }, 16., color))
                    .child(div().min_w_0().child(lang.diagnostic(&message)))
                    .into_any_element();
                column = column.children(state.test_reveal.render("add-account-result", result, Duration::from_millis(160)));
            }
            column = column.child(sync_range);
            let ready = state.can_add_password(cx);
            let test_leading = state.testing.then(|| spinner("test-spin", 14., t.ink));
            let add_leading = state.submitting.then(|| spinner("add-spin", 14., gpui::white().into()));
            column = column.child(
                div()
                    .pt(px(8.))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        press_button(
                            t,
                            "add-account-test",
                            state.test_label(lang),
                            test_leading,
                            Variant::Subtle,
                            Size::Md,
                            true,
                            None,
                            !ready,
                        )
                        .children(probe("add-account-test"))
                        .when(ready, |d| d.on_click(cx.listener(|app, _, window, cx| app.test_add_account(window, cx)))),
                    )
                    .child(
                        press_button(
                            t,
                            "add-account-submit",
                            if state.submitting {
                                lang.t("正在验证并保存…")
                            } else {
                                lang.t(if gmail { "连接" } else { "添加邮箱" })
                            },
                            add_leading,
                            Variant::Primary,
                            Size::Md,
                            true,
                            Some(20.),
                            !ready,
                        )
                        .children(probe("add-account-submit"))
                        .when(ready, |d| d.on_click(cx.listener(|app, _, window, cx| app.add_password_account(window, cx)))),
                    ),
            );
        }
        let _ = window;
        let mut form = div().flex().flex_col().gap(px(16.)).text_size(px(13.)).line_height(px(19.5));
        if gmail && preset.oauth_configured {
            let mut methods = div().flex().flex_wrap().gap(px(6.));
            for (app_password, button_id, title) in [
                (false, "gmail-browser", "Google 浏览器登录"),
                (true, "gmail-password", "应用专用密码 (IMAP)"),
            ] {
                let selected = state.gmail_app_password == app_password;
                let busy = state.testing || state.submitting;
                let variant = if selected { Variant::Subtle } else { Variant::Ghost };
                methods = methods.child(
                    press_button(t, button_id, lang.t(title), None, variant, Size::Sm, true, None, busy)
                        .track_focus(if app_password { &state.imap_method_focus } else { &state.google_method_focus })
                        .focus_visible(|s| s.border_1().border_color(t.accent).text_color(t.accent_text))
                        .when(!busy && !selected, |d| {
                            d.on_click(cx.listener(move |app, _, window, cx| app.switch_gmail_method(app_password, window, cx)))
                        }),
                );
            }
            form = form.child(methods);
        } else if gmail && waftmail_core::GMAIL_OAUTH_APPROVED {
            form = form.child(div().text_size(px(12.)).text_color(t.ink_2).child(lang.t("当前版本未启用 Google 登录。")));
        }
        let form = form.child(info);
        if gmail && !browser {
            form.child(div().flex().items_start().gap(px(16.)).child(column.flex_1()).child(self.gmail_guide(cx)))
        } else {
            form.child(column)
        }
    }

    /// `GmailAppPasswordGuide`: Google's two pages for an app password, beside the form.
    fn gmail_guide(&self, cx: &mut Context<Self>) -> Div {
        let t = self.theme();
        let lang = self.lang;
        let _ = cx;
        let steps = [
            ("开启两步验证", "https://myaccount.google.com/signinoptions/two-step-verification"),
            ("创建应用专用密码", "https://myaccount.google.com/apppasswords"),
        ];
        div()
            .w(px(220.))
            .flex_none()
            .rounded(px(12.))
            .bg(t.wash)
            .p(px(16.))
            .text_size(px(12.))
            .line_height(px(19.5))
            .text_color(t.ink_2)
            .child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.ink).child(lang.t("如何获取应用专用密码？")))
            .child(div().mt(px(8.)).flex().flex_col().gap(px(8.)).children(steps.into_iter().enumerate().map(|(ix, (title, url))| {
                div()
                    .flex()
                    .child(div().w(px(16.)).flex_none().child(format!("{}.", ix + 1)))
                    .child(
                        div()
                            .id(("gmail-step", ix))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.accent_text)
                            .hover(|s| s.underline())
                            .child(waftmail_mail_view::skip_ink_text(lang.t(title)))
                            .child(icon("external-link", 12., t.accent_text))
                            .on_click(move |_, _, cx| cx.open_url(url)),
                    )
            })))
            .child(div().mt(px(12.)).child(lang.t("在 Google 页面输入应用名称 Waft 并生成密码，再把 16 位密码粘贴到这里。")))
            .child(div().mt(px(8.)).text_color(t.ink_3).child(lang.t("某些工作或学校账号及启用高级保护的账号可能无法创建应用专用密码。")))
    }

    /// The open list: a select's (the system pop-up menu, its chosen item over the select),
    /// or the address domain menu (under its button, aligned to its right edge).
    fn render_add_account_popup(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.mail.add_account.as_ref()?;
        let popup = state.popup.as_ref()?;
        let t = self.theme();
        let viewport = window.viewport_size();
        let anchor = popup.anchor;
        let id = popup.id;
        let layer = div()
            .id("add-account-popup-layer")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(state) = app.mail.add_account.as_mut() {
                        state.popup = None;
                    }
                    cx.notify();
                }),
            );
        if popup.menu {
            // `min-w-[188px] rounded-[14px] p-1.5 text-[13px]`, `sideOffset={6}`, `align="end"`.
            let items: Vec<AnyElement> = popup
                .choices
                .iter()
                .enumerate()
                .flat_map(|(ix, (value, label))| {
                    let lit = ix == popup.highlighted;
                    let chosen = *value == popup.current;
                    let other = value.starts_with('\u{0}');
                    let value = value.clone();
                    let separator = other.then(|| div().mx(px(4.)).my(px(4.)).h(px(1.)).bg(t.border_subtle).into_any_element());
                    let item = div()
                        .id(("domain-choice", ix))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(9.))
                        .px(px(10.))
                        .py(px(6.))
                        .text_size(px(13.))
                        .line_height(px(19.5))
                        .text_color(if lit { gpui::white().into() } else { t.ink })
                        .when(lit, |d| d.bg(t.accent))
                        .child(
                            div()
                                .size(px(14.))
                                .flex_none()
                                .when(chosen && !other, |d| d.child(icon("check", 14., if lit { gpui::white().into() } else { t.ink }))),
                        )
                        .child(div().flex_1().child(label.clone()))
                        .on_mouse_move(cx.listener(move |app, _, _, cx| {
                            if let Some(p) = app.mail.add_account.as_mut().and_then(|s| s.popup.as_mut()) {
                                if p.highlighted != ix {
                                    p.highlighted = ix;
                                    cx.notify();
                                }
                            }
                        }))
                        .on_click(cx.listener(move |app, _, window, cx| app.choose_in_add_account(id, value.clone(), window, cx)))
                        .into_any_element();
                    separator.into_iter().chain(std::iter::once(item))
                })
                .collect();
            let width = 188f32.max(f32::from(anchor.size.width));
            let right = (f32::from(viewport.width) - f32::from(anchor.right())).max(6.);
            return Some(
                layer
                    .child(
                        div()
                            .id("address-domain-menu")
                            .absolute()
                            .top(px(f32::from(anchor.bottom()) + 6.))
                            .right(px(right))
                            .min_w(px(width))
                            .p(px(6.))
                            .rounded(px(14.))
                            .bg(Theme::over(t.menu_bg, if t.dark { gpui::rgb(0x22242b) } else { gpui::rgb(0xffffff) }))
                            .shadow(shadows(&t.menu_shadow))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .children(items),
                    )
                    .into_any_element(),
            );
        }
        const ITEM: f32 = crate::app::settings::SELECT_ITEM;
        const PAD: f32 = crate::app::settings::SELECT_PAD;
        let widest = popup
            .choices
            .iter()
            .map(|(_, l)| crate::compose::exact::text_width(window, l, 13., FontWeight::NORMAL))
            .fold(0., f32::max);
        let width = (widest + 22. + 20. + 2. * PAD).max(f32::from(anchor.size.width) + 10.).ceil();
        let height = popup.choices.len() as f32 * ITEM + 2. * PAD;
        // By the value it has, not the highlighted row: see `select_list_top`.
        let chosen = popup.choices.iter().position(|(value, _)| *value == popup.current).unwrap_or(0);
        let top = crate::app::settings::select_list_top(f32::from(anchor.top()), f32::from(anchor.size.height), chosen, height, f32::from(viewport.height));
        let left = (f32::from(anchor.left()) - 22. + 8. - PAD).max(6.).min(f32::from(viewport.width) - width - 6.);
        let items = popup.choices.iter().enumerate().map(|(ix, (value, label))| {
            let lit = ix == popup.highlighted;
            let chosen = *value == popup.current;
            let value = value.clone();
            div()
                .id(("add-account-choice", ix))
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
                .when(lit, |d| d.bg(gpui::rgb(0x007aff)))
                .when(chosen, |d| {
                    d.child(div().absolute().left(px(6.)).top(px(5.)).child(icon("check", 12., if lit { gpui::white().into() } else { t.ink })))
                })
                .child(label.clone())
                .on_mouse_move(cx.listener(move |app, _, _, cx| {
                    if let Some(p) = app.mail.add_account.as_mut().and_then(|s| s.popup.as_mut()) {
                        if p.highlighted != ix {
                            p.highlighted = ix;
                            cx.notify();
                        }
                    }
                }))
                .on_click(cx.listener(move |app, _, window, cx| app.choose_in_add_account(id, value.clone(), window, cx)))
        });
        Some(
            layer
                .child(
                    div()
                        .id("add-account-select")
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
                .into_any_element(),
        )
    }

    // ------------------------------------------------------------------ demos and tests

    /// `--demo add-account…` and `--demo strip-…` (ui-reference's `openAccountDemo`), the
    /// motion over: the providers; a provider's form (`add-account-qq`, `-customImap`,
    /// `-outlook`, `-gmail`, `-zoho`); 自定义邮箱 typed in and refused by 测试收发连接
    /// (`-result`, the sample mailbox's answer shown as the server's); QQ 邮箱's domain menu
    /// (`-domains`); 自定义邮箱 typed in with 仅收信 ticked (`-receive-only`). The strip:
    /// Lumen's password refused (`strip-reauth`), with 更新密码 open (`strip-password`, and
    /// `strip-password-receive-only` for a 仅收信 Lumen that never synced), Alex Chen's sync
    /// under way (`strip-syncing`).
    pub(crate) fn account_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(rest) = demo.strip_prefix("strip-") {
            return self.strip_demo(rest, window, cx);
        }
        self.open_add_account(window, cx);
        if let Some(state) = self.mail.add_account.as_mut() {
            state.still = true;
        }
        let preset = match demo {
            "add-account" => return,
            "add-account-result" | "add-account-receive-only" => "customImap",
            "add-account-domains" => "qq",
            other => other.trim_start_matches("add-account-"),
        };
        self.choose_preset(preset, window, cx);
        if let Some(state) = self.mail.add_account.as_mut() {
            state.advanced.settle();
        }
        match demo {
            "add-account-result" => {
                self.fill_add_account("alex@lumen.example", "not-the-password", Some(("imap.lumen.example", 993, "smtp.lumen.example", 465)), cx);
                if let Some(state) = self.mail.add_account.as_mut() {
                    state.test_result = Some((false, "邮箱服务器拒绝了密码或授权码: AUTHENTICATIONFAILED".into()));
                    state.test_reveal = Reveal::new(true);
                }
            }
            "add-account-receive-only" => {
                self.fill_add_account("alex@lumen.example", "lumen-app-password", None, cx);
                self.set_field(Field::ImapHost, "imap.lumen.example", cx);
                self.set_add_account_receive_only(Some(true), cx);
            }
            // The menu opens under its button once the form has been drawn.
            "add-account-domains" => {
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(Duration::from_millis(600)).await;
                    let _ = this.update_in(cx, |app, window, cx| {
                        let Some(state) = app.mail.add_account.as_ref() else { return };
                        let domain = state.fixed_domain.clone().unwrap_or_default();
                        let mut choices: Vec<(String, String)> =
                            provider_domains("qq").unwrap_or_default().iter().map(|d| (d.to_string(), format!("@{d}"))).collect();
                        choices.push(("\u{0}other".into(), app.lang.t("其他域名…")));
                        app.open_add_account_popup("address-domain", choices, domain, true, window, cx);
                    });
                })
                .detach();
            }
            _ => {}
        }
        cx.notify();
    }

    /// Fills the form as typed (the end-to-end run and the screenshots): the address, the
    /// password and, when given, the servers.
    pub(crate) fn fill_add_account(&mut self, email: &str, password: &str, servers: Option<(&str, u16, &str, u16)>, cx: &mut Context<Self>) {
        if let Some((imap, imap_port, smtp, smtp_port)) = servers {
            self.set_field(Field::ImapHost, imap, cx);
            self.set_field(Field::ImapPort, &imap_port.to_string(), cx);
            self.set_field(Field::SmtpHost, smtp, cx);
            self.set_field(Field::SmtpPort, &smtp_port.to_string(), cx);
        }
        self.set_field(Field::Email, email, cx);
        self.type_address(email.to_owned(), cx);
        self.set_field(Field::Password, password, cx);
        cx.notify();
    }

    /// What the form shows of a test or an addition, for the end-to-end run.
    pub(crate) fn add_account_result(&self) -> Option<(bool, String)> {
        self.mail.add_account.as_ref().and_then(|s| s.test_result.clone())
    }

    /// The password field's input, for the end-to-end run's input method.
    pub(crate) fn add_account_password_input(&self) -> Option<Entity<TextInput>> {
        self.mail.add_account.as_ref().map(|s| s.input(Field::Password).clone())
    }

    /// Whether 添加并同步 (or 测试收发连接) has started.
    pub(crate) fn add_account_sent(&self) -> bool {
        self.mail.add_account.as_ref().is_some_and(|s| s.testing || s.submitting)
    }

    pub(crate) fn add_account_busy(&self) -> bool {
        self.mail.add_account.as_ref().is_some_and(|s| s.testing || s.submitting || s.detecting)
    }

    pub(crate) fn test_add_account_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.test_add_account(window, cx);
    }
}

/// A percentage of the parent's width (`max-w-[55%]`).
fn relative_width(share: f32) -> gpui::Length {
    gpui::relative(share).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gmail_tab_cycles_through_only_the_visible_method_and_fields() {
        use GmailFocus::*;
        for (imap, order) in [(false, vec![Google, Imap, SignIn]), (true, vec![Google, Imap, Email, Password])] {
            assert_eq!(gmail_tab(None, imap, false), Google);
            assert_eq!(gmail_tab(None, imap, true), *order.last().unwrap());
            for (index, &current) in order.iter().enumerate() {
                let next = gmail_tab(Some(current), imap, false);
                assert_eq!(next, order[(index + 1) % order.len()]);
                assert_eq!(gmail_tab(Some(next), imap, true), current);
            }
        }
    }

    #[test]
    fn gmail_gallery_offers_only_app_passwords_pending_approval() {
        let gmail = waftmail_core::Core::provider_presets().into_iter().find(|p| p.id == ProviderKind::Gmail).unwrap();
        assert!(!gmail.oauth_configured);
        assert!(!uses_browser(&gmail, false));
        assert!(!uses_browser(&gmail, true));
        assert_eq!(short_label("gmail"), Some(("Gmail", Some("应用专用密码"))));
    }

    #[test]
    fn gmail_defaults_to_google_when_configured_and_still_offers_imap() {
        let mut gmail = waftmail_core::Core::provider_presets().into_iter().find(|p| p.id == ProviderKind::Gmail).unwrap();
        gmail.oauth_configured = true;
        assert!(uses_browser(&gmail, false));
        assert!(!uses_browser(&gmail, true));
        gmail.oauth_configured = false;
        assert!(!uses_browser(&gmail, false));
        assert!(!uses_browser(&gmail, true));
    }

    /// 仅收信 sends the servers as AddAccountModal's `passwordServerConfig` does:
    /// `receiveOnly` and an empty outgoing server; clear, the config as filled in.
    #[test]
    fn receive_only_drops_the_outgoing_server() {
        let filled = ServerConfig {
            imap_host: "imap.lumen.example".into(),
            imap_port: 993,
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "smtp.lumen.example".into(),
            smtp_port: 465,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
            login_name: None,
        };
        assert_eq!(receiving_only(false, filled.clone()), filled);
        let sent = serde_json::to_value(receiving_only(true, filled)).unwrap();
        assert_eq!(
            sent,
            serde_json::json!({
                "imapHost": "imap.lumen.example", "imapPort": 993, "imapTls": true, "receiveOnly": true,
                "smtpHost": "", "smtpPort": 0, "smtpTls": "", "needsImapId": false, "oauthClientId": null,
            })
        );
    }

    #[test]
    fn addresses_split_at_the_providers_own_domains() {
        let qq = provider_domains("qq");
        assert_eq!(address_parts("alex@QQ.com ", qq), Some(("alex".into(), "qq.com".into())));
        assert_eq!(address_parts("alex@example.com", qq), None);
        assert_eq!(address_parts("@qq.com", qq), None);
        assert_eq!(address_parts("alex@qq.com", None), None);
        assert_eq!(join_address(" alex ", "qq.com"), "alex@qq.com");
        assert_eq!(join_address("  ", "qq.com"), "");
    }

    #[test]
    fn addresses_and_ports_are_checked_as_the_form_checks_them() {
        assert!(valid_email("a@b"));
        assert!(!valid_email("a@b@c"));
        assert!(!valid_email("a b@c"));
        assert!(!valid_email("<a>@c"));
        assert!(!valid_email("@c"));
        assert_eq!(mail_domain("a@Example.COM."), Some("example.com".into()));
        assert_eq!(mail_domain("a@localhost"), None);
        assert!(valid_port("993") && valid_port(" 25 ") && valid_port("65535"));
        assert!(!valid_port("") && !valid_port("0") && !valid_port("65536") && !valid_port("99.5") && !valid_port("abc"));
    }

    #[test]
    fn the_sync_ranges_keep_a_saved_one_not_offered() {
        let values: Vec<String> = sync_range_choices(Some(14)).into_iter().map(|(v, _)| v).collect();
        assert_eq!(values, ["14", "30", "90", "365", "all"]);
        assert_eq!(sync_range_choices(None).len(), 4);
        assert_eq!(sync_range_value(None), "all");
        assert_eq!(sync_range_days("all"), None);
        assert_eq!(sync_range_days("90"), Some(90));
    }
}
