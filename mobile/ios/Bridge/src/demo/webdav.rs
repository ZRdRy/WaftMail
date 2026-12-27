//! A WebDAV folder that is not there: connecting to it, syncing, and the passwords next to it.
//!
//! A folder whose address says `backup` was written to by a computer: it holds a mailbox the
//! phone does not have, a newer signature, a name both changed, and three passwords. Any other
//! folder starts empty. A device at home (`….local`, a private address) shows its own
//! certificate first. The password "wrong" is refused, and so are a sync password and a recovery
//! key with "wrong" in them.

use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::sleep;
use waftmail_core::models::AddPasswordAccountRequest;
use waftmail_core::{Account, AuthMethod, Core, MailboxProfile, DATA_CHANGED};

use super::answers::ANSWERS;
use super::servers::sync_soon;
use crate::methods::Work::{Later, Now};
use crate::methods::{webdav, Methods, Pending};
use crate::params::{json, Failure, Params};

pub const METHODS: Methods = &[
    ("webdav_status", Now(|core, _| json(status(core)?))),
    ("preview_webdav_sync", Later(connect)),
    ("confirm_webdav_sync", Later(confirm)),
    (
        "cancel_webdav_preview",
        Now(|_, p| {
            let token = p.text("token")?;
            drive().plan.take_if(|plan| plan.token == token);
            json(())
        }),
    ),
    ("inspect_webdav_certificate", Later(certificate)),
    ("sync_webdav_accounts", Later(sync)),
    ("disconnect_webdav", Later(disconnect)),
    // The passwords
    ("webdav_credentials_status", Now(|_, _| json(passwords_status()))),
    ("prepare_webdav_credentials", Later(prepare_backup)),
    ("confirm_webdav_credentials", Later(back_up)),
    ("retry_webdav_credentials", Later(|_, _| Ok(Box::pin(async { json(true) })))),
    ("disable_webdav_credentials", Later(withdraw)),
    ("preview_webdav_credential_restore", Later(preview_restore)),
    ("confirm_webdav_credential_restore", Later(restore)),
    (
        "cancel_webdav_credential_preview",
        Now(|_, p| {
            let token = p.text("token")?;
            drive().passwords.take_if(|step| step.token == token);
            json(())
        }),
    ),
];

pub const ACCOUNT_SYNC_CHANGED: &str = "waftmail://account-sync-changed";
const CREDENTIAL_SYNC_CHANGED: &str = "waftmail://mail-credential-sync-changed";
const NOT_CONNECTED: &str = "尚未连接 WebDAV";
const EXPIRED: &str = "WebDAV 预览已过期，请重新预览";
const CREDENTIALS_EXPIRED: &str = "邮箱凭据预览已过期，请重新预览";

/// What a computer has written to a folder.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    /// A mailbox the phone does not have, and what it is called there.
    mailbox: AddPasswordAccountRequest,
    alias: String,
    /// A mailbox whose signature is newer there.
    update: Change,
    /// One that both devices have changed.
    conflict: Change,
    recovery_key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Change {
    account: String,
    #[serde(default)]
    display_name: Option<String>,
    signature: String,
}

/// The connection, and what waits for the user's word.
#[derive(Default)]
struct Drive {
    url: Option<String>,
    synced_at: i64,
    plan: Option<Plan>,
    /// The mailboxes whose passwords are backed up, and since when.
    backup: Option<(Vec<String>, i64)>,
    passwords: Option<PasswordStep>,
}

struct Plan {
    token: String,
    url: String,
}

/// A backup or a recovery that was shown and not yet confirmed.
struct PasswordStep {
    token: String,
    accounts: Vec<String>,
}

fn drive() -> MutexGuard<'static, Drive> {
    static DRIVE: LazyLock<Mutex<Drive>> = LazyLock::new(Mutex::default);
    DRIVE.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn token() -> String {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    format!("sample-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// Whether a computer has written to this folder.
fn holds_backup(url: &str) -> bool {
    url.contains("backup")
}

// ---- The mailboxes ----

fn status(core: &Core) -> Result<Value, Failure> {
    let accounts = core.list_accounts()?.len();
    let drive = drive();
    Ok(json!({
        "url": drive.url,
        "accountCount": if drive.url.is_some() { accounts } else { 0 },
        "lastSyncedAt": drive.url.as_ref().map(|_| drive.synced_at),
        "issue": null,
    }))
}

fn connect(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, setup) = (core.clone(), webdav::setup(p)?);
    if drive().url.is_some() {
        return Err("请先断开当前 WebDAV 连接".into());
    }
    if setup.passphrase.trim().chars().count() < 12 || setup.passphrase == setup.password {
        return Err("同步密码至少 12 个字符，并且须与 WebDAV 登录密码不同".into());
    }
    let address = url::Url::parse(setup.url.trim()).map_err(|_| "WebDAV 地址无效")?;
    let Some(host) = address.host().filter(|_| address.scheme() == "https" && address.query().is_none()) else {
        return Err("请输入 HTTPS WebDAV 文件夹地址，用户名和密码单独填写".into());
    };
    if setup.username.trim().is_empty() || setup.password.is_empty() {
        return Err("请输入有效的 WebDAV 用户名和应用密码".into());
    }
    let at_home = match host {
        url::Host::Domain(name) => name.ends_with(".local"),
        url::Host::Ipv4(address) => address.is_private(),
        url::Host::Ipv6(_) => false,
    };
    let url = format!("{}/", address.as_str().trim_end_matches('/'));
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(1000)).await;
        if at_home && setup.certificate.is_none() {
            return Err("这台设备使用自己签发的证书，需要确认后才能连接".into());
        }
        if setup.password == "wrong" {
            return Err("WebDAV 登录失败或没有文件夹权限".into());
        }
        if holds_backup(&url) && setup.passphrase.contains("wrong") {
            return Err("同步密码错误或 WebDAV 文件已损坏".into());
        }
        let items = items(&core, holds_backup(&url))?;
        let token = token();
        drive().plan = Some(Plan { token: token.clone(), url });
        Ok(json!({ "token": token, "items": items }))
    }))
}

/// What connecting changes: everything goes to an empty folder; one with a backup brings the
/// computer's version of what differs here.
fn items(core: &Core, holds_backup: bool) -> Result<Vec<Value>, Failure> {
    let Backup { mailbox, update, conflict, .. } = &ANSWERS.backup;
    let accounts = core.list_accounts()?;
    let row = |account: &Account, action| item(account.provider.as_str(), &account.auth_method, &account.email, action);
    if !holds_backup {
        return Ok(accounts.iter().map(|account| row(account, "upload")).collect());
    }
    let mut items = Vec::new();
    for account in &accounts {
        let change = [update, conflict].into_iter().find(|change| change.account == account.id);
        let Some(change) = change else { continue };
        let local = profile(core, account)?;
        let cloud = change.apply(&local);
        if cloud == local {
            continue;
        }
        if change.account == update.account {
            items.push(row(account, "update"));
            continue;
        }
        let version = |profile: &MailboxProfile| {
            json!({
                "displayName": profile.display_name, "alias": profile.alias, "group": profile.group,
                "color": account.color, "signature": profile.signature, "incoming": null, "outgoing": null,
            })
        };
        let mut item = row(account, "conflict");
        (item["local"], item["cloud"]) = (version(&local), version(&cloud));
        items.push(item);
    }
    if !accounts.iter().any(|account| account.email == mailbox.email) {
        items.push(item(mailbox.provider.as_str(), &AuthMethod::Password, &mailbox.email, "import"));
    }
    Ok(items)
}

fn item(provider: &str, method: &AuthMethod, email: &str, action: &str) -> Value {
    json!({
        "id": identity(provider, method, email), "email": email, "action": action, "keepLocalServer": false,
        "local": null, "cloud": null,
    })
}

/// A mailbox's name across devices.
fn identity(provider: &str, method: &AuthMethod, email: &str) -> String {
    format!("{provider}/{}/{}", method.as_str(), email.to_lowercase())
}

fn profile(core: &Core, account: &Account) -> Result<MailboxProfile, Failure> {
    let organization = core.settings()?.account_organization.remove(&account.id).unwrap_or_default();
    Ok(MailboxProfile {
        display_name: account.display_name.clone(),
        signature: account.signature.clone(),
        alias: organization.alias,
        group: organization.group,
    })
}

impl Change {
    fn apply(&self, profile: &MailboxProfile) -> MailboxProfile {
        MailboxProfile {
            display_name: self.display_name.clone().unwrap_or_else(|| profile.display_name.clone()),
            signature: self.signature.clone(),
            ..profile.clone()
        }
    }

    /// Takes over what the computer wrote.
    fn adopt(&self, core: &Core) -> Result<(), Failure> {
        let accounts = core.list_accounts()?;
        let account = accounts.iter().find(|account| account.id == self.account).ok_or("账号不存在")?;
        let before = profile(core, account)?;
        Ok(core.edit_mailbox_profile(&account.id, &before, &self.apply(&before))?)
    }
}

fn confirm(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, token, choices) = (core.clone(), p.text("token")?, p.get::<serde_json::Map<String, Value>>("choices")?);
    let plan = drive().plan.take_if(|plan| plan.token == token).ok_or(EXPIRED)?;
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(1000)).await;
        let brings_changes = holds_backup(&plan.url);
        if brings_changes {
            let Backup { mailbox, alias, update, conflict, .. } = &ANSWERS.backup;
            let items = items(&core, true)?;
            let undecided = |item: &&Value| item["action"] == "conflict" && !choices.contains_key(item["id"].as_str().unwrap_or_default());
            if items.iter().any(|item| undecided(&item)) {
                return Err("WebDAV 有待确认的账号配置冲突".into());
            }
            for item in &items {
                match item["action"].as_str() {
                    Some("import") => {
                        // Its password comes with the other backup, or from the user.
                        let account = core.accept_sample_account(AddPasswordAccountRequest { password: String::new(), ..mailbox.clone() })?;
                        let before = profile(&core, &account)?;
                        core.edit_mailbox_profile(&account.id, &before, &MailboxProfile { alias: alias.clone(), ..before.clone() })?;
                    }
                    Some("update") => update.adopt(&core)?,
                    Some("conflict") if choices[item["id"].as_str().unwrap_or_default()] == "cloud" => conflict.adopt(&core)?,
                    _ => {}
                }
            }
            core.announce_sample(DATA_CHANGED, ());
        }
        {
            let mut drive = drive();
            (drive.url, drive.synced_at) = (Some(plan.url), now());
        }
        core.announce_sample(ACCOUNT_SYNC_CHANGED, brings_changes);
        json(())
    }))
}

fn certificate(_: &Core, p: &Params) -> Result<Pending, Failure> {
    let address = url::Url::parse(p.text("url")?.trim()).map_err(|_| "WebDAV 地址无效")?;
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(500)).await;
        Ok(json!({
            "host": address.host_str(),
            "fingerprint": "5f2c9a".repeat(10) + "81d4",
            "name": "nas.local",
            "expires": now() + 400 * 86_400_000,
        }))
    }))
}

fn sync(core: &Core, _: &Params) -> Result<Pending, Failure> {
    if drive().url.is_none() {
        return Err(NOT_CONNECTED.into());
    }
    let core = core.clone();
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(900)).await;
        drive().synced_at = now();
        core.announce_sample(ACCOUNT_SYNC_CHANGED, false);
        json(())
    }))
}

/// The files in the folder stay, and so do the mailboxes.
fn disconnect(core: &Core, _: &Params) -> Result<Pending, Failure> {
    let core = core.clone();
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(500)).await;
        *drive() = Drive::default();
        core.announce_sample(ACCOUNT_SYNC_CHANGED, false);
        json(())
    }))
}

// ---- The passwords ----

fn passwords_status() -> Value {
    let drive = drive();
    let accounts = drive.backup.as_ref().map(|(accounts, _)| accounts.clone()).unwrap_or_default();
    json!({ "enabled": !accounts.is_empty(), "selectedIds": accounts, "issue": null, "operation": null })
}

/// The folder in use, once connected.
fn folder() -> Result<String, Failure> {
    drive().url.clone().ok_or_else(|| NOT_CONNECTED.into())
}

fn check_recovery_key(key: &str) -> Result<(), Failure> {
    match key.trim() {
        key if !key.starts_with("wv1-") || key.len() != 47 => Err("恢复密钥格式无效".into()),
        key if key.contains("wrong") => Err("恢复密钥错误或邮箱凭据文件损坏".into()),
        _ => Ok(()),
    }
}

/// Without the key of a backup another device made, there is nothing to confirm yet.
fn prepare_backup(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, accounts, key) = (core.clone(), p.get::<Vec<String>>("accountIds")?, p.maybe("recoveryKey")?);
    if let Some(key) = &key {
        check_recovery_key(key)?;
    }
    if accounts.is_empty() {
        return Err("请选择要同步登录凭据的邮箱".into());
    }
    let folder = folder()?;
    let ready = |account: &Account| account.auth_method == AuthMethod::Password && !account.needs_reauth;
    let known = core.list_accounts()?;
    if !accounts.iter().all(|id| known.iter().any(|account| account.id == *id && ready(account))) {
        return Err("所选邮箱需要先登录，再开启凭据同步".into());
    }
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(700)).await;
        let is_new = drive().backup.is_none();
        let replaces = is_new && holds_backup(&folder);
        if replaces && key.is_none() {
            return Ok(json!({ "token": null, "recoveryKey": null, "replacesOtherDevice": false }));
        }
        let token = token();
        drive().passwords = Some(PasswordStep { token: token.clone(), accounts });
        let shown = (is_new && !replaces).then_some(&ANSWERS.backup.recovery_key);
        Ok(json!({ "token": token, "recoveryKey": shown, "replacesOtherDevice": replaces }))
    }))
}

fn take_step(p: &Params) -> Result<PasswordStep, Failure> {
    let token = p.text("token")?;
    drive().passwords.take_if(|step| step.token == token).ok_or_else(|| CREDENTIALS_EXPIRED.into())
}

fn back_up(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, step) = (core.clone(), take_step(p)?);
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(900)).await;
        drive().backup = Some((step.accounts, now()));
        core.announce_sample(CREDENTIAL_SYNC_CHANGED, ());
        json(())
    }))
}

/// Takes the backup of the passwords away.
fn withdraw(core: &Core, _: &Params) -> Result<Pending, Failure> {
    let core = core.clone();
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(700)).await;
        drive().backup = None;
        core.announce_sample(CREDENTIAL_SYNC_CHANGED, ());
        json(true)
    }))
}

fn preview_restore(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let core = core.clone();
    check_recovery_key(&p.text("recoveryKey")?)?;
    let folder = folder()?;
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(900)).await;
        let accounts = core.list_accounts()?;
        let own = drive().backup.clone();
        let (emails, updated_at): (Vec<String>, i64) = match own {
            Some((ids, at)) => (accounts.iter().filter(|a| ids.contains(&a.id)).map(|a| a.email.clone()).collect(), at),
            // The computer backed up every mailbox with a password, the phone's own and one more.
            None if holds_backup(&folder) => {
                let own = accounts.iter().filter(|a| a.auth_method == AuthMethod::Password).map(|a| a.email.clone());
                let mut emails: Vec<_> = own.chain([ANSWERS.backup.mailbox.email.clone()]).collect();
                emails.sort();
                emails.dedup();
                (emails, now() - 2 * 86_400_000)
            }
            None => return Err("未找到邮箱凭据备份".into()),
        };
        let mut ready = Vec::new();
        let rows: Vec<Value> = emails
            .iter()
            .map(|email| match accounts.iter().find(|account| account.email == *email) {
                Some(account) if account.needs_reauth => {
                    ready.push(account.id.clone());
                    row(account, "ready")
                }
                Some(account) => row(account, "alreadyConnected"),
                None => {
                    let provider = ANSWERS.backup.mailbox.provider.as_str();
                    json!({ "id": identity(provider, &AuthMethod::Password, email), "email": email, "outcome": "missingAccount" })
                }
            })
            .collect();
        let token = (!ready.is_empty()).then(token);
        drive().passwords = token.clone().map(|token| PasswordStep { token, accounts: ready });
        Ok(json!({ "token": token, "updatedAt": updated_at, "rows": rows }))
    }))
}

fn row(account: &Account, outcome: &str) -> Value {
    let id = identity(account.provider.as_str(), &account.auth_method, &account.email);
    json!({ "id": id, "email": account.email, "outcome": outcome })
}

/// Signs in to every mailbox that waits for its password.
fn restore(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, step) = (core.clone(), take_step(p)?);
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(1500)).await;
        let mut rows = Vec::new();
        for id in &step.accounts {
            let account = core.accept_sample_password(id, "sample", None)?;
            sync_soon(&core, id);
            rows.push(row(&account, "restored"));
        }
        Ok(rows.into())
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_backup_is_complete() {
        let Backup { mailbox, update, conflict, recovery_key, .. } = &ANSWERS.backup;
        assert!(check_recovery_key(recovery_key).is_ok());
        assert_eq!(check_recovery_key("wv1-short").unwrap_err().0, "恢复密钥格式无效");
        assert!(mailbox.email.ends_with("example.com") && update.account != conflict.account);
    }
}
