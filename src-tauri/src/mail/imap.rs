use super::tls;
use crate::db::{Database, MutationOpPayload};
use crate::models::{ServerConfig, TestConnectionResult};
use crate::net_proxy::Via;
use async_imap::types::{Flag, NameAttribute};
use base64::Engine;
use futures::StreamExt;
use imap_proto::{AttributeValue, MailboxDatum, Response, Status};
use mail_parser::{MessageParser, MimeHeaders};
use rustls::pki_types::ServerName;
use std::path::Path;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;

pub(crate) trait AsyncRw: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug> AsyncRw for T {}

pub(crate) type BoxedStream = Box<dyn AsyncRw>;
pub(crate) type ImapSession = async_imap::Session<BoxedStream>;

pub(crate) fn is_gmail_host(cfg: &ServerConfig) -> bool {
    let host = cfg.imap_host.trim().trim_end_matches('.');
    host.eq_ignore_ascii_case("imap.gmail.com") || host.eq_ignore_ascii_case("imap.googlemail.com")
}

struct XOAuth2Auth {
    payload: String,
}

impl async_imap::Authenticator for XOAuth2Auth {
    type Response = String;
    fn process(&mut self, _challenge: &[u8]) -> Self::Response {
        self.payload.clone()
    }
}

async fn connect_tcp(via: Via, host: &str, port: u16, addr: &str) -> Result<TcpStream, String> {
    tokio::time::timeout(std::time::Duration::from_secs(15), crate::net_proxy::connect(via, host, port))
        .await
        .map_err(|_| format!("连接 IMAP 服务器超时（{addr}），请检查网络或代理设置"))?
        .map_err(|e| format!("无法连接 IMAP 服务器 {addr}: {e}"))
}

enum OpenError {
    Failed(String),
    /// rustls could not agree on a cipher suite or version with the server.
    Incompatible(String),
}

impl OpenError {
    fn message(self) -> String {
        match self {
            OpenError::Failed(message) | OpenError::Incompatible(message) => message,
        }
    }
}

async fn starttls(tcp: TcpStream) -> Result<TcpStream, String> {
    let mut client = async_imap::Client::new(tcp);
    let _greeting =
        tokio::time::timeout(std::time::Duration::from_secs(10), client.read_response())
            .await
            .map_err(|_| "读取 IMAP 欢迎信息超时".to_string())?
            .map_err(|e| format!("读取 IMAP 欢迎信息失败: {e}"))?;
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        client.run_command_and_check_ok("STARTTLS", None),
    )
    .await
    .map_err(|_| "IMAP STARTTLS 协商超时".to_string())?
    .map_err(|e| format!("IMAP STARTTLS 不可用: {e}"))?;
    Ok(client.into_inner())
}

async fn open_stream(
    cfg: &ServerConfig,
    host: &str,
    addr: &str,
    tcp: TcpStream,
    platform_tls: bool,
) -> Result<BoxedStream, OpenError> {
    let (stage, tcp) = if cfg.imap_tls {
        ("TLS", tcp)
    } else {
        ("STARTTLS", starttls(tcp).await.map_err(OpenError::Failed)?)
    };
    let limit = std::time::Duration::from_secs(15);
    let timed_out = |_| OpenError::Failed(format!("IMAP {stage} 握手超时（{addr}）"));
    if platform_tls {
        let tls = tokio::time::timeout(limit, tls::connect_platform(host, tcp))
            .await
            .map_err(timed_out)?
            .map_err(|e| OpenError::Failed(format!("IMAP {stage} 握手失败: {e}")))?;
        return Ok(Box::new(tls));
    }
    let connector = tls::connector().map_err(OpenError::Failed)?;
    let server_name = ServerName::try_from(host.to_string())
        .map_err(|_| OpenError::Failed(format!("无效的 IMAP 主机名: {host}")))?;
    match tokio::time::timeout(limit, connector.connect(server_name, tcp))
        .await
        .map_err(timed_out)?
    {
        Ok(tls) => Ok(Box::new(tls)),
        Err(e) => {
            let message = tls::connection_error("IMAP", &format!("{stage} 握手失败"), &e);
            if tls::needs_platform_tls(&e) {
                Err(OpenError::Incompatible(message))
            } else {
                Err(OpenError::Failed(message))
            }
        }
    }
}

pub(crate) async fn connect_imap(
    via: Via,
    cfg: &ServerConfig,
    email: &str,
    secret_or_token: &str,
    is_oauth: bool,
) -> Result<ImapSession, String> {
    let host = cfg.imap_host.trim();
    if host.is_empty() {
        return Err("缺少 IMAP 服务器地址".into());
    }
    let addr = format!("{host}:{}", cfg.imap_port);
    let tcp = connect_tcp(via, host, cfg.imap_port, &addr).await?;
    let stream = match open_stream(cfg, host, &addr, tcp, false).await {
        Ok(stream) => stream,
        Err(OpenError::Incompatible(first)) => {
            let tcp = connect_tcp(via, host, cfg.imap_port, &addr).await?;
            open_stream(cfg, host, &addr, tcp, true)
                .await
                .map_err(|e| format!("{first}（系统 TLS 重试: {}）", e.message()))?
        }
        Err(OpenError::Failed(message)) => return Err(message),
    };

    let mut client = async_imap::Client::new(stream);
    if cfg.imap_tls {
        let _greeting =
            tokio::time::timeout(std::time::Duration::from_secs(10), client.read_response())
                .await
                .map_err(|_| format!("等待 IMAP 服务响应超时（{addr}）"))?
                .map_err(|e| format!("IMAP 握手响应异常: {e}"))?;
    }

    let mut session = if is_oauth {
        let auth_raw = format!("user={email}\x01auth=Bearer {secret_or_token}\x01\x01");
        let auth = XOAuth2Auth { payload: auth_raw };
        tokio::time::timeout(
            std::time::Duration::from_secs(15),
            client.authenticate("XOAUTH2", auth),
        )
        .await
        .map_err(|_| "IMAP XOAUTH2 认证超时".to_string())?
        .map_err(|(e, _)| format!("IMAP XOAUTH2 认证失败: {e}"))?
    } else {
        tokio::time::timeout(
            std::time::Duration::from_secs(15),
            client.login(cfg.login(email), secret_or_token),
        )
        .await
        .map_err(|_| "IMAP 登录超时，请检查网络连接或授权码".to_string())?
        .map_err(|(e, _)| {
            let detail = if credentials_rejected(&e) { LOGIN_REJECTED } else { LOGIN_RETRY };
            // Server prose can echo the LOGIN command. Keep only known response codes.
            format!("{detail}: {}", safe_login_code(&e))
        })?
    };

    // Send IMAP ID for Chinese providers (163/126/QQ/Exmail) to prevent Unsafe Login
    if cfg.needs_imap_id {
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            session.run_command_and_check_ok(
                r#"ID ("name" "Waft" "version" "0.1.0" "vendor" "Waft")"#,
            ),
        )
        .await;
    }

    Ok(session)
}

/// Starts the message when the server turned the password or authorization code down. Sync
/// reads it to ask for a new password instead of trying the rejected one again and again.
pub(crate) const LOGIN_REJECTED: &str = "邮箱服务器拒绝了密码或授权码";

const LOGIN_RETRY: &str = "IMAP 登录暂时失败";

pub(crate) fn login_reply_code(error: &str) -> Option<&str> {
    let (category, code) = error.split_once(": ")?;
    (matches!(category, LOGIN_REJECTED | LOGIN_RETRY) && matches!(
        code, "UNAVAILABLE" | "LIMIT" | "INUSE" | "SERVERBUG" | "EXPIRED" | "APP_PASSWORD_REQUIRED"
            | "AUTHENTICATIONFAILED" | "LOGIN_NO" | "IO"
    )).then_some(code)
}

fn safe_login_code(error: &async_imap::error::Error) -> &'static str {
    use async_imap::error::Error;
    let (Error::No(detail) | Error::Bad(detail)) = error else { return "IO"; };
    let detail = detail.to_ascii_uppercase();
    for (text, code) in [
        ("[UNAVAILABLE]", "UNAVAILABLE"),
        ("[LIMIT]", "LIMIT"),
        ("[INUSE]", "INUSE"),
        ("[SERVERBUG]", "SERVERBUG"),
        ("[EXPIRED]", "EXPIRED"),
        ("APPLICATION-SPECIFIC PASSWORD REQUIRED", "APP_PASSWORD_REQUIRED"),
        ("[AUTHENTICATIONFAILED]", "AUTHENTICATIONFAILED"),
    ] {
        if detail.contains(text) {
            return code;
        }
    }
    "LOGIN_NO"
}

pub(crate) fn login_rejected(error: &str) -> bool {
    error.starts_with(LOGIN_REJECTED)
}

/// A LOGIN denial without a credential error can be temporary. Keep it eligible for retry.
pub(crate) fn credentials_rejected(error: &async_imap::error::Error) -> bool {
    let async_imap::error::Error::No(detail) = error else {
        return false;
    };
    let detail = detail.to_ascii_uppercase();
    if ["[UNAVAILABLE]", "[LIMIT]", "[INUSE]", "[SERVERBUG]"]
        .iter()
        .any(|temporary| detail.contains(temporary))
    {
        return false;
    }
    [
        "[AUTHENTICATIONFAILED]",
        "[EXPIRED]",
        "APPLICATION-SPECIFIC PASSWORD REQUIRED",
        "INVALID CREDENTIALS",
        "INVALID PASSWORD",
        "INCORRECT PASSWORD",
        "BAD PASSWORD",
        "USERNAME AND PASSWORD NOT ACCEPTED",
    ]
    .iter()
    .any(|rejection| detail.contains(rejection))
}

pub(crate) async fn test_imap_connection(
    via: Via,
    cfg: &ServerConfig,
    email: &str,
    password: &str,
) -> TestConnectionResult {
    match connect_imap(via, cfg, email, password, false).await {
        Ok(mut session) => {
            let mut caps = Vec::new();
            if let Ok(Ok(cap_data)) = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                session.capabilities(),
            )
            .await
            {
                for c in cap_data.iter() {
                    caps.push(format!("{c:?}"));
                }
            }
            let _ = tokio::time::timeout(std::time::Duration::from_secs(3), session.logout()).await;
            TestConnectionResult {
                ok: true,
                message: "IMAP 登录成功".into(),
                capabilities: caps,
            }
        }
        Err(e) => TestConnectionResult {
            ok: false,
            message: e,
            capabilities: vec![],
        },
    }
}

/// Ends a session politely, if there is one.
pub(crate) async fn close(session: Option<ImapSession>) {
    if let Some(mut session) = session {
        let _ = tokio::time::timeout(std::time::Duration::from_secs(3), session.logout()).await;
    }
}

/// `existing` is a session that is already logged in (the one that just pushed local
/// changes); without it a new connection is made.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn sync_imap_account(
    existing: Option<ImapSession>,
    db: &Database,
    account_id: &str,
    email: &str,
    cfg: &ServerConfig,
    secret_or_token: &str,
    is_oauth: bool,
    attachments_dir: &Path,
    progress: impl FnMut(crate::models::SyncProgress),
) -> Result<usize, String> {
    let via = crate::net_proxy::via(account_id);
    let connect = || async {
        let session = connect_imap(via, cfg, email, secret_or_token, is_oauth).await?;
        if !is_oauth {
            super::sync::imap_password_accepted(db, account_id)?;
        }
        Ok::<_, String>(session)
    };
    let mut session = match existing {
        Some(session) => session,
        None => connect().await?,
    };
    let gmail_ids = if is_gmail_host(cfg) {
        tokio::time::timeout(std::time::Duration::from_secs(15), session.capabilities())
            .await
            .map_err(|_| "读取 IMAP 服务器能力超时")?
            .is_ok_and(|caps| caps.has_str("X-GM-EXT-1"))
    } else {
        false
    };
    sync_session(session, db, account_id, email, attachments_dir, gmail_ids, connect, progress).await
}

#[allow(clippy::too_many_arguments)]
async fn sync_session<F>(
    mut session: ImapSession,
    db: &Database,
    account_id: &str,
    email: &str,
    attachments_dir: &Path,
    gmail_ids: bool,
    reconnect: impl Fn() -> F,
    mut progress: impl FnMut(crate::models::SyncProgress),
) -> Result<usize, String>
where
    F: std::future::Future<Output = Result<ImapSession, String>>,
{
    let mut remote_folders = account_folders(&mut session, db, account_id).await?;
    remote_folders.sort_by_key(|folder| match folder.role {
        "inbox" => 0,
        "sent" => 1,
        "drafts" => 2,
        "archive" => 3,
        "trash" => 4,
        "spam" => 5,
        _ => 10,
    });
    let mut listed = Vec::with_capacity(remote_folders.len());
    for (idx, folder) in remote_folders.iter().enumerate() {
        let display = folder.display_name();
        let path = mailbox_display_path(&folder.decoded_name, folder.delimiter.as_deref());
        let id = db.upsert_catalog_folder(
            account_id, &display, &folder.remote_name, folder.role, None, (idx as i64) + 1,
            Some(folder.is_system()), (folder.role == "label").then_some(path.as_slice()),
        )?;
        listed.push((folder, id, display));
    }
    let names = remote_folders.iter().map(|folder| folder.remote_name.as_str()).collect::<Vec<_>>();
    db.reconcile_imap_folders(account_id, &names)?;
    let pending_folders = db.pending_imap_folders(account_id)?;
    let window = db.sync_window()?;
    let mut session = Some(session);
    let mut total = 0;
    let mut first_error = None;
    let mut failed_folders = 0;
    let mut sent_name = None;
    let mut fallback_name = None;

    for (folder, folder_id, display) in listed {
        if session.is_none() {
            session = Some(reconnect().await.map_err(|error| {
                format!("{}，重新连接失败：{error}", first_error.as_deref().unwrap_or("同步中断"))
            })?);
        }
        // A MOVE can become visible between EXAMINE and FETCH. No rows have been
        // written at that point. Reopen just this folder with a fresh full listing.
        let mut retries = 0;
        let result = loop {
            let settled = retries == 0 && !pending_folders.contains(&folder.remote_name);
            let result = sync_folder(
                session.as_mut().expect("IMAP session connected"), db, account_id, email, attachments_dir,
                folder, &folder_id, &display, settled, gmail_ids, window, &mut sent_name, &mut fallback_name,
                &mut progress,
            ).await;
            if retries == 2 || !matches!(&result, Err(error) if error == FOLDER_CHANGED_DURING_SYNC) {
                break result;
            }
            retries += 1;
            tokio::time::sleep(std::time::Duration::from_millis(150 * retries)).await;
        };
        match result {
            Ok((stored, missing)) => {
                total += stored;
                if folder.role == "inbox" && missing == 0 {
                    db.finish_inbox_notifications(account_id);
                }
                if missing > 0 {
                    failed_folders += 1;
                    first_error.get_or_insert_with(|| format!("文件夹 {display} 有 {missing} 封邮件待读取"));
                }
            }
            Err(error) => {
                failed_folders += 1;
                first_error.get_or_insert_with(|| format!("{display}：{error}"));
                // The command may have left the wire out of sync. Later folders use a fresh channel.
                session = None;
            }
        }
    }
    if let Some(discovered) = sent_name.or(fallback_name) {
        let _ = db.update_account_display_name_if_default(account_id, &discovered);
    }
    close(session).await;
    if let Some(error) = first_error {
        return Err(format!("未完整同步 {failed_folders} 个文件夹：{error}"));
    }
    if !pending_folders.is_empty() {
        let roles = remote_folders.iter().map(|f| f.role).collect::<Vec<_>>();
        db.reconcile_imap_returns(account_id, &names, &roles)?;
        if roles.iter().filter(|role| **role == "archive").count() == 1 {
            db.resume_waiting_archives(account_id)?;
        }
    }
    if gmail_ids {
        if let Err(error) = db.share_cached_gmail_bodies(account_id) {
            tracing::warn!("合并 Gmail 本地正文失败: {error}");
        }
    }
    db.mark_account_synced(account_id)?;
    Ok(total)
}

type FlagState = (bool, bool, bool, bool);

struct FlagRow {
    uid: u32,
    status: FlagState,
    gmail_id: Option<u64>,
    arrival: Option<i64>,
}

pub(crate) async fn checked_uid_search(
    session: &mut ImapSession, criteria: &str,
) -> Result<Option<std::collections::HashSet<u32>>, String> {
    let mut uids = std::collections::HashSet::new();
    let ok = checked_mail_command(session, &format!("UID SEARCH {criteria}"), |response| {
        if let Response::MailboxData(MailboxDatum::Search(found)) = response {
            uids.extend(found.iter().copied());
        }
    }).await?;
    Ok(ok.then_some(uids))
}

async fn checked_mail_command(
    session: &mut ImapSession, query: &str, mut consume: impl FnMut(&Response<'_>),
) -> Result<bool, String> {
    let tag = tokio::time::timeout(std::time::Duration::from_secs(60), session.run_command(query))
        .await.map_err(|_| "IMAP 命令超时")?.map_err(|e| e.to_string())?;
    loop {
        let response = tokio::time::timeout(std::time::Duration::from_secs(60), session.read_response())
            .await.map_err(|_| "IMAP 邮件读取超时")?.map_err(|e| e.to_string())?
            .ok_or("读取 IMAP 邮件时连接已关闭")?;
        match response.parsed() {
            Response::Done { tag: done, status, .. } if *done == tag => {
                consume(response.parsed());
                return Ok(*status == Status::Ok);
            }
            Response::Data { status: Status::Bye, .. } => return Err("读取 IMAP 邮件时连接已关闭".into()),
            other => consume(other),
        }
    }
}

/// The library's FETCH stream discards the tagged status. A rejected or partial
/// metadata command must never be interpreted as an empty successful inventory.
async fn fetch_flag_rows(session: &mut ImapSession, query: &str) -> Result<Option<Vec<FlagRow>>, String> {
    let mut rows = Vec::new();
    let ok = checked_mail_command(session, query, |response| {
        if let Response::Fetch(_, attrs) = response {
                let mut uid = None;
                let mut status = None;
                let mut gmail_id = None;
                let mut arrival = None;
                for attr in attrs {
                    match attr {
                        AttributeValue::Uid(value) => uid = Some(*value),
                        AttributeValue::Flags(value) => {
                            let has = |flag| value.iter().any(|it| Flag::from(it.as_ref()) == flag);
                            status = Some((!has(Flag::Seen), has(Flag::Flagged), has(Flag::Draft), has(Flag::Answered)));
                        }
                        AttributeValue::GmailMsgId(value) => gmail_id = Some(*value),
                        AttributeValue::InternalDate(value) => {
                            arrival = chrono::DateTime::parse_from_str(value.as_ref(), "%d-%b-%Y %H:%M:%S %z")
                                .ok().map(|date| date.timestamp_millis());
                        }
                        _ => {}
                    }
                }
                // Servers may also send unrelated unsolicited FETCH updates.
                if let (Some(uid), Some(status)) = (uid, status) {
                    rows.push(FlagRow { uid, status, gmail_id, arrival });
                }
        }
    }).await?;
    Ok(ok.then_some(rows))
}

fn previous_modseq(saved: &str, current: &str, epoch: i64, next: i64, known: usize) -> Option<u64> {
    let (old, count) = saved.split_once('|').map_or((saved, None), |(value, count)| (value, Some(count)));
    let mut old = old.splitn(5, ':');
    let mut new = current.splitn(5, ':');
    let old_epoch = old.next()?.parse::<i64>().ok()?;
    let old_next = old.next()?.parse::<i64>().ok()?;
    let old_total = old.next()?.parse::<usize>().ok()?;
    let old_modseq = old.next()?.parse::<u64>().ok()?;
    let new_epoch = new.next()?.parse::<i64>().ok()?;
    let new_next = new.next()?.parse::<i64>().ok()?;
    new.next()?;
    let new_modseq = new.next()?.parse::<u64>().ok()?;
    (old_epoch == epoch && epoch == new_epoch && next > 0 && old_next == next && new_next >= next
        && old_modseq > 0 && new_modseq >= old_modseq && old.next() == new.next()
        && count.map_or(Some(old_total), |value| value.parse().ok()) == Some(known))
        .then_some(old_modseq)
}

const FOLDER_CHANGED_DURING_SYNC: &str = "IMAP 目录在核对期间发生变化，请重试";

#[allow(clippy::too_many_arguments)]
async fn sync_folder(
    session: &mut ImapSession,
    db: &Database,
    account_id: &str,
    email: &str,
    attachments_dir: &Path,
    folder: &RemoteFolder,
    folder_id: &str,
    display: &str,
    settled: bool,
    gmail_ids: bool,
    window: Option<crate::db::SyncWindow>,
    sent_name: &mut Option<String>,
    fallback_name: &mut Option<String>,
    progress: &mut impl FnMut(crate::models::SyncProgress),
) -> Result<(usize, usize), String> {
    let mailbox = tokio::time::timeout(
        std::time::Duration::from_secs(60), session.examine(&folder.remote_name),
    ).await.map_err(|_| "IMAP 打开目录超时")?.map_err(|e| e.to_string())?;
    let epoch = i64::from(mailbox.uid_validity.ok_or("服务器未返回 UIDVALIDITY")?);
    let (previous_epoch, previous_next) = db.get_folder_sync_info(account_id, &folder.remote_name)?;
    let snapshot_key = format!("imap_snapshot:{folder_id}");
    // QQ can replace a draft in place. Folder counts and UIDNEXT won't reveal that edit.
    let qq_drafts = folder.role == "drafts" && is_qq_account(db, account_id)?;
    let fingerprint = mailbox.highest_modseq.filter(|modseq| !qq_drafts && *modseq > 0).zip(mailbox.uid_next)
        .map(|(modseq, next)| {
            let suffix = if gmail_ids { ":gmail-ids" } else { "" };
            let range = window.map(|window| format!(":last-{}-days", window.days)).unwrap_or_default();
            format!("{epoch}:{next}:{}:{modseq}{suffix}{range}", mailbox.exists)
        });
    let saved = if settled && previous_next != 0 {
        if let Some(current) = fingerprint.as_deref() {
            let saved = db.get_sync_cursor(account_id, &snapshot_key)?;
            let local_count = db.imap_message_count(folder_id, epoch)?;
            let unchanged = match window {
                None => local_count == mailbox.exists as usize && saved.as_deref() == Some(current),
                Some(_) => saved.as_deref().and_then(|saved| saved.rsplit_once('|'))
                    .is_some_and(|(saved, stored)| saved == current && stored == local_count.to_string()),
            };
            if unchanged {
                return Ok((0, 0));
            }
            saved
        } else {
            None
        }
    } else {
        None
    };
    let saved = match saved {
        Some(s) => Some(s),
        None => db.get_sync_cursor(account_id, &snapshot_key)?,
    };
    let known = db.imap_flags(folder_id, epoch)?;

    if known.is_empty() && mailbox.exists > 0 && window.is_none() {
        progress(crate::models::SyncProgress {
            folder: display.to_owned(),
            completed: 0,
            total: mailbox.exists as usize,
        });
    }
    let legacy = if previous_next == 0 { db.legacy_imap_uids(folder_id, epoch)? } else { Default::default() };
    let known_ids = if gmail_ids { db.imap_gmail_ids(folder_id, epoch)? } else { Default::default() };
    let mut ids = std::collections::HashMap::new();
    let mut identities = Vec::new();
    let mut present = std::collections::BTreeSet::new();
    let mut changes = Vec::new();
    // Messages outside the download range, by the arrival time the server recorded.
    let mut outside = std::collections::HashSet::new();
    if mailbox.exists > 0 {
        let items = match (gmail_ids, window.is_some()) {
            (false, false) => "(UID FLAGS)",
            (true, false) => "(UID FLAGS X-GM-MSGID)",
            (false, true) => "(UID FLAGS INTERNALDATE)",
            (true, true) => "(UID FLAGS INTERNALDATE X-GM-MSGID)",
        };
        let baseline = if settled && previous_epoch == epoch {
            saved.as_deref().zip(fingerprint.as_deref())
                .and_then(|(saved, current)| previous_modseq(saved, current, epoch, previous_next, known.len()))
        } else {
            None
        };
        let mut delta = None;
        if let Some(modseq) = baseline {
            // CONDSTORE reports changed flags, not expunged UIDs. Check membership before
            // advancing the checkpoint and fall back if the server refuses the extension.
            if let Some(members) = checked_uid_search(session, "ALL").await? {
                let query = format!("UID FETCH 1:* {items} (CHANGEDSINCE {modseq})");
                if let Some(rows) = fetch_flag_rows(session, &query).await? {
                    let seen: std::collections::HashSet<_> = rows.iter().map(|row| row.uid).collect();
                    if members.len() == mailbox.exists as usize
                        && members.iter().all(|uid| i64::from(*uid) < previous_next || known.contains_key(uid) || seen.contains(uid))
                    {
                        delta = Some((members, rows));
                    }
                }
            }
        }
        let rows = match delta {
            Some((members, rows)) => {
                // The previous complete pass already evaluated any uncached UIDs before
                // UIDNEXT. The saved range still matches and the rolling cutoff moves forward.
                outside.extend(members.iter().copied().filter(|uid| i64::from(*uid) < previous_next && !known.contains_key(uid)));
                present.extend(members);
                rows
            }
            None => {
                let rows = fetch_flag_rows(session, &format!("UID FETCH 1:* {items}")).await?
                    .ok_or("IMAP 服务器拒绝读取邮件标记")?;
                present.extend(rows.iter().map(|row| row.uid));
                if present.len() != mailbox.exists as usize {
                    return Err(FOLDER_CHANGED_DURING_SYNC.into());
                }
                rows
            }
        };
        for row in rows {
            let uid = row.uid;
            if !present.contains(&uid) {
                continue;
            }
            let mut status = row.status;
            status.2 = is_draft_in(folder.role, status.2);
            if window.is_some_and(|window| !window.includes(row.arrival)) {
                outside.insert(uid);
            }
            if known.get(&uid).is_some_and(|value| value != &status) {
                changes.push((uid, status));
            }
            if let Some(id) = row.gmail_id.filter(|_| gmail_ids) {
                let key = format!("{}{id}", crate::db::GMAIL_IMAP_PREFIX);
                if known.contains_key(&uid) && known_ids.get(&uid) != Some(&key) {
                    identities.push((uid, key.clone()));
                }
                if !known.contains_key(&uid) || legacy.contains(&uid) {
                    ids.insert(uid, (key, status));
                }
            }
        }
    }
    if folder.role == "drafts" {
        // Otherwise every round downloads them again, and the queue turns them away again.
        outside.extend(db.held_drafts(account_id, &folder.remote_name, epoch)?);
    }
    let mut edited = Vec::new();
    if qq_drafts && !known.is_empty() {
        let mut cached = db.imap_draft_headers(folder_id, epoch)?;
        cached.retain(|uid, _| present.contains(uid) && !outside.contains(uid) && !legacy.contains(uid));
        if !cached.is_empty() {
            for (uid, label) in draft_labels(session, 1).await? {
                if cached.get(&uid).is_some_and(|old| draft_header_changed(old, &label)) {
                    edited.push(uid);
                }
            }
        }
    }
    let missing: Vec<u32> = present.iter().rev().copied()
        .filter(|id| legacy.contains(id) || (!known.contains_key(id) && !outside.contains(id))).collect();
    let mut stored = 0;
    let already_available = present.iter().filter(|id| known.contains_key(id) && !legacy.contains(id)).count();
    let mut announce = |stored| progress(crate::models::SyncProgress {
        folder: display.to_owned(),
        completed: already_available + stored,
        total: already_available + missing.len(),
    });
    if !missing.is_empty() {
        announce(0);
    }
    for batch in missing.chunks(32) {
        stored += fetch_and_store_sequence(
            session, db, account_id, email, folder_id, folder.role, epoch,
            batch, &ids, attachments_dir, sent_name, fallback_name,
        ).await?;
        announce(stored);
    }
    let mut unreadable = missing.len() - stored;
    // Keep edits out of the new-mail count. A failed download leaves the old
    // headers in place, so the next round will try that UID again.
    for batch in edited.chunks(32) {
        let refreshed = fetch_and_store_sequence(
            session, db, account_id, email, folder_id, folder.role, epoch,
            batch, &ids, attachments_dir, sent_name, fallback_name,
        ).await?;
        unreadable += batch.len() - refreshed;
    }
    // During UIDVALIDITY recovery, don't discard the old epoch until the replacement is complete.
    if unreadable == 0 || previous_epoch == epoch {
        let vanished: Vec<u32> = known.keys().copied().filter(|uid| !present.contains(uid)).collect();
        let next = mailbox.uid_next.map(i64::from)
            .unwrap_or_else(|| i64::from(present.last().copied().unwrap_or(0)) + 1);
        db.finish_imap_folder(folder_id, epoch, next, &vanished, &changes, &identities)?;
    }
    if unreadable == 0 {
        if !settled {
            db.finish_folder_moves(folder_id)?;
        }
        if let Some(current) = fingerprint {
            let snapshot = match window {
                None => current,
                Some(_) => format!("{current}|{}", db.imap_flags(folder_id, epoch)?.len()),
            };
            db.set_sync_cursor(account_id, &snapshot_key, &snapshot)?;
        }
    }
    Ok((stored, unreadable))
}

pub(crate) fn submission_id(message: &mail_parser::Message<'_>) -> Option<uuid::Uuid> {
    use super::smtp::{BOUNDARY_PREFIX, SUBMISSION_HEADER};
    message.header_raw(SUBMISSION_HEADER)
        .and_then(|id| uuid::Uuid::parse_str(id.trim()).ok())
        .or_else(|| {
            let boundary = message.content_type()?.attribute("boundary")?;
            uuid::Uuid::parse_str(boundary.strip_prefix(BOUNDARY_PREFIX)?).ok()
        })
}

#[allow(clippy::too_many_arguments)]
async fn fetch_and_store_sequence(
    session: &mut ImapSession,
    db: &Database,
    account_id: &str,
    account_email: &str,
    folder_id: &str,
    role: &str,
    uid_validity: i64,
    batch: &[u32],
    gmail_ids: &std::collections::HashMap<u32, (String, FlagState)>,
    attachments_dir: &Path,
    sent_name: &mut Option<String>,
    fallback_name: &mut Option<String>,
) -> Result<usize, String> {
    let mut missing = Vec::new();
    let mut cached_writes = Vec::new();
    for &uid in batch {
        let cached = match gmail_ids.get(&uid) {
            Some((key, (_, _, false, _))) => db.cached_gmail_input(account_id, key)?,
            _ => None,
        };
        let Some(mut input) = cached else {
            missing.push(uid);
            continue;
        };
        let (_, status) = &gmail_ids[&uid];
        let id = format!("{folder_id}:imap:{uid_validity}:{uid}");
        for att in &mut input.attachments {
            let index = att.id.rsplit(':').next().unwrap_or_default();
            att.id = format!("{id}:att:{index}");
            att.message_id = id.clone();
        }
        input.id = id;
        input.folder_id = folder_id.to_owned();
        input.remote_uid = Some(i64::from(uid));
        input.uid_validity = Some(uid_validity);
        apply_imap_location_flags(&mut input, role, *status);
        note_account_name(&input, role, account_email, sent_name, fallback_name);
        cached_writes.push((input, None));
    }
    let reused = cached_writes.len();
    if !cached_writes.is_empty() {
        let db = db.clone();
        tokio::task::spawn_blocking(move || db.upsert_received_messages_batch(cached_writes))
            .await
            .map_err(|e| e.to_string())??;
    }
    if missing.is_empty() {
        return Ok(reused);
    }
    // Keep the original DB transaction, but release raw MIME buffers as we go.
    // Each fetch owns its bytes. Only carry the Gmail key for this UID to the worker.
    let parse = |batch: Vec<(u32, async_imap::types::Fetch, Option<String>)>| {
        let account = account_id.to_owned();
        let sender = account_email.to_owned();
        let folder = folder_id.to_owned();
        let role = role.to_owned();
        let dir = attachments_dir.to_path_buf();
        tokio::task::spawn_blocking(move || -> Result<_, String> {
            let parser = MessageParser::default();
            let mut inputs = Vec::with_capacity(batch.len());
            for (uid, fetch, key) in batch {
                let Some(parsed) = fetch.body().and_then(|bytes| parser.parse(bytes)) else { continue };
                let received_at = fetch.internal_date().map(|date| date.timestamp_millis());
                let mut input = super::mime::incoming_message(
                    &parsed, format!("{folder}:imap:{uid_validity}:{uid}"), &account,
                    &folder, &dir, 25 * 1024 * 1024, received_at,
                )?;
                input.remote_uid = Some(i64::from(uid));
                input.uid_validity = Some(uid_validity);
                input.provider_msg_id = Some(key.unwrap_or_else(|| format!("{folder}:{uid_validity}:{uid}")));
                let flags: Vec<_> = fetch.flags().collect();
                apply_imap_location_flags(&mut input, &role, (
                    !flags.contains(&Flag::Seen), flags.contains(&Flag::Flagged),
                    flags.contains(&Flag::Draft), flags.contains(&Flag::Answered),
                ));
                let submission = if input.is_sent && input.from.email.eq_ignore_ascii_case(&sender) {
                    submission_id(&parsed)
                } else {
                    None
                };
                inputs.push((input, received_at, submission));
            }
            Ok(inputs)
        })
    };
    let mut writes = Vec::with_capacity(missing.len());
    let mut fetched = Vec::with_capacity(missing.len());
    let mut raw_size = 0usize;
    {
        let query = "(UID FLAGS INTERNALDATE BODY.PEEK[])";
        let range = missing.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let mut seen_uids = std::collections::HashSet::with_capacity(missing.len());

        let mut stream = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            session.uid_fetch(&range, query),
        )
        .await
        .map_err(|_| "IMAP 邮件读取超时")?
        .map_err(|e| e.to_string())?;
        while let Some(row) = tokio::time::timeout(std::time::Duration::from_secs(90), stream.next())
            .await
            .map_err(|_| "IMAP 邮件读取超时")?
        {
            let fetch = row.map_err(|e| e.to_string())?;
            let uid = fetch.uid.ok_or("IMAP 邮件缺少 UID")?;
            if !missing.contains(&uid) || !seen_uids.insert(uid) {
                continue;
            }
            let Some(raw_bytes) = fetch.body() else {
                seen_uids.remove(&uid);
                continue;
            };
            raw_size = raw_size.saturating_add(raw_bytes.len());
            fetched.push((uid, fetch, gmail_ids.get(&uid).map(|(key, _)| key.clone())));
            if raw_size >= 16 * 1024 * 1024 {
                writes.extend(parse(std::mem::take(&mut fetched)).await.map_err(|e| e.to_string())??);
                raw_size = 0;
            }
        }
    }
    if !fetched.is_empty() {
        writes.extend(parse(fetched).await.map_err(|e| e.to_string())??);
    }
    let mut stored = std::collections::HashSet::with_capacity(writes.len());
    let mut sent = sent_name.clone();
    let mut fallback = fallback_name.clone();
    for (input, _, _) in &writes {
        if let Some(uid) = input.remote_uid { stored.insert(uid as u32); }
        note_account_name(input, role, account_email, &mut sent, &mut fallback);
    }
    let db = db.clone();
    tokio::task::spawn_blocking(move || db.upsert_received_with_submissions(writes.into_iter()))
        .await.map_err(|e| e.to_string())??;
    *sent_name = sent;
    *fallback_name = fallback;

    if stored.len() < missing.len() {
        let unreadable: Vec<_> = missing.iter().copied().filter(|uid| !stored.contains(uid)).collect();
        tracing::warn!(folder_id, uid_validity, uids = ?unreadable, "IMAP messages left for retry");
    }
    Ok(reused + stored.len())
}

/// Whether a letter in a folder of this role is a draft. What is in the Inbox or in Sent is a
/// letter, even when it still carries the mark of the draft it once was.
fn is_draft_in(role: &str, marked: bool) -> bool {
    match role {
        "drafts" => true,
        "inbox" | "sent" => false,
        _ => marked,
    }
}

fn apply_imap_location_flags(input: &mut crate::db::UpsertMessageInput, role: &str, status: FlagState) {
    input.is_unread = status.0;
    input.is_starred = status.1;
    input.is_answered = status.3;
    input.is_draft = is_draft_in(role, status.2);
    input.is_sent = role == "sent";
    input.is_trash = role == "trash";
    input.is_spam = role == "spam";
    input.in_inbox = role == "inbox";
}

fn note_account_name(
    input: &crate::db::UpsertMessageInput,
    role: &str,
    account_email: &str,
    sent_name: &mut Option<String>,
    fallback_name: &mut Option<String>,
) {
    let from = &input.from;
    let belongs_to_account = |p: &crate::models::Participant| p.email.eq_ignore_ascii_case(account_email)
        && !p.name.trim().is_empty() && !p.name.contains('@');
    if role == "sent" && sent_name.is_none() && belongs_to_account(from) && from.name != "未知发件人" {
        *sent_name = Some(from.name.trim().to_owned());
    } else if fallback_name.is_none() {
        *fallback_name = input.to.iter().chain(input.cc.iter()).find(|p| belongs_to_account(p))
            .map(|p| p.name.trim().to_owned());
    }
}

/// The original bytes of one letter, as the server stores them, for checking its signatures.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn download_message(
    via: Via,
    cfg: &ServerConfig,
    email: &str,
    secret: &str,
    oauth: bool,
    folder: &str,
    epoch: i64,
    uid: u32,
) -> Result<Vec<u8>, String> {
    let mut session = connect_imap(via, cfg, email, secret, oauth).await?;
    let res = read_location_bytes(&mut session, folder, epoch, uid).await;
    close(Some(session)).await;
    res
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn download_attachment(
    via: Via,
    cfg: &ServerConfig,
    email: &str,
    secret: &str,
    oauth: bool,
    folder: &str,
    epoch: i64,
    uid: u32,
    index: usize,
) -> Result<Vec<u8>, String> {
    let mut session = connect_imap(via, cfg, email, secret, oauth).await?;
    let res = read_location_bytes(&mut session, folder, epoch, uid).await;
    close(Some(session)).await;
    let bytes = res?;
    let msg = MessageParser::default().parse(&bytes).ok_or("无法解析附件")?;
    let part = msg.attachments().nth(index).ok_or("找不到远端附件")?;
    Ok(part.contents().to_vec())
}

pub(crate) async fn fetch_attachment_parts_from_session(
    session: &mut ImapSession,
    folder: &str,
    epoch: i64,
    uid: u32,
    indices: &[usize],
) -> Result<Vec<(usize, Vec<u8>)>, String> {
    if indices.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = read_location_bytes(session, folder, epoch, uid).await?;
    let msg = MessageParser::default().parse(&bytes).ok_or("无法解析附件")?;
    let mut found = Vec::with_capacity(indices.len());
    for &idx in indices {
        if let Some(part) = msg.attachments().nth(idx) {
            found.push((idx, part.contents().to_vec()));
        }
    }
    Ok(found)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn fetch_attachment_parts(
    via: Via,
    cfg: &ServerConfig,
    email: &str,
    secret: &str,
    oauth: bool,
    folder: &str,
    epoch: i64,
    uid: u32,
    indices: &[usize],
) -> Result<Vec<(usize, Vec<u8>)>, String> {
    if indices.is_empty() {
        return Ok(Vec::new());
    }
    let mut session = connect_imap(via, cfg, email, secret, oauth).await?;
    let res = fetch_attachment_parts_from_session(&mut session, folder, epoch, uid, indices).await;
    close(Some(session)).await;
    res
}

pub(crate) async fn read_location_bytes(
    session: &mut ImapSession, folder: &str, epoch: i64, uid: u32,
) -> Result<Vec<u8>, String> {
    let mailbox = tokio::time::timeout(std::time::Duration::from_secs(60), session.examine(folder))
        .await
        .map_err(|_| "IMAP 打开目录超时")?
        .map_err(|e| e.to_string())?;
    if mailbox.uid_validity.map(i64::from) != Some(epoch) {
        return Err("邮件目录已变更，请刷新后重试".into());
    }
    let mut bytes = None;
    let ok = checked_mail_command(session, &format!("UID FETCH {uid} (UID BODY.PEEK[])"), |response| {
        let Response::Fetch(_, attrs) = response else { return; };
        if attrs.iter().any(|value| matches!(value, AttributeValue::Uid(id) if *id == uid)) {
            bytes = attrs.iter().find_map(|value| match value {
                AttributeValue::BodySection { section: None, data: Some(body), .. }
                | AttributeValue::Rfc822(Some(body)) => Some(body.to_vec()),
                _ => None,
            }).or(bytes.take());
        }
    }).await?;
    if !ok {
        return Err("IMAP 服务器拒绝读取邮件正文".into());
    }
    bytes.ok_or_else(|| "找不到远端邮件".into())
}

#[derive(Clone, Copy)]
enum MoveMode {
    Native,
    CopyWithUidPlus,
}

async fn move_mode(session: &mut ImapSession) -> Result<MoveMode, String> {
    use async_imap::types::Capability;

    let capabilities = session.capabilities().await.map_err(|e| e.to_string())?;
    let supports = |name: &str| {
        capabilities.iter().any(|capability| {
            matches!(capability, Capability::Atom(value) if value.eq_ignore_ascii_case(name))
        })
    };
    if supports("MOVE") || supports("IMAP4rev2") {
        Ok(MoveMode::Native)
    } else if supports("UIDPLUS") {
        Ok(MoveMode::CopyWithUidPlus)
    } else {
        Err(MOVE_UNSUPPORTED.into())
    }
}

#[derive(Default)]
pub(crate) struct MoveReceipt {
    pub epoch: u32,
    pub next: u32,
    // Original queue coordinates -> server-assigned UIDVALIDITY and UID.
    pub mapped: std::collections::HashMap<(String, i64), (u32, u32)>,
    /// Original queue coordinates of letters that were where they belong already.
    pub in_place: std::collections::HashSet<(String, i64)>,
    /// Original queue coordinates of letters that the server had no more: another program took
    /// them away.
    pub gone: std::collections::HashSet<(String, i64)>,
}

pub(crate) struct MovedCopy {
    pub id: String,
    pub epoch: u32,
    pub min_uid: u32,
    pub uid: u32,
    pub handoff: Option<(String, String)>,
    pub ambiguous: bool,
    /// Gmail lists one message in several folders. Once it was moved, all those rows lead to
    /// the same number.
    pub shared: bool,
}

fn quoted_mailbox(name: &str) -> Result<String, String> {
    if name.contains(['\r', '\n', '\0']) {
        return Err(MOVE_TARGET_UNCLEAR.into());
    }
    Ok(format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// The first number a message moved there can get. Where the message may be listed already
/// (see `Database::lists_moved_mail_already`) that is any number.
async fn destination_boundary(
    session: &mut ImapSession, db: &Database, account: &str, destination: &str,
) -> Result<MoveReceipt, String> {
    let mut receipt = MoveReceipt::default();
    let query = format!("STATUS {} (UIDVALIDITY UIDNEXT)", quoted_mailbox(destination)?);
    let ok = checked_mail_command(session, &query, |response| {
        if let Response::MailboxData(MailboxDatum::Status { mailbox, status }) = response {
            if same_mailbox(mailbox, destination) {
                for attribute in status {
                    match attribute {
                        imap_proto::StatusAttribute::UidValidity(epoch) => receipt.epoch = *epoch,
                        imap_proto::StatusAttribute::UidNext(next) => receipt.next = *next,
                        _ => {}
                    }
                }
            }
        }
    }).await?;
    if !ok || receipt.epoch == 0 || receipt.next == 0 {
        return Ok(MoveReceipt::default());
    }
    if db.lists_moved_mail_already(account, destination)? {
        receipt.next = 1;
    }
    Ok(receipt)
}

// COPYUID can be tagged (COPY) or untagged (MOVE). It names what was really there to move, which
// may be less than was asked for. Bound range expansion by the request size and reject
// contradictory or unrelated mappings.
fn expand_uids(set: &[imap_proto::rfc4315::UidSetMember], limit: usize) -> Option<Vec<u32>> {
    use imap_proto::rfc4315::UidSetMember::{Uid, UidRange};
    let mut result = Vec::new();
    for item in set {
        match item {
            Uid(uid) => result.push(*uid),
            UidRange(range) => result.extend(range.clone().take(limit + 1 - result.len())),
        }
        if result.len() > limit { return None; }
    }
    (!result.contains(&0)).then_some(result)
}

type CopyUids = std::collections::HashMap<u32, (u32, u32)>;

async fn move_uids(
    session: &mut ImapSession,
    uid_set: &str,
    destination: &str,
    mode: MoveMode,
) -> Result<CopyUids, String> {
    let command = match mode { MoveMode::Native => "MOVE", MoveMode::CopyWithUidPlus => "COPY" };
    let query = format!("UID {command} {uid_set} {}", quoted_mailbox(destination)?);
    let requested: std::collections::HashSet<u32> = uid_set.split(',').filter_map(|uid| uid.parse().ok()).collect();
    let mut mapped = CopyUids::new();
    let mut taken = std::collections::HashSet::new();
    let mut invalid = false;
    let ok = checked_mail_command(session, &query, |response| {
        let outcome = match response {
            Response::Done { outcome, .. } | Response::Data { status: Status::Ok, outcome } => outcome,
            _ => return,
        };
        let Some(imap_proto::ResponseCode::CopyUid(epoch, from, to)) = &outcome.code else { return };
        let n = requested.len();
        let (Some(from), Some(to)) = (expand_uids(from, n), expand_uids(to, n)) else {
            invalid = true;
            return;
        };
        if *epoch == 0 || from.len() != to.len() {
            invalid = true;
            return;
        }
        for (src, dst) in from.into_iter().zip(to) {
            // The same answer twice, untagged and tagged, says nothing new.
            if mapped.get(&src) == Some(&(*epoch, dst)) {
                continue;
            }
            if !requested.contains(&src) || !taken.insert(dst) || mapped.insert(src, (*epoch, dst)).is_some() {
                invalid = true;
            }
        }
    }).await?;
    if !ok || invalid { return Err(MOVE_OUTCOME_UNKNOWN.into()); }
    if matches!(mode, MoveMode::CopyWithUidPlus) {
        // Only what has its copy may go here.
        let copied = if mapped.is_empty() {
            uid_set.to_owned()
        } else {
            let copied: std::collections::BTreeSet<_> = mapped.keys().collect();
            copied.into_iter().map(u32::to_string).collect::<Vec<_>>().join(",")
        };
        session.run_command_and_check_ok(&format!("UID STORE {copied} +FLAGS.SILENT (\\Deleted)"))
            .await.map_err(|e| e.to_string())?;
        session.run_command_and_check_ok(&format!("UID EXPUNGE {copied}"))
            .await.map_err(|e| e.to_string())?;
    }
    Ok(mapped)
}

pub(crate) const CHANGED_FOLDER: &str = "邮件目录版本无法核实，旧操作已暂停。请在刷新后对目标邮件重新操作，并在设置的邮箱页关闭旧操作。";
pub(crate) const MOVE_UNSUPPORTED: &str = "此邮箱暂不支持安全移动邮件，请在网页版邮箱处理。";
pub(crate) const MOVE_TARGET_UNCLEAR: &str = "无法确认唯一的系统文件夹，移动已暂停。";
pub(crate) const ARCHIVE_PENDING: &str = "正在等待服务器更新归档文件夹列表。";
pub(crate) const QQ_ARCHIVE_HINT: &str = "QQ 邮箱未返回归档文件夹。请在网页版打开「设置 → 账号与安全 → 安全设置」，在「收取选项」中勾选「收取我的文件夹」，保存后同步。";
pub(crate) const ARCHIVE_UNCONFIRMED: &str = "无法确认服务器上的归档文件夹。请刷新邮箱后重新提交归档。";
// Persisted by previous versions before any MOVE was sent.
pub(crate) const ARCHIVE_CREATE_FAILED: &str = "邮箱服务器上没有归档文件夹，自动创建也没有成功，归档已暂停。";
/// Name of the folder created on servers that offer no archive folder of their own.
const ARCHIVE_FOLDER_NAME: &str = "Archive";
/// Remembers that folder per account: servers may file it under a parent of their choosing.
const CREATED_ARCHIVE_SCOPE: &str = "imap_created_archive";
pub(crate) const MOVED_UID_MISSING: &str = "多次同步后仍找不到移动后的邮件，请核对服务器上的邮件位置。";
pub(crate) const MOVED_UID_PENDING: &str = "正在等待服务器同步移动后的邮件。";
pub(crate) const ARCHIVED_NOT_FOUND: &str = "没有在归档文件夹里找到要移回的邮件，请到归档文件夹里手动移回。";
pub(crate) const SPAM_NOT_FOUND: &str = "无法在垃圾邮件中查找要恢复的邮件";
pub(crate) const MOVE_OUTCOME_UNKNOWN: &str = "移动结果未核实。请先检查原文件夹和目标文件夹，再处理这条操作。";

#[derive(Default)]
pub(crate) struct ImapMoveContext {
    pub receipt: MoveReceipt,
    folders: Option<Vec<RemoteFolder>>,
    mode: Option<MoveMode>,
    /// The folder currently selected on the session and the UIDVALIDITY it reported.
    selected: Option<(String, i64)>,
}

/// Save a copy of a confirmed SMTP delivery in the account's server Sent folder.
pub(crate) async fn save_sent_copy(
    session: &mut ImapSession,
    db: &Database,
    account_id: &str,
    id: &str,
    moves: &mut ImapMoveContext,
) -> Result<(), String> {
    let Some(copy) = db.sent_copy(account_id, id)? else {
        return Ok(());
    };
    let token = crate::db::sent_copy_uuid(&copy.rfc_message_id).ok_or("发件副本的邮件 ID 无效")?;
    if moves.folders.is_none() {
        moves.folders = Some(list_remote_folders(session).await?);
    }
    let mut sent = moves.folders.iter().flatten().filter(|folder| folder.role == "sent");
    let unclear = "无法确认唯一的服务器「已发送」文件夹";
    let folder = sent.next().ok_or(unclear)?;
    if sent.next().is_some() {
        return Err(unclear.into());
    }
    // A previous APPEND may have succeeded even if the server's confirmation got lost.
    // Check inside Sent before every attempt, including when the server files SMTP mail.
    moves.selected = None;
    session.examine(&folder.remote_name).await.map_err(|err| err.to_string())?;
    let query = format!(r#"HEADER Message-ID "<{token}@waftmail.local>""#);
    let matches = checked_uid_search(session, &query).await?
        .ok_or("无法核对服务器上的发件副本")?;
    if matches.is_empty() {
        let message = super::smtp::build_mime_with_identity(
            &copy.sender.name, &copy.sender.email, &copy.request, true,
            Some((&copy.rfc_message_id, copy.date)),
        )?;
        session.append(&folder.remote_name, Some(r"(\Seen)"), None, message.formatted())
            .await.map_err(|err| err.to_string())?;
    }
    Ok(())
}

/// Applies one queued change on a logged-in session. Discard the session after an error.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn apply_imap_action(
    session: &mut ImapSession,
    db: &Database,
    account_id: &str,
    op_id: &str,
    payload: &MutationOpPayload,
    target: Option<&str>,
    moves: &mut ImapMoveContext,
    move_started: &mut bool,
) -> Result<(), String> {
    if !payload.rebound_uids.is_empty() {
        return Err(MOVED_UID_PENDING.into());
    }
    if payload.remote_uids.is_empty() {
        return Ok(());
    }

    let action = payload.action.as_str();
    let flags = match action {
        "read" => Some(r"+FLAGS.SILENT (\Seen)"),
        "unread" => Some(r"-FLAGS.SILENT (\Seen)"),
        "star" => Some(r"+FLAGS.SILENT (\Flagged)"),
        "unstar" => Some(r"-FLAGS.SILENT (\Flagged)"),
        "answered" => Some(r"+FLAGS.SILENT (\Answered)"),
        _ => None,
    };
    // A rapid Archive → Junk → Not Junk can queue the return before the first
    // LIST. Resolve the local ARCHIVE placeholder against the live account.
    let returning_to_archive = if matches!(action, "notSpam" | "restore" | "unarchive") {
        match payload.target_folder_id.as_deref() {
            Some(id) => db.restore_target(account_id, id)?.is_some_and(|(_, role)| role == "archive"),
            None => false,
        }
    } else {
        false
    };
    let destination = match if returning_to_archive { "archive" } else { action } {
        "move" => Some(target.ok_or(MOVE_TARGET_UNCLEAR)?),
        "notSpam" | "restore" | "unarchive" => Some(target.unwrap_or("INBOX")),
        role @ ("trash" | "spam" | "archive") => {
            if moves.folders.is_none() {
                moves.folders = Some(account_folders(session, db, account_id).await?);
            }
            let has_archive = moves.folders.iter().flatten().any(|folder| folder.role == "archive");
            if action == "archive" && !has_archive {
                let before = moves.folders.take().unwrap_or_default();
                moves.folders = Some(create_archive_folder(session, db, account_id, &before).await?);
            }
            let mut candidates = moves.folders.iter().flatten().filter(|folder| folder.role == role);
            let folder = candidates.next().ok_or(MOVE_TARGET_UNCLEAR)?;
            if candidates.next().is_some() {
                return Err(MOVE_TARGET_UNCLEAR.into());
            }
            // Another action may run before the first pull. Bind the handoff
            // to the listed server path, including Junk and Deleted Messages.
            db.upsert_catalog_folder(account_id, &folder.display_name(), &folder.remote_name,
                role, None, 6, Some(true), None)?;
            Some(folder.remote_name.as_str())
        }
        _ => None,
    };
    let mode = if destination.is_some() {
        if moves.mode.is_none() {
            moves.mode = Some(move_mode(session).await?);
        }
        moves.mode
    } else {
        None
    };

    let moved = db.moved_imap_sources(account_id, payload)?;
    let mut relocated = std::collections::BTreeMap::<String, Vec<_>>::new();
    let mut originals = std::collections::HashMap::new();
    let mut by_folder = std::collections::BTreeMap::<String, Vec<i64>>::new();
    for key @ (folder, uid) in &payload.remote_uids {
        if !moved.contains_key(key) {
            by_folder.entry(folder.clone()).or_default().push(*uid);
        }
    }
    for (original, (source, copy)) in moved {
        relocated.entry(source).or_default().push((original, copy));
    }
    // A confirmed MOVE can become searchable later than its tagged OK. Resolve
    // every such UID before the first write, even for multi-folder threads.
    let mut resolved_epochs = std::collections::BTreeMap::new();
    for (source, copies) in &relocated {
        if destination.is_some_and(|target| same_mailbox(source, target)) {
            continue;
        }
        moves.selected = None;
        let lookups = copies.iter().map(|(_, copy)| copy).collect::<Vec<_>>();
        // A round trip can end in the same named folder with a new epoch.
        // Only COPYUID can replace the original version for every UID here.
        // Mixed batches still have to validate all untouched original UIDs.
        let original_epoch = if by_folder.contains_key(source.as_str()) {
            Some(*payload.uid_validities.get(source).ok_or(CHANGED_FOLDER)?)
        } else if lookups.iter().any(|c| c.uid == 0) {
            let original = payload.uid_validities.get(source).copied();
            // All originals moved. STATUS may already describe a new mailbox
            // version, but without COPYUID only FETCH can bind the new copy.
            if original.is_some_and(|old| lookups.iter().any(|c| c.epoch > 0 && i64::from(c.epoch) != old)) {
                return Err(MOVED_UID_PENDING.into());
            }
            original
        } else {
            None
        };
        let mut source = source.clone();
        let (epoch, found) = match locate_moved_uids(session, db, &source, &lookups, original_epoch).await {
            // Gmail takes a message out of Spam or the Trash for all its labels at once. The
            // other labels are put back from All Mail then.
            Err(error) if error == MOVED_UID_PENDING => {
                let (name, epoch, found) = find_in_all_mail(session, db, account_id, &source, &lookups).await?.ok_or(error)?;
                source = name;
                (epoch, found)
            }
            located => located?,
        };
        moves.selected = Some((source.clone(), epoch));
        resolved_epochs.insert(source.clone(), epoch);
        for ((original, _), uid) in copies.iter().zip(found) {
            originals.insert((source.clone(), i64::from(uid)), original.clone());
            by_folder.entry(source.clone()).or_default().push(i64::from(uid));
        }
    }
    // Mail restored before a sync has read it in the Trash (or taken back out of the archive
    // before it was read there) is still listed in the folder it came from, under a number the
    // server no longer uses.
    let mut not_yet_read_there = Vec::new();
    let mut in_place = std::collections::HashSet::new();
    let mut unmoved = Vec::new();
    for (folder, uids) in by_folder {
        // Marking a run of messages read (or starred) queues one operation per conversation,
        // usually all in the same folder. The folder selected for the previous flag change
        // is still selected, with the version it reported then, so it is not selected again.
        // A relocated UID has just been looked up on a fresh SELECT.
        let expected = resolved_epochs.get(&folder).or_else(|| payload.uid_validities.get(&folder))
            .copied().filter(|epoch| *epoch > 0).ok_or(CHANGED_FOLDER)?;
        let validity = match &moves.selected {
            Some((name, validity)) if *name == folder && (flags.is_some() || resolved_epochs.contains_key(&folder)) => *validity,
            _ => {
                moves.selected = None;
                let required = flags.is_none().then_some(expected);
                let validity = i64::from(select_move_folder(session, &folder, required).await?);
                moves.selected = Some((folder.clone(), validity));
                validity
            }
        };
        if validity != expected {
            return Err(CHANGED_FOLDER.into());
        }
        if let Some(flags) = flags {
            let mut uids = uids;
            uids.sort_unstable();
            uids.dedup();
            store_flags(session, &uids, flags).await?;
        } else if let (Some(destination), Some(mode)) = (destination, mode) {
            // A moved row and the row read for its new place can name the same message.
            let mut uids = uids;
            uids.sort_unstable();
            uids.dedup();
            let uid_set = uids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
            if same_mailbox(destination, &folder) {
                // A confirmed trash MOVE is already resolved through moved_imap_sources.
                // If the source still names the destination, a header-only search
                // in Trash could pick up an unrelated, older copy.
                if action == "restore" {
                    let here = checked_uid_search(session, &format!("UID {uid_set}")).await?;
                    if !here.is_some_and(|found| uids.iter().all(|uid| u32::try_from(*uid).is_ok_and(|n| found.contains(&n)))) {
                        return Err(MOVED_UID_PENDING.into());
                    }
                }
                let mut elsewhere = Vec::new();
                // Without Message-IDs there is nothing to look for (operations queued before
                // they were noted). Mail that never left the folder is where it should be.
                if matches!(action, "unarchive" | "notSpam") && !payload.rfc_message_ids.is_empty() {
                    let missing = if action == "notSpam" { "无法确认邮件是否已移入垃圾邮件" } else { ARCHIVED_NOT_FOUND };
                    let here = checked_uid_search(session, &format!("UID {uid_set}")).await?.ok_or(missing)?;
                    elsewhere.extend(uids.iter().copied().filter(|uid| !u32::try_from(*uid).is_ok_and(|uid| here.contains(&uid))));
                }
                in_place.extend(uids.iter().filter(|uid| !elsewhere.contains(uid)).map(|uid| (folder.clone(), *uid)));
                not_yet_read_there.extend(elsewhere.into_iter().map(|uid| (folder.clone(), uid)));
                continue;
            }
            // A disconnect or restart after the first write cannot safely be replayed.
            if !*move_started {
                moves.receipt = destination_boundary(session, db, account_id, destination).await?;
                if !db.claim_imap_move(account_id, op_id, destination, &moves.receipt)? {
                    return Ok(());
                }
            }
            *move_started = true;
            let mapped = move_uids(session, &uid_set, destination, mode).await?;
            // In Gmail a message that is missing under one label was moved with another one.
            let shared = db.lists_moved_mail_already(account_id, &folder)?;
            for uid in uids {
                let key = (folder.clone(), uid);
                let target = u32::try_from(uid).ok().and_then(|uid| mapped.get(&uid));
                let original = originals.remove(&key).unwrap_or(key);
                if let Some(target) = target {
                    moves.receipt.mapped.insert(original, *target);
                } else if !shared {
                    unmoved.push(original);
                }
            }
        }
    }
    // An owned name: the folder list the search reads next is part of the same context.
    if let (false, Some(destination), Some(mode)) = (not_yet_read_there.is_empty(), destination.map(str::to_owned), mode) {
        restore_by_message_id(session, db, account_id, op_id, payload, &not_yet_read_there, &destination, mode, moves, move_started).await?;
    }
    moves.receipt.in_place = in_place;
    // A server that tells new numbers tells one for every letter it had.
    if !moves.receipt.mapped.is_empty() {
        moves.receipt.gone.extend(unmoved);
    }
    Ok(())
}

async fn store_flags(session: &mut ImapSession, uids: &[i64], flags: &str) -> Result<(), String> {
    for batch in uids.chunks(200) {
        let uid_set = batch.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        session.run_command_and_check_ok(&format!("UID STORE {uid_set} {flags}"))
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Whether two names are the same mailbox. Only the Inbox is spelled in more than one way.
fn same_mailbox(a: &str, b: &str) -> bool {
    a == b || (a.eq_ignore_ascii_case("INBOX") && b.eq_ignore_ascii_case("INBOX"))
}

/// Finds mail in the Trash (or, taken back out of the archive, there) by its Message-ID and
/// moves it to the destination only when there is a unique match. `wanted` are the letters that
/// are not at the destination yet.
#[allow(clippy::too_many_arguments)]
async fn restore_by_message_id(
    session: &mut ImapSession,
    db: &Database,
    account_id: &str,
    op_id: &str,
    payload: &MutationOpPayload,
    wanted: &[(String, i64)],
    destination: &str,
    mode: MoveMode,
    moves: &mut ImapMoveContext,
    move_started: &mut bool,
) -> Result<(), String> {
    if moves.folders.is_none() {
        moves.folders = Some(account_folders(session, db, account_id).await?);
    }
    let (role, missing) = match payload.action.as_str() {
        "unarchive" => ("archive", ARCHIVED_NOT_FOUND),
        "notSpam" => ("spam", SPAM_NOT_FOUND),
        _ => ("trash", "无法在废纸篓中查找要恢复的邮件"),
    };
    let mut places = moves.folders.iter().flatten().filter(|folder| folder.role == role);
    let folder = places.next().ok_or(MOVE_TARGET_UNCLEAR)?.remote_name.clone();
    if places.next().is_some() {
        return Err(MOVE_TARGET_UNCLEAR.into());
    }
    if same_mailbox(&folder, destination) {
        return Ok(());
    }
    moves.selected = None;
    let epoch = select_move_folder(session, &folder, None).await?;
    // With no acknowledged handoff the local checkpoint is a conservative
    // lower bound. Never move a pre-existing copy found by header alone.
    let (version, next) = db.imap_search_boundary(account_id, &folder)?;
    if version != 0 && version != i64::from(epoch) {
        return Err(CHANGED_FOLDER.into());
    }
    let min_uid = u32::try_from(next).map_err(|_| CHANGED_FOLDER)?;
    let shared = db.lists_moved_mail_already(account_id, destination)?;
    // Letters without a Message-ID have no place in that list, and then nobody can tell which
    // of the others is which.
    let named = payload.rfc_message_ids.len() == payload.remote_uids.len();
    let letters = payload.rfc_message_ids.iter().enumerate()
        .map(|(n, id)| (id, if named { payload.remote_uids.get(n) } else { None }))
        .filter(|(_, letter)| letter.is_none_or(|letter| wanted.contains(letter)))
        .collect::<Vec<_>>();
    let copies = letters.iter().map(|(id, _)| MovedCopy {
        id: (*id).clone(), epoch, min_uid, uid: 0, handoff: None, ambiguous: false, shared,
    }).collect::<Vec<_>>();
    let found = find_moved_uids(session, db, &copies.iter().collect::<Vec<_>>(), epoch, missing).await?;
    if found.is_empty() {
        // 撤销 said nothing yet; the user has to know that the mail stayed in the archive.
        return if role == "trash" { Ok(()) } else { Err(missing.into()) };
    }
    if !*move_started {
        moves.receipt = destination_boundary(session, db, account_id, destination).await?;
        if !db.claim_imap_move(account_id, op_id, destination, &moves.receipt)? {
            return Ok(());
        }
    }
    *move_started = true;
    let uid_set = found.iter().collect::<std::collections::BTreeSet<_>>().into_iter()
        .map(u32::to_string).collect::<Vec<_>>().join(",");
    let mapped = move_uids(session, &uid_set, destination, mode).await?;
    for ((_, letter), uid) in letters.iter().zip(found) {
        if let (Some(letter), Some(target)) = (letter, mapped.get(&uid)) {
            moves.receipt.mapped.insert((*letter).clone(), *target);
        }
    }
    Ok(())
}

// A SELECT immediately after MOVE may lack UIDVALIDITY or report a stale
// version. Retry only the read, never the MOVE or a write using an old UID.
async fn select_move_folder(
    session: &mut ImapSession, folder: &str, expected: Option<i64>,
) -> Result<u32, String> {
    // Only a positive, conflicting version proves that the UID cannot be
    // used. Missing metadata can recover via the bounded pull/rebind path.
    let mut failure = MOVED_UID_PENDING;
    for delay in [0, 150, 350] {
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        let selected = session.select(folder).await.map_err(|e| e.to_string())?;
        if let Some(epoch) = selected.uid_validity.filter(|v| *v > 0) {
            if expected.is_none_or(|wanted| wanted == i64::from(epoch)) {
                return Ok(epoch);
            }
            failure = CHANGED_FOLDER;
        }
    }
    Err(failure.into())
}

async fn locate_moved_uids(
    session: &mut ImapSession, db: &Database, folder: &str, copies: &[&MovedCopy], original_epoch: Option<i64>,
) -> Result<(i64, Vec<u32>), String> {
    let mut epoch = original_epoch;
    for copy in copies.iter().filter(|copy| copy.epoch > 0) {
        let version = i64::from(copy.epoch);
        if epoch.replace(version).is_some_and(|other| other != version) {
            return Err(CHANGED_FOLDER.into());
        }
    }
    for delay in [0, 150, 350] {
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        let current = select_move_folder(session, folder, epoch).await?;
        epoch = Some(i64::from(current));
        let found = find_moved_uids(session, db, copies, current, MOVED_UID_PENDING).await?;
        if found.len() == copies.len() {
            return Ok((i64::from(current), found));
        }
    }
    Err(MOVED_UID_PENDING.into())
}

/// Looks in Gmail's All Mail for mail that has left Spam or the Trash again. Nothing else holds
/// a message that was there before, and All Mail never lists what is still in either of them.
async fn find_in_all_mail(
    session: &mut ImapSession, db: &Database, account: &str, left: &str, copies: &[&MovedCopy],
) -> Result<Option<(String, i64, Vec<u32>)>, String> {
    if !copies.iter().all(|copy| copy.shared) || db.lists_moved_mail_already(account, left)? {
        return Ok(None);
    }
    let Some(all_mail) = db.folder_name_for_role(account, "archive")? else { return Ok(None) };
    let copies = copies.iter().map(|copy| MovedCopy {
        id: copy.id.clone(), epoch: 0, min_uid: 1, uid: 0, handoff: None, ambiguous: false, shared: true,
    }).collect::<Vec<_>>();
    let epoch = select_move_folder(session, &all_mail, None).await?;
    let found = find_moved_uids(session, db, &copies.iter().collect::<Vec<_>>(), epoch, MOVED_UID_PENDING).await?;
    Ok((found.len() == copies.len()).then(|| (all_mail, i64::from(epoch), found)))
}

// IMAP HEADER searches are case-insensitive substring matches. Verify the
// actual header without setting Seen before using a search hit for a write.
async fn matches_message_id(session: &mut ImapSession, uid: u32, id: &str) -> Result<bool, String> {
    let query = format!("UID FETCH {uid} (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])");
    let expected = id.trim_start_matches('<').trim_end_matches('>');
    let mut matched = false;
    let ok = checked_mail_command(session, &query, |response| {
        let Response::Fetch(_, attrs) = response else { return };
        if !attrs.iter().any(|attr| matches!(attr, AttributeValue::Uid(value) if *value == uid)) {
            return;
        }
        for attr in attrs {
            if let AttributeValue::BodySection { data: Some(body), .. } = attr {
                matched = MessageParser::default().parse(body.as_ref())
                    .is_some_and(|message| message.message_id() == Some(expected));
            }
        }
    }).await?;
    Ok(ok && matched)
}

async fn find_moved_uids(
    session: &mut ImapSession, db: &Database, copies: &[&MovedCopy], epoch: u32, missing: &str,
) -> Result<Vec<u32>, String> {
    let mut found = Vec::with_capacity(copies.len());
    let mut seen = std::collections::HashMap::new();
    // Two rows may only end at one number when they are listings of the same message.
    let mut taken = |uid: u32, copy: &MovedCopy, id: &str| {
        let other = seen.insert(uid, id.to_owned());
        other.is_some_and(|other| !copy.shared || id.is_empty() || other != id)
    };
    for copy in copies {
        if copy.epoch != 0 && copy.epoch != epoch { return Err(CHANGED_FOLDER.into()); }
        if copy.ambiguous { return Err(MOVED_UID_PENDING.into()); }
        let id = copy.id.trim();
        if copy.uid > 0 {
            // A retained STATUS boundary means COPYUID was inconsistent.
            if copy.min_uid > 0 { return Err(MOVED_UID_PENDING.into()); }
            if taken(copy.uid, copy, id) { return Err(MOVED_UID_PENDING.into()); }
            // Another of its rows may have taken the message out of this folder since. A MOVE
            // of a number that is gone succeeds without moving anything.
            if copy.shared && !checked_uid_search(session, &format!("UID {}", copy.uid)).await?
                .is_some_and(|here| here.contains(&copy.uid)) {
                return Ok(Vec::new());
            }
            found.push(copy.uid);
            continue;
        }
        // Anything that could end the quoted string early is not a Message-ID a server
        // would have stored.
        if id.is_empty() || id.contains(['"', '\\', '\r', '\n']) {
            return Err(missing.into());
        }
        let mut matches = checked_uid_search(session, &format!(r#"HEADER Message-ID "{id}""#)).await?
            .ok_or(missing)?
            .into_iter()
            .filter(|uid| *uid > 0 && *uid >= copy.min_uid);
        let Some(uid) = matches.next() else { return Ok(Vec::new()) };
        if matches.next().is_some() {
            if let Some((message, target)) = &copy.handoff {
                db.mark_ambiguous_move(message, target)?;
            }
            return Err(MOVED_UID_PENDING.into());
        }
        if taken(uid, copy, id) || !matches_message_id(session, uid, id).await? {
            return Err(MOVED_UID_PENDING.into());
        }
        found.push(uid);
    }
    Ok(found)
}

/// Decodes RFC 3501 Modified UTF-7 folder names (e.g. `&XfJT0ZAB-` -> `已删除`)
pub fn decode_mutf7(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'-' {
                out.push('&');
                i += 2;
                continue;
            }
            if let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'-') {
                let b64_slice = &input[i + 1..i + 1 + rel_end];
                let standard_b64 = b64_slice.replace(',', "/");
                if let Ok(raw) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(&standard_b64) {
                    if raw.len() % 2 == 0 {
                        let u16s: Vec<u16> = raw
                            .chunks_exact(2)
                            .map(|c| u16::from_be_bytes([c[0], c[1]]))
                            .collect();
                        if let Ok(decoded) = String::from_utf16(&u16s) {
                            out.push_str(&decoded);
                            i += 1 + rel_end + 1;
                            continue;
                        }
                    }
                }
            }
        }
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

/// Reverses RFC 3501 quoted-string escaping (`\\` -> `\`, `\"` -> `"`).
///
/// `imap-proto`'s `quoted()` parser returns the raw slice between the double quotes without
/// unescaping `quoted-specials`, whereas `async-imap` re-escapes every `\` and `"` when
/// issuing `EXAMINE`, `SELECT`, `RENAME`, `DELETE`, `UID MOVE`, `UID COPY`, or `SUBSCRIBE`.
/// Returns `None` when `raw` has no escape sequences or is not a valid quoted-string body.
fn unescape_imap_quoted(raw: &str) -> Option<String> {
    if !raw.contains('\\') {
        return None;
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.next() {
                Some(escaped @ ('\\' | '"')) => out.push(escaped),
                _ => return None,
            },
            '"' => return None,
            other => out.push(other),
        }
    }
    Some(out)
}

/// Returns true when the mailbox name token in a raw `* LIST` response line was encoded as an
/// RFC 3501 quoted string (`"..."`) rather than a literal (`{N}\r\n...`) or atom.
fn list_mailbox_is_quoted(raw: &[u8]) -> bool {
    let Some(open) = raw.iter().position(|&b| b == b'(') else {
        return false;
    };
    let Some(close_rel) = raw[open + 1..].iter().position(|&b| b == b')') else {
        return false;
    };
    let Some(rest) = raw[open + 1 + close_rel + 1..].strip_prefix(b" ") else {
        return false;
    };
    let after_delim = if rest.starts_with(b"\"") {
        let mut i = 1;
        let mut closed = false;
        while i < rest.len() {
            match rest[i] {
                b'\\' => i += 2,
                b'"' => {
                    i += 1;
                    closed = true;
                    break;
                }
                _ => i += 1,
            }
        }
        if !closed {
            return false;
        }
        &rest[i..]
    } else if rest.len() >= 3 && rest[..3].eq_ignore_ascii_case(b"NIL") {
        &rest[3..]
    } else {
        return false;
    };
    after_delim
        .strip_prefix(b" ")
        .is_some_and(|name| name.starts_with(b"\""))
}

struct RemoteFolder {
    remote_name: String,
    decoded_name: String,
    delimiter: Option<String>,
    role: &'static str,
    server_role: bool,
    special_use: bool,
}

impl RemoteFolder {
    fn is_system(&self) -> bool {
        self.role != "label" || self.special_use
    }

    fn archive_parts(&self) -> (Option<&str>, &str) {
        let name = self.decoded_name.as_str();
        let parts = match self.delimiter.as_deref().filter(|d| !d.is_empty()) {
            Some(delimiter) => name.rsplit_once(delimiter),
            None => name.rsplit_once(['/', '.']),
        };
        parts.map_or((None, name), |(parent, leaf)| (Some(parent), leaf))
    }

    /// Whether mail software in some language gives the folder for drafts this name.
    fn is_named_for_drafts(&self) -> bool {
        let (parent, leaf) = self.archive_parts();
        infer_folder_role(&self.decoded_name, &[]) == "drafts"
            || parent.is_none_or(|parent| parent.eq_ignore_ascii_case("INBOX"))
                && matches!(leaf.to_lowercase().as_str(),
                    "草稿夹" | "草稿夾" | "下書き" | "임시보관함" | "임시 보관함" | "entwürfe" | "brouillons" | "borradores"
                    | "bozze" | "rascunhos" | "concepten" | "kladder" | "utkast" | "luonnokset" | "kopie robocze"
                    | "wersje robocze" | "robocze" | "koncepty" | "rozepsané" | "piszkozatok" | "ciorne" | "taslaklar"
                    | "πρόχειρα" | "черновики" | "чернетки" | "thư nháp")
    }

    fn qq_root(name: &str) -> bool {
        matches!(name.to_ascii_lowercase().as_str(),
            "其他文件夹" | "其它文件夹" | "我的文件夹" | "其他資料夾" | "其它資料夾" | "我的資料夾"
            | "other folders" | "my folders" | "inbox")
    }

    fn qq_archive_candidate(&self) -> bool {
        let (parent, leaf) = self.decoded_name.rsplit_once('/').map_or_else(
            || self.archive_parts(), |(root, name)| (Some(root), name));
        parent.is_none_or(Self::qq_root) && (infer_folder_role(leaf, &[]) == "archive"
            || matches!(leaf, "归档邮件" | "歸檔" | "已歸檔" | "歸檔郵件"))
    }

    // Keep the exact wire spelling and separator of a listed sibling.
    fn qq_archive_sibling(&self) -> Option<String> {
        let separator = if self.remote_name.contains('/') {
            "/"
        } else {
            self.delimiter.as_deref().filter(|s| !s.is_empty())?
        };
        let (root, _) = self.remote_name.split_once(separator)?;
        Self::qq_root(&decode_mutf7(root)).then(|| format!("{root}{separator}{ARCHIVE_FOLDER_NAME}"))
    }

    fn display_name(&self) -> String {
        localized_folder_name(&self.decoded_name, self.role, self.delimiter.as_deref())
    }
}

fn mailbox_display_path(decoded: &str, delimiter: Option<&str>) -> Vec<String> {
    match delimiter.filter(|separator| !separator.is_empty()) {
        Some(separator) => decoded.split(separator).map(str::to_owned).collect(),
        None => vec![decoded.to_owned()],
    }
}

async fn list_remote_folders(session: &mut ImapSession) -> Result<Vec<RemoteFolder>, String> {
    // Session::list drops the tagged status, so a partial LIST ending in NO could look
    // complete. Reconcile the sidebar only after this LIST's tagged OK.
    let tag = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        session.run_command("LIST \"\" *"),
    )
    .await
    .map_err(|_| "IMAP 文件夹列表超时")?
    .map_err(|e| format!("LIST 文件夹失败: {e}"))?;
    let mut folders = Vec::new();
    loop {
        let response = tokio::time::timeout(std::time::Duration::from_secs(60), session.read_response())
            .await
            .map_err(|_| "读取 IMAP 文件夹列表超时")?
            .map_err(|e| format!("读取目录失败: {e}"))?
            .ok_or("读取 IMAP 目录时连接已关闭")?;
        let (raw_name, raw_delimiter, attrs) = match response.parsed() {
            Response::Done { tag: done, status, outcome } if *done == tag => {
                if *status != Status::Ok {
                    return Err(format!("LIST 文件夹失败: {}", outcome.information.as_deref().unwrap_or("服务器拒绝")));
                }
                break;
            }
            Response::Data { status: Status::Bye, .. } => {
                return Err("读取 IMAP 目录时连接已关闭".into());
            }
            Response::MailboxData(MailboxDatum::List(entry)) => {
                (entry.name.as_ref(), entry.delimiter.as_deref(), &entry.name_attributes)
            }
            _ => continue,
        };
        if attrs.iter().any(|attr| {
            matches!(attr, NameAttribute::NoSelect)
                || matches!(attr, NameAttribute::Extension(name) if name.eq_ignore_ascii_case(r"\NonExistent"))
        }) {
            continue;
        }
        let unescaped_name = if raw_name.contains('\\') && list_mailbox_is_quoted(response.borrow_owner()) {
            unescape_imap_quoted(raw_name)
        } else {
            None
        };
        let remote_name = unescaped_name.unwrap_or_else(|| raw_name.to_owned());
        let delimiter = raw_delimiter.map(|sep| {
            unescape_imap_quoted(sep).unwrap_or_else(|| sep.to_owned())
        });
        let decoded_name = decode_mutf7(&remote_name);
        let explicit = server_folder_role(&decoded_name, attrs);
        let role = explicit.unwrap_or_else(|| {
            // Dovecot can expose special mailboxes inside the INBOX namespace.
            delimiter.as_deref()
                .and_then(|sep| decoded_name.split_once(sep))
                .filter(|(parent, _)| parent.eq_ignore_ascii_case("INBOX"))
                .map(|(_, leaf)| infer_folder_role(leaf, &[]))
                .filter(|role| matches!(*role, "sent" | "drafts"))
                .unwrap_or_else(|| infer_folder_role(&decoded_name, attrs))
        });
        folders.push(RemoteFolder {
            remote_name,
            special_use: is_imap_special_use(&decoded_name, attrs),
            decoded_name,
            delimiter,
            role,
            server_role: explicit.is_some(),
        });
    }
    resolve_folder_roles(&mut folders);
    Ok(folders)
}

fn is_imap_special_use(name: &str, attrs: &[NameAttribute<'_>]) -> bool {
    let lower = name.to_ascii_lowercase();
    ["[gmail]", "[googlemail]", "[google mail]"].into_iter().any(|root| {
        lower == root || lower.strip_prefix(root).is_some_and(|child| child.starts_with('/'))
    }) || attrs.iter().any(|attr| matches!(attr,
        NameAttribute::All | NameAttribute::Flagged
    ) || matches!(attr, NameAttribute::Extension(name)
        if name.eq_ignore_ascii_case(r"\Important") || name.eq_ignore_ascii_case(r"\Virtual")))
}

fn encode_mutf7(name: &str) -> String {
    let mut encoded = String::new();
    let mut utf16 = Vec::new();
    let flush = |encoded: &mut String, utf16: &mut Vec<u8>| {
        if !utf16.is_empty() {
            let base64 = base64::engine::general_purpose::STANDARD_NO_PAD.encode(&*utf16);
            encoded.push('&');
            encoded.push_str(&base64.replace('/', ","));
            encoded.push('-');
            utf16.clear();
        }
    };
    for code in name.encode_utf16() {
        if (0x20..=0x7e).contains(&code) {
            flush(&mut encoded, &mut utf16);
            encoded.push(code as u8 as char);
            if code == u16::from(b'&') {
                encoded.push('-');
            }
        } else {
            utf16.extend(code.to_be_bytes());
        }
    }
    flush(&mut encoded, &mut utf16);
    encoded
}

/// Why a draft or an old version of one stays in the queue.
pub(super) enum DraftError {
    /// The server keeps another text under the name of this version.
    Conflict,
    /// The server said no.
    Refused(String),
    /// It may have arrived. Only a later look at the folder can tell.
    Unclear(String),
    /// A transport failure makes the rest of this IMAP connection unsafe.
    Connection(String),
}

impl From<async_imap::error::Error> for DraftError {
    fn from(error: async_imap::error::Error) -> Self {
        use async_imap::error::Error::{Bad, No};
        let text = error.to_string();
        if matches!(error, No(_) | Bad(_)) { Self::Refused(text) } else { Self::Connection(text) }
    }
}

/// Errors of the reading commands come as text. Reading again costs little, so they count as
/// a broken connection.
impl From<String> for DraftError {
    fn from(error: String) -> Self {
        Self::Connection(error)
    }
}

/// The one folder of the server that holds drafts, selected.
pub(super) struct DraftsFolder {
    pub name: String,
    pub epoch: i64,
    /// Every message stored from now on gets this number or a higher one.
    next: Option<u32>,
    trash: Option<String>,
}

/// `None` when the server lists no folder for drafts, or several of which none is marked.
pub(super) async fn drafts_folder(session: &mut ImapSession, db: &Database, account: &str) -> Result<Option<DraftsFolder>, String> {
    let mut folders = list_remote_folders(session).await?;
    if !folders.iter().any(|f| f.role == "drafts" || f.is_named_for_drafts()) {
        // New IMAP mailboxes may contain only INBOX. Re-list even if a second
        // client raced CREATE, and only use a confirmed Drafts folder.
        let _ = session.create("Drafts").await;
        folders = list_remote_folders(session).await?;
    }
    let only = |role: &str| {
        let mut all = folders.iter().filter(|f| f.role == role);
        all.next().filter(|_| all.next().is_none())
    };
    let Some(folder) = only("drafts") else { return Ok(None) };
    let selected = session.select(&folder.remote_name).await.map_err(|e| e.to_string())?;
    let epoch = selected.uid_validity.filter(|v| *v > 0).ok_or(CHANGED_FOLDER)?;
    db.upsert_folder(account, &folder.display_name(), &folder.remote_name, "drafts", None, 5)?;
    Ok(Some(DraftsFolder {
        name: folder.remote_name.clone(),
        epoch: i64::from(epoch),
        next: selected.uid_next,
        trash: only("trash").map(|f| f.remote_name.clone()),
    }))
}

/// What the header of a message says: its Message-ID, its subject and its date.
type DraftLabel = (Option<String>, Option<String>, Option<String>);

fn draft_header_changed(cached: &(String, String, i64), remote: &DraftLabel) -> bool {
    let (old_id, old_subject, old_date) = cached;
    let (id, subject, date) = remote;
    let date = date.as_deref().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
    id.as_ref().is_some_and(|value| value != old_id)
        || subject.as_deref().unwrap_or("(无主题)") != old_subject
        || date.is_some_and(|value| value.timestamp_millis() != *old_date)
}

fn draft_label(raw: &[u8]) -> DraftLabel {
    let Some(message) = MessageParser::default().parse_headers(raw) else { return Default::default() };
    let date = message.date().map(|date| date.to_rfc3339());
    (message.message_id().map(str::to_owned), message.subject().map(str::to_owned), date)
}

/// The labels of the messages from `first` on, read without setting Seen.
async fn draft_labels(session: &mut ImapSession, first: u32) -> Result<Vec<(u32, DraftLabel)>, String> {
    let mut labels = Vec::new();
    let query = format!("UID FETCH {first}:* (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID SUBJECT DATE)])");
    let ok = checked_mail_command(session, &query, |response| {
        let Response::Fetch(_, attrs) = response else { return };
        let uid = attrs.iter().find_map(|a| match a {
            // `*` is the last message, even when its number is lower.
            AttributeValue::Uid(uid) if *uid >= first => Some(*uid),
            _ => None,
        });
        let Some(uid) = uid else { return };
        for attr in attrs {
            if let AttributeValue::BodySection { data: Some(header), .. } = attr {
                labels.push((uid, draft_label(header)));
            }
        }
    }).await?;
    if !ok { return Err("服务器拒绝读取草稿箱".into()); }
    Ok(labels)
}

/// The messages of the selected folder with this Message-ID, oldest first.
pub(super) async fn draft_uids(session: &mut ImapSession, id: &str) -> Result<Vec<u32>, String> {
    let query = format!(r#"HEADER Message-ID "{id}""#);
    let mut found = Vec::new();
    for uid in checked_uid_search(session, &query).await?.unwrap_or_default() {
        if matches_message_id(session, uid, id).await? { found.push(uid); }
    }
    if found.is_empty() {
        // Some servers do not index newly appended drafts immediately, or do
        // not implement HEADER search.
        let id = id.trim_matches(['<', '>']);
        found.extend(draft_labels(session, 1).await?.into_iter().filter(|(_, (of, ..))| of.as_deref() == Some(id)).map(|(uid, _)| uid));
    }
    found.sort_unstable();
    found.dedup();
    Ok(found)
}

/// Stores a draft and returns its number, or `None` when the server does not show it.
pub(super) async fn store_draft(
    session: &mut ImapSession, drafts: &mut DraftsFolder, id: &str, raw: &[u8], stored: impl FnOnce() -> Result<(), String>,
) -> Result<Option<u32>, DraftError> {
    session.append(drafts.name.as_str(), Some(r"(\Seen \Draft)"), None, raw).await?;
    stored().map_err(DraftError::Refused)?;
    for delay in [0, 200, 800] {
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        let mut found = draft_uids(session, id).await?;
        if let (Some(next), []) = (drafts.next, found.as_slice()) {
            // Some servers give every message they store a Message-ID of their own.
            let (_, subject, date) = draft_label(raw);
            found = draft_labels(session, next).await?.into_iter()
                .filter(|(_, label)| (&label.1, &label.2) == (&subject, &date)).map(|(uid, _)| uid).collect();
        }
        if let [uid] = found[..] {
            drafts.next = uid.checked_add(1);
            return Ok(Some(uid));
        }
    }
    Ok(None)
}

pub(super) async fn draft_bytes(session: &mut ImapSession, uid: u32) -> Result<Vec<u8>,String> {
    let range = uid.to_string();
    let mut stream = session.uid_fetch(&range, "(UID BODY.PEEK[])").await.map_err(|e|e.to_string())?;
    let mut raw = None;
    while let Some(row) = stream.next().await {
        let fetch = row.map_err(|e|e.to_string())?;
        if fetch.uid == Some(uid) {
            if let Some(bytes) = fetch.body() {
                raw = Some(bytes.to_vec());
            }
        }
    }
    raw.ok_or_else(|| "服务器尚未返回新草稿的编号".into())
}

/// Takes an old version of a draft off the server. One that was begun elsewhere (`original`)
/// stays in the trash, a version that Waft stored itself is erased.
pub(super) async fn remove_draft(
    session: &mut ImapSession, drafts: &mut DraftsFolder, uid: u32, original: bool,
) -> Result<(), DraftError> {
    let caps = session.capabilities().await?;
    let has = |name: &str| caps.has_str(name) || caps.has_str("IMAP4rev2");
    let (moves, uidplus) = (has("MOVE"), has("UIDPLUS"));
    // Gmail files what is deleted from its Drafts in the trash or in All Mail, one copy for
    // every version. Only what is deleted from the trash is gone.
    let through_trash = caps.has_str("X-GM-EXT-1") && (moves || uidplus);
    if original || through_trash {
        let Some(trash) = drafts.trash.clone() else {
            // Without a trash there is no safe place for it. Two drafts are better than none.
            return if original { Ok(()) } else { erase_draft(session, uid, uidplus).await };
        };
        let set = uid.to_string();
        if checked_uid_search(session, &format!("UID {set}")).await?.is_some_and(|here| here.is_empty()) {
            return Ok(());
        }
        if !moves && !uidplus {
            session.run_command_and_check_ok(&format!("UID COPY {uid} {}", quoted_mailbox(&trash)?)).await?;
            return erase_draft(session, uid, false).await;
        }
        let mode = if moves { MoveMode::Native } else { MoveMode::CopyWithUidPlus };
        let copies = move_uids(session, &set, &trash, mode).await?;
        if let Some((epoch, copy)) = copies.get(&uid).copied().filter(|_| !original) {
            let selected = session.select(&trash).await?;
            if selected.uid_validity == Some(epoch) {
                erase_draft(session, copy, uidplus).await?;
            }
            let selected = session.select(&drafts.name).await?;
            if selected.uid_validity.map(i64::from) != Some(drafts.epoch) {
                return Err(DraftError::Connection(CHANGED_FOLDER.into()));
            }
            drafts.next = selected.uid_next;
        }
        return Ok(());
    }
    erase_draft(session, uid, uidplus).await
}

async fn erase_draft(session: &mut ImapSession, uid: u32, uidplus: bool) -> Result<(), DraftError> {
    session.run_command_and_check_ok(&format!("UID STORE {uid} +FLAGS.SILENT (\\Deleted)")).await?;
    if uidplus {
        return Ok(session.run_command_and_check_ok(&format!("UID EXPUNGE {uid}")).await?);
    }
    // A plain EXPUNGE also removes what another client flagged.
    let flagged = checked_uid_search(session, "DELETED").await?
        .ok_or_else(|| DraftError::Refused("服务器拒绝核对待清理的草稿".into()))?;
    if flagged.iter().any(|other| *other != uid) {
        return Err(DraftError::Refused("服务器不支持单独清理旧草稿，请在网页邮箱核对".into()));
    }
    Ok(session.run_command_and_check_ok("EXPUNGE").await?)
}

pub(crate) async fn purge_uid(session: &mut ImapSession, remote: &str, validity: i64, uid: u32) -> Result<(), String> {
    let caps = session.capabilities().await.map_err(|e| e.to_string())?;
    if !(caps.has_str("UIDPLUS") || caps.has_str("IMAP4rev2")) {
        return Err("此邮箱不支持安全地彻底舍弃，请在网页版邮箱操作。".into());
    }
    let folders = list_remote_folders(session).await?;
    if !folders.iter().any(|f| f.role == "trash" && f.remote_name == remote) {
        return Err(CHANGED_FOLDER.into());
    }
    let selected = session.select(remote).await.map_err(|e| e.to_string())?;
    if uid == 0 || validity <= 0 || selected.uid_validity.map(i64::from) != Some(validity) {
        return Err(CHANGED_FOLDER.into());
    }
    expunge_one(session, uid).await
}

async fn expunge_one(session: &mut ImapSession, uid: u32) -> Result<(), String> {
    // A plain EXPUNGE would also remove messages flagged by another client.
    session.run_command_and_check_ok(&format!("UID STORE {uid} +FLAGS.SILENT (\\Deleted)"))
        .await.map_err(|e| e.to_string())?;
    session.run_command_and_check_ok(&format!("UID EXPUNGE {uid}")).await.map_err(|e| e.to_string())
}

async fn encoded_leaf(session: &mut ImapSession, name: &str, gmail: bool) -> Result<String, String> {
    let caps = session.capabilities().await.map_err(|e| e.to_string())?;
    if gmail && !caps.has_str("X-GM-EXT-1") {
        return Err("无法确认 Gmail 标签服务，请刷新后重试".into());
    }
    if caps.has_str("UTF8=ONLY") || (caps.has_str("IMAP4rev2") && !caps.has_str("IMAP4rev1")) {
        Ok(name.to_owned())
    } else {
        Ok(encode_mutf7(name))
    }
}

pub(crate) async fn create_folder(
    session: &mut ImapSession, db: &Database, account: &str, parent: Option<&str>, name: &str, gmail: bool,
) -> Result<String, String> {
    let folders = account_folders(session, db, account).await?;
    let (prefix, delimiter) = if let Some(parent) = parent {
        let folder = folders.iter().find(|f| f.remote_name == parent).ok_or("该标签已不存在，请刷新")?;
        if folder.is_system() {
            return Err("系统标签只能隐藏".into());
        }
        let sep = folder.delimiter.as_deref().filter(|s| !s.is_empty()).ok_or("此文件夹不支持子文件夹")?;
        (format!("{parent}{sep}"), Some(sep))
    } else {
        if infer_folder_role(name, &[]) != "label" {
            return Err("这是邮箱自带文件夹的名称，请换一个".into());
        }
        let delimiter = folders.iter().find_map(|folder| folder.delimiter.as_deref());
        (new_folder_parent(&folders).unwrap_or_default(), delimiter)
    };
    super::folders::check_leaf_name(name, delimiter)?;
    let leaf = encoded_leaf(session, name, gmail).await?;
    let remote = format!("{prefix}{leaf}");
    if folders.iter().any(|f| same_mailbox(&remote, &f.remote_name)) {
        return Err(super::folders::NAME_TAKEN.into());
    }
    session.create(&remote).await.map_err(|error| {
        let error = error.to_string();
        if error.to_ascii_lowercase().contains("already") {
            super::folders::NAME_TAKEN.into()
        } else {
            format!("新建文件夹失败: {error}")
        }
    })?;

    // Some servers prepend their namespace to CREATE. Prefer the exact path,
    // otherwise accept only a unique new root folder with the requested name.
    let after = account_folders(session, db, account).await?;
    let candidates = after.iter().filter(|folder| {
        !folder.is_system() && !folders.iter().any(|old| old.remote_name == folder.remote_name)
    });
    let folder = candidates.clone().find(|folder| folder.remote_name == remote).or_else(|| {
        if parent.is_some() {
            return None;
        }
        let mut matching = candidates.filter(|folder| folder.display_name() == name);
        let first = matching.next()?;
        matching.next().is_none().then_some(first)
    }).ok_or("新建的文件夹没有出现在服务器的列表里，请刷新后确认")?;
    let _ = session.subscribe(&folder.remote_name).await;
    let path = mailbox_display_path(&folder.decoded_name, folder.delimiter.as_deref());
    db.add_label(account, &folder.display_name(), &folder.remote_name, Some(&path))
}

/// Some servers keep every folder of a mailbox inside its inbox, and take new ones only there.
/// Where the mailbox's own ones are (Sent, Trash…) tells; without any, where all others are does.
fn new_folder_parent(folders: &[RemoteFolder]) -> Option<String> {
    let own: Vec<_> = folders.iter().filter(|folder| !matches!(folder.role, "inbox" | "label")).collect();
    let guides = if own.is_empty() { folders.iter().filter(|folder| folder.role != "inbox").collect() } else { own };
    let mut parents = guides.into_iter().map(|folder| {
        let separator = folder.delimiter.as_deref().filter(|separator| !separator.is_empty())?;
        let (parent, _) = folder.remote_name.split_once(separator)?;
        parent.eq_ignore_ascii_case("INBOX").then(|| format!("{parent}{separator}"))
    });
    let first = parents.next()??;
    parents.all(|parent| parent.is_some()).then_some(first)
}

pub(crate) async fn edit_folder(
    session: &mut ImapSession, db: &Database, account_id: &str, remote: &str,
    name: Option<&str>, gmail: bool,
) -> Result<(), String> {
    let folders = account_folders(session, db, account_id).await?;
    let folder = folders.iter().find(|folder| folder.remote_name == remote)
        .ok_or("该标签已不存在，请刷新")?;
    if folder.is_system() {
        return Err("系统标签只能隐藏".into());
    }

    let leaf = encoded_leaf(session, name.unwrap_or_default(), gmail).await?;
    let Some(name) = name else {
        session.delete(remote).await.map_err(|e| e.to_string())?;
        return db.update_catalog_label(account_id, remote, None);
    };

    let delimiter = folder.delimiter.as_deref();
    super::folders::check_leaf_name(name, delimiter)?;
    let new_path = super::folders::replace_leaf(remote, &leaf, delimiter);
    if new_path == remote {
        return Ok(());
    }
    let children = delimiter.map(|sep| format!("{remote}{sep}"));
    let mut renames = Vec::new();
    for item in &folders {
        let suffix = if item.remote_name == remote {
            ""
        } else if children.as_ref().is_some_and(|prefix| item.remote_name.starts_with(prefix)) {
            &item.remote_name[remote.len()..]
        } else {
            continue;
        };
        if item.is_system() {
            return Err("系统标签只能隐藏".into());
        }
        let new = format!("{new_path}{suffix}");
        let display = if suffix.is_empty() { name.to_owned() } else { item.display_name() };
        let path = mailbox_display_path(&decode_mutf7(&new), delimiter);
        renames.push((item.remote_name.clone(), new, display, path));
    }
    session.rename(remote, &new_path).await.map_err(|e| e.to_string())?;
    db.rename_imap_folders(account_id, &renames)
}

/// The server's folders, with the archive folder Waftmail created earlier counted as such.
fn is_qq_account(db: &Database, account_id: &str) -> Result<bool, String> {
    Ok(db.get_account(account_id)?.is_some_and(|a| {
        let host = a.server_config.imap_host.trim().trim_end_matches('.');
        matches!(a.provider, crate::models::ProviderKind::Qq | crate::models::ProviderKind::ExmailQq)
            || host.eq_ignore_ascii_case("imap.qq.com") || host.eq_ignore_ascii_case("imap.exmail.qq.com")
    }))
}

async fn account_folders(
    session: &mut ImapSession,
    db: &Database,
    account_id: &str,
) -> Result<Vec<RemoteFolder>, String> {
    let mut folders = list_remote_folders(session).await?;
    let created = db.get_sync_cursor(account_id, CREATED_ARCHIVE_SCOPE)?;
    adopt_created_archive(&mut folders, created.as_deref());
    // QQ puts CREATE "Archive" below its own namespace. A new installation
    // has no remembered path. Never adopt an arbitrary user's Project/Archive.
    if !folders.iter().any(|f| f.role == "archive") && is_qq_account(db, account_id)? {
        // Prefer LIST. A mailbox missing from LIST must answer STATUS by its exact name.
        let cached = db.imap_archive_names(account_id)?;
        let mut known = folders.iter().filter(|f| !f.is_system() && cached.contains(&f.remote_name));
        let path = match (known.next(), known.next()) {
            (Some(folder), None) => Some(folder.remote_name.clone()),
            (None, None) => {
                let mut candidates = folders.iter().filter(|f| !f.is_system() && f.qq_archive_candidate());
                match (candidates.next(), candidates.next()) {
                    (Some(folder), None) => Some(folder.remote_name.clone()),
                    (None, None) => {
                        let remembered = created.as_ref().or_else(|| cached.iter().next().filter(|_| cached.len() == 1));
                        discover_qq_archive(session, &mut folders, remembered).await?
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(path) = path {
            adopt_created_archive(&mut folders, Some(&path));
            db.set_sync_cursor(account_id, CREATED_ARCHIVE_SCOPE, &path)?;
        }
    }
    Ok(folders)
}

// STATUS is read-only and does not change the selected source mailbox. Only
// use an exact, positive UIDVALIDITY response, never a bare tagged OK.
async fn discover_qq_archive(
    session: &mut ImapSession,
    folders: &mut Vec<RemoteFolder>,
    remembered: Option<&String>,
) -> Result<Option<String>, String> {
    let mut paths = vec![ARCHIVE_FOLDER_NAME.to_owned(), encode_mutf7("其他文件夹/Archive")];
    paths.extend(folders.iter().filter_map(RemoteFolder::qq_archive_sibling));
    paths.extend(remembered.cloned());
    paths.sort();
    paths.dedup();
    let mut confirmed = Vec::new();
    for remote in paths {
        if folders.iter().any(|f| f.remote_name == remote) {
            continue;
        }
        let status = tokio::time::timeout(std::time::Duration::from_secs(15),
            session.status(&remote, "(UIDVALIDITY)")).await.map_err(|_| "IMAP 文件夹列表超时")?;
        match status {
            Ok(mailbox) if mailbox.uid_validity.is_some_and(|epoch| epoch > 0) => confirmed.push(remote),
            Ok(_) | Err(async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_)) => {}
            Err(error) => return Err(format!("读取目录失败: {error}")),
        }
    }
    // Read both if more than one is accessible. The normal MOVE guard requires
    // exactly one archive and will ask for review instead of choosing for us.
    let unique = confirmed.first().filter(|_| confirmed.len() == 1).cloned();
    for remote_name in confirmed {
        folders.push(RemoteFolder {
            decoded_name: decode_mutf7(&remote_name), remote_name,
            delimiter: None, role: "archive", server_role: false, special_use: false,
        });
    }
    Ok(unique)
}

fn adopt_created_archive(folders: &mut [RemoteFolder], created: Option<&str>) {
    let Some(created) = created else { return };
    if folders.iter().any(|folder| folder.role == "archive") {
        return;
    }
    if let Some(folder) = folders
        .iter_mut()
        .find(|folder| folder.remote_name == created && !folder.is_system())
    {
        folder.role = "archive";
    }
}

/// Creates an archive folder on a server that has none, and returns the folder list with it.
/// The server decides where the folder lands (some file new folders under a parent), so the
/// folder that appeared is looked up in a fresh listing and remembered for later syncs.
async fn create_archive_folder(
    session: &mut ImapSession,
    db: &Database,
    account_id: &str,
    before: &[RemoteFolder],
) -> Result<Vec<RemoteFolder>, String> {
    // Ambiguous LIST matches stay visible as ordinary folders. Creating a
    // third one cannot establish which one the user meant.
    if is_qq_account(db, account_id)? {
        let cached = db.imap_archive_names(account_id)?;
        let mut candidates = before.iter().filter(|f| {
            !f.is_system() && (cached.contains(&f.remote_name) || f.qq_archive_candidate())
        });
        if candidates.nth(1).is_some() {
            return Err(MOVE_TARGET_UNCLEAR.into());
        }
    }
    // A prior CREATE may be acknowledged before LIST exposes its result.
    // Do not issue another CREATE while that account is waiting for it.
    if db.waiting_for_archive(account_id)? {
        return Err(ARCHIVE_PENDING.into());
    }
    let created = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        session.create(ARCHIVE_FOLDER_NAME),
    )
    .await
    .map_err(|_| "IMAP 创建归档文件夹超时")?;
    let already_exists = matches!(&created, Err(async_imap::error::Error::No(detail))
        if detail.to_ascii_uppercase().contains("[ALREADYEXISTS]"));
    for delay in [0, 200, 600] {
        if delay > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        }
        let mut after = account_folders(session, db, account_id).await?;
        let mut archives = after.iter().filter(|f| f.role == "archive");
        let remote_name = if let Some(folder) = archives.next() {
            if archives.next().is_some() {
                return Err(MOVE_TARGET_UNCLEAR.into());
            }
            folder.remote_name.clone()
        } else if created.is_ok() {
            let mut appeared = after.iter_mut().filter(|folder| {
                !folder.is_system() && folder.archive_parts().1.eq_ignore_ascii_case(ARCHIVE_FOLDER_NAME)
                    && !before.iter().any(|old| old.remote_name == folder.remote_name)
            });
            let Some(folder) = appeared.next() else { continue };
            if appeared.next().is_some() {
                return Err(MOVE_TARGET_UNCLEAR.into());
            }
            folder.role = "archive";
            folder.remote_name.clone()
        } else {
            continue;
        };
        if infer_folder_role(&decode_mutf7(&remote_name), &[]) != "archive" {
            db.set_sync_cursor(account_id, CREATED_ARCHIVE_SCOPE, &remote_name)?;
        }
        if created.is_ok() {
            // Clients that show only subscribed folders should list it as well.
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(30),
                session.subscribe(&remote_name),
            ).await;
        }
        return Ok(after);
    }
    if created.is_ok() || already_exists {
        Err(ARCHIVE_PENDING.into())
    } else {
        Err(ARCHIVE_UNCONFIRMED.into())
    }
}

fn resolve_folder_roles(folders: &mut [RemoteFolder]) {
    for role in ["inbox", "sent", "drafts", "trash", "spam", "archive"] {
        let mut explicit = 0;
        let mut guessed = 0;
        for folder in folders.iter().filter(|folder| folder.role == role) {
            if folder.server_role {
                explicit += 1;
            } else {
                guessed += 1;
            }
        }
        if explicit > 0 || guessed > 1 {
            for folder in folders.iter_mut().filter(|folder| folder.role == role && !folder.server_role) {
                folder.role = "label";
            }
        }
    }
    // A server that does not say which folder is for drafts can name it in its own language.
    if !folders.iter().any(|folder| folder.role == "drafts") {
        let mut named = folders.iter_mut().filter(|folder| folder.role == "label" && folder.is_named_for_drafts());
        if let (Some(folder), None) = (named.next(), named.next()) {
            folder.role = "drafts";
        }
    }
}

fn server_folder_role(remote_name: &str, attrs: &[NameAttribute<'_>]) -> Option<&'static str> {
    if remote_name.eq_ignore_ascii_case("INBOX") {
        return Some("inbox");
    }
    attrs.iter().find_map(|attr| match attr {
        NameAttribute::Sent => Some("sent"),
        NameAttribute::Drafts => Some("drafts"),
        NameAttribute::Trash => Some("trash"),
        NameAttribute::Junk => Some("spam"),
        NameAttribute::Archive => Some("archive"),
        NameAttribute::Extension(name) if name.eq_ignore_ascii_case(r"\Spam") => Some("spam"),
        _ => None,
    })
}

fn infer_folder_role(remote_name: &str, attrs: &[NameAttribute<'_>]) -> &'static str {
    if let Some(role) = server_folder_role(remote_name, attrs) {
        return role;
    }
    let lower = remote_name.to_lowercase();
    let name = lower
        .strip_prefix("[gmail]/")
        .or_else(|| lower.strip_prefix("[google mail]/"))
        .unwrap_or(&lower);
    match name {
        "sent" | "sent mail" | "sent items" | "sent messages" | "已发送" | "已发送邮件" => "sent",
        "draft" | "drafts" | "draft messages" | "草稿" | "草稿箱" | "草稿匣" => "drafts",
        "trash" | "bin" | "deleted" | "deleted items" | "deleted messages" | "已删除" | "已删除邮件" | "废纸篓" => "trash",
        "junk" | "junk mail" | "junk email" | "spam" | "bulk mail" | "垃圾邮件" | "垃圾箱" => "spam",
        "archive" | "archives" | "all mail" | "归档" | "已归档" => "archive",
        _ if attrs.contains(&NameAttribute::All) => "archive",
        _ => "label",
    }
}

fn localized_folder_name(remote_name: &str, role: &str, delimiter: Option<&str>) -> String {
    match role {
        "inbox" => "收件箱".into(),
        "sent" => "已发送".into(),
        "drafts" => "草稿箱".into(),
        "trash" => "废纸篓".into(),
        "spam" => "垃圾邮件".into(),
        "archive" => "归档".into(),
        _ => delimiter.and_then(|sep| remote_name.rsplit_once(sep))
            .map_or(remote_name, |(_, leaf)| leaf).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn user_folders_with_system_words_keep_their_own_role() {
        for folder in ["Presentations", "Deleted Projects", "Archive/2025"] {
            assert_eq!(infer_folder_role(folder, &[]), "label", "{folder}");
        }
        assert_eq!(infer_folder_role("Deleted Messages", &[]), "trash");
        assert_eq!(infer_folder_role("Sent Items", &[]), "sent");
    }

    #[tokio::test]
    async fn imap_move_obeys_capabilities_and_stops_if_copy_fails() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

        let copy = r#"UID COPY 7 "Trash""#;
        let store = r"UID STORE 7 +FLAGS.SILENT (\Deleted)";
        let expunge = "UID EXPUNGE 7";
        let native = r#"UID MOVE 7 "Trash""#;
        let cases: &[(&str, Option<&str>, bool, &[&str])] = &[
            ("UIDPLUS", None, true, &[copy, store, expunge]),
            ("UIDPLUS", Some(copy), false, &[copy]),
            ("UIDPLUS", Some(store), false, &[copy, store]),
            ("MOVE UIDPLUS", None, true, &[native]),
            ("IDLE", None, false, &[]),
        ];
        for &(capabilities, fail_on, should_succeed, expected) in cases {
            let (client, server) = tokio::io::duplex(4096);
            let task = tokio::spawn(async move {
                let (read, mut write) = tokio::io::split(server);
                let mut read = BufReader::new(read);
                let mut commands = Vec::new();
                let mut line = String::new();
                while read.read_line(&mut line).await.unwrap() > 0 {
                    let (tag, command) = line.trim().split_once(' ').unwrap();
                    commands.push(command.to_owned());
                    let response = if command == "CAPABILITY" {
                        format!("* CAPABILITY IMAP4rev1 {capabilities}\r\n{tag} OK capabilities\r\n")
                    } else if fail_on == Some(command) {
                        format!("{tag} NO command rejected\r\n")
                    } else {
                        format!("{tag} OK complete\r\n")
                    };
                    write.write_all(response.as_bytes()).await.unwrap();
                    line.clear();
                }
                commands
            });
            let mut session = async_imap::Client::new(Box::new(client) as BoxedStream)
                .login("fixture", "fixture")
                .await
                .map_err(|(error, _)| error)
                .unwrap();
            let result = match move_mode(&mut session).await {
                Ok(mode) => move_uids(&mut session, "7", "Trash", mode).await,
                Err(error) => Err(error),
            };
            drop(session);
            let commands = task.await.unwrap();
            assert_eq!(result.is_ok(), should_succeed, "{result:?}");
            assert_eq!(commands[1], "CAPABILITY");
            assert_eq!(&commands[2..], expected);
        }
    }

    #[test]
    fn special_use_wins_and_ambiguous_names_stay_custom() {
        let remote_folder = |name: &str, attrs: &[NameAttribute<'_>]| RemoteFolder {
            remote_name: name.into(),
            decoded_name: name.into(),
            delimiter: Some("/".into()),
            role: infer_folder_role(name, attrs),
            server_role: server_folder_role(name, attrs).is_some(),
            special_use: is_imap_special_use(name, attrs),
        };
        let mut folders = [
            remote_folder("Deleted Items", &[]),
            remote_folder("Messages/Recently Removed", &[NameAttribute::Trash]),
            remote_folder("Sent", &[]),
            remote_folder("Sent Items", &[]),
        ];
        resolve_folder_roles(&mut folders);
        assert_eq!(folders.map(|folder| folder.role), ["label", "trash", "label", "label"]);
        // The folder for drafts, where nothing says which one it is.
        for (names, roles) in [
            (["INBOX", "Entwürfe"], ["inbox", "drafts"]),
            (["INBOX/Brouillons", "Projects/Bozze"], ["drafts", "label"]),
            (["Drafts", "Entwürfe"], ["drafts", "label"]),
            (["Borradores", "Rascunhos"], ["label", "label"]),
        ] {
            let mut folders = names.map(|name| remote_folder(name, &[]));
            resolve_folder_roles(&mut folders);
            assert_eq!(folders.map(|folder| folder.role), roles, "{names:?}");
        }
        let mut folders = [remote_folder("Entwürfe", &[]), remote_folder("Unsent", &[NameAttribute::Drafts])];
        resolve_folder_roles(&mut folders);
        assert_eq!(folders.map(|folder| folder.role), ["label", "drafts"]);
    }

    async fn folder_session(
        mut reply: impl FnMut(&str) -> (String, &'static str) + Send + 'static,
    ) -> (ImapSession, tokio::task::JoinHandle<Vec<String>>) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (client, server) = tokio::io::duplex(4096);
        let task = tokio::spawn(async move {
            let (reader, mut writer) = tokio::io::split(server);
            let mut reader = BufReader::new(reader);
            let mut commands = Vec::new();
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap() > 0 {
                let (tag, command) = line.trim_end().split_once(' ').unwrap();
                let (data, status) = if command.starts_with("LOGIN ") {
                    (String::new(), "OK")
                } else {
                    commands.push(command.to_owned());
                    reply(command)
                };
                let response = format!("{data}{tag} {status} complete\r\n");
                writer.write_all(response.as_bytes()).await.unwrap();
                if command == "LOGOUT" { break; }
                line.clear();
            }
            commands
        });
        let session = async_imap::Client::new(Box::new(client) as BoxedStream)
            .login("fixture", "fixture").await.map_err(|(error, _)| error).unwrap();
        (session, task)
    }

    #[tokio::test]
    async fn imap_folder_creation_finds_the_folder_where_the_server_put_it() {
        let leaf = "&mHl27g- &- 2027";
        let nested = format!("INBOX.{leaf}");
        let filed = format!("Others/{leaf}");
        // The folders there are, what CREATE has to ask for, and the folder that appears.
        let servers: [(&str, &str, &str, &str, &[&str]); 5] = [
            ("/", "Sent,INBOX/Work", leaf, leaf, &["项目 & 2027"]),
            // Courier, Cyrus and cPanel keep everything inside the inbox.
            (".", "INBOX.Sent,INBOX.Work,Shared.Team", &nested, &nested, &["INBOX", "项目 & 2027"]),
            (".", "INBOX.Work", &nested, &nested, &["INBOX", "项目 & 2027"]),
            // QQ Mail files new folders under one of its own.
            ("/", "Sent Messages,Others/Work", leaf, &filed, &["Others", "项目 & 2027"]),
            ("/", "", leaf, leaf, &["项目 & 2027"]),
        ];
        for (separator, folders, asked, appears, path) in servers {
            let db = Database::open_in_memory().unwrap();
            let account = crate::perf_tests::add_account(&db, "imap-new-folder");
            db.upsert_folder(&account, "Work", "Work", "label", None, 30).unwrap();
            let listed = |more: Option<&str>| {
                std::iter::once("INBOX").chain(folders.split(',').filter(|name| !name.is_empty())).chain(more)
                    .map(|name| format!("* LIST () \"{separator}\" \"{name}\"\r\n")).collect::<String>()
            };
            let (before, after) = (listed(None), listed(Some(appears)));
            let (create, subscribe) = (format!("CREATE \"{asked}\""), format!("SUBSCRIBE \"{appears}\""));
            let mut created = false;
            let (mut session, server) = folder_session(move |command| match command {
                "LIST \"\" *" => (if created { after.clone() } else { before.clone() }, "OK"),
                "CAPABILITY" => ("* CAPABILITY IMAP4rev1\r\n".into(), "OK"),
                _ if command == create => {
                    created = true;
                    (String::new(), "OK")
                }
                // Not every server knows it, and the folder is there all the same.
                _ if command == subscribe => (String::new(), "NO"),
                _ => panic!("unexpected command {command}"),
            }).await;
            let id = create_folder(&mut session, &db, &account, None, "项目 & 2027", false).await.unwrap();
            let stored = db.list_folders(Some(&account)).unwrap().pop().unwrap();
            assert_eq!((stored.id, stored.remote_name, stored.name.as_str()), (id, appears.to_owned(), "项目 & 2027"));
            assert_eq!((stored.role.as_str(), stored.is_system, stored.sort_order), ("label", false, 31));
            assert_eq!(stored.path_segments.unwrap(), path);
            drop(session);
            assert_eq!(server.await.unwrap().last().unwrap(), &format!("SUBSCRIBE \"{appears}\""));
        }
    }

    #[tokio::test]
    async fn imap_folder_creation_refused_leaves_nothing_behind() {
        let db = Database::open_in_memory().unwrap();
        let account = crate::perf_tests::add_account(&db, "imap-refused-folder");
        let (mut session, server) = folder_session(|command| match command {
            "LIST \"\" *" => ("* LIST () \"/\" INBOX\r\n* LIST () \"/\" Work\r\n".into(), "OK"),
            "CAPABILITY" => ("* CAPABILITY IMAP4rev1\r\n".into(), "OK"),
            "CREATE \"work\"" => (String::new(), "NO [ALREADYEXISTS]"),
            "CREATE \"Travel\"" => (String::new(), "NO [OVERQUOTA]"),
            "CREATE \"Trips\"" => (String::new(), "OK"),
            _ => panic!("unexpected command {command}"),
        }).await;
        for (name, refusal) in [
            ("Sent", "这是邮箱自带文件夹的名称，请换一个"),
            ("inbox", "这是邮箱自带文件夹的名称，请换一个"),
            ("已删除", "这是邮箱自带文件夹的名称，请换一个"),
            ("Work/Travel", "新名称不能包含文件夹分隔符"),
            ("Work", "已有同名的文件夹"),
            ("work", "已有同名的文件夹"),
            ("Travel", "新建文件夹失败"),
            ("Trips", "新建的文件夹没有出现在服务器的列表里，请刷新后确认"),
        ] {
            let error = create_folder(&mut session, &db, &account, None, name, false).await.unwrap_err();
            assert!(error.starts_with(refusal), "{name}: {error}");
        }
        assert!(db.list_folders(Some(&account)).unwrap().iter().all(|folder| folder.role != "label"));
        drop(session);
        assert_eq!(server.await.unwrap().iter().filter(|command| command.starts_with("CREATE ")).count(), 3);
    }

    #[tokio::test]
    async fn subfolders_use_the_listed_parent_delimiter_and_require_a_live_parent() {
        let db = Database::open_in_memory().unwrap();
        db.seed_demo_if_empty().unwrap();
        let account = db.list_accounts().unwrap().remove(0).id;
        let mut created = false;
        let (mut session, server) = folder_session(move |command| match command {
            "LIST \"\" *" => {
                let mut list = String::from("* LIST () \"/\" \"INBOX\"\r\n* LIST () \".\" \"A.B\"\r\n* LIST () NIL \"Flat\"\r\n");
                if created {
                    list.push_str("* LIST () \".\" \"A.B.C\"\r\n");
                }
                (list, "OK")
            }
            "CAPABILITY" => ("* CAPABILITY IMAP4rev1\r\n".into(), "OK"),
            "SUBSCRIBE \"A.B.C\"" => (String::new(), "OK"),
            "CREATE \"A.B.C\"" if !created => {
                created = true;
                (String::new(), "OK")
            }
            _ => panic!("unexpected command {command}"),
        }).await;
        for (parent, name) in [("Missing", "C"), ("Flat", "C"), ("INBOX", "C"), ("A.B", "C.D")] {
            assert!(create_folder(&mut session, &db, &account, Some(parent), name, false).await.is_err());
        }
        create_folder(&mut session, &db, &account, Some("A.B"), "C", false).await.unwrap();
        let child = db.list_folders(Some(&account)).unwrap().into_iter().find(|f| f.remote_name == "A.B.C").unwrap();
        assert_eq!(child.path_segments.unwrap(), ["A", "B", "C"]);
        drop(session);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn purge_rejects_a_reused_trash_uid_before_setting_deleted() {
        let (mut session, server) = folder_session(|command| match command {
            "CAPABILITY" => ("* CAPABILITY IMAP4rev1 UIDPLUS\r\n".into(), "OK"),
            "LIST \"\" *" => ("* LIST (\\Trash) \"/\" \"Trash\"\r\n".into(), "OK"),
            cmd if cmd.starts_with("SELECT ") => ("* 1 EXISTS\r\n* OK [UIDVALIDITY 8] epoch\r\n".into(), "OK"),
            _ => panic!("unexpected command {command}"),
        }).await;
        assert_eq!(purge_uid(&mut session, "Trash", 7, 1).await.unwrap_err(), CHANGED_FOLDER);
        drop(session);
        let commands = server.await.unwrap();
        assert!(commands.iter().any(|cmd| cmd.starts_with("SELECT ")));
    }

    #[tokio::test]
    async fn folder_count_changes_retry_only_until_the_listing_settles() {
        for persistent in [false, true] {
            let db = Database::open_in_memory().unwrap();
            let account = crate::perf_tests::add_account(&db, "imap-changing-folder");
            let mut rounds = 0;
            let (session, server) = folder_session(move |command| match command {
                "LIST \"\" *" => ("* LIST () \"/\" \"INBOX\"\r\n".into(), "OK"),
                cmd if cmd.starts_with("EXAMINE ") => {
                    rounds += 1;
                    let count = usize::from(persistent || rounds == 1);
                    (format!("* {count} EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT 2] next\r\n"), "OK")
                }
                cmd if cmd.starts_with("UID FETCH ") => (String::new(), "OK"),
                "LOGOUT" => ("* BYE finished\r\n".into(), "OK"),
                _ => panic!("unexpected command {command}"),
            }).await;
            let result = sync_session(session, &db, &account, "user@example.test", Path::new(""), false,
                || async { Err("unexpected reconnect".into()) }, |_| {}).await;
            let commands = server.await.unwrap();
            let attempts = commands.iter().filter(|cmd| cmd.starts_with("EXAMINE ")).count();
            if persistent {
                assert_eq!(attempts, 3);
                assert!(result.unwrap_err().contains(FOLDER_CHANGED_DURING_SYNC));
            } else {
                assert_eq!(attempts, 2);
                assert_eq!(result.unwrap(), 0);
            }
        }
    }

    #[tokio::test]
    async fn folder_refresh_reconciles_web_changes_only_after_tagged_list_ok() {
        let db = Database::open_in_memory().unwrap();
        db.seed_demo_if_empty().unwrap();
        let a = db.list_accounts().unwrap().remove(0);
        for name in ["Before rename", "Deleted on web"] {
            db.upsert_folder(&a.id, name, name, "label", None, 10).unwrap();
        }
        let run = |session| sync_session(
            session, &db, &a.id, &a.email, Path::new(""), false,
            || async { Err("unexpected reconnect".into()) }, |_| {},
        );
        for status in ["NO", "OK"] {
            let (session, server) = folder_session(move |command| match command {
                "LIST \"\" *" => (
                    "* LIST () \"/\" \"INBOX\"\r\n* LIST () \"/\" \"Renamed on web\"\r\n* LIST (\\Important) \"/\" \"Priority\"\r\n".into(),
                    status,
                ),
                cmd if cmd.starts_with("EXAMINE ") => ("* 0 EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n".into(), "OK"),
                "LOGOUT" => ("* BYE finished\r\n".into(), "OK"),
                _ => panic!("unexpected command {command}"),
            }).await;
            assert_eq!(run(session).await.is_ok(), status == "OK");
            server.await.unwrap();
            let labels = db.list_folders(Some(&a.id)).unwrap().into_iter()
                .filter(|f| f.role == "label").collect::<Vec<_>>();
            if status == "NO" {
                assert!(labels.iter().any(|f| f.name == "Before rename"));
                assert!(labels.iter().any(|f| f.name == "Deleted on web"));
                assert!(!labels.iter().any(|f| f.name == "Renamed on web"));
            } else {
                assert_eq!(labels.len(), 2);
                assert!(labels.iter().any(|f| f.name == "Renamed on web"));
                assert!(labels.iter().any(|f| f.name == "Priority" && f.is_system));
            }
        }
    }

    #[tokio::test]
    async fn quoted_imap_labels_sync_incrementally_without_rebinding_old_folders() {
        let db = Database::open_in_memory().unwrap();
        let account = crate::perf_tests::add_account(&db, "imap-quoted-labels");
        let old_name = r#"Team\\A\"B"#;
        let old_id = db.upsert_folder(&account, old_name, old_name, "label", Some("#E11D48"), 10).unwrap();
        db.finish_imap_folder(&old_id, 9, 2, &[], &[], &[]).unwrap();
        let other = crate::perf_tests::add_account(&db, "imap-other-labels");
        let other_id = db.upsert_folder(&other, old_name, old_name, "label", None, 10).unwrap();

        for expected_stored in [1, 0] {
            let (session, server) = folder_session(|command| match command {
                "LIST \"\" *" => (concat!(
                    "* LIST () NIL INBOX\r\n",
                    "* LIST () \"\\\\\" \"Team\\\\A\\\"B\"\r\n",
                    "* LIST () \"/\" \"A\\\\\"\r\n",
                    "* LIST () \"/\" {3}\r\nA\\\\\r\n",
                    "* LIST () \"/\" \"&mHl27g-\\\\\"\r\n",
                    "* LIST () \"\\\"\" \"Team\\\"Leaf\"\r\n",
                    "* LIST () \".\" \"INBOX.Projects.Operations\"\r\n",
                ).into(), "OK"),
                r#"EXAMINE "Team\\A\"B""# => (
                    "* 1 EXISTS\r\n* OK [UIDVALIDITY 21] epoch\r\n* OK [UIDNEXT 2] next\r\n* OK [HIGHESTMODSEQ 5] modseq\r\n".into(),
                    "OK",
                ),
                r#"EXAMINE "INBOX""# | r#"EXAMINE "A\\""# | r#"EXAMINE "A\\\\""# |
                r#"EXAMINE "&mHl27g-\\""# | r#"EXAMINE "Team\"Leaf""# | r#"EXAMINE "INBOX.Projects.Operations""# => (
                    "* 0 EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n".into(), "OK",
                ),
                "UID FETCH 1:* (UID FLAGS)" => ("* 1 FETCH (UID 1 FLAGS ())\r\n".into(), "OK"),
                cmd if cmd.starts_with("UID FETCH 1 ") && cmd.contains("BODY.PEEK") => {
                    let body = "From: Sender <sender@example.invalid>\r\nTo: self@example.invalid\r\n\
                        Subject: Quoted folder fixture\r\nMessage-ID: <quoted@example.invalid>\r\n\r\nBody\r\n";
                    (format!("* 1 FETCH (UID 1 FLAGS () BODY[] {{{}}}\r\n{body})\r\n", body.len()), "OK")
                }
                "LOGOUT" => ("* BYE finished\r\n".into(), "OK"),
                cmd if cmd.starts_with("EXAMINE ") => (String::new(), "NO"),
                _ => panic!("unexpected command {command}"),
            }).await;

            let stored = sync_session(
                session, &db, &account, "self@example.invalid", Path::new(""), false,
                || async { Err("unexpected reconnect".into()) }, |_| {},
            ).await.expect("the server accepts each exact mailbox name");
            assert_eq!(stored, expected_stored);
            let commands = server.await.unwrap();
            assert_eq!(commands.iter().filter(|cmd| cmd.contains("BODY.PEEK")).count(), expected_stored);
        }

        let folders = db.list_folders(Some(&account)).unwrap();
        for (remote, display) in [
            (r#"Team\A"B"#, r#"A"B"#),
            (r"A\", r"A\"),
            (r"A\\", r"A\\"),
            (r"&mHl27g-\", r"项目\"),
            (r#"Team"Leaf"#, "Leaf"),
        ] {
            assert!(folders.iter().any(|f| f.remote_name == remote && f.name == display), "missing {remote:?}");
        }
        let corrected = folders.iter().find(|f| f.remote_name == r#"Team\A"B"#).unwrap();
        assert_eq!(corrected.path_segments.as_deref(), Some(&["Team".to_owned(), "A\"B".to_owned()][..]));
        let dotted = folders.iter().find(|f| f.remote_name == "INBOX.Projects.Operations").unwrap();
        assert_eq!(dotted.path_segments.as_ref().unwrap(), &["INBOX", "Projects", "Operations"]);
        assert_ne!(corrected.id, old_id);
        assert_eq!(db.imap_flags(&corrected.id, 21).unwrap().len(), 1);
        assert_eq!(db.get_folder_sync_info(&account, old_name).unwrap(), (9, 2));
        assert!(db.remote_folder(&account, &old_id).unwrap().is_none());
        assert_eq!(db.remote_folder(&other, &other_id).unwrap().as_deref(), Some(old_name));
    }

    #[tokio::test]
    async fn imap_folder_edit_preserves_hierarchy_and_refuses_system_folders() {
        let db = Database::open_in_memory().unwrap();
        db.seed_demo_if_empty().unwrap();
        let a = db.list_accounts().unwrap().remove(0);
        let id = db.upsert_folder(&a.id, "Old", "Team.Old", "label", None, 10).unwrap();
        let child = db.upsert_folder(&a.id, "Child", "Team.Old.Child", "label", None, 10).unwrap();
        let leaf = "项目 & 🙂";
        let wire = "Team.&mHl27g- &- &2D3eQg-";
        assert_eq!(decode_mutf7(wire), format!("Team.{leaf}"));
        let mut renamed = false;
        let (mut session, server) = folder_session(move |command| {
            let base = if renamed { wire } else { "Team.Old" };
            if command.starts_with("LIST ") {
                (format!("* LIST () \".\" \"{base}\"\r\n* LIST () \".\" \"{base}.Child\"\r\n* LIST (\\Flagged) \".\" \"Starred\"\r\n"), "OK")
            } else if command == "CAPABILITY" {
                ("* CAPABILITY IMAP4rev1 X-GM-EXT-1\r\n".into(), "OK")
            } else if command == "RENAME \"Team.Old\" \"Team.Used\"" {
                (String::new(), "NO")
            } else if command == format!("RENAME \"Team.Old\" \"{wire}\"") {
                renamed = true;
                (String::new(), "OK")
            } else if command == format!("DELETE \"{wire}\"") {
                (String::new(), "OK")
            } else {
                panic!("unexpected command {command}");
            }
        }).await;
        assert!(edit_folder(&mut session, &db, &a.id, "Starred", None, true).await.is_err());
        assert!(edit_folder(&mut session, &db, &a.id, "Team.Old", Some("a.b"), true).await.is_err());
        assert!(edit_folder(&mut session, &db, &a.id, "Team.Old", Some("Used"), true).await.is_err());
        assert_eq!(db.remote_folder(&a.id, &id).unwrap().as_deref(), Some("Team.Old"));
        edit_folder(&mut session, &db, &a.id, "Team.Old", Some(leaf), true).await.unwrap();
        assert_eq!(db.remote_folder(&a.id, &id).unwrap().as_deref(), Some(wire));
        assert_eq!(db.remote_folder(&a.id, &child).unwrap().unwrap(), format!("{wire}.Child"));
        let folders = db.list_folders(Some(&a.id)).unwrap();
        let path = |id: &str| folders.iter().find(|folder| folder.id == id).unwrap().path_segments.as_ref().unwrap();
        assert_eq!(path(&id), &["Team", leaf]);
        assert_eq!(path(&child), &["Team", leaf, "Child"]);
        edit_folder(&mut session, &db, &a.id, wire, None, true).await.unwrap();
        assert!(db.remote_folder(&a.id, &id).unwrap().is_none());
        assert!(db.remote_folder(&a.id, &child).unwrap().is_some());
        drop(session);
        assert_eq!(server.await.unwrap().iter().filter(|c| c.starts_with("DELETE ")).count(), 1);
    }

    #[tokio::test]
    async fn imap_folder_edits_quote_each_name_once() {
        let db = Database::open_in_memory().unwrap();
        let account = crate::perf_tests::add_account(&db, "imap-quoted-edits");
        let old = r#"Team\A"B"#;
        let new = r#"Team\C"D"#;
        let id = db.upsert_folder(&account, r#"A"B"#, old, "label", None, 10).unwrap();
        let mut renamed = false;
        let (mut session, server) = folder_session(move |command| match command {
            "LIST \"\" *" => {
                let wire = if renamed { r#"Team\\C\"D"# } else { r#"Team\\A\"B"# };
                (format!("* LIST () \"\\\\\" \"{wire}\"\r\n"), "OK")
            }
            "CAPABILITY" => ("* CAPABILITY IMAP4rev1\r\n".into(), "OK"),
            r#"RENAME "Team\\A\"B" "Team\\C\"D""# => {
                renamed = true;
                (String::new(), "OK")
            }
            r#"DELETE "Team\\C\"D""# if renamed => (String::new(), "OK"),
            _ => panic!("unexpected command {command}"),
        }).await;

        edit_folder(&mut session, &db, &account, old, Some(r#"C"D"#), false).await.unwrap();
        assert_eq!(db.remote_folder(&account, &id).unwrap().as_deref(), Some(new));
        edit_folder(&mut session, &db, &account, new, None, false).await.unwrap();
        assert!(db.remote_folder(&account, &id).unwrap().is_none());
        drop(session);
        let commands = server.await.unwrap();
        assert_eq!(commands.iter().filter(|cmd| cmd.starts_with("RENAME ")).count(), 1);
        assert_eq!(commands.iter().filter(|cmd| cmd.starts_with("DELETE ")).count(), 1);
    }

    #[tokio::test]
    async fn syncs_all_folders_and_streams_a_second_batch_without_uid_collisions() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (client, server) = tokio::io::duplex(512 * 1024);
        let server = tokio::spawn(async move {
            let (rx, mut tx) = tokio::io::split(server);
            let mut rx = BufReader::new(rx);
            let mut folder = String::new();
            loop {
                let mut line = String::new();
                if rx.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let (tag, command) = line.trim().split_once(' ').unwrap();
                let mut response = String::new();
                let count = |f: &str| match f {
                    "INBOX" => 43,
                    "Sent" | "Folder13" => 1,
                    _ => 0,
                };
                if command.starts_with("LIST ") {
                    let folders = ["INBOX".to_string(), "Sent".to_string()]
                        .into_iter()
                        .chain((1..=13).map(|i| format!("Folder{i}")));
                    for f in folders {
                        response += &format!("* LIST () \"/\" \"{f}\"\r\n");
                    }
                } else if let Some(selected) = command.strip_prefix("EXAMINE ") {
                    folder = selected.trim_matches('"').into();
                    let n = count(&folder);
                    response += &format!(
                        "* {n} EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT {}] next\r\n",
                        n + 1
                    );
                } else if command.starts_with("UID FETCH") {
                    if command.contains("BODY.PEEK") {
                        let uids = command.split_whitespace().nth(2).unwrap().split(',');
                        for uid in uids {
                            let body=format!("From: {folder} <sender@example.invalid>\r\nTo: self@example.invalid\r\nReply-To: Desk <desk@example.invalid>, other@example.invalid\r\nSubject: {folder}-{uid}\r\nMessage-ID: <{folder}-{uid}@example.invalid>\r\n\r\nBody {folder} {uid}\r\n");
                            response += &format!(
                                "* {uid} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n{body})\r\n",
                                body.len()
                            );
                        }
                    } else {
                        for uid in 1..=count(&folder) {
                            response += &format!("* {uid} FETCH (UID {uid} FLAGS ())\r\n");
                        }
                    }
                } else if command.starts_with("LOGOUT") {
                    response += "* BYE logging out\r\n";
                } else {
                    assert!(command.starts_with("LOGIN"), "unexpected command {command}");
                }
                response += &format!("{tag} OK complete\r\n");
                tx.write_all(response.as_bytes()).await.unwrap();
                if command.starts_with("LOGOUT") {
                    break;
                }
            }
        });
        let client = async_imap::Client::new(Box::new(client) as BoxedStream);
        let session = client
            .login("self", "fixture")
            .await
            .map_err(|(e, _)| e)
            .unwrap();
        let db = Database::open_in_memory().unwrap();
        db.seed_demo_if_empty().unwrap();
        let a = db.list_accounts().unwrap().remove(0);
        let count = sync_session(session, &db, &a.id, "self@example.invalid", Path::new("."), false, || async { Err("unexpected reconnect".into()) }, |_| {})
            .await
            .unwrap();
        assert_eq!(count, 45);
        for folder in ["INBOX", "Sent", "Folder13"] {
            let local = db
                .list_folders(Some(&a.id))
                .unwrap()
                .into_iter()
                .find(|f| f.remote_name == folder)
                .unwrap();
            let id = format!("{}:imap:7:1", local.id);
            let msg = db.get_message_for_security(&id).unwrap().unwrap();
            assert_eq!(msg.subject, format!("{folder}-1"));
            let reply_to = msg.reply_to.unwrap();
            assert_eq!(reply_to[0].email, "desk@example.invalid");
            assert_eq!(reply_to[1].email, "other@example.invalid");
            assert!(msg.text_body.contains(&format!("Body {folder} 1")));
        }
        server.await.unwrap();
    }

    #[tokio::test]
    async fn a_missing_body_keeps_other_folders_usable_and_is_retried_without_duplicate_rows() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let db = Database::open_in_memory().unwrap();
        let account = crate::perf_tests::add_account(&db, "loopback");
        for first_round in [true, false] {
            let (client, server) = tokio::io::duplex(64 * 1024);
            let task = tokio::spawn(async move {
                let (read, mut write) = tokio::io::split(server);
                let mut lines = BufReader::new(read).lines();
                let mut inbox = false;
                while let Some(line) = lines.next_line().await.unwrap() {
                    let (tag, command) = line.split_once(' ').unwrap();
                    let mut reply = String::new();
                    if command.starts_with("LIST ") {
                        reply += "* LIST () \"/\" \"INBOX\"\r\n* LIST (\\All) \"/\" \"All Mail\"\r\n";
                    } else if command.starts_with("EXAMINE ") {
                        inbox = command.contains("INBOX");
                        let count = if inbox { 2 } else { 1 };
                        reply += &format!("* {count} EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT 3] next\r\n");
                    } else if command.contains("(UID FLAGS X-GM-MSGID)") {
                        reply += "* 1 FETCH (UID 1 FLAGS () X-GM-MSGID 253)\r\n";
                        if inbox { reply += "* 2 FETCH (UID 2 FLAGS () X-GM-MSGID 254)\r\n"; }
                    } else if command.contains("BODY.PEEK[]") {
                        assert!(inbox, "Gmail reuses the inbox body for the All Mail copy");
                        for uid in command.split_whitespace().nth(2).unwrap().split(',') {
                            if first_round && inbox && uid == "2" {
                                reply += "* 2 FETCH (UID 2 FLAGS () BODY[] NIL)\r\n";
                                continue;
                            }
                            let body = format!("From: a@example.invalid\r\nSubject: mail {uid}\r\nMessage-ID: <loopback-{uid}@example.invalid>\r\n\r\nBody {uid}\r\n");
                            reply += &format!("* {uid} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n{body})\r\n", body.len());
                        }
                    } else if command.starts_with("LOGOUT") {
                        reply += "* BYE logging out\r\n";
                    } else {
                        assert!(command.starts_with("LOGIN"), "{command}");
                    }
                    reply += &format!("{tag} OK complete\r\n");
                    write.write_all(reply.as_bytes()).await.unwrap();
                    if command.starts_with("LOGOUT") { break; }
                }
            });
            let session = async_imap::Client::new(Box::new(client) as BoxedStream)
                .login("example", "synthetic").await.map_err(|(error, _)| error).unwrap();
            let mut updates = Vec::new();
            let dir = crate::perf_tests::scratch();
            let tracked = db.track_sync_changes(&account).track_inbox_notifications(&account, None);
            let result = sync_session(
                session, &tracked, &account, "reader@example.invalid", &dir, true,
                || async { Err("unexpected reconnect".into()) }, |progress| updates.push(progress),
            ).await;
            assert_eq!(db.get_sync_cursor(&account, "inbox_notification_round").unwrap().as_deref() == Some("initial"), first_round);
            assert_eq!(tracked.take_new_inbox_count(), 0);
            if first_round {
                assert!(result.unwrap_err().contains("1 封邮件待读取"));
                assert!(updates.iter().any(|v| v.completed == 0 && v.total == 2));
                assert!(updates.iter().any(|v| v.completed == 1 && v.total == 2));
                assert!(updates.iter().any(|v| v.completed == 1 && v.total == 1));
            } else {
                assert_eq!(result.unwrap(), 1);
                assert!(updates.iter().any(|v| v.completed == 2 && v.total == 2));
            }
            let rows = db.list_threads(Some(&account), "inbox", None, false, false, 10, None).unwrap();
            assert_eq!(rows.len(), if first_round { 1 } else { 2 });
            let first = rows.iter().find(|row| row.subject == "mail 1").unwrap();
            assert_eq!(first.message_count, 1);
            assert_eq!(db.get_thread_detail(&first.id).unwrap().unwrap().messages.len(), 1);
            let folders = db.list_folders(Some(&account)).unwrap();
            let inbox = folders.iter().find(|folder| folder.remote_name == "INBOX").unwrap();
            let archive = folders.iter().find(|folder| folder.remote_name == "All Mail").unwrap();
            assert_eq!(db.imap_gmail_ids(&inbox.id, 7).unwrap().get(&1).unwrap(), "gmail-imap:253");
            assert_eq!(db.imap_gmail_ids(&archive.id, 7).unwrap().get(&1).unwrap(), "gmail-imap:253");
            let archive_mail = db.get_message_for_security(&format!("{}:imap:7:1", archive.id)).unwrap().unwrap();
            assert!(archive_mail.text_body.contains("Body 1"));
            task.await.unwrap();
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[tokio::test]
    async fn unchanged_folders_skip_the_flag_listing_until_the_server_reports_a_change() {
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listings = Arc::new(AtomicUsize::new(0));
        let changes = Arc::new(AtomicUsize::new(0));
        let modseq = Arc::new(AtomicU64::new(5));
        let db = Database::open_in_memory().unwrap();
        db.seed_demo_if_empty().unwrap();
        let a = db.list_accounts().unwrap().remove(0);
        let mut synced = Vec::new();
        for round in 0..5 {
            if round >= 2 {
                modseq.store(4 + round, Ordering::SeqCst);
            }
            let (client, server) = tokio::io::duplex(64 * 1024);
            let (listings, changes, modseq) = (listings.clone(), changes.clone(), modseq.clone());
            let task = tokio::spawn(async move {
                let (rx, mut tx) = tokio::io::split(server);
                let mut rx = BufReader::new(rx);
                loop {
                    let mut line = String::new();
                    if rx.read_line(&mut line).await.unwrap() == 0 {
                        break;
                    }
                    let (tag, command) = line.trim().split_once(' ').unwrap();
                    let mut response = String::new();
                    if command.starts_with("LIST ") {
                        response += "* LIST () \"/\" \"INBOX\"\r\n";
                    } else if command.starts_with("EXAMINE ") {
                        response += &format!(
                            "* 2 EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT {}] next\r\n* OK [HIGHESTMODSEQ {}] modseq\r\n",
                            if round >= 2 { 4 } else { 3 }, modseq.load(Ordering::SeqCst)
                        );
                    } else if command == "UID SEARCH ALL" {
                        response += "* SEARCH 1 3\r\n";
                    } else if command.starts_with("UID FETCH") {
                        if command.contains("BODY.PEEK") {
                            for uid in command.split_whitespace().nth(2).unwrap().split(',') {
                                let body = format!("From: a <a@example.invalid>\r\nSubject: s{uid}\r\nMessage-ID: <{uid}@example.invalid>\r\n\r\nBody {uid}\r\n");
                                response += &format!(
                                    "* {uid} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n{body})\r\n",
                                    body.len()
                                );
                            }
                        } else if command.contains("CHANGEDSINCE") {
                            changes.fetch_add(1, Ordering::SeqCst);
                            if round == 2 {
                                assert!(command.ends_with("(CHANGEDSINCE 5)"), "{command}");
                                response += "* 1 FETCH (UID 1 FLAGS (\\Seen \\Answered))\r\n* 2 FETCH (UID 3 FLAGS ())\r\n";
                            } else {
                                tx.write_all(format!("{tag} BAD extension refused\r\n").as_bytes()).await.unwrap();
                                continue;
                            }
                        } else {
                            listings.fetch_add(1, Ordering::SeqCst);
                            if round == 4 {
                                tx.write_all(format!("* 1 FETCH (UID 1 FLAGS ())\r\n{tag} NO incomplete\r\n").as_bytes()).await.unwrap();
                                continue;
                            }
                            response += if round == 3 {
                                "* 1 FETCH (UID 1 FLAGS (\\Seen \\Flagged \\Answered))\r\n* 2 FETCH (UID 3 FLAGS ())\r\n"
                            } else {
                                "* 1 FETCH (UID 1 FLAGS ())\r\n* 2 FETCH (UID 2 FLAGS ())\r\n"
                            };
                        }
                    } else if command.starts_with("LOGOUT") {
                        response += "* BYE logging out\r\n";
                    }
                    response += &format!("{tag} OK complete\r\n");
                    tx.write_all(response.as_bytes()).await.unwrap();
                    if command.starts_with("LOGOUT") {
                        break;
                    }
                }
            });
            let session = async_imap::Client::new(Box::new(client) as BoxedStream)
                .login("self", "fixture")
                .await
                .map_err(|(e, _)| e)
                .unwrap();
            let result = sync_session(session, &db, &a.id, "self@example.invalid", Path::new("."), false,
                || async { Err("unexpected reconnect".into()) }, |_| {}).await;
            if round == 4 { assert!(result.is_err()); } else { synced.push(result.unwrap()); }
            task.await.unwrap();
        }
        assert_eq!(synced, [2, 0, 1, 0]);
        assert_eq!(listings.load(Ordering::SeqCst), 3);
        assert_eq!(changes.load(Ordering::SeqCst), 3);
        let inbox = db
            .list_folders(Some(&a.id))
            .unwrap()
            .into_iter()
            .find(|f| f.remote_name == "INBOX")
            .unwrap();
        let flags = db.imap_flags(&inbox.id, 7).unwrap();
        assert!(!flags[&1].0, "message 1 was read on the server");
        assert!(flags[&1].1, "the completed fallback set the star");
        let answered = db.get_message_for_security(&format!("{}:imap:7:1", inbox.id)).unwrap().unwrap();
        assert_eq!(serde_json::to_value(answered).unwrap()["isAnswered"], true);
        assert!(!flags.contains_key(&2) && flags.contains_key(&3));
        assert!(flags[&3].0, "the new message is unread");
    }

    /// One sync of an Inbox holding UIDs 1 and 2 (subjects `s1`, `s2`) with these server flags,
    /// without CONDSTORE, so every sync lists all flags. `during` runs when the sync opens the
    /// Inbox: after the changes waiting for the server were sent, before the flags are read.
    async fn sync_two_messages(
        db: &Database,
        account: &str,
        flags: [&'static str; 2],
        during: impl FnOnce() + Send + 'static,
    ) -> usize {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (client, server) = tokio::io::duplex(64 * 1024);
        let task = tokio::spawn(async move {
            let mut during = Some(during);
            let (rx, mut tx) = tokio::io::split(server);
            let mut rx = BufReader::new(rx);
            loop {
                let mut line = String::new();
                if rx.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let (tag, command) = line.trim().split_once(' ').unwrap();
                let mut response = String::new();
                if command.starts_with("LIST ") {
                    response += "* LIST () \"/\" \"INBOX\"\r\n";
                } else if command.starts_with("EXAMINE ") {
                    if let Some(during) = during.take() {
                        during();
                    }
                    response += "* 2 EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT 3] next\r\n";
                } else if command.starts_with("UID FETCH") && command.contains("BODY.PEEK") {
                    for uid in command.split_whitespace().nth(2).unwrap().split(',') {
                        let body = format!("From: a <a@example.invalid>\r\nSubject: s{uid}\r\nMessage-ID: <queued-{uid}@example.invalid>\r\n\r\nBody {uid}\r\n");
                        let flags = flags[uid.parse::<usize>().unwrap() - 1];
                        response += &format!("* {uid} FETCH (UID {uid} FLAGS ({flags}) BODY[] {{{}}}\r\n{body})\r\n", body.len());
                    }
                } else if command.starts_with("UID FETCH") {
                    response += &format!("* 1 FETCH (UID 1 FLAGS ({}))\r\n* 2 FETCH (UID 2 FLAGS ({}))\r\n", flags[0], flags[1]);
                } else if command.starts_with("LOGOUT") {
                    response += "* BYE logging out\r\n";
                }
                response += &format!("{tag} OK complete\r\n");
                tx.write_all(response.as_bytes()).await.unwrap();
                if command.starts_with("LOGOUT") {
                    break;
                }
            }
        });
        let session = async_imap::Client::new(Box::new(client) as BoxedStream)
            .login("self", "fixture")
            .await
            .map_err(|(e, _)| e)
            .unwrap();
        let stored = sync_session(session, db, account, "self@example.invalid", Path::new("."), false,
            || async { Err("unexpected reconnect".into()) }, |_| {}).await.unwrap();
        task.await.unwrap();
        stored
    }

    #[tokio::test]
    async fn a_full_pull_settles_only_confirmed_returns_during_backoff() {
        for case in ["missing", "wrong message", "still in junk", "partial", "returned", "legacy", "unarchive", "review"] {
            let db = Database::open_in_memory().unwrap();
            let account = crate::perf_tests::add_account(&db, "retry-spam");
            sync_two_messages(&db, &account, ["", ""], || {}).await;
            let thread = db.list_threads(Some(&account), "inbox", None, false, false, 50, None)
                .unwrap().into_iter().find(|t| t.subject == "s1").unwrap().id;
            let act = |action: &str| db.mutate_threads(&crate::models::ThreadMutationRequest {
                thread_ids: vec![thread.clone()], action: action.into(), target_folder_id: None, snooze_until: None,
            }).unwrap().remove(0);
            let archive = matches!(case, "unarchive" | "review");
            db.complete_pending_op(&act(if archive { "archive" } else { "spam" }).op_id).unwrap();
            let op = act(if archive { "unarchive" } else { "notSpam" });
            if case == "unarchive" {
                act("star");
            }
            if case == "review" {
                db.mark_op_for_review(&op.op_id, super::ARCHIVED_NOT_FOUND).unwrap();
            } else {
                let reason = if case == "legacy" { super::SPAM_NOT_FOUND } else { super::MOVED_UID_PENDING };
                db.fail_pending_op(&op.op_id, reason).unwrap();
            }
            assert!(db.list_due_pending_ops(&account).unwrap().is_empty());

            // The original UID 1 is gone. A matching new UID must be in the
            // Inbox, with no copy left in Junk, before we retire the retry.
            let (session, server) = folder_session(move |command| match command {
                "LIST \"\" *" if archive => ("* LIST () \"/\" \"INBOX\"\r\n* LIST (\\Archive) \"/\" \"Archive\"\r\n".into(), "OK"),
                "LIST \"\" *" => ("* LIST () \"/\" \"INBOX\"\r\n* LIST (\\Junk) \"/\" \"Junk\"\r\n".into(), "OK"),
                cmd if cmd.starts_with("EXAMINE ") => {
                    let junk = cmd.contains("Junk") || cmd.contains("Archive");
                    if junk && case == "partial" { return (String::new(), "NO"); }
                    let exists = if junk { case == "still in junk" } else { case != "missing" };
                    (format!("* {} EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT 4] next\r\n", usize::from(exists)), "OK")
                }
                cmd if cmd.starts_with("UID FETCH") && cmd.contains("BODY.PEEK") => {
                    let id = if case == "wrong message" { "different" } else { "queued-1" };
                    let body = format!("From: a <a@example.invalid>\r\nSubject: s1\r\nMessage-ID: <{id}@example.invalid>\r\n\r\nBody 1\r\n");
                    (format!("* 1 FETCH (UID 3 FLAGS () BODY[] {{{}}}\r\n{body})\r\n", body.len()), "OK")
                }
                cmd if cmd.starts_with("UID FETCH") => ("* 1 FETCH (UID 3 FLAGS ())\r\n".into(), "OK"),
                "LOGOUT" => ("* BYE done\r\n".into(), "OK"),
                _ => panic!("unexpected command {command}"),
            }).await;
            let pulled = sync_session(session, &db, &account, "self@example.invalid", Path::new("."), false,
                || async { Err("unexpected reconnect".into()) }, |_| {}).await;
            server.await.unwrap();
            assert_eq!(pulled.is_ok(), case != "partial", "{case}: {pulled:?}");
            let returned = matches!(case, "returned" | "legacy" | "unarchive" | "review");
            if case == "unarchive" {
                let due = db.list_due_pending_ops(&account).unwrap();
                assert_eq!(due.len(), 1);
                let star: super::MutationOpPayload = serde_json::from_str(&due[0].payload_json).unwrap();
                assert_eq!(star.action, "star");
                assert_eq!(star.remote_uids, [("INBOX".to_owned(), 3)]);
            }
            assert_eq!(db.sync_pending_count(&account).unwrap(), i64::from(!returned || case == "unarchive"), "{case}");
            if returned {
                assert_eq!(db.get_thread_detail(&thread).unwrap().unwrap().messages.len(), 1, "{case}");
            }
        }
    }

    #[tokio::test]
    async fn a_sync_keeps_read_and_star_changes_that_still_wait_to_be_sent() {
        use crate::models::{Account, AuthMethod, ProviderKind, ThreadMutationRequest};
        let db = Database::open_in_memory().unwrap();
        let a = Account {
            id: "queued-flags".into(),
            email: "self@example.invalid".into(),
            display_name: "self".into(),
            capabilities: crate::providers::presets::capabilities_for(&ProviderKind::CustomImap),
            provider: ProviderKind::CustomImap,
            auth_method: AuthMethod::Password,
            color: "#0090FF".into(),
            signature: String::new(),
            server_config: ServerConfig::default(),
            needs_reauth: false,
            last_synced_at: None,
            unread_count: 0,
            created_at: 1,
        };
        db.insert_account(&a).unwrap();
        db.ensure_default_folders(&a.id).unwrap();
        assert_eq!(sync_two_messages(&db, &a.id, ["", ""], || {}).await, 2);
        let threads = db.list_threads(Some(&a.id), "inbox", None, false, false, 50, None).unwrap();
        let thread = |subject: &str| threads.iter().find(|t| t.subject == subject).unwrap().id.clone();
        let (first, second) = (thread("s1"), thread("s2"));
        // (unread, starred) of a conversation.
        let state = |thread: &str| {
            let summary = db.get_thread_detail(thread).unwrap().unwrap().summary;
            (summary.is_unread, summary.is_starred)
        };
        let act = |db: &Database, thread: &str, action: &str| {
            db.mutate_threads(&ThreadMutationRequest {
                thread_ids: vec![thread.into()],
                action: action.into(),
                target_folder_id: None,
                snooze_until: None,
            })
            .unwrap()
            .remove(0)
        };
        assert_eq!((state(&first), state(&second)), ((true, false), (true, false)));

        // Marked read while a sync is under way, after it sent what was queued: the server
        // still says unread, and the sync must not write that back over the change.
        let marked = std::sync::Arc::new(std::sync::Mutex::new(None));
        {
            let (db, first, marked) = (db.clone(), first.clone(), marked.clone());
            sync_two_messages(&db.clone(), &a.id, ["", ""], move || {
                *marked.lock().unwrap() = Some(act(&db, &first, "read"));
            })
            .await;
        }
        let op = marked.lock().unwrap().take().expect("marked read during the sync");
        assert_eq!(state(&first), (false, false), "the queued read survives the sync");
        assert_eq!(state(&second), (true, false), "the other message follows the server");
        assert_eq!(db.count_pending_ops(Some(&a.id)).unwrap(), 1);

        // A failed attempt is tried again, so the change still wins.
        db.fail_pending_op(&op.op_id, "connection reset").unwrap();
        sync_two_messages(&db, &a.id, ["", ""], || {}).await;
        assert_eq!(state(&first), (false, false), "a change that will be retried still wins");

        // Given up (held for review): the server's flags apply again.
        db.mark_op_for_review(&op.op_id, "refused").unwrap();
        sync_two_messages(&db, &a.id, ["", ""], || {}).await;
        assert_eq!(state(&first), (true, false), "a change held for review no longer wins");

        // Dismissed: likewise.
        let op = act(&db, &first, "read");
        db.mark_op_for_review(&op.op_id, "refused").unwrap();
        db.dismiss_review_op(&op.op_id).unwrap();
        sync_two_messages(&db, &a.id, ["", ""], || {}).await;
        assert_eq!(state(&first), (true, false), "a dismissed change no longer wins");

        // Sent: the server's flags apply, the new ones and later changes made elsewhere.
        let op = act(&db, &first, "read");
        db.complete_pending_op(&op.op_id).unwrap();
        sync_two_messages(&db, &a.id, ["\\Seen", ""], || {}).await;
        assert_eq!(state(&first), (false, false));
        sync_two_messages(&db, &a.id, ["", "\\Seen"], || {}).await;
        assert_eq!((state(&first), state(&second)), ((true, false), (false, false)), "nothing queued: the server's flags apply");

        // Only the flag a change sets, on the messages it names: a queued star keeps the star of
        // message 1, while its read mark and all of message 2 follow the server.
        let op = act(&db, &first, "star");
        assert_eq!(serde_json::from_str::<MutationOpPayload>(&op.payload_json).unwrap().remote_uids, [("INBOX".to_owned(), 1)]);
        sync_two_messages(&db, &a.id, ["\\Seen", "\\Flagged"], || {}).await;
        assert_eq!(state(&first), (false, true), "read on the server, the queued star kept");
        assert_eq!(state(&second), (true, true), "starred on the server");
        db.complete_pending_op(&op.op_id).unwrap();
        sync_two_messages(&db, &a.id, ["\\Seen", "\\Flagged"], || {}).await;
        assert_eq!(state(&first), (false, false), "sent, then unstarred elsewhere: the server's flag applies");
    }

    #[test]
    fn decodes_chinese_imap_modified_utf7_folders() {
        assert_eq!(decode_mutf7("&XfJT0ZAB-"), "已发送");
        assert_eq!(decode_mutf7("&XfJSIJZk-"), "已删除");
        assert_eq!(decode_mutf7("&g0l6P3ux-"), "草稿箱");
        assert_eq!(decode_mutf7("A&-B"), "A&B");
        assert_eq!(decode_mutf7("INBOX"), "INBOX");
    }

    #[tokio::test]
    async fn qq_system_folders_only_explains_the_pause_until_archive_is_visible() {
        let db = Database::open_in_memory().unwrap();
        let template = crate::perf_tests::add_account(&db, "template");
        let mut config = db.get_account(&template).unwrap().unwrap();
        let account = "qq-hidden".to_owned();
        config.id = account.clone();
        config.email = "qq-hidden@example.invalid".into();
        config.provider = crate::models::ProviderKind::Qq;
        db.insert_account(&config).unwrap();
        db.ensure_default_folders(&account).unwrap();
        sync_two_messages(&db, &account, ["", ""], || {}).await;
        let rows = db.list_threads(Some(&account), "inbox", None, false, false, 50, None).unwrap();
        let archive = |subject: &str| {
            let thread = rows.iter().find(|t| t.subject == subject).unwrap();
            db.mutate_threads(&crate::models::ThreadMutationRequest {
                thread_ids: vec![thread.id.clone()], action: "archive".into(), target_folder_id: None, snooze_until: None,
            }).unwrap().remove(0)
        };
        let op = archive("s1");
        db.fail_pending_op(&op.op_id, ARCHIVE_PENDING).unwrap();
        let detail = crate::mail::sync::problem_detail(&db, &account, None, 1);
        assert!(detail.0.contains("设置 → 账号与安全 → 安全设置"), "{detail:?}");
        assert!(detail.0.contains("收取选项"), "{detail:?}");
        db.mark_op_for_review(&op.op_id, ARCHIVE_UNCONFIRMED).unwrap();
        assert!(db.review_summary(&account).unwrap().unwrap().1.contains("我的文件夹"));
        assert!(db.sync_review_items().unwrap()[0].reason.contains("我的文件夹"));
        let unknown = archive("s2");
        db.mark_op_for_review(&unknown.op_id, MOVE_OUTCOME_UNKNOWN).unwrap();
        sync_two_messages(&db, &account, ["", ""], || {}).await;
        assert!(db.list_due_pending_ops(&account).unwrap().is_empty());

        let (session, server) = folder_session(|command| {
            let data = match command {
                "LIST \"\" *" => "* LIST () \"/\" INBOX\r\n* LIST () \"/\" Archive\r\n",
                "EXAMINE \"INBOX\"" => "* 2 EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT 3] next\r\n",
                "EXAMINE \"Archive\"" => "* 0 EXISTS\r\n* OK [UIDVALIDITY 9] epoch\r\n* OK [UIDNEXT 1] next\r\n",
                _ if command.starts_with("UID FETCH") => "* 1 FETCH (UID 1 FLAGS ())\r\n* 2 FETCH (UID 2 FLAGS ())\r\n",
                "LOGOUT" => "* BYE bye\r\n",
                _ => "",
            };
            (data.into(), "OK")
        }).await;
        sync_session(session, &db, &account, "self@example.invalid", Path::new("."), false,
            || async { Err("unexpected reconnect".into()) }, |_| {}).await.unwrap();
        server.await.unwrap();
        let review = db.sync_review_items().unwrap();
        assert_eq!(review[0].reason, ARCHIVE_UNCONFIRMED);
        assert!(review[0].retryable);
        assert!(!review[1].retryable);
        assert_eq!(db.retry_review_op(&op.op_id).unwrap(), Some((account.clone(), true)));
        let due = db.list_due_pending_ops(&account).unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].op_id, op.op_id);
        assert_eq!(db.sync_review_items().unwrap()[0].id, unknown.op_id);
    }

    #[tokio::test]
    async fn qq_multiple_archive_paths_do_not_create_or_move() {
        let db = Database::open_in_memory().unwrap();
        let account = crate::perf_tests::add_account(&db, "qq-ambiguous");
        let mut config = db.get_account(&account).unwrap().unwrap();
        config.server_config.imap_host = "imap.qq.com".into();
        db.insert_account(&config).unwrap();
        sync_two_messages(&db, &account, ["", ""], || {}).await;
        let thread = db.list_threads(Some(&account), "inbox", None, false, false, 50, None).unwrap().remove(0);
        let op = db.mutate_threads(&crate::models::ThreadMutationRequest {
            thread_ids: vec![thread.id], action: "archive".into(), target_folder_id: None, snooze_until: None,
        }).unwrap().remove(0);
        let (mut session, server) = folder_session(|command| match command {
            "LIST \"\" *" => ("* LIST () \"/\" INBOX\r\n* LIST () \"/\" \"My Folders/Archive\"\r\n* LIST () \"/\" \"Other Folders/Archive\"\r\n".into(), "OK"),
            _ => (String::new(), "NO"),
        }).await;
        let payload = serde_json::from_str(&op.payload_json).unwrap();
        let result = apply_imap_action(&mut session, &db, &account, &op.op_id, &payload, None,
            &mut ImapMoveContext::default(), &mut false).await;
        drop(session);
        let commands = server.await.unwrap();
        assert_eq!(commands, ["LIST \"\" *"]);
        assert_eq!(result.unwrap_err(), MOVE_TARGET_UNCLEAR);
    }

    #[tokio::test]
    async fn qq_archive_status_uses_only_the_accounts_listed_namespace() {
        let db = Database::open_in_memory().unwrap();
        for (id, root, separator) in [("first", "我的文件夹", "."), ("second", "其它文件夹", "/")] {
            let account = crate::perf_tests::add_account(&db, id);
            let mut config = db.get_account(&account).unwrap().unwrap();
            config.server_config.imap_host = "imap.qq.com".into();
            db.insert_account(&config).unwrap();
            let prefix = format!("{}{separator}", encode_mutf7(root));
            let expected = format!("{prefix}Archive");
            let target = expected.clone();
            let (mut session, server) = folder_session(move |command| match command {
                "LIST \"\" *" => (format!("* LIST () \"{separator}\" \"{prefix}Test\"\r\n* LIST () \"/\" Projects/Test\r\n"), "OK"),
                _ if command.starts_with("STATUS ") && command.contains(&target) =>
                    (format!("* STATUS \"{target}\" (UIDVALIDITY 9)\r\n"), "OK"),
                _ => (String::new(), "NO"),
            }).await;
            let folders = account_folders(&mut session, &db, &account).await.unwrap();
            drop(session);
            let commands = server.await.unwrap();
            assert!(!commands.iter().any(|command| command.contains("Projects/Archive")));
            let archives = folders.iter().filter(|f| f.role == "archive").map(|f| &f.remote_name).collect::<Vec<_>>();
            assert_eq!(archives, [&expected], "{commands:?}");
            assert_eq!(db.get_sync_cursor(&account, CREATED_ARCHIVE_SCOPE).unwrap(), Some(expected));
        }
    }

    #[tokio::test]
    async fn qq_draft_changed_in_place_refreshes_the_body_once() {
        let db = Database::open_in_memory().unwrap();
        let account = crate::perf_tests::add_account(&db, "qq-draft");
        let mut config = db.get_account(&account).unwrap().unwrap();
        config.server_config.imap_host = "imap.qq.com".into();
        db.insert_account(&config).unwrap();

        let pull = async |version: &'static str, fail_download: bool| {
            let (session, server) = folder_session(move |command| {
                let headers = format!("Message-ID: <{version}@example.invalid>\r\nSubject: Same subject\r\n\r\n");
                let data = match command {
                    "LIST \"\" *" => "* LIST (\\Drafts) \"/\" Drafts\r\n* LIST (\\Archive) \"/\" Archive\r\n".into(),
                    "EXAMINE \"Drafts\"" => "* 1 EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT 2] next\r\n* OK [HIGHESTMODSEQ 5] seq\r\n".into(),
                    "EXAMINE \"Archive\"" => "* 0 EXISTS\r\n* OK [UIDVALIDITY 8] epoch\r\n".into(),
                    _ if command.contains("BODY.PEEK[HEADER.FIELDS") => {
                        format!("* 1 FETCH (UID 1 BODY[HEADER.FIELDS (MESSAGE-ID SUBJECT DATE)] {{{}}}\r\n{headers})\r\n", headers.len())
                    }
                    _ if command.contains("BODY.PEEK[]") && fail_download => return (String::new(), "NO"),
                    _ if command.contains("BODY.PEEK[]") => {
                        let body = format!("{headers}Body {version}\r\n");
                        format!("* 1 FETCH (UID 1 FLAGS (\\Seen) BODY[] {{{}}}\r\n{body})\r\n", body.len())
                    }
                    "UID FETCH 1:* (UID FLAGS)" => "* 1 FETCH (UID 1 FLAGS (\\Seen))\r\n".into(),
                    "LOGOUT" => "* BYE bye\r\n".into(),
                    _ => return (String::new(), "NO"),
                };
                (data, "OK")
            }).await;
            let count = sync_session(session, &db, &account, "self@example.invalid", Path::new("."), false,
                || async { Err("unexpected reconnect".into()) }, |_| {}).await;
            let commands = server.await.unwrap();
            let bodies = commands.iter().filter(|c| c.contains("BODY.PEEK[]")).count();
            count.map(|n| (n, bodies))
        };
        let draft = || {
            let threads = db.list_threads(Some(&account), "drafts", None, false, false, 50, None).unwrap();
            assert_eq!(threads.len(), 1);
            let mut detail = db.get_thread_view(&threads[0].id, false).unwrap().unwrap();
            assert_eq!(detail.messages.len(), 1);
            detail.messages.remove(0)
        };
        assert_eq!(pull("original", false).await.unwrap(), (1, 1));
        let before = draft();
        let open_edit = db.draft_edit_info(&account, &before.id).unwrap().0;
        assert!(pull("edited", true).await.is_err());
        assert_eq!(draft().snippet, "Body original");
        assert_eq!(db.draft_edit_info(&account, &before.id).unwrap().0, open_edit);
        assert_eq!(pull("edited", false).await.unwrap(), (0, 1));
        let after = draft();
        assert_eq!(after.id, before.id);
        let version = after.body_version.unwrap();
        assert!(version > before.body_version.unwrap());
        let body = db.get_message_body(&after.id, version).unwrap().unwrap();
        assert_eq!(body.text_body.trim(), "Body edited");
        assert_eq!(after.snippet, "Body edited");
        assert_ne!(db.draft_edit_info(&account, &after.id).unwrap().0, open_edit);
        assert_eq!(pull("edited", false).await.unwrap(), (0, 0));
    }

    #[tokio::test]
    async fn qq_archive_missing_from_list_is_read_and_written_through_one_confirmed_path() {
        let db = Database::open_in_memory().unwrap();
        let account = crate::perf_tests::add_account(&db, "qq-status");
        let mut config = db.get_account(&account).unwrap().unwrap();
        config.server_config.imap_host = "imap.qq.com".into();
        db.insert_account(&config).unwrap();
        sync_two_messages(&db, &account, ["", ""], || {}).await;
        let thread = db.list_threads(Some(&account), "inbox", None, false, false, 50, None)
            .unwrap().into_iter().find(|t| t.subject == "s1").unwrap().id;
        let op = db.mutate_threads(&crate::models::ThreadMutationRequest {
            thread_ids: vec![thread], action: "archive".into(), target_folder_id: None, snooze_until: None,
        }).unwrap().remove(0);
        let path = "&UXZO1mWHTvZZOQ-/Archive";
        let mut archive = false;
        let (mut session, server) = folder_session(move |command| {
            let data = match command {
                "LIST \"\" *" => "* LIST () \"/\" INBOX\r\n* LIST () \"/\" \"&UXZO1mWHTvZZOQ-/Test\"\r\n".into(),
                "CAPABILITY" => "* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n".into(),
                _ if command.starts_with("STATUS ") && command.contains(path) =>
                    format!("* STATUS \"{path}\" (UIDVALIDITY 9)\r\n"),
                _ if command.starts_with("STATUS ") || command.starts_with("CREATE ") => return (String::new(), "NO"),
                _ if command.starts_with("SELECT ") => "* 2 EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n".into(),
                _ if command.starts_with("EXAMINE ") => {
                    archive = command.contains(path);
                    let (count, epoch) = if archive { (2, 9) } else if command.contains("INBOX") { (1, 7) } else { (0, 8) };
                    format!("* {count} EXISTS\r\n* OK [UIDVALIDITY {epoch}] epoch\r\n* OK [UIDNEXT 4] next\r\n")
                }
                _ if command.contains("BODY.PEEK") => {
                    let mut rows = String::new();
                    for uid in command.split_whitespace().nth(2).unwrap().split(',') {
                        let body = format!("From: a <a@example.invalid>\r\nSubject: s{uid}\r\nMessage-ID: <queued-{uid}@example.invalid>\r\n\r\nBody {uid}\r\n");
                        rows += &format!("* {uid} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n{body})\r\n", body.len());
                    }
                    rows
                }
                _ if command.starts_with("UID FETCH") && archive => "* 1 FETCH (UID 1 FLAGS ())\r\n* 2 FETCH (UID 3 FLAGS ())\r\n".into(),
                _ if command.starts_with("UID FETCH") => "* 1 FETCH (UID 2 FLAGS ())\r\n".into(),
                "LOGOUT" => "* BYE bye\r\n".into(),
                _ => String::new(),
            };
            (data, "OK")
        }).await;
        let payload = serde_json::from_str(&op.payload_json).unwrap();
        apply_imap_action(&mut session, &db, &account, &op.op_id, &payload, None,
            &mut ImapMoveContext::default(), &mut false).await.unwrap();
        db.complete_pending_op(&op.op_id).unwrap();
        sync_session(session, &db, &account, "self@example.invalid", Path::new("."), false,
            || async { Err("unexpected reconnect".into()) }, |_| {}).await.unwrap();
        let commands = server.await.unwrap();
        assert!(!commands.iter().any(|c| c.starts_with("CREATE ")));
        assert!(commands.contains(&format!("UID MOVE 1 \"{path}\"")));
        assert!(commands.contains(&format!("EXAMINE \"{path}\"")));
        let rows = db.list_threads(Some(&account), "archive", None, false, false, 50, None).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|t| t.subject == "s3"));
        assert!(rows.iter().any(|t| t.subject == "s1"));
    }

    #[tokio::test]
    async fn custom_imap_folder_keeps_replies_when_the_latest_message_is_in_inbox() {
        let db = Database::open_in_memory().unwrap();
        db.seed_demo_if_empty().unwrap();
        let account = db.list_accounts().unwrap().remove(0);
        let mut inbox = false;
        let mut count = 0;
        let (session, server) = folder_session(move |command| {
            let mut response = String::new();
            if command.starts_with("LIST ") {
                response += "* LIST () \"/\" \"INBOX\"\r\n* LIST () \"/\" \"测试\"\r\n";
            } else if let Some(name) = command.strip_prefix("EXAMINE ") {
                inbox = name.trim_matches('"') == "INBOX";
                count = if inbox { 1 } else { 4 };
                response += &format!("* {count} EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT {}] next\r\n", count + 1);
            } else if command.starts_with("UID FETCH") && command.contains("BODY.PEEK") {
                for uid in command.split_whitespace().nth(2).unwrap().split(',') {
                    let uid: u32 = uid.parse().unwrap();
                    let id = if inbox { 5 } else { uid };
                    let refs = if id <= 2 || inbox { "References: <topic@example.invalid>\r\n" } else { "" };
                    let body = format!("From: Sender <sender@example.invalid>\r\nSubject: Test {id}\r\nDate: 0{id} Jan 2025 10:00:00 +0000\r\nMessage-ID: <test-{id}@example.invalid>\r\n{refs}\r\nBody {id}\r\n");
                    response += &format!("* {uid} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n{body})\r\n", body.len());
                }
            } else if command.starts_with("UID FETCH") {
                for uid in 1..=count {
                    response += &format!("* {uid} FETCH (UID {uid} FLAGS ())\r\n");
                }
            } else if command == "LOGOUT" {
                response += "* BYE done\r\n";
            }
            (response, "OK")
        }).await;
        let stored = sync_session(session, &db, &account.id, "self@example.invalid", Path::new("."), false,
            || async { Err("unexpected reconnect".into()) }, |_| {}).await.unwrap();
        server.await.unwrap();
        let folder = db.list_folders(Some(&account.id)).unwrap().into_iter()
            .find(|folder| folder.remote_name == "测试").unwrap();
        let rows = db.list_threads(Some(&account.id), "label", Some(&folder.id), false, false, 50, None).unwrap();
        assert_eq!(stored, 5);
        assert_eq!(db.imap_message_count(&folder.id, 7).unwrap(), 4);
        assert_eq!(rows.len(), 3);
        assert_eq!(folder.total_count, 3);
        let split = rows.iter().find(|thread| thread.in_inbox).unwrap();
        assert_eq!(split.message_count, 3);
    }

    #[test]
    fn builds_tls_connector_without_panicking() {
        tls::connector().expect("TLS connector with explicit ring CryptoProvider");
    }

    /// A one-folder IMAP server: UIDs 1 to 3 arrived in 2020, 4 to 6 yesterday. Each
    /// command it receives is added to `log`.
    async fn range_session(log: std::sync::Arc<std::sync::Mutex<Vec<String>>>) -> ImapSession {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let (client, server) = tokio::io::duplex(256 * 1024);
        let recent = (chrono::Utc::now() - chrono::Duration::days(1))
            .format("%d-%b-%Y %H:%M:%S +0000")
            .to_string();
        tokio::spawn(async move {
            let (rx, mut tx) = tokio::io::split(server);
            let mut rx = BufReader::new(rx);
            loop {
                let mut line = String::new();
                if rx.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let (tag, command) = line.trim().split_once(' ').unwrap();
                log.lock().unwrap().push(command.to_owned());
                let arrived = |uid: u32| if uid > 3 { recent.clone() } else { "01-Jan-2020 10:00:00 +0000".to_owned() };
                let mut response = String::new();
                if command.starts_with("LIST ") {
                    response += "* LIST () \"/\" \"INBOX\"\r\n";
                } else if command.starts_with("EXAMINE ") {
                    response += "* 6 EXISTS\r\n* OK [UIDVALIDITY 7] epoch\r\n* OK [UIDNEXT 7] next\r\n* OK [HIGHESTMODSEQ 9] modseq\r\n";
                } else if command.starts_with("UID FETCH") && command.contains("BODY.PEEK") {
                    for uid in command.split_whitespace().nth(2).unwrap().split(',') {
                        let uid: u32 = uid.parse().unwrap();
                        let body = format!("From: Sender <sender@example.invalid>\r\nTo: self@example.invalid\r\nSubject: Mail {uid}\r\nMessage-ID: <range-{uid}@example.invalid>\r\n\r\nBody {uid}\r\n");
                        response += &format!(
                            "* {uid} FETCH (UID {uid} FLAGS () INTERNALDATE \"{}\" BODY[] {{{}}}\r\n{body})\r\n",
                            arrived(uid),
                            body.len()
                        );
                    }
                } else if command.starts_with("UID FETCH") {
                    for uid in 1..=6 {
                        let date = if command.contains("INTERNALDATE") {
                            format!(" INTERNALDATE \"{}\"", arrived(uid))
                        } else {
                            String::new()
                        };
                        response += &format!("* {uid} FETCH (UID {uid} FLAGS (){date})\r\n");
                    }
                } else if command.starts_with("LOGOUT") {
                    response += "* BYE logging out\r\n";
                } else {
                    assert!(command.starts_with("LOGIN"), "unexpected command {command}");
                }
                response += &format!("{tag} OK complete\r\n");
                tx.write_all(response.as_bytes()).await.unwrap();
                if command.starts_with("LOGOUT") {
                    break;
                }
            }
        });
        async_imap::Client::new(Box::new(client) as BoxedStream)
            .login("self", "fixture")
            .await
            .map_err(|(e, _)| e)
            .unwrap()
    }

    #[tokio::test]
    async fn download_range_skips_older_mail_and_a_longer_range_fetches_it() {
        let db = Database::open_in_memory().unwrap();
        db.seed_demo_if_empty().unwrap();
        let a = db.list_accounts().unwrap().remove(0);
        let set_window = |days: Option<u32>| {
            let mut settings = db.get_settings().unwrap();
            settings.sync_window_days = days;
            db.save_settings(&settings).unwrap();
        };
        let sync = || async {
            let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let session = range_session(log.clone()).await;
            let stored = sync_session(session, &db, &a.id, "self@example.invalid", Path::new("."), false,
                || async { Err("unexpected reconnect".into()) }, |_| {})
                .await
                .unwrap();
            let log = log.lock().unwrap().clone();
            let bodies: Vec<String> = log.iter()
                .filter(|command| command.contains("BODY.PEEK"))
                .map(|command| command.split_whitespace().nth(2).unwrap().to_owned())
                .collect();
            let listings = log.iter().filter(|command| command.starts_with("UID FETCH 1:*")).count();
            (stored, bodies, listings, log)
        };

        set_window(Some(30));
        let (stored, bodies, listings, log) = sync().await;
        assert_eq!(stored, 3);
        assert_eq!(bodies, ["6,5,4"]);
        assert_eq!(listings, 1);
        assert!(log.iter().any(|command| command == "UID FETCH 1:* (UID FLAGS INTERNALDATE)"), "{log:?}");

        // Nothing changed on the server: the snapshot holds and nothing is listed again.
        let (stored, bodies, listings, _) = sync().await;
        assert_eq!((stored, bodies.len(), listings), (0, 0, 0));

        // All mail: the older three are fetched, and the next sync is quiet again.
        set_window(None);
        let (stored, bodies, _, _) = sync().await;
        assert_eq!(stored, 3);
        assert_eq!(bodies, ["3,2,1"]);
        let (stored, bodies, listings, _) = sync().await;
        assert_eq!((stored, bodies.len(), listings), (0, 0, 0));

        // A shorter range keeps what is already here.
        set_window(Some(30));
        let (stored, bodies, _, _) = sync().await;
        assert_eq!((stored, bodies.len()), (0, 0));
        let inbox = db.list_folders(Some(&a.id)).unwrap().into_iter().find(|f| f.remote_name == "INBOX").unwrap();
        assert_eq!(db.imap_flags(&inbox.id, 7).unwrap().len(), 6);
    }

    #[test]
    fn unescapes_only_valid_imap_quoted_sequences_and_detects_quoted_list_entries() {
        assert_eq!(unescape_imap_quoted("INBOX"), None);
        assert_eq!(unescape_imap_quoted(r"A\\ "), Some(r"A\ ".into()));
        assert_eq!(unescape_imap_quoted(r"A\\"), Some(r"A\".into()));
        assert_eq!(unescape_imap_quoted(r#"A\"B"#), Some(r#"A"B"#.into()));
        assert_eq!(unescape_imap_quoted(r#"A\\\"B"#), Some(r#"A\"B"#.into()));
        assert_eq!(unescape_imap_quoted(r"A\\\\"), Some(r"A\\".into()));
        assert_eq!(unescape_imap_quoted(r"\\"), Some(r"\".into()));
        assert_eq!(unescape_imap_quoted(r"A\"), None);
        assert_eq!(unescape_imap_quoted(r"A\B"), None);
        assert_eq!(unescape_imap_quoted(r#"A"B"#), None);
        assert_eq!(unescape_imap_quoted(r#"A\\"B"#), None);

        assert!(list_mailbox_is_quoted(b"* LIST () \"/\" \"A\\\\ \"\r\n"));
        assert!(list_mailbox_is_quoted(b"* LIST (\\HasNoChildren) \"\\\\\" \"Team\\\\Sub\"\r\n"));
        assert!(list_mailbox_is_quoted(b"* LIST () NIL \"A\\\"B\"\r\n"));
        assert!(list_mailbox_is_quoted(b"* LIST () \"\\\"\" \"A\\\\\"\r\n"));
        assert!(!list_mailbox_is_quoted(b"* LIST () \"/\" {3}\r\nA\\\\\r\n"));
        assert!(!list_mailbox_is_quoted(b"* LIST () \"/\" {4}\r\n\"A\\\"\"\r\n"));
        assert!(!list_mailbox_is_quoted(b"* LIST () \"/\" INBOX\r\n"));
        // Trailing bytes from a following buffered response must not affect the current line.
        assert!(!list_mailbox_is_quoted(
            b"* LIST () \"/\" {3}\r\nA\\\\\r\n* LIST () \"/\" \"Next\"\r\n"
        ));
    }
}
