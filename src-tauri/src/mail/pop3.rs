use crate::db::Database;
use crate::models::{Pop3Config, Pop3Security};
use crate::net_proxy::Via;
use mail_parser::MessageParser;
use rustls::pki_types::ServerName;
use std::{collections::HashMap, path::Path, sync::OnceLock, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::time::timeout;
use super::imap::BoxedStream;
use tokio_rustls::TlsConnector;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
const DATA_TIMEOUT: Duration = Duration::from_secs(180);
const MAX_METADATA_BYTES: usize = 24 * 1024 * 1024;
const MAX_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_MESSAGE_LINE: usize = 1024 * 1024;
const MAX_HEADER_BYTES: usize = 512 * 1024;
/// Mail that has not been downloaded is checked newest first; after this many messages in a
/// row from before the download range, everything older is taken to be outside it too.
const OLD_MAIL_IN_A_ROW: usize = 10;
/// Where the last check stopped: the range in days and the newest message found outside it.
const RANGE_STOP_SCOPE: &str = "pop3_range_stop";
const MISSING_UIDL: &str = "POP3 服务器未提供 UIDL，无法可靠地识别已收取邮件";
const LOGIN_REJECTED: &str = "POP3 登录被拒绝，请检查密码或邮箱授权码";
const SMTP_ON_POP3_PORT: &str = "这个端口提供的是 SMTP 发信服务，请填写 POP3 收信端口。";
const UNEXPECTED_220_GREETING: &str = "收信端口返回了 220 欢迎码，请核对 POP3 收信端口。";

pub(crate) fn login_rejected(error: &str) -> bool {
    error == LOGIN_REJECTED
}

fn response_status(line: &[u8]) -> Option<bool> {
    match line.split(|byte| byte.is_ascii_whitespace()).next() {
        Some(b"+OK") => Some(true),
        Some(b"-ERR") => Some(false),
        _ => None,
    }
}

fn greeting_error(line: &[u8]) -> &'static str {
    let banner = line
        .strip_prefix(b"220 ")
        .or_else(|| line.strip_prefix(b"220-"));
    if let Some(banner) = banner {
        // The first word is usually the host name. It does not establish the protocol.
        let claims_smtp = banner
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|word| !word.is_empty())
            .skip(1)
            .any(|word| word.eq_ignore_ascii_case(b"SMTP") || word.eq_ignore_ascii_case(b"ESMTP"));
        if claims_smtp {
            return SMTP_ON_POP3_PORT;
        }
        return UNEXPECTED_220_GREETING;
    }
    if line == b"220\r\n" {
        return UNEXPECTED_220_GREETING;
    }
    "POP3 服务器返回了无效状态"
}

struct Session<S> {
    io: BufReader<S>,
    line: Vec<u8>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Session<S> {
    fn new(stream: S) -> Self {
        Self {
            io: BufReader::new(stream),
            line: Vec::new(),
        }
    }

    async fn read_line(&mut self, limit: usize) -> Result<(), String> {
        self.line.clear();
        let received = (&mut self.io)
            .take((limit + 1) as u64)
            .read_until(b'\n', &mut self.line)
            .await
            .map_err(|e| format!("读取 POP3 服务器响应失败: {e}"))?;
        if received > limit {
            return Err("POP3 响应超过大小限制".into());
        }
        if !self.line.ends_with(b"\r\n") {
            return Err("POP3 服务器提前断开了连接".into());
        }
        Ok(())
    }

    async fn status(&mut self) -> Result<bool, String> {
        self.read_line(1024).await?;
        response_status(&self.line).ok_or_else(|| "POP3 服务器返回了无效状态".into())
    }

    async fn greet(&mut self) -> Result<(), String> {
        timeout(COMMAND_TIMEOUT, self.read_line(1024))
            .await
            .map_err(|_| "读取 POP3 欢迎信息超时")??;
        match response_status(&self.line) {
            Some(true) => Ok(()),
            Some(false) => Err("POP3 服务器暂未接受连接".into()),
            None => Err(greeting_error(&self.line).into()),
        }
    }

    async fn command(&mut self, command: &str) -> Result<bool, String> {
        self.line.clear();
        self.line.extend_from_slice(command.as_bytes());
        self.line.extend_from_slice(b"\r\n");
        timeout(COMMAND_TIMEOUT, async {
            let stream = self.io.get_mut();
            stream.write_all(&self.line).await?;
            stream.flush().await
        })
        .await
        .map_err(|_| "发送 POP3 请求超时")?
        .map_err(|e| format!("发送 POP3 请求失败: {e}"))?;
        timeout(COMMAND_TIMEOUT, self.status())
            .await
            .map_err(|_| "等待 POP3 服务器响应超时")?
    }

    async fn login(&mut self, email: &str, password: &str) -> Result<(), String> {
        if !self.command(&format!("USER {email}")).await?
            || !self.command(&format!("PASS {password}")).await?
        {
            // A busy maildrop or another server-side refusal need not mean the secret expired.
            let reply = String::from_utf8_lossy(&self.line).to_ascii_lowercase();
            let reason = reply.strip_prefix("-err ").unwrap_or("");
            let auth_error = if reason.starts_with('[') {
                reason.starts_with("[auth]")
            } else {
                [
                    "authentication failed",
                    "invalid login",
                    "invalid credentials",
                    "bad password",
                ]
                .iter()
                .any(|phrase| reason.contains(phrase))
            };
            return Err(if auth_error {
                LOGIN_REJECTED.into()
            } else {
                "POP3 服务器未接受登录，请核对账号或稍后重试".into()
            });
        }
        Ok(())
    }

    async fn multiline(
        &mut self,
        max_bytes: usize,
        line_limit: usize,
        mut consume: impl FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        timeout(DATA_TIMEOUT, async {
            let mut remaining = max_bytes;
            loop {
                // Allow room for the terminator and for an escaped leading dot.
                self.read_line(line_limit.min(remaining.saturating_add(3)))
                    .await?;
                if self.line == b".\r\n" {
                    return Ok(());
                }
                let line = if self.line.starts_with(b"..") {
                    &self.line[1..]
                } else {
                    &self.line
                };
                remaining = remaining
                    .checked_sub(line.len())
                    .ok_or("POP3 响应超过大小限制")?;
                consume(line)?;
            }
        })
        .await
        .map_err(|_| "读取 POP3 邮件数据超时")?
    }

    async fn entries<T>(
        &mut self,
        command: &str,
        rejected: &str,
        parse_value: impl Fn(&str) -> Option<T>,
    ) -> Result<HashMap<u32, T>, String> {
        if !self.command(command).await? {
            return Err(rejected.into());
        }
        let mut values = HashMap::new();
        self.multiline(MAX_METADATA_BYTES, 1024, |line| {
            let row = std::str::from_utf8(line).map_err(|_| "POP3 列表包含无效数据")?;
            let mut fields = row.split_ascii_whitespace();
            let number = fields
                .next()
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|number| *number != 0)
                .ok_or("POP3 列表中的邮件编号无效")?;
            let value = fields
                .next()
                .and_then(&parse_value)
                .ok_or("POP3 列表中的邮件信息无效")?;
            if fields.next().is_some() || values.insert(number, value).is_some() {
                return Err("POP3 列表包含无效或重复的邮件编号".into());
            }
            Ok(())
        })
        .await?;
        Ok(values)
    }

    /// The header of message `number` (`TOP number 0`), or `None` if the server refused.
    async fn header(&mut self, number: u32) -> Result<Option<Vec<u8>>, String> {
        if !self.command(&format!("TOP {number} 0")).await? {
            return Ok(None);
        }
        let mut header = Vec::new();
        self.multiline(MAX_HEADER_BYTES, MAX_MESSAGE_LINE, |line| {
            header.extend_from_slice(line);
            Ok(())
        })
        .await?;
        Ok(Some(header))
    }

    async fn retrieve(&mut self, number: u32, bytes: usize) -> Result<Option<Vec<u8>>, String> {
        if !self.command(&format!("RETR {number}")).await? {
            return Ok(None);
        }
        let mut mail = Vec::with_capacity(bytes);
        self.multiline(MAX_MESSAGE_BYTES, MAX_MESSAGE_LINE, |line| {
            mail.extend_from_slice(line);
            Ok(())
        })
        .await?;
        Ok(Some(mail))
    }
}

fn valid_uidl(uidl: &str) -> bool {
    (1..=70).contains(&uidl.len()) && uidl.bytes().all(|byte| byte.is_ascii_graphic())
}

async fn connect(
    via: Via,
    config: &Pop3Config,
    email: &str,
    password: &str,
    tls: &TlsConnector,
) -> Result<Session<BoxedStream>, String> {
    let host = config.host.trim();
    if host.is_empty() || config.port == 0 {
        return Err("请填写有效的 POP3 收信服务器和端口".into());
    }
    if [email, password].iter().any(|value| {
        value.is_empty() || value.bytes().any(|byte| matches!(byte, b'\r' | b'\n' | 0))
    }) {
        return Err("POP3 登录信息为空或含有无效字符".into());
    }

    let stream = match open_stream(via, config, host, tls, false).await {
        Ok(stream) => stream,
        Err(Opened::Incompatible(first)) => open_stream(via, config, host, tls, true)
            .await
            .map_err(|e| format!("{first}（系统 TLS 重试: {}）", e.message()))?,
        Err(Opened::Failed(message)) => return Err(message),
    };
    let mut session = Session::new(stream);
    if config.security == Pop3Security::Tls {
        session.greet().await?;
    }
    session.login(email, password).await?;
    Ok(session)
}

enum Opened {
    Failed(String),
    /// rustls could not agree on a cipher suite or version with the server.
    Incompatible(String),
}

impl Opened {
    fn message(self) -> String {
        match self {
            Opened::Failed(message) | Opened::Incompatible(message) => message,
        }
    }
}

async fn open_stream(
    via: Via,
    config: &Pop3Config,
    host: &str,
    tls: &TlsConnector,
    platform_tls: bool,
) -> Result<BoxedStream, Opened> {
    let mut tcp = timeout(COMMAND_TIMEOUT, crate::net_proxy::connect(via, host, config.port))
        .await
        .map_err(|_| Opened::Failed("连接 POP3 服务器超时".into()))?
        .map_err(|e| Opened::Failed(format!("无法连接 POP3 服务器: {e}")))?;

    if config.security == Pop3Security::StartTls {
        let mut plain = Session::new(tcp);
        plain.greet().await.map_err(Opened::Failed)?;
        if !plain.command("STLS").await.map_err(Opened::Failed)? {
            return Err(Opened::Failed(
                "POP3 服务器未接受 STLS 加密，请核对端口和加密方式".into(),
            ));
        }
        if !plain.io.buffer().is_empty() {
            return Err(Opened::Failed("POP3 服务器的 STLS 响应无效".into()));
        }
        tcp = plain.io.into_inner();
    }

    if platform_tls {
        let stream = timeout(COMMAND_TIMEOUT, super::tls::connect_platform(host, tcp))
            .await
            .map_err(|_| Opened::Failed("POP3 TLS 握手超时".into()))?
            .map_err(|e| Opened::Failed(format!("POP3 TLS 验证失败: {e}")))?;
        return Ok(Box::new(stream));
    }
    let server_name = ServerName::try_from(host.to_owned())
        .map_err(|_| Opened::Failed("POP3 主机名无效".into()))?;
    match timeout(COMMAND_TIMEOUT, tls.connect(server_name, tcp))
        .await
        .map_err(|_| Opened::Failed("POP3 TLS 握手超时".into()))?
    {
        Ok(stream) => Ok(Box::new(stream)),
        Err(e) => {
            let message = super::tls::connection_error("POP3", "TLS 验证失败", &e);
            if super::tls::needs_platform_tls(&e) {
                Err(Opened::Incompatible(message))
            } else {
                Err(Opened::Failed(message))
            }
        }
    }
}

fn tls_connector() -> Result<&'static TlsConnector, String> {
    static CONNECTOR: OnceLock<Result<TlsConnector, String>> = OnceLock::new();
    CONNECTOR
        .get_or_init(super::tls::connector)
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) async fn test_connection(
    via: Via,
    config: &Pop3Config,
    email: &str,
    password: &str,
) -> Result<(), String> {
    let mut session = connect(via, config, email, password, tls_connector()?).await?;
    check_uidl(&mut session).await?;
    let _ = session.command("QUIT").await;
    Ok(())
}

async fn check_uidl<S: AsyncRead + AsyncWrite + Unpin>(
    session: &mut Session<S>,
) -> Result<(), String> {
    if !session.command("STAT").await? {
        return Err("无法读取 POP3 邮箱状态".into());
    }
    let count = std::str::from_utf8(&session.line)
        .ok()
        .and_then(|status| status.split_ascii_whitespace().nth(1))
        .and_then(|value| value.parse::<u32>().ok())
        .ok_or("POP3 邮箱状态无效")?;

    if count == 0 {
        session.entries("UIDL", MISSING_UIDL, parse_uidl).await?;
    } else {
        if !session.command("UIDL 1").await? {
            return Err(MISSING_UIDL.into());
        }
        let mut fields = std::str::from_utf8(&session.line)
            .map_err(|_| "POP3 服务器返回了无效的 UIDL")?
            .split_ascii_whitespace()
            .skip(1);
        if fields.next().and_then(|number| number.parse::<u32>().ok()) != Some(1)
            || !fields.next().is_some_and(valid_uidl)
            || fields.next().is_some()
        {
            return Err("POP3 服务器返回了无效的 UIDL".into());
        }
    }
    Ok(())
}

fn parse_uidl(value: &str) -> Option<String> {
    valid_uidl(value).then(|| value.to_owned())
}

pub(crate) async fn sync_account(
    db: &Database,
    account_id: &str,
    config: &Pop3Config,
    email: &str,
    password: &str,
    attachments_dir: &Path,
) -> Result<usize, String> {
    let mut session = connect(crate::net_proxy::via(account_id), config, email, password, tls_connector()?).await?;
    let stored = sync_session(db, account_id, attachments_dir, &mut session).await?;
    db.finish_inbox_notifications(account_id);
    db.mark_account_synced(account_id)?;
    Ok(stored)
}

async fn sync_session<S: AsyncRead + AsyncWrite + Unpin>(
    db: &Database,
    account_id: &str,
    attachments_dir: &Path,
    session: &mut Session<S>,
) -> Result<usize, String> {
    let mut ids = session.entries("UIDL", MISSING_UIDL, parse_uidl).await?;
    db.filter_pop3_listing(account_id, &mut ids)?;
    let mut downloaded = std::collections::HashSet::new();
    if ids.is_empty() {
        let _ = session.command("QUIT").await;
        return Ok(0);
    }
    let sizes = session
        .entries("LIST", "无法读取 POP3 邮件大小", |value| {
            value.parse::<usize>().ok()
        })
        .await?;
    let mut ids: Vec<_> = ids.into_iter().collect();
    ids.sort_unstable_by_key(|(number, _)| *number);
    let parser = MessageParser::default();
    if let Some(window) = db.sync_window()? {
        let outside = outside_range(db, account_id, session, &parser, &ids, window).await?;
        ids.retain(|(number, _)| !outside.contains(number));
    }
    let folder_id = format!("{account_id}:inbox");
    let mut issue = None;
    let mut stored = 0;
    for (number, uidl) in ids {
        if downloaded.contains(&uidl) {
            continue;
        }
        let Some(&size) = sizes.get(&number) else {
            issue.get_or_insert("POP3 的 UIDL 和邮件大小列表不一致");
            continue;
        };
        if size > MAX_MESSAGE_BYTES {
            issue.get_or_insert("有 POP3 邮件超过 64 MiB 收信上限");
            continue;
        }
        let Some(bytes) = session.retrieve(number, size).await? else {
            issue.get_or_insert("POP3 服务器未能提供部分邮件");
            continue;
        };
        let Some(parsed) = parser.parse(&bytes) else {
            issue.get_or_insert("无法解析部分 POP3 邮件");
            continue;
        };
        let msg_id = format!("{account_id}:pop3:{}", super::files::cache_key(&uidl));
        let message = super::mime::incoming_message(
            &parsed,
            msg_id,
            account_id,
            &folder_id,
            attachments_dir,
            MAX_MESSAGE_BYTES,
            None,
        )?;
        stored += usize::from(db.store_pop3_message(&uidl, message)?);
        downloaded.insert(uidl);
    }
    let _ = session.command("QUIT").await;
    issue.map_or(Ok(stored), |detail| Err(detail.into()))
}

/// The numbers of messages, among `ids` (sorted by number, oldest first), that arrived
/// before the download range. POP3 cannot search by date, so headers are read newest
/// first until `OLD_MAIL_IN_A_ROW` messages in a row are older than the range. The newest
/// of those is remembered, so the next sync stops there without reading more headers.
async fn outside_range<S: AsyncRead + AsyncWrite + Unpin>(
    db: &Database,
    account_id: &str,
    session: &mut Session<S>,
    parser: &MessageParser,
    ids: &[(u32, String)],
    window: crate::db::SyncWindow,
) -> Result<std::collections::HashSet<u32>, String> {
    let days = window.days.to_string();
    let saved = db.get_sync_cursor(account_id, RANGE_STOP_SCOPE)?;
    let stop_at = saved
        .as_deref()
        .and_then(|saved| saved.split_once('|'))
        .filter(|(saved_days, _)| *saved_days == days)
        .map(|(_, uidl)| uidl.to_owned());
    let mut outside = std::collections::HashSet::new();
    let mut old_in_a_row = Vec::new();
    for (index, (number, uidl)) in ids.iter().enumerate().rev() {
        if stop_at.as_deref() == Some(uidl.as_str()) {
            outside.extend(ids[..=index].iter().map(|(number, _)| *number));
            return Ok(outside);
        }
        let Some(header) = session.header(*number).await? else {
            // Without TOP the arrival dates are unknown; download as before.
            tracing::warn!("POP3 server refused TOP; the download range is not applied");
            return Ok(Default::default());
        };
        let arrived = parser
            .parse_headers(&header)
            .and_then(|message| message.date().map(|date| date.to_timestamp() * 1000));
        if window.includes(arrived) {
            old_in_a_row.clear();
            continue;
        }
        outside.insert(*number);
        old_in_a_row.push(uidl);
        if old_in_a_row.len() >= OLD_MAIL_IN_A_ROW {
            outside.extend(ids[..index].iter().map(|(number, _)| *number));
            db.set_sync_cursor(account_id, RANGE_STOP_SCOPE, &format!("{days}|{}", old_in_a_row[0]))?;
            return Ok(outside);
        }
    }
    Ok(outside)
}

#[cfg(test)]
mod tests;
