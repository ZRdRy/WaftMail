//! The main window's side of the mail protocol layer (`waftmail-core`'s `Core::start_mail`):
//! what App.tsx and the store do with the app's events, and the sync controls MessageList.tsx
//! and Sidebar.tsx show.
//!
//! - Start-up: the mail code starts for a real data directory (`--data-dir`, not the seeded
//!   sample mailbox), with the credential store main.rs chose (`--keychain`).
//! - `waftmail://data-changed`: changes are gathered for 70 ms, then the lists, folders,
//!   counts and the open conversation are read again (`refreshAll`), keeping the selection
//!   and the list's scroll position.
//! - `waftmail://sync-status`: the latest status of each account (`setSyncStatus`), shown by
//!   the list's sync button, the strip under the list and the account switcher's dot.
//! - `waftmail://delivery`: how a send ended, as a toast; `finishCompose`'s 撤销发送 countdown.
//! - `waftmail://new-mail`: the desktop shows an OS notification; here only a log line.
//! - `useMessageBody` for a body kept only on the server (removed by storage cleanup): it is
//!   downloaded again while the reader says 正在加载邮件正文….
//! - 立即同步 (`syncNow`), 重新授权 (`reauthorizeAccount`).
//! - The account dialogs: 添加邮箱账号 (`add_account.rs`) and 更新密码 (`password_form.rs`);
//!   Settings › 账号 draws its page from what is gathered here (`AccountDetails`).

pub(crate) mod add_account;
pub(crate) mod controls;
pub(crate) mod password_form;
mod oauth_e2e;
mod accounts_e2e;
// The sample mailbox leaving once a real one is added (`forgetAccounts`).
mod samples_e2e;
pub(crate) mod probe;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
use futures::future::BoxFuture;
use futures::StreamExt;
use gpui::{
    div, percentage, prelude::*, px, Animation, AnimationExt, AnyElement, AsyncWindowContext, Context,
    Task, Transformation, WeakEntity, Window,
};
use waftmail_core::models::{MessageDetail, OutgoingServer, Pop3Security, ProviderKind, ProviderPreset, SendOutcome, SendResponse, SyncStatusPayload};
use waftmail_core::{CredentialStore, DataChange, MailEvent, MailOptions};

use super::toast::ToastKind;
use super::{MenuAction, WaftApp};
use crate::compose::{ComposePartial, Queued};
use crate::model::{Mailbox, ThreadAction};
use crate::widgets::{icon, seg};

/// How long data changes are gathered before the window reads again (App.tsx).
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(70);

/// What the sync controls and the 撤销发送 toast ask for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MailAction {
    /// `syncNow(accountId)`: one mailbox, or all of them.
    SyncNow(Option<String>),
    /// 去处理: Settings › 账号, where paused changes are resolved.
    OpenAccountSettings,
    /// 重新授权: the account's browser sign-in again (`reauthorizeAccount`).
    Reauthorize(String),
    /// 撤销发送 on the countdown toast (`undoScheduledDelivery`).
    UndoSend(String),
    /// 添加邮箱账号 (`setAddAccountOpen(true)`), from the sidebar, the palette and Settings.
    OpenAddAccount,
}

/// What the account dialogs and Settings › 账号 show of a mailbox (the app's `Account`), beyond
/// what the window's own list keeps.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AccountDetails {
    pub id: String,
    pub email: String,
    pub display_name: String,
    /// `ProviderKind` as the app writes it (`gmail`, `customImap`, …).
    pub provider: String,
    /// `oauth` or `password`.
    pub auth_method: String,
    pub color: String,
    pub signature: String,
    pub needs_reauth: bool,
    /// When it last synced, in milliseconds.
    pub last_synced_at: Option<i64>,
    /// The incoming server (POP3's when it fetches with POP3) and the SMTP server.
    pub incoming_host: String,
    pub smtp_host: String,
    /// The incoming server as its panel in 账号 shows it: `IMAP · imap.example.com:993 · SSL / TLS`.
    pub incoming_server: String,
    /// The SMTP server it sends through; `None` for a 仅收信 mailbox.
    pub outgoing: Option<OutgoingServer>,
    pub pop3: bool,
    /// 仅收信 (`serverConfig.receiveOnly`): it has no outgoing server.
    pub receive_only: bool,
    /// 登录用户名 (`serverConfig.loginName`): what signs in when it is not the address, else
    /// empty.
    pub login_name: String,
}

impl AccountDetails {
    /// Whether it sends through an SMTP server of its own, which 服务器与网络 can change: a mailbox
    /// signed in with a password. The browser sign-ins send through their provider's service.
    pub(crate) fn sets_servers(&self) -> bool {
        self.auth_method == "password" && self.connects()
    }

    /// Whether there is a mailbox on a server behind it, which 网络连接 is about.
    pub(crate) fn connects(&self) -> bool {
        self.provider != "demo"
    }
}

/// `ProviderKind` as the app writes it.
pub(crate) fn provider_id(kind: &ProviderKind) -> String {
    serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// The sample mailboxes' servers as a demo set them (the reference window's `serverConfig`
/// and `lastSyncedAt`): 仅收信 ones, and ones that have never synced.
#[derive(Default)]
pub(crate) struct SampleServers {
    pub receive_only: HashSet<String>,
    pub never_synced: HashSet<String>,
}

/// What the strip under the list says, kept to draw it while it closes.
#[derive(Clone, Debug, PartialEq)]
enum StripView {
    /// A mailbox waits for a new password or sign-in.
    SignIn { account: AccountDetails },
    Status { text: String, progress: Option<String>, retry: Option<(String, MailAction)>, over_empty_list: bool },
}

/// The strip's motion: its height animates as it appears and goes (`duration: 0.16`).
struct StripMotion {
    reveal: controls::Reveal,
    last: Option<StripView>,
    seen: bool,
}

/// A body being downloaded for the reader.
struct BodyJob {
    thread_id: String,
    message_id: String,
    version: i64,
    download: BoxFuture<'static, Result<String, String>>,
}

pub(crate) struct MailState {
    /// `syncStatus`: the latest status of each account, in the order they first reported.
    pub(super) statuses: Vec<SyncStatusPayload>,
    /// `syncRequests`: the 立即同步 runs under way (`None`: all mailboxes).
    sync_requests: HashSet<Option<String>>,
    /// Changes heard since the last refresh, and whether one said "everything".
    changes: Vec<DataChange>,
    refresh_everything: bool,
    refresh_timer: Option<Task<()>>,
    /// `reauthorizingId`: one browser sign-in at a time.
    reauthorizing: Option<String>,
    bodies: UnboundedSender<BodyJob>,
    /// Bodies being downloaded, so a body is asked for once.
    downloading: RefCell<HashSet<(String, i64)>>,
    /// The end-to-end run (`--demo mail-e2e`) drives the compose windows it opens.
    pub(crate) e2e: bool,
    /// `list_provider_presets`.
    pub(crate) presets: Vec<ProviderPreset>,
    /// The mailboxes as the account dialogs show them, read with the window's lists.
    pub(crate) details: Vec<AccountDetails>,
    // Presentation only. Compose, OAuth and account sync retain the saved identity.
    outlook_addresses: HashMap<String, String>,
    /// In sample mode, what the demos changed of the sample mailboxes' servers.
    pub(crate) sample_servers: SampleServers,
    /// 添加邮箱账号, while open.
    pub(crate) add_account: Option<add_account::AddAccount>,
    /// 更新密码 under the strip and in Settings › 账号.
    pub(crate) strip_password: Option<password_form::PasswordForm>,
    pub(crate) settings_password: Option<password_form::PasswordForm>,
    pub(crate) strip_password_reveal: controls::Reveal,
    pub(crate) settings_password_reveal: controls::Reveal,
    strip: RefCell<StripMotion>,
    /// Settings › 账号's own state (its editor, the removal question, 本地存储).
    pub(crate) accounts_page: crate::app::settings::accounts::AccountsPage,
    /// What the end-to-end run checks: the deliveries reported and the queued sends.
    deliveries: Vec<SendResponse>,
    queued: Vec<Queued>,
    last_sync: Option<Result<usize, String>>,
    /// The main window, for what compose windows report.
    window: Option<gpui::AnyWindowHandle>,
    _events: Option<Task<()>>,
    _activation: Option<gpui::Subscription>,
}

impl MailState {
    /// Changes were heard and the gathered refresh has not started yet.
    pub(super) fn refresh_pending(&self) -> bool {
        self.refresh_timer.is_some()
    }

    pub(super) fn visible_address<'a>(&'a self, id: &str, saved: &'a str) -> &'a str {
        self.outlook_addresses.get(id).map_or(saved, String::as_str)
    }

    pub(super) fn visible_name<'a>(&'a self, id: &str, saved: &'a str, name: &'a str) -> &'a str {
        if name.is_empty() || name.eq_ignore_ascii_case(saved) {
            self.visible_address(id, saved)
        } else {
            name
        }
    }

    /// The mailbox whose browser sign-in is under way (`reauthorizingId`).
    pub(crate) fn reauthorizing_id(&self) -> Option<String> {
        self.reauthorizing.clone()
    }

    pub fn new(cx: &mut Context<WaftApp>) -> MailState {
        let (bodies, mut jobs) = futures::channel::mpsc::unbounded::<BodyJob>();
        cx.spawn(async move |this, cx| {
            while let Some(job) = jobs.next().await {
                let this = this.clone();
                cx.spawn(async move |cx| {
                    let BodyJob { thread_id, message_id, version, download } = job;
                    let result = download.await;
                    let _ = this.update(cx, |app, cx| app.body_downloaded(&thread_id, &message_id, version, result, cx));
                })
                .detach();
            }
        })
        .detach();
        MailState {
            statuses: Vec::new(),
            sync_requests: HashSet::new(),
            changes: Vec::new(),
            refresh_everything: false,
            refresh_timer: None,
            reauthorizing: None,
            bodies,
            downloading: RefCell::new(HashSet::new()),
            e2e: false,
            presets: waftmail_core::Core::provider_presets(),
            details: Vec::new(),
            outlook_addresses: HashMap::new(),
            sample_servers: SampleServers::default(),
            add_account: None,
            strip_password: None,
            settings_password: None,
            strip_password_reveal: controls::Reveal::new(false),
            settings_password_reveal: controls::Reveal::new(false),
            strip: RefCell::new(StripMotion { reveal: controls::Reveal::new(false), last: None, seen: false }),
            accounts_page: Default::default(),
            deliveries: Vec::new(),
            queued: Vec::new(),
            last_sync: None,
            window: None,
            _events: None,
            _activation: None,
        }
    }
}

/// `toLocaleString()` for counts: digits grouped by three with commas.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (ix, c) in digits.chars().enumerate() {
        if ix > 0 && (digits.len() - ix) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The mailboxes as the account dialogs show them: `list_accounts`, or in sample mode the
/// sample mailboxes as the reference window serves them (synced a minute ago from
/// example.test's servers, with the names and signatures saved in this run).
/// What the account page and the strip need of a stored account.
pub(crate) fn details_of(a: waftmail_core::models::Account) -> AccountDetails {
    let servers = &a.server_config;
    let incoming_server = match &servers.pop3 {
        Some(p) => format!("POP3 · {}:{} · {}", p.host, p.port, if p.security == Pop3Security::Tls { "SSL / TLS" } else { "STLS" }),
        None => format!("IMAP · {}:{} · {}", servers.imap_host, servers.imap_port, if servers.imap_tls { "SSL / TLS" } else { "STARTTLS" }),
    };
    let outgoing = (!servers.receive_only).then(|| OutgoingServer {
        host: servers.smtp_host.clone(),
        port: servers.smtp_port,
        tls: servers.smtp_tls.clone(),
    });
    AccountDetails {
        incoming_server,
        outgoing,
        provider: provider_id(&a.provider),
        auth_method: serde_json::to_value(&a.auth_method).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
        incoming_host: a.server_config.pop3.as_ref().map_or_else(|| a.server_config.imap_host.clone(), |p| p.host.clone()),
        smtp_host: a.server_config.smtp_host.clone(),
        pop3: a.server_config.pop3.is_some(),
        receive_only: a.server_config.receive_only,
        login_name: a.server_config.login_name.clone().unwrap_or_default(),
        needs_reauth: a.needs_reauth,
        last_synced_at: a.last_synced_at,
        signature: a.signature,
        color: a.color,
        display_name: a.display_name,
        email: a.email,
        id: a.id,
    }
}

fn account_details(
    mailbox: &Mailbox,
    sample_profiles: &std::collections::HashMap<String, waftmail_core::AccountProfile>,
    sample_servers: &SampleServers,
) -> Vec<AccountDetails> {
    match &mailbox.core {
        Some(core) => match core.list_accounts() {
            Ok(list) => list.into_iter().map(details_of).collect(),
            Err(e) => {
                eprintln!("[waftmail-native] could not read the accounts: {e}");
                Vec::new()
            }
        },
        None => mailbox
            .accounts
            .iter()
            .map(|a| {
                let profile = sample_profiles.get(&a.id);
                let receive_only = sample_servers.receive_only.contains(&a.id);
                AccountDetails {
                    id: a.id.clone(),
                    email: a.email.clone(),
                    display_name: profile.map_or_else(|| a.display_name.clone(), |p| p.display_name.clone()),
                    provider: a.provider.clone(),
                    auth_method: a.auth_method.clone(),
                    color: a.color.clone(),
                    signature: profile.map(|p| p.signature.clone()).unwrap_or_default(),
                    needs_reauth: a.needs_reauth,
                    last_synced_at: (!sample_servers.never_synced.contains(&a.id)).then_some(mailbox.now_ms - 60_000),
                    incoming_host: "imap.example.test".into(),
                    smtp_host: if receive_only { String::new() } else { "smtp.example.test".into() },
                    incoming_server: "IMAP · imap.example.test:993 · SSL / TLS".into(),
                    outgoing: (!receive_only).then(|| OutgoingServer { host: "smtp.example.test".into(), port: 465, tls: "tls".into() }),
                    pop3: a.pop3,
                    receive_only,
                    login_name: String::new(),
                }
            })
            .collect(),
    }
}

impl WaftApp {
    // ------------------------------------------------------------------ start-up and events

    /// Starts the mail code for the data directory (`run()` in the desktop), with `credentials`
    /// as main.rs chose them, after listening to its events so none is missed. `None`: sample
    /// mode, or the seeded sample mailbox, whose made-up accounts can't reach a server.
    pub(super) fn start_mail(&mut self, credentials: Option<CredentialStore>, window: &mut Window, cx: &mut Context<Self>) {
        self.mail.window = Some(window.window_handle());
        self.load_account_details();
        let (Some(core), Some(credentials)) = (self.mailbox.core.clone(), credentials) else { return };
        // One stream for the run, handed from a main window let go in the background to the
        // one built again, so no send result is lost or heard twice (src/system/release.rs).
        let mut events = crate::system::release::mail_events(&core);
        self.mail._events = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update_in(cx, |app, window, cx| app.on_mail_event(event, window, cx)).is_err() {
                    break;
                }
            }
        }));
        // WebDAV account sync starts with the mail code (settings/webdav.rs).
        self.watch_account_sync(&core, window, cx);
        if let Err(e) = core.start_mail(MailOptions { credentials, ..MailOptions::default() }) {
            eprintln!("[waftmail-native] the mail code did not start: {e}");
            self.mail._events = None;
            return;
        }
        // Where each account's sync stands, from before this window listened.
        for status in core.sync_statuses() {
            if !self.mail.statuses.iter().any(|s| s.account_id == status.account_id) {
                self.mail.statuses.push(status);
            }
        }
        // New mail is announced only while no Waft window is in use: active and not closed to
        // the background (a hidden window can stay active on Windows: system::window::main_hidden).
        core.set_window_in_use(window.is_window_active() && !crate::system::window::main_hidden(cx));
        // No 添加邮箱账号 here when there is no mailbox: the app opens it by itself only as
        // its welcome ends (FirstRunTour's `askForAccount`, app/tour.rs `sync_tour`).
        let watched = core.clone();
        self.mail._activation = Some(cx.observe_window_activation(window, move |app, window, cx| {
            watched.set_window_in_use(window.is_window_active() && !crate::system::window::main_hidden(cx));
            if window.is_window_active() {
                app.icloud_window_back(window, cx);
            }
        }));
    }

    pub(super) fn on_mail_event(&mut self, event: MailEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            MailEvent::SyncStatus(status) => {
                // `setSyncStatus`.
                // A sync round's timing for WAFT_PERF_TRACE (src/perf_trace.rs).
                crate::perf_trace::sync_status(&status.account_id, &status.state);
                if self.settings.open && self.settings.page == super::settings::values::Page::Accounts
                    && matches!(status.state.as_str(), "idle" | "error" | "retrying")
                    && (status.needs_review || self.mail.accounts_page.review.iter().any(|op| op.account_id == status.account_id))
                {
                    self.refresh_account_reviews();
                }
                match self.mail.statuses.iter_mut().find(|s| s.account_id == status.account_id) {
                    Some(slot) => *slot = status,
                    None => self.mail.statuses.push(status),
                }
                cx.notify();
            }
            MailEvent::DataChanged(change) => {
                match change {
                    Some(change) => self.mail.changes.push(change),
                    None => self.mail.refresh_everything = true,
                }
                // Replacing the timer cancels the one before (`clearTimeout`).
                self.mail.refresh_timer = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(REFRESH_DEBOUNCE).await;
                    let _ = this.update_in(cx, |app, window, cx| app.flush_mail_changes(window, cx));
                }));
            }
            MailEvent::Delivery(result) => {
                // App.tsx `showDelivery`.
                let text = self.lang.diagnostic(&result.detail);
                let kind = match result.outcome {
                    SendOutcome::Sent => ToastKind::Success,
                    SendOutcome::Uncertain => ToastKind::Warning,
                    _ => ToastKind::Error,
                };
                self.mail.deliveries.push(result);
                self.toast(kind, text, None, cx);
            }
            MailEvent::NewMail(news) => {
                // The desktop shows an OS notification (mail_notifications.rs); the window
                // itself shows nothing.
                eprintln!("[waftmail-native] new mail ({}): {}", news.count, news.text);
            }
            MailEvent::Other { name, .. } => {
                if std::env::var_os("WAFT_MAIL_LOG").is_some() {
                    eprintln!("[waftmail-native] mail event {name}");
                }
            }
        }
    }

    fn flush_mail_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mail.refresh_timer = None;
        let everything = std::mem::take(&mut self.mail.refresh_everything);
        let changes = std::mem::take(&mut self.mail.changes);
        if everything {
            self.refresh_mailbox(None, window, cx);
        } else if !changes.is_empty() {
            self.refresh_mailbox(Some(&changes), window, cx);
        }
    }

    // ------------------------------------------------------------------ refreshAll

    // `refresh_mailbox` (`refreshAll`) is in app/list.rs, with the list it reads.

    // ------------------------------------------------------------------ syncNow

    pub(super) fn run_mail_action(&mut self, action: MailAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            MailAction::SyncNow(account) => self.sync_now(account, window, cx),
            MailAction::OpenAccountSettings => self.open_settings(Some("accounts"), window, cx),
            MailAction::Reauthorize(account) => self.reauthorize(account, window, cx),
            MailAction::UndoSend(id) => self.undo_send(id, window, cx),
            MailAction::OpenAddAccount => self.open_add_account(window, cx),
        }
    }

    /// `list_accounts` for the account dialogs; in sample mode, the sample mailboxes as the
    /// reference window serves them (synced a minute ago from example.test's servers).
    pub(crate) fn load_account_details(&mut self) {
        let details = account_details(&self.mailbox, &self.settings.sample_profiles, &self.mail.sample_servers);
        self.mail.details = self.in_mailbox_order(details);
        self.mail.outlook_addresses = self.mailbox.core.as_ref().and_then(|core| core.outlook_addresses().ok()).unwrap_or_default();
    }

    /// The accounts as the account page and the strip show them, read again in the
    /// background once the list has read the accounts (`refreshAccounts`).
    pub(super) fn reload_account_details(&mut self, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else { return self.load_account_details() };
        let task = cx.background_spawn(async move {
            core.list_accounts().map(|list| (list, core.outlook_addresses().unwrap_or_default())).map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let accounts = task.await;
            let _ = this.update(cx, |app, cx| match accounts {
                Ok((list, addresses)) => {
                    app.mail.outlook_addresses = addresses;
                    let senders = |app: &Self| app.mail.details.iter().filter(|a| !a.receive_only).map(|a| a.id.clone()).collect::<HashSet<_>>();
                    let before = senders(app);
                    app.mail.details = app.in_mailbox_order(list.into_iter().map(details_of).collect());
                    // Sending was turned on or off, here or by account sync.
                    if senders(app) != before {
                        app.refresh_compose_accounts(cx);
                    }
                    cx.notify();
                }
                Err(e) => eprintln!("[waftmail-native] could not read the accounts: {e}"),
            });
        })
        .detach();
    }

    pub(crate) fn mail_running(&self) -> Option<waftmail_core::Core> {
        self.mailbox.core.clone().filter(|core| core.mail_started())
    }

    /// `syncNow(accountId)`: the account (or all) synced now, then 已同步 N 封新邮件 or
    /// 邮箱已是最新状态; a failure says why, with 去处理 when paused changes need the user.
    pub(super) fn sync_now(&mut self, account: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.mail_running() else {
            return self.run_menu_action(MenuAction::Pending("sync"), window, cx);
        };
        let busy = &self.mail.sync_requests;
        if busy.contains(&None) || busy.contains(&account) || (account.is_none() && !busy.is_empty()) {
            return;
        }
        self.mail.sync_requests.insert(account.clone());
        let task = core.sync_account(account.as_deref());
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.mail.sync_requests.remove(&account);
                app.mail.last_sync = Some(result.as_ref().map(|n| *n).map_err(|e| e.message().to_owned()));
                let lang = app.lang;
                match result {
                    Ok(count) => {
                        let unfinished = app
                            .mail
                            .statuses
                            .iter()
                            .any(|s| account.as_ref().is_none_or(|a| a == &s.account_id) && s.pending_ops_count > 0);
                        if count > 0 || !unfinished {
                            let text =
                                if count > 0 { lang.tf("已同步 {0} 封新邮件", &[&count.to_string()]) } else { lang.t("邮箱已是最新状态") };
                            app.toast(ToastKind::Success, text, None, cx);
                        }
                    }
                    Err(e) => {
                        // Paused changes are not retried by syncing again; point to where they
                        // are resolved.
                        let paused = app.mail.statuses.iter().any(|s| s.state == "error" && s.needs_review);
                        let action = paused.then(|| (lang.t("去处理"), MenuAction::Mail(MailAction::OpenAccountSettings)));
                        app.toast(ToastKind::Error, lang.diagnostic(e.message()), action, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// `reauthorizeAccount`: the provider's sign-in in the default browser, then 已重新授权.
    fn reauthorize(&mut self, account_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(core) = self.mail_running() else {
            return self.run_menu_action(MenuAction::Pending("reauthorize"), window, cx);
        };
        if self.mail.reauthorizing.is_some() {
            return;
        }
        let Some(account) = self.mailbox.account(&account_id) else { return };
        let email = account.email.clone();
        let provider = match serde_json::from_value(serde_json::Value::String(account.provider.clone())) {
            Ok(provider) => provider,
            Err(e) => return eprintln!("[waftmail-native] {account_id}: unknown provider: {e}"),
        };
        self.mail.reauthorizing = Some(account_id.clone());
        cx.notify();
        let task = core.start_oauth_account(provider, None, Some(account_id), "");
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.mail.reauthorizing = None;
                let lang = app.lang;
                match result {
                    Ok(_) => {
                        app.refresh_mailbox(None, window, cx);
                        app.toast(ToastKind::Success, lang.tf("已重新授权 {0}", &[&email]), None, cx);
                    }
                    Err(e) => app.toast(ToastKind::Error, lang.diagnostic(e.message()), None, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ sending

    /// Runs `f` with the main window once the current update is over (for what a compose
    /// window reports, which arrives without the main window).
    pub(super) fn with_main_window(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static) {
        let Some(handle) = self.mail.window else { return };
        let me = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = me.update(cx, |app, cx| f(app, window, cx));
            });
        });
    }

    /// `finishCompose` for a queued message: while it waits (the 撤销发送延迟 setting), a
    /// toast counts down with 撤销发送; a reply's conversation is archived if 回复后归档 is
    /// on; then the lists are read again.
    pub(super) fn delivery_queued(&mut self, queued: Queued, window: &mut Window, cx: &mut Context<Self>) {
        self.mail.queued.push(queued.clone());
        let Queued { delivery_id, send_at, is_reply, thread_id } = queued;
        if send_at > now_ms() {
            let key = format!("delivery:{delivery_id}");
            self.show_countdown(&key, &delivery_id, send_at, cx);
            cx.spawn(async move |this, cx| loop {
                let remaining = send_at - now_ms();
                let wait = if remaining > 0 && remaining % 1000 != 0 { remaining % 1000 } else { 1000 };
                cx.background_executor().timer(Duration::from_millis(wait as u64)).await;
                let going = this.update(cx, |app, cx| {
                    // Closed, or withdrawn (`onDismiss: clearTimer`).
                    if !app.toast_shown(&key) {
                        return false;
                    }
                    if send_at - now_ms() <= 0 {
                        app.dismiss_toast(&key, cx);
                        return false;
                    }
                    app.show_countdown(&key, &delivery_id, send_at, cx);
                    true
                });
                if !matches!(going, Ok(true)) {
                    break;
                }
            })
            .detach();
        }
        if let Some(thread) = thread_id.filter(|_| is_reply && self.settings.values.archive_after_reply) {
            self.apply_quietly(vec![thread], ThreadAction::Archive, cx);
        }
        self.refresh_mailbox(None, window, cx);
    }

    fn show_countdown(&mut self, key: &str, delivery_id: &str, send_at: i64, cx: &mut Context<Self>) {
        let lang = self.lang;
        let seconds = ((send_at - now_ms()).max(0) as f64 / 1000.).ceil() as i64;
        let title = lang.tf("邮件将在 {0} 秒后发出", &[&seconds.to_string()]);
        let undo = (lang.t("撤销发送"), MenuAction::Mail(MailAction::UndoSend(delivery_id.to_owned())));
        self.toast_keyed(key, ToastKind::Normal, title, Some(undo), cx);
    }

    /// 撤销发送 (`undoScheduledDelivery`): back to a compose window with the draft, unless it
    /// already started going out.
    fn undo_send(&mut self, delivery_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_toast(&format!("delivery:{delivery_id}"), cx);
        let Some(core) = self.mailbox.core.clone() else { return };
        let lang = self.lang;
        match core.undo_scheduled_delivery(&delivery_id) {
            Ok(None) => self.toast(ToastKind::Info, lang.t("邮件已进入投递流程"), None, cx),
            Ok(Some(mut draft)) => {
                draft.draft_id = Some(delivery_id);
                // The end-to-end run sends it again as it is.
                let demo = self.mail.e2e.then(|| "send-as-is".to_owned());
                self.open_compose(ComposePartial::from_request(draft), demo, window, cx);
                self.toast(ToastKind::Info, lang.t("已撤销发送，返回草稿编辑"), None, cx);
                self.refresh_mailbox(None, window, cx);
            }
            Err(e) => self.toast(ToastKind::Error, lang.diagnostic(e.message()), None, cx),
        }
    }

    // ------------------------------------------------------------------ bodies

    /// A body kept only on the server, for the reader's card: downloaded once (asked for
    /// again while on its way, nothing more happens), then laid out in the card if the
    /// conversation is still open. Until then the card says 正在加载邮件正文….
    pub(super) fn download_body(&self, thread_id: &str, message: &MessageDetail, download: BoxFuture<'static, Result<String, String>>) {
        let Some(version) = message.body_version else { return };
        if !self.mail.downloading.borrow_mut().insert((message.id.clone(), version)) {
            return;
        }
        let job = BodyJob { thread_id: thread_id.to_owned(), message_id: message.id.clone(), version, download };
        if self.mail.bodies.unbounded_send(job).is_err() {
            self.mail.downloading.borrow_mut().remove(&(message.id.clone(), version));
        }
    }

    fn body_downloaded(&mut self, thread_id: &str, message_id: &str, version: i64, result: Result<String, String>, cx: &mut Context<Self>) {
        self.mail.downloading.borrow_mut().remove(&(message_id.to_owned(), version));
        let Some(mut view) = self.reader.thread.take() else { return };
        if view.thread_id == thread_id {
            let flat = view.flat();
            let card = view
                .cards
                .iter_mut()
                .find(|c| c.msg.id == message_id && c.msg.body_version == Some(version) && c.body.is_none() && (c.expanded || flat));
            if let Some(card) = card {
                match result {
                    Ok(html) => self.set_card_body(card, html),
                    Err(e) => {
                        eprintln!("[reader] the body of {message_id} could not be downloaded: {e}");
                        card.error = Some(self.lang.diagnostic(&e));
                    }
                }
            }
        }
        self.reader.thread = Some(view);
        cx.notify();
    }

    // ------------------------------------------------------------------ what the list shows

    /// The statuses of the mailboxes shown (`visibleSyncs`).
    pub(super) fn visible_syncs(&self) -> impl Iterator<Item = &SyncStatusPayload> {
        let active = self.sidebar.active_account.clone();
        self.mail.statuses.iter().filter(move |s| active.as_ref().is_none_or(|a| &s.account_id == a))
    }

    /// `isSyncing`: a mailbox shown is syncing or sending its changes.
    fn list_syncing(&self) -> bool {
        self.visible_syncs().any(|s| s.state == "syncing" || s.state == "writing")
    }

    /// The account switcher's pulsing dot beside a mailbox that is syncing.
    pub(super) fn account_sync_dot(&self, account_id: &str) -> Option<AnyElement> {
        let syncing = self.mail.statuses.iter().any(|s| s.account_id == account_id && s.state == "syncing");
        let accent = self.theme().accent;
        syncing.then(|| {
            // `animate-pulse`: opacity 1 → 0.5 → 1 every 2 s; at rest under Reduce Motion
            // (index.css's `prefers-reduced-motion` rule).
            let dot = div().size(px(6.)).flex_none().rounded_full().bg(accent);
            if crate::motion::reduced_motion() {
                return dot.into_any_element();
            }
            dot
                .with_animation(
                    gpui::SharedString::from(format!("sync-dot-{account_id}")),
                    Animation::new(Duration::from_secs(2)).repeat(),
                    |dot, delta| dot.opacity(1. - 0.5 * (1. - (2. * delta - 1.).abs())),
                )
                .into_any_element()
        })
    }

    /// The list header's 同步邮箱 button: spins while a mailbox shown syncs, and can't be
    /// pressed then.
    pub(super) fn sync_button(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let t = self.theme();
        let syncing = self.list_syncing();
        let glyph = icon("refresh-cw", 14., if syncing { t.accent } else { t.ink_2 });
        // `animate-spin`, still under Reduce Motion.
        let glyph: AnyElement = if syncing && !crate::motion::reduced_motion() {
            glyph
                .with_animation(
                    "sync-spin",
                    Animation::new(Duration::from_secs(1)).repeat(),
                    |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
                )
                .into_any_element()
        } else {
            glyph.into_any_element()
        };
        let account = self.sidebar.active_account.clone();
        seg(t, "sync", glyph)
            .w(px(32.))
            .px(px(0.))
            .tooltip(crate::compose::tooltip::tip(self.lang.t("同步邮箱"), t, t.dark))
            .tooltip_show_delay(crate::compose::tooltip::DELAY)
            .when(!syncing, |d| {
                d.on_click(cx.listener(move |app, _, window, cx| {
                    app.run_mail_action(MailAction::SyncNow(account.clone()), window, cx)
                }))
            })
    }

    /// What the strip under the list says now (MessageList.tsx): an account that needs a new
    /// password or sign-in, what is syncing, or why it stopped, with 重试 or 去处理.
    fn strip_view(&self) -> Option<StripView> {
        let lang = self.lang;
        let visible: Vec<&SyncStatusPayload> = self.visible_syncs().collect();
        let syncing = visible.iter().copied().find(|s| s.state == "syncing" || s.state == "writing");
        let error = visible
            .iter()
            .copied()
            .find(|s| s.needs_reauth)
            .or_else(|| visible.iter().copied().find(|s| s.needs_review))
            .or_else(|| visible.iter().copied().find(|s| s.state == "error"));
        let retrying = visible.iter().copied().find(|s| s.state == "retrying");
        // An account that waits for the user to sign in again or give a new password; also
        // after a restart, when no error is reported any more.
        let error_account = error.and_then(|e| self.mailbox.account(&e.account_id));
        let sign_in = error_account
            .filter(|a| error.is_some_and(|e| e.needs_reauth) || a.needs_reauth)
            .or_else(|| {
                self.mailbox.accounts.iter().find(|a| {
                    a.needs_reauth && a.provider != "demo" && self.sidebar.active_account.as_ref().is_none_or(|id| &a.id == id)
                })
            });
        if let Some(account) = sign_in {
            let details = self.mail.details.iter().find(|d| d.id == account.id).cloned().unwrap_or_else(|| AccountDetails {
                id: account.id.clone(),
                email: account.email.clone(),
                display_name: account.display_name.clone(),
                provider: account.provider.clone(),
                auth_method: account.auth_method.clone(),
                color: account.color.clone(),
                needs_reauth: account.needs_reauth,
                ..Default::default()
            });
            return Some(StripView::SignIn { account: AccountDetails { auth_method: account.auth_method.clone(), ..details } });
        }
        if syncing.is_none() && error.is_none() && retrying.is_none() {
            return None;
        }
        let text = match (syncing, error, retrying) {
            (Some(s), _, _) if s.state == "writing" => lang.tf("正在提交邮件操作，剩余 {0} 项", &[&s.pending_ops_count.to_string()]),
            (Some(s), _, _) if s.progress.is_some() => {
                lang.tf("正在同步 {0}…", &[&s.progress.as_ref().map(|p| p.folder.clone()).unwrap_or_default()])
            }
            (Some(s), _, _) | (None, Some(s), _) => lang.diagnostic(&s.detail),
            (None, None, Some(s)) if s.pending_ops_count > 0 => lang.tf("有 {0} 项邮件操作等待提交", &[&s.pending_ops_count.to_string()]),
            _ => lang.t("邮箱连接暂时失败，等待重试"),
        };
        let progress = syncing.and_then(|s| s.progress.as_ref()).map(|p| format!("{} / {}", grouped(p.completed), grouped(p.total)));
        let retry = if syncing.is_none() { error.or(retrying) } else { None }.map(|s| {
            let review = error.is_some_and(|e| e.needs_review);
            let action = if review { MailAction::OpenAccountSettings } else { MailAction::SyncNow(Some(s.account_id.clone())) };
            (lang.t(if review { "去处理" } else { "重试" }), action)
        });
        // A one-line notice can use the bottom of an empty list without moving its centre.
        let over_empty_list = self.rows.is_empty();
        Some(StripView::Status { text, progress, retry, over_empty_list })
    }

    /// The strip under the list, appearing and going with its height animated (0.16 s), the
    /// 更新密码 form opening under it.
    pub(super) fn sync_strip(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        const DURATION: Duration = Duration::from_millis(160);
        let view = self.strip_view();
        let mut motion = self.mail.strip.borrow_mut();
        if !motion.seen {
            // `initial={false}`: a strip shown as the window opens doesn't animate.
            motion.seen = true;
            motion.reveal = controls::Reveal::new(view.is_some());
        }
        match &view {
            Some(_) => {
                motion.reveal.set(true);
                motion.last = view.clone();
            }
            None => motion.reveal.set(false),
        }
        let shown = motion.last.clone()?;
        let over_empty_list = matches!(shown, StripView::Status { over_empty_list: true, .. });
        let content = self.render_strip(&shown, cx);
        let strip = motion.reveal.render("sync-strip", content, DURATION)?;
        Some(
            div()
                .flex_none()
                .when(over_empty_list, |d| d.absolute().left_0().right_0().bottom_0())
                .child(strip)
                .into_any_element(),
        )
    }

    fn render_strip(&self, view: &StripView, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let lang = self.lang;
        let strip = div().border_t_1().border_color(t.border_subtle).px(px(12.)).py(px(6.)).text_size(px(11.)).line_height(px(16.5));
        match view {
            StripView::SignIn { account } => {
                let password = account.auth_method == "password";
                let text = if password {
                    lang.tf("服务器拒绝了 {0} 的邮箱密码或授权码", &[&account.email])
                } else {
                    lang.tf("{0} 需要重新授权", &[&account.email])
                };
                let id = account.id.clone();
                let action = if password {
                    let open = self.mail.password_form(password_form::FormPlace::Strip).is_some_and(|f| f.account_id == account.id);
                    controls::text_link(t, "sync-update-password", lang.t(if open { "取消" } else { "更新密码" })).on_click(cx.listener(
                        move |app, _, window, cx| app.toggle_password_form(password_form::FormPlace::Strip, &id, window, cx),
                    ))
                } else {
                    let waiting = self.mail.reauthorizing.as_deref() == Some(id.as_str());
                    let busy = self.mail.reauthorizing.is_some();
                    controls::text_link(t, "sync-reauthorize", lang.t(if waiting { "等待浏览器授权" } else { "重新授权" }))
                        .when(busy, |d| d.opacity(0.6))
                        .when(!busy, |d| {
                            d.on_click(cx.listener(move |app, _, window, cx| {
                                app.run_mail_action(MailAction::Reauthorize(id.clone()), window, cx)
                            }))
                        })
                };
                let form = password.then(|| self.render_password_form(password_form::FormPlace::Strip, account, false, cx)).flatten();
                strip
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(div().min_w_0().truncate().text_color(t.red).child(text))
                            .child(action),
                    )
                    .children(form)
                    .into_any_element()
            }
            StripView::Status { text, progress, retry, .. } => {
                let progress = progress.clone().map(|p| {
                    div().flex_none().font_features(crate::widgets::tabular_nums()).text_color(t.ink_2).child(p)
                });
                let retry = retry.clone().map(|(label, action)| {
                    controls::text_link(t, "sync-retry", label)
                        .children(probe::probe("sync-retry"))
                        .on_click(cx.listener(move |app, _, window, cx| app.run_mail_action(action.clone(), window, cx)))
                });
                strip
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(div().min_w_0().truncate().text_color(t.ink_3).child(text.clone()))
                    .children(progress)
                    .children(retry)
                    .into_any_element()
            }
        }
    }

    /// The strip demos (`--demo strip-…`, see `account_demo`): in the sample mailbox, Lumen's
    /// password refused (`reauth`), with 更新密码 open (`password`), or Alex Chen's sync under
    /// way (`syncing`). `motion` and `motion-password`, run with `WAFT_MOTION_TRACE`, time the
    /// two reveals: 1.5 s in Alex Chen's sync starts and a second later ends (the strip comes
    /// and goes), or Lumen's 更新密码 is pressed and a second later 取消 (the form opens and
    /// closes); the app quits a second after that.
    pub(crate) fn strip_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(rest) = demo.strip_prefix("motion") {
            let password = rest == "-password";
            if password {
                self.strip_demo("reauth", window, cx);
            }
            cx.spawn_in(window, async move |this, cx| {
                let executor = cx.background_executor().clone();
                for (step, wait) in [("in", 1500), ("out", 1000), ("quit", 1000)] {
                    executor.timer(Duration::from_millis(wait)).await;
                    let _ = this.update_in(cx, |app, window, cx| {
                        println!("[motion] step {step} {:.1}", controls::motion_clock());
                        let account = |app: &Self| app.mailbox.accounts.iter().find(|a| a.auth_method == "password").map(|a| a.id.clone());
                        match (step, password) {
                            ("quit", _) => cx.quit(),
                            ("in", false) => app.strip_demo("syncing", window, cx),
                            ("out", false) => app.mail.statuses.clear(),
                            (_, true) => {
                                if let Some(id) = account(app) {
                                    app.toggle_password_form(password_form::FormPlace::Strip, &id, window, cx);
                                }
                            }
                            _ => {}
                        }
                        cx.notify();
                    });
                }
            })
            .detach();
            return;
        }
        match demo {
            "reauth" | "password" | "password-receive-only" => {
                let Some(account) = self.mailbox.accounts.iter_mut().find(|a| a.auth_method == "password") else { return };
                account.needs_reauth = true;
                let id = account.id.clone();
                if demo == "password-receive-only" {
                    self.receive_only_sample(&id, true);
                }
                self.load_account_details();
                if demo != "reauth" {
                    self.toggle_password_form(password_form::FormPlace::Strip, &id, window, cx);
                    self.mail.strip_password_reveal.settle();
                }
            }
            "syncing" => {
                let Some(first) = self.mailbox.accounts.first().map(|a| a.id.clone()) else { return };
                self.mail.statuses.push(SyncStatusPayload {
                    account_id: first,
                    state: "syncing".into(),
                    detail: String::new(),
                    pending_ops_count: 0,
                    progress: Some(waftmail_core::models::SyncProgress { folder: "收件箱".into(), completed: 1240, total: 3480 }),
                    needs_review: false,
                    needs_reauth: false,
                });
            }
            _ => {}
        }
        cx.notify();
    }

    /// The demos' 仅收信 sample mailbox (ui-reference's `RECEIVE_ONLY`): `id` keeps no
    /// outgoing server and, when `refused`, has never synced and lost its password.
    pub(crate) fn receive_only_sample(&mut self, id: &str, refused: bool) {
        self.mail.sample_servers.receive_only.insert(id.to_owned());
        if refused {
            self.mail.sample_servers.never_synced.insert(id.to_owned());
            if let Some(account) = self.mailbox.accounts.iter_mut().find(|a| a.id == id) {
                account.needs_reauth = true;
            }
        }
        self.load_account_details();
    }

    // ------------------------------------------------------------------ end-to-end run

    /// `--demo mail-e2e:<IMAP port>:<SMTP port>`, with a new `--data-dir`, in a build that
    /// trusts the test's own certificate authority (tests/mail_app_e2e.rs runs it against
    /// loopback servers): adds the account in 添加邮箱账号 (a wrong password refused by 测试收发连接
    /// first), waits for the list, has the servers take a new password (`change the password
    /// now` on stdout) and puts it in with the strip's 更新密码 (a wrong one refused first),
    /// removes older bodies with storage cleanup, opens such a mail (its body is downloaded
    /// again), stars it, replies with Cc, Bcc and an attachment, withdraws the send with
    /// 撤销发送, sends again, syncs with 立即同步, renames and deletes a folder, forwards a
    /// mail with its attachment, and removes the account in Settings › 账号. Prints
    /// `[mail-e2e] PASS` and quits, or `[mail-e2e] FAIL: …` and exits with status 1.
    pub(super) fn mail_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        // These runs start on a new data directory, as a newcomer does just past the welcome
        // (which demos leave out): the window then asks for a mailbox by itself
        // (FirstRunTour's `askForAccount`, app/tour.rs `sync_tour`).
        let newcomer = ["mail-e2e", "mail-accounts-e2e", "mail-review-retry-e2e", "mail-receive-only-e2e", "mail-proxy-e2e"];
        if newcomer.iter().any(|d| demo.starts_with(d)) && self.mailbox.accounts.is_empty() {
            self.tour.ask_for_account = true;
        }
        // Microsoft sign-in against the test's stand-ins (app/mail/oauth_e2e.rs).
        if demo == "mail-oauth-e2e" {
            return self.oauth_demo(window, cx);
        }
        // The ways in to 添加邮箱账号, 本地存储 and the changes to review (app/mail/accounts_e2e.rs).
        if ["mail-accounts-e2e", "mail-review-retry-e2e", "mail-receive-only-e2e", "mail-proxy-e2e"].iter().any(|d| demo.starts_with(d)) {
            return self.accounts_e2e_demo(demo, window, cx);
        }
        // 邮箱分组's suggestions, on the sample mailboxes (app/mail/accounts_e2e.rs).
        if demo == "mail-groups-e2e" {
            return self.groups_e2e_demo(window, cx);
        }
        // The sample mailbox leaving once a real one is added (app/mail/samples_e2e.rs).
        if demo.starts_with("mail-samples-e2e") {
            return self.samples_e2e_demo(demo, window, cx);
        }
        let mut ports = demo.split(':').skip(1).map(|p| p.parse::<u16>().ok());
        let (Some(Some(imap)), Some(Some(smtp))) = (ports.next(), ports.next()) else {
            println!("[mail-e2e] FAIL: usage --demo mail-e2e:<imap port>:<smtp port>");
            std::process::exit(1);
        };
        let Some(core) = self.mail_running() else {
            println!("[mail-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        // Only ever against loopback servers, in a data directory with no account of its own.
        if !self.mailbox.accounts.is_empty() {
            println!("[mail-e2e] FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        self.mail.e2e = true;
        crate::compose::LOOPBACK_SEND_RUN.store(true, std::sync::atomic::Ordering::SeqCst);
        cx.spawn_in(window, async move |this, cx| {
            match run_e2e(&this, core, imap, smtp, cx).await {
                Ok(()) => {
                    println!("[mail-e2e] PASS");
                    cx.update(|_, cx| cx.quit()).ok();
                }
                Err(e) => {
                    println!("[mail-e2e] FAIL: {e}");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    }
}

const E2E_USER: &str = "reader@example.test";
const E2E_PASSWORD: &str = "loopback-app-password";
/// The password the test's servers take once the run prints `change the password now`.
const E2E_NEW_PASSWORD: &str = "loopback-new-password";

/// Polls `check` on the window every 50 ms for up to `seconds`.
async fn wait_for(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    seconds: u64,
    mut check: impl FnMut(&mut WaftApp) -> bool,
) -> Result<(), String> {
    let started = Instant::now();
    loop {
        if this.update(cx, |app, _| check(app)).map_err(|_| "the window closed".to_owned())? {
            println!("[mail-e2e] {what}");
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("timed out waiting for: {what}"));
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
}

fn thread_by_subject(app: &WaftApp, subject: &str) -> Option<String> {
    app.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
}

/// A toast showing `source` (`uiText`), or its text up to the first placeholder.
fn toast_titled(app: &WaftApp, source: &str) -> bool {
    let text = app.lang.t(source);
    let prefix = text.split("{0}").next().unwrap_or_default().to_owned();
    app.toast_titles().iter().any(|t| t.starts_with(&prefix))
}

async fn run_e2e(
    this: &WeakEntity<WaftApp>,
    core: waftmail_core::Core,
    imap: u16,
    smtp: u16,
    cx: &mut AsyncWindowContext,
) -> Result<(), String> {
    let fail = |e: waftmail_core::Error| e.message().to_owned();
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(|_| "the window closed".to_owned())
    };
    let closed = |_| "the window closed".to_owned();

    // 添加邮箱账号 opened by itself on the new data directory, as past the welcome (`mail_demo`).
    wait_for(this, cx, "添加邮箱账号 opened by itself", 10, |app| app.add_account_open()).await?;
    // 自定义邮箱 with the loopback servers, a wrong password first: 测试收发连接 says so and
    // nothing is saved.
    update(cx, &mut |app, window, cx| {
        app.choose_preset("customImap", window, cx);
        app.fill_add_account(E2E_USER, "not-the-password", Some(("127.0.0.1", imap, "127.0.0.1", smtp)), cx);
        app.test_add_account_now(window, cx);
    })?;
    wait_for(this, cx, "测试收发连接 refused the wrong password", 60, |app| {
        !app.add_account_busy() && app.add_account_result().is_some_and(|(ok, _)| !ok)
    })
    .await?;
    let refused = this.update(cx, |app, _| app.add_account_result()).map_err(closed)?;
    println!("[mail-e2e] the test said: {refused:?}");
    if !this.update(cx, |app, _| app.mailbox.accounts.is_empty()).map_err(closed)? {
        return Err("a failed test saved the mailbox".into());
    }
    // The right password: 添加邮箱 saves it; the dialog closes and the mailbox syncs.
    update(cx, &mut |app, window, cx| {
        app.fill_add_account(E2E_USER, E2E_PASSWORD, None, cx);
        app.add_password_account(window, cx);
    })?;
    wait_for(this, cx, "添加邮箱 saved the mailbox and closed", 60, |app| {
        !app.add_account_open() && !app.mailbox.accounts.is_empty() && toast_titled(app, "已添加邮箱 {0}，正在后台同步")
    })
    .await?;
    let account_id = this
        .update(cx, |app, _| app.mailbox.accounts.first().map(|a| a.id.clone()))
        .map_err(closed)?
        .ok_or("no mailbox")?;
    println!("[mail-e2e] account added");

    // The list fills from `data-changed` alone.
    wait_for(this, cx, "the synced mail is listed", 60, |app| {
        thread_by_subject(app, "Quarterly plan").is_some() && thread_by_subject(app, "Old report").is_some()
    })
    .await?;
    wait_for(this, cx, "the first sync finished", 60, |app| {
        app.mail.statuses.iter().any(|s| s.account_id == account_id && s.state == "idle")
    })
    .await?;

    // The provider takes a new password (the test's servers switch when told): syncs are
    // refused until the mailbox is marked; the strip under the list offers 更新密码, where a
    // wrong password is refused under the field and the right one is saved.
    println!("[mail-e2e] change the password now");
    let started = Instant::now();
    loop {
        update(cx, &mut |app, _, _| app.mail.last_sync = None)?;
        update(cx, &mut |app, window, cx| app.run_mail_action(MailAction::SyncNow(Some(account_id.clone())), window, cx))?;
        wait_for(this, cx, "a sync round ended", 60, |app| app.mail.last_sync.is_some()).await?;
        let marked = this
            .update(cx, |app, _| {
                app.load_account_details();
                app.mail.details.iter().any(|a| a.id == account_id && a.needs_reauth)
            })
            .map_err(closed)?;
        if marked {
            break;
        }
        if started.elapsed() > Duration::from_secs(60) {
            return Err("the mailbox was never marked for a new password".into());
        }
        cx.background_executor().timer(Duration::from_millis(300)).await;
    }
    wait_for(this, cx, "the strip offers 更新密码", 20, |app| {
        matches!(app.strip_view(), Some(StripView::SignIn { account }) if account.id == account_id)
    })
    .await?;
    let place = password_form::FormPlace::Strip;
    let type_password = |app: &mut WaftApp, text: &str, cx: &mut Context<WaftApp>| {
        if let Some(form) = app.mail.password_form(place) {
            form.input.clone().update(cx, |i, cx| i.set_text(text, cx));
        }
    };
    update(cx, &mut |app, window, cx| {
        app.toggle_password_form(place, &account_id, window, cx);
        type_password(app, "still-the-old-one", cx);
        app.submit_password_form(place, window, cx);
    })?;
    wait_for(this, cx, "更新密码 refused the wrong password under the field", 60, |app| {
        app.mail.password_form(place).is_some_and(|f| !f.saving && f.error.is_some())
    })
    .await?;
    let said = this.update(cx, |app, _| app.mail.password_form(place).and_then(|f| f.error.clone())).map_err(closed)?;
    println!("[mail-e2e] 更新密码 said: {said:?}");
    update(cx, &mut |app, window, cx| {
        type_password(app, E2E_NEW_PASSWORD, cx);
        app.submit_password_form(place, window, cx);
    })?;
    wait_for(this, cx, "更新密码 saved the new password", 60, |app| {
        app.load_account_details();
        toast_titled(app, "已更新 {0} 的密码，正在同步")
            && app.mail.password_form(place).is_none()
            && app.mail.details.iter().any(|a| a.id == account_id && !a.needs_reauth)
    })
    .await?;

    // Storage cleanup (Settings › 本地存储) removes the stored body of mail older than the range.
    core.update_settings(|s| s.sync_window_days = Some(30)).map_err(fail)?;
    let cleaned = core.clear_local_storage(&account_id, true).await.map_err(fail);
    core.update_settings(|s| s.sync_window_days = None).map_err(fail)?;
    let cleaned = cleaned?;
    if cleaned.bodies == 0 {
        return Err(format!("storage cleanup removed no body: {cleaned:?}"));
    }
    println!("[mail-e2e] storage cleanup removed {} bodies", cleaned.bodies);

    // Open the old mail: 正在加载邮件正文… while its body is downloaded again, then the body.
    // The conversation is read in the background (app/detail.rs); the reader is looked at
    // when its cards first show, right after the update that shows them, before a download
    // can land.
    let first_shown: std::rc::Rc<Cell<Option<bool>>> = Default::default();
    let mut watch = None;
    update(cx, &mut |app, _, cx| {
        if let Some(id) = thread_by_subject(app, "Old report") {
            let seen = first_shown.clone();
            let shows = move |app: &WaftApp| {
                let view = app.reader.thread.as_ref().filter(|v| v.thread_id == id)?;
                Some(view.cards.iter().any(|c| c.body.is_none() && c.error.is_none() && c.html.is_none()))
            };
            watch = Some(cx.observe_self(move |app, _| {
                if seen.get().is_none() {
                    seen.set(shows(app));
                }
            }));
            app.select_thread(&thread_by_subject(app, "Old report").unwrap_or_default());
            cx.notify();
        }
    })?;
    wait_for(this, cx, "the old mail was read", 10, |_| first_shown.get().is_some()).await?;
    drop(watch);
    if first_shown.get() != Some(true) {
        return Err("the old mail did not wait for its body".into());
    }
    println!("[mail-e2e] the reader waits for the body");
    wait_for(this, cx, "the body was downloaded and shown", 30, |app| {
        app.reader.thread.as_ref().is_some_and(|v| {
            v.cards.iter().any(|c| c.html.as_deref().is_some_and(|h| h.contains("Figures from 2024")) && c.body.is_some())
        })
    })
    .await?;

    // Star it (pushed to the server with the next round).
    update(cx, &mut |app, window, cx| {
        if let Some(id) = thread_by_subject(app, "Old report") {
            app.mutate(vec![id], ThreadAction::Star, window, cx);
        }
    })?;

    // Reply with Cc, Bcc and an attachment, with five seconds to undo.
    core.update_settings(|s| s.send_delay_seconds = 5).map_err(fail)?;
    update(cx, &mut |app, window, cx| app.compose_demo("compose-reply:e2e-reply", window, cx))?;
    wait_for(this, cx, "the 撤销发送 countdown is shown", 20, |app| {
        app.mail.queued.first().is_some_and(|q| app.toast_shown(&format!("delivery:{}", q.delivery_id)))
            && toast_titled(app, "邮件将在 {0} 秒后发出")
    })
    .await?;
    // 撤销发送: the compose window opens again with the draft (and, in this run, sends it).
    core.update_settings(|s| s.send_delay_seconds = 1).map_err(fail)?;
    let mut pressed = None;
    update(cx, &mut |app, window, cx| pressed = app.press_newest_toast_action(window, cx))?;
    let undo_label = this.update(cx, |app, _| app.lang.t("撤销发送")).map_err(|_| "the window closed")?;
    if pressed.as_deref() != Some(undo_label.as_str()) {
        return Err(format!("the newest toast's button was {pressed:?}"));
    }
    wait_for(this, cx, "the send was withdrawn and queued again", 20, |app| {
        toast_titled(app, "已撤销发送") && app.mail.queued.len() == 2
    })
    .await?;
    wait_for(this, cx, "the delivery was reported", 60, |app| !app.mail.deliveries.is_empty()).await?;
    let outcome = this.update(cx, |app, _| app.mail.deliveries[0].clone()).map_err(|_| "the window closed")?;
    if !matches!(outcome.outcome, SendOutcome::Sent) {
        return Err(format!("the send ended {:?}: {}", outcome.outcome, outcome.detail));
    }
    println!("[mail-e2e] sent: {}", outcome.detail);

    // 立即同步 (the palette's 立即同步邮箱): the star and the copy in Sent reach the server.
    update(cx, &mut |app, _, _| app.mail.last_sync = None)?;
    update(cx, &mut |app, window, cx| {
        app.run_menu_action(MenuAction::Mail(MailAction::SyncNow(Some(account_id.clone()))), window, cx)
    })?;
    wait_for(this, cx, "立即同步 finished", 60, |app| app.mail.last_sync.is_some()).await?;
    let synced = this.update(cx, |app, _| app.mail.last_sync.clone()).map_err(|_| "the window closed")?;
    if let Some(Err(e)) = synced {
        return Err(format!("立即同步 failed: {e}"));
    }
    wait_for(this, cx, "the sent reply is listed", 30, |app| {
        app.mailbox.threads.iter().any(|t| t.subject == "Old report" && t.message_count >= 2)
    })
    .await?;

    // Create in the chosen mailbox through the same dialog as the sidebar's plus button.
    update(cx, &mut |app, window, cx| {
        let target = super::sidebar::FolderTarget::Create { account: account_id.clone(), parent: None };
        app.open_folder_dialog(target, "  Receipts  ", window, cx);
    })?;
    update(cx, &mut |app, window, cx| app.submit_rename(window, cx))?;
    wait_for(this, cx, "the folder was created", 30, |app| {
        app.mailbox.folders.iter().any(|f| f.account_id == account_id && f.name == "Receipts")
    }).await?;

    // Rename and delete a folder on the server (the sidebar's label dialogs).
    let projects = this
        .update(cx, |app, _| app.mailbox.folders.iter().find(|f| f.name == "Projects").map(|f| f.id.clone()))
        .map_err(|_| "the window closed")?
        .ok_or("no Projects folder")?;
    update(cx, &mut |app, window, cx| app.save_folder(super::sidebar::FolderTarget::Rename { folder: projects.clone() }, "Projects 2026".into(), window, cx))?;
    wait_for(this, cx, "the folder was renamed", 30, |app| app.mailbox.folders.iter().any(|f| f.name == "Projects 2026")).await?;
    let renamed = this
        .update(cx, |app, _| app.mailbox.folders.iter().find(|f| f.name == "Projects 2026").map(|f| f.id.clone()))
        .map_err(|_| "the window closed")?
        .ok_or("no renamed folder")?;
    update(cx, &mut |app, window, cx| {
        app.run_menu_action(MenuAction::Sidebar(super::sidebar::SidebarAction::DeleteLabel(renamed.clone())), window, cx)
    })?;
    wait_for(this, cx, "the folder was deleted", 30, |app| !app.mailbox.folders.iter().any(|f| f.name.starts_with("Projects"))).await?;

    // Forward the mail with an attachment: the original's file comes along
    // (`prepare_forward_attachments`, read from the server) and goes out with the forward.
    update(cx, &mut |app, window, cx| {
        if let Some(id) = thread_by_subject(app, "Budget sheet") {
            app.select_thread(&id);
            app.compose_demo("compose-forward:e2e-forward", window, cx);
        }
    })?;
    wait_for(this, cx, "the forward was reported", 60, |app| app.mail.deliveries.len() >= 2).await?;
    let outcome = this.update(cx, |app, _| app.mail.deliveries[1].clone()).map_err(closed)?;
    if !matches!(outcome.outcome, SendOutcome::Sent) {
        return Err(format!("the forward ended {:?}: {}", outcome.outcome, outcome.detail));
    }
    println!("[mail-e2e] forwarded: {}", outcome.detail);

    // 立即同步 again: the forward's copy reaches Sent, so removing the account discards no
    // sync task.
    update(cx, &mut |app, _, _| app.mail.last_sync = None)?;
    update(cx, &mut |app, window, cx| app.run_mail_action(MailAction::SyncNow(Some(account_id.clone())), window, cx))?;
    wait_for(this, cx, "立即同步 finished again", 60, |app| app.mail.last_sync.is_some()).await?;
    wait_for(this, cx, "no sync task is left", 30, |_| core.account_removal_counts(&account_id).is_ok_and(|c| c == [0, 0, 0])).await?;

    // Nothing waits to be sent or written.
    wait_for(this, cx, "no change waits for the server", 30, |app| {
        app.mail.statuses.iter().all(|s| s.pending_ops_count == 0 && s.state == "idle")
    })
    .await?;

    // 移除账号 in Settings › 账号: the question with what this computer would lose, then
    // 确认移除; the mailbox and its local mail go, the server keeps everything.
    update(cx, &mut |app, window, cx| {
        app.open_settings(Some("accounts"), window, cx);
        app.ask_remove_account(account_id.clone(), cx);
    })?;
    let asked = this.update(cx, |app, _| app.mail.accounts_page.removal.clone()).map_err(closed)?;
    let Some((asked_for, counts)) = asked else { return Err("移除账号 asked nothing".into()) };
    if asked_for != account_id {
        return Err(format!("移除账号 asked about {asked_for}"));
    }
    println!("[mail-e2e] 移除账号 asked first: drafts, deliveries, sync tasks {counts:?}");
    if counts != [0, 0, 0] {
        return Err(format!("移除账号 would discard {counts:?}"));
    }
    update(cx, &mut |app, window, cx| app.remove_account_confirmed(window, cx))?;
    wait_for(this, cx, "the mailbox was removed", 60, |app| {
        app.mailbox.accounts.is_empty() && app.mail.details.is_empty() && toast_titled(app, "已移除 {0}")
    })
    .await?;
    Ok(())
}
