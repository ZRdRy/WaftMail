//! What mail servers would have answered: looking for new mail, finding and trying the servers of
//! a new mailbox, a new password, labels, mailing lists, and pictures on the web. Also what the
//! phone keeps for each mailbox and the sorting model's pass over earlier mail, which a mailbox
//! of forty letters would not show.
//!
//! The address and the password decide how adding a mailbox goes: see [`found_servers`] and
//! [`refusal`].

use std::collections::BTreeMap;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Value};
use tokio::time::sleep;
use waftmail_core::decision_model::{DECISION_BACKFILL, DECISION_STATUS};
use waftmail_core::models::{
    AddPasswordAccountRequest, AutoconfigResult, OutgoingServer, Pop3Security, ServerConfig, TestConnectionResult,
};
use waftmail_core::{Core, ProviderKind, DATA_CHANGED};
use waftmail_host::async_runtime;

use super::{fixtures, letters};
use crate::methods::Work::{Later, Now};
use crate::methods::{compose, later, Methods, Pending};
use crate::params::{json, Answer, Failure, Params};

pub const METHODS: Methods = &[
    ("sync_account", Later(sync_account)),
    ("discover_autoconfig", Later(discover)),
    ("test_connection", Later(test_connection)),
    ("add_password_account", Later(add_mailbox)),
    ("start_oauth_account", Later(|_, _| Err("演示邮箱不能在网页上登录".into()))),
    ("update_account_password", Later(update_password)),
    ("update_account_outgoing", Later(update_outgoing)),
    ("domain_icon", Now(|_, _| json(()))),
    ("local_storage_info", Now(|_, p| storage_info(&p.text("accountId")?))),
    ("clear_local_storage", Later(clear_storage)),
    ("create_folder", Later(create_label)),
    ("rename_folder", Later(|core, p| change_label(core, p, Some(p.text("name")?)))),
    ("delete_folder", Later(|core, p| change_label(core, p, None))),
    ("send_message", Later(send)),
    ("unsubscribe_message", Later(unsubscribe)),
    // A picture on the web that a letter shows, as a `data:` URL; null for any other address.
    ("demo_picture", Now(|_, p| json(picture(&p.text("url")?)))),
    ("save_decision_config", Now(|core, p| json(core.save_sample_decision_config(p.get("req")?)?))),
    ("decision_status", Now(|_, _| json(sorting().status()))),
    ("decision_retry", Now(|_, _| json(()))),
    ("decision_backfill", Now(sort_earlier_mail)),
    ("decision_check_draft", Now(|_, _| json(()))),
];

// ---- New mail ----

fn sync_account(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, only) = (core.clone(), p.maybe("accountId")?);
    Ok(Box::pin(async move { json(sync(core, only).await?) }))
}

/// Looks for new mail and finds none.
pub async fn sync(core: Core, only: Option<String>) -> Result<usize, Failure> {
    let accounts = core.list_accounts()?;
    let asked: Vec<_> = accounts.into_iter().filter(|a| only.as_ref().is_none_or(|id| *id == a.id)).collect();
    for account in asked.iter().filter(|a| !a.needs_reauth) {
        core.report_sample_sync(&account.id, "syncing", "")?;
    }
    sleep(Duration::from_millis(900)).await;
    for account in asked.iter().filter(|a| !a.needs_reauth) {
        core.finish_sample_sync(&account.id)?;
    }
    match asked.as_slice() {
        [account] if account.needs_reauth => Err("邮箱没有接受保存的授权码，请更新密码".into()),
        _ => Ok(0),
    }
}

/// The same without waiting for it, as the mail code does after a change.
pub fn sync_soon(core: &Core, account_id: &str) {
    async_runtime::spawn(sync(core.clone(), Some(account_id.to_owned())));
}

// ---- Mailboxes ----

fn discover(_: &Core, p: &Params) -> Result<Pending, Failure> {
    let email = p.text("email")?;
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(1000)).await;
        json(found_servers(email.trim().rsplit('@').next().unwrap_or_default().to_lowercase().as_str()))
    }))
}

/// What a search for the servers of an address finds.
fn found_servers(domain: &str) -> AutoconfigResult {
    let servers = |source: &str| AutoconfigResult {
        imap_host: format!("imap.{domain}"),
        imap_port: 993,
        imap_tls: true,
        smtp_host: format!("smtp.{domain}"),
        smtp_port: 465,
        smtp_tls: "tls".into(),
        source: source.into(),
        ..AutoconfigResult::default()
    };
    match domain {
        "studio.example" => {
            AutoconfigResult { found: true, imap_verified: true, smtp_verified: true, ..servers("autoconfig") }
        }
        "receive.example" => AutoconfigResult { found: true, imap_verified: true, ..servers("dns") },
        "pop.example" => AutoconfigResult {
            imap_host: String::new(),
            smtp_verified: true,
            pop3_only: true,
            pop3_host: Some(format!("pop.{domain}")),
            pop3_port: Some(995),
            pop3_security: Some(Pop3Security::Tls),
            ..servers("pop3")
        },
        "office.example" => AutoconfigResult {
            found: true,
            imap_host: "outlook.office365.com".into(),
            imap_verified: true,
            smtp_host: "smtp.office365.com".into(),
            smtp_port: 587,
            smtp_tls: "starttls".into(),
            smtp_verified: true,
            provider: Some(ProviderKind::Outlook),
            ..servers("mx")
        },
        "proton.example" => {
            AutoconfigResult { imap_host: String::new(), smtp_host: String::new(), unsupported: Some("proton".into()), ..servers("mx") }
        }
        "expired.example" => AutoconfigResult { tls_problem: Some("certificate".into()), ..servers("tls-problem") },
        domain if !domain.contains('.') => {
            AutoconfigResult { imap_host: String::new(), smtp_host: String::new(), ..servers("invalid-domain") }
        }
        _ => servers("heuristic"),
    }
}

/// Why the servers turn a sign-in down: the password is "wrong", or nobody can send from
/// `receive.example`.
fn refusal(email: &str, password: &str, servers: &ServerConfig) -> Option<String> {
    let pop3 = servers.pop3.is_some();
    if password.trim() == "wrong" {
        let refused = if pop3 { "POP3 登录被拒绝，请检查密码或邮箱授权码" } else { "邮箱服务器拒绝了密码或授权码: AUTHENTICATIONFAILED" };
        return Some(refused.into());
    }
    (email.trim().ends_with("@receive.example") && !servers.receive_only)
        .then(|| format!("{} 已通过，但 SMTP {} 未解析到地址", if pop3 { "POP3" } else { "IMAP" }, servers.smtp_host))
}

/// How long servers take to check a sign-in.
const SIGN_IN: Duration = Duration::from_millis(1500);

fn test_connection(_: &Core, p: &Params) -> Result<Pending, Failure> {
    let (email, password, servers): (_, _, ServerConfig) = (p.text("email")?, p.text("password")?, p.get("serverConfig")?);
    Ok(Box::pin(async move {
        sleep(SIGN_IN).await;
        let incoming = if servers.pop3.is_some() { "POP3 登录与 UIDL 验证通过" } else { "IMAP 登录成功" };
        let (ok, message) = match refusal(&email, &password, &servers) {
            Some(refusal) => (false, refusal),
            None if servers.receive_only => (true, incoming.to_owned()),
            None => {
                let ServerConfig { smtp_host, smtp_port, .. } = servers;
                (true, format!("收发验证均通过（{incoming} · SMTP {smtp_host}:{smtp_port} 握手与认证正常）"))
            }
        };
        json(TestConnectionResult { ok, message, capabilities: Vec::new() })
    }))
}

fn add_mailbox(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, req): (_, AddPasswordAccountRequest) = (core.clone(), p.get("req")?);
    Ok(Box::pin(async move {
        sleep(SIGN_IN).await;
        if let Some(refusal) = refusal(&req.email, &req.password, &req.server_config) {
            return Err(refusal.into());
        }
        let account = core.accept_sample_account(req)?;
        sync_soon(&core, &account.id);
        json(account)
    }))
}

fn update_password(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let core = core.clone();
    let (id, password, login_name) = (p.text("accountId")?, p.text("password")?, p.maybe("loginName")?);
    Ok(Box::pin(async move {
        sleep(SIGN_IN).await;
        let account = core.list_accounts()?.into_iter().find(|account| account.id == id).ok_or("账号不存在")?;
        // Only the incoming server is asked about a password that was replaced.
        let servers = ServerConfig { receive_only: true, ..account.server_config };
        if let Some(refusal) = refusal(&account.email, &password, &servers) {
            return Err(refusal.into());
        }
        let account = core.accept_sample_password(&id, &password, login_name.as_deref())?;
        sync_soon(&core, &id);
        json(account)
    }))
}

fn update_outgoing(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, id, outgoing) = (core.clone(), p.text("accountId")?, p.optional::<OutgoingServer>("outgoing")?);
    Ok(Box::pin(async move {
        // Turning sending off asks no server.
        if outgoing.is_some() {
            sleep(Duration::from_millis(900)).await;
        }
        json(core.accept_sample_outgoing(&id, outgoing)?)
    }))
}

fn create_label(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, account, name) = (core.clone(), p.text("accountId")?, p.text("name")?);
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(600)).await;
        json(core.accept_new_sample_label(&account, &name)?)
    }))
}

fn change_label(core: &Core, p: &Params, name: Option<String>) -> Result<Pending, Failure> {
    let (core, id) = (core.clone(), p.text("folderId")?);
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(600)).await;
        json(core.accept_sample_label(&id, name.as_deref())?)
    }))
}

// ---- What the phone keeps ----

/// By mailbox, in megabytes: attachments, and the text of letters older than what is synced.
fn kept() -> MutexGuard<'static, BTreeMap<String, (u64, u64)>> {
    static KEPT: LazyLock<Mutex<BTreeMap<String, (u64, u64)>>> = LazyLock::new(|| {
        let kept = [("me", (318, 94)), ("work", (836, 264)), ("qq", (62, 24))];
        Mutex::new(kept.into_iter().map(|(id, size)| (id.to_owned(), size)).collect())
    });
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

const MEGABYTE: u64 = 1_000_000;
const LETTERS_IN_A_MEGABYTE: u64 = 21;

fn storage_info(account_id: &str) -> Answer {
    let (attachments, letters) = kept().get(account_id).copied().unwrap_or_default();
    Ok(json!({
        "canClear": true,
        "attachmentBytes": attachments * MEGABYTE,
        "olderBodies": letters * LETTERS_IN_A_MEGABYTE,
        "olderBodyBytes": letters * MEGABYTE,
        "reclaimableDbBytes": 0,
    }))
}

fn clear_storage(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, id, older_bodies) = (core.clone(), p.text("accountId")?, p.flag("olderBodies")?);
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(900)).await;
        let mut kept = kept();
        let mut none = (0, 0);
        let (attachments, letters) = kept.get_mut(&id).unwrap_or(&mut none);
        let cleared = std::mem::take(if older_bodies { letters } else { attachments });
        core.announce_sample(DATA_CHANGED, ());
        Ok(json!({
            "attachments": if older_bodies { 0 } else { cleared },
            "bodies": if older_bodies { cleared * LETTERS_IN_A_MEGABYTE } else { 0 },
            "reclaimedBytes": cleared * MEGABYTE,
        }))
    }))
}

// ---- Letters ----

fn send(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, message) = (core.clone(), compose::message(p)?);
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(900)).await;
        let sent = core.send_sample_message(&message)?;
        core.announce_sample(DATA_CHANGED, ());
        json(sent)
    }))
}

fn unsubscribe(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let id = p.text("messageId")?;
    if !core.sample_list_is_left_at_once(&id)? {
        // Opens a page or writes a letter, which takes no server.
        return later(core.unsubscribe_message(&id));
    }
    Ok(Box::pin(async {
        sleep(Duration::from_millis(800)).await;
        Ok(json!({ "kind": "unsubscribed" }))
    }))
}

fn picture(url: &str) -> Option<String> {
    let name = url.strip_prefix("https://images.example.test/")?;
    Some(letters::data_url(name, fixtures::file(name)?))
}

// ---- Sorting ----

/// The sorting model's last pass, and one over earlier mail while it runs.
struct Sorting {
    checked_at: i64,
    decided: usize,
    /// The number of the pass that runs, if one does, and of the last one.
    running: Option<u32>,
    passes: u32,
}

impl Sorting {
    fn status(&self) -> Value {
        json!({
            "working": self.running.is_some(), "error": null, "detail": null, "failedAt": null,
            "checkedAt": self.checked_at, "decided": self.decided,
        })
    }
}

fn sorting() -> MutexGuard<'static, Sorting> {
    static SORTING: LazyLock<Mutex<Sorting>> = LazyLock::new(|| {
        Mutex::new(Sorting { checked_at: now() - 4 * 60_000, decided: 3, running: None, passes: 0 })
    });
    SORTING.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn announce_sorting(core: &Core) {
    let (status, running) = {
        let sorting = sorting();
        (sorting.status(), sorting.running.is_some())
    };
    core.announce_sample(DECISION_STATUS, status);
    core.announce_sample(DECISION_BACKFILL, running);
}

fn sort_earlier_mail(core: &Core, p: &Params) -> Answer {
    let start: Option<bool> = p.optional("start")?;
    let running = sorting().running;
    match (start, running) {
        (Some(true), None) => {
            if !core.decision_config()?.enabled {
                return Err("请先启用决策模型和分拣功能".into());
            }
            let pass = {
                let mut sorting = sorting();
                sorting.passes += 1;
                sorting.running = Some(sorting.passes);
                sorting.passes
            };
            announce_sorting(core);
            let core = core.clone();
            async_runtime::spawn(async move {
                sleep(Duration::from_millis(1300)).await;
                {
                    let mut sorting = sorting();
                    if sorting.running != Some(pass) {
                        return;
                    }
                    (sorting.running, sorting.checked_at, sorting.decided) = (None, now(), 41);
                }
                core.announce_sample(DATA_CHANGED, ());
                announce_sorting(&core);
            });
        }
        (Some(false), Some(_)) => {
            sorting().running = None;
            announce_sorting(core);
        }
        _ => {}
    }
    json(sorting().running.is_some())
}
