use crate::models::{ComposeRequest, SendOutcome, SendResponse, ServerConfig};
use crate::net_proxy::Via;
use futures::future::select_ok;
use lettre::message::{header, Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, DEFAULT_MECHANISMS};
use lettre::transport::smtp::client::{AsyncSmtpConnection, AsyncTokioStream, TlsParameters};
use lettre::transport::smtp::commands::{Data, Mail, Rcpt};
use lettre::transport::smtp::extension::{ClientId, Extension, MailBodyParameter, MailParameter};
use lettre::transport::smtp::response::Severity;
use lettre::Message;
use rustls::pki_types::ServerName;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{lookup_host, TcpStream};
use tokio::time::{timeout, timeout_at, Instant};

const SMTP_CHECK_TIMEOUT: Duration = Duration::from_secs(12);

pub fn build_rfc5322_message(
    from_name: &str,
    from_email: &str,
    req: &ComposeRequest,
) -> Result<Message, String> {
    build_mime(from_name, from_email, req, false)
}

// Gmail needs Bcc in its API request; the private IMAP copy keeps it for the sender.
pub(crate) fn build_mime(
    from_name: &str,
    from_email: &str,
    req: &ComposeRequest,
    keep_bcc: bool,
) -> Result<Message, String> {
    build_mime_with_identity(from_name, from_email, req, keep_bcc, None)
}

pub(crate) fn build_mime_with_identity(
    from_name: &str,
    from_email: &str,
    req: &ComposeRequest,
    keep_bcc: bool,
    identity: Option<(&str, i64)>,
) -> Result<Message, String> {
    let from_mbox: Mailbox = match format!("{from_name} <{from_email}>").parse() {
        Ok(m) => m,
        Err(_) => from_email
            .parse()
            .map_err(|e| format!("发件人地址格式错误: {e}"))?,
    };

    // A draft may have no recipients. The envelope is only needed by lettre's
    // builder and never appears in the MIME uploaded to the draft folder.
    let draft = identity.is_some_and(|(id, _)| id.starts_with("<draft-"));
    let mut builder = Message::builder().subject(&req.subject);
    if draft {
        let envelope = lettre::address::Envelope::new(None, vec![from_mbox.email.clone()])
            .map_err(|err| err.to_string())?;
        builder = builder.envelope(envelope);
    }
    builder = builder.from(from_mbox);

    if keep_bcc {
        builder = builder.keep_bcc();
    }
    let add: [(_, fn(_, Mailbox) -> _); 3] = [
        (&req.to, lettre::message::MessageBuilder::to),
        (&req.cc, lettre::message::MessageBuilder::cc),
        (&req.bcc, lettre::message::MessageBuilder::bcc),
    ];
    for (people, add) in add {
        for addr in people {
            match addr.trim().parse::<Mailbox>() {
                Ok(mailbox) => builder = add(builder, mailbox),
                // Somebody is still typing it. The draft on this computer keeps it.
                Err(_) if draft => {}
                Err(_) => return Err(format!("收件地址格式错误: {addr}")),
            }
        }
    }
    if let Some(ref reply_to) = req.in_reply_to {
        if !reply_to.is_empty() {
            builder = builder.in_reply_to(reply_to.clone());
        }
    }
    if let Some(ref refs) = req.references {
        if !refs.is_empty() {
            builder = builder.references(refs.clone());
        }
    }

    // Reuse the random submission UUID in the outer MIME boundary. Some servers
    // regenerate Message-ID and strip custom headers when saving a Sent copy.
    let mut alternative = MultiPart::alternative();
    let mut mixed = MultiPart::mixed();
    if let Some(id) = identity.and_then(|(rfc_id, _)| crate::db::sent_copy_uuid(rfc_id)) {
        let boundary = format!("{BOUNDARY_PREFIX}{id}");
        if req.attachments.is_empty() {
            alternative = alternative.boundary(boundary);
        } else {
            mixed = mixed.boundary(boundary);
        }
    }
    let alt_part = alternative
        .singlepart(SinglePart::plain(req.text_body.clone()))
        .singlepart(SinglePart::html(req.html_body.clone()));

    let email_msg = if req.attachments.is_empty() {
        builder.multipart(alt_part)
    } else {
        let mut mixed = mixed.multipart(alt_part);
        for att in &req.attachments {
            let bytes = super::files::attachment_bytes(att)?;
            let ct = att
                .mime_type
                .parse()
                .map_err(|_| format!("附件类型无效: {}", att.filename))?;
            mixed = mixed.singlepart(Attachment::new(att.filename.clone()).body(bytes, ct));
        }
        builder.multipart(mixed)
    };

    let mut message = email_msg.map_err(|e| format!("构建邮件 MIME 失败: {e}"))?;
    if let Some((rfc_id, date)) = identity {
        identify_message(&mut message, rfc_id, date);
    }
    Ok(message)
}

pub(crate) async fn test_smtp_connection(
    via: Via,
    cfg: &ServerConfig,
    email: &str,
    password: &str,
) -> Result<String, String> {
    let connection = connect_and_authenticate_smtp(via, cfg, email, password, SMTP_CHECK_TIMEOUT).await?;
    Ok(finish_smtp_check(connection, cfg).await)
}

async fn connect_and_authenticate_smtp(
    via: Via,
    cfg: &ServerConfig,
    email: &str,
    password: &str,
    timeout: Duration,
) -> Result<AsyncSmtpConnection, String> {
    let host = &cfg.smtp_host;
    if host.trim().is_empty() {
        return Err("缺少 SMTP 主机地址".into());
    }
    let hello_name = ClientId::Domain("[127.0.0.1]".into());
    let tls = TlsParameters::new(host.clone()).map_err(|e| format!("创建 SMTP 连接失败: {e}"))?;
    let starttls = cfg.smtp_tls == "starttls" || cfg.smtp_port == 587;
    let mut connection = match crate::net_proxy::for_mail(via, host.trim()).map_err(proxy_error)? {
        Some(proxy) => tokio::time::timeout(timeout, connect_through(&proxy, cfg, !starttls, &hello_name))
            .await
            .map_err(|_| "SMTP 验证超时".to_string())??,
        None => AsyncSmtpConnection::connect_tokio1(
            (host.as_str(), cfg.smtp_port),
            Some(timeout),
            &hello_name,
            (!starttls).then(|| tls.clone()),
            None,
        )
        .await
        .map_err(smtp_verification_error)?,
    };
    if starttls {
        connection
            .starttls(tls, &hello_name)
            .await
            .map_err(smtp_verification_error)?;
    }
    authenticate_smtp(connection, cfg.login(email), password).await
}

fn proxy_error(error: String) -> String {
    format!("无法连接 SMTP 服务器: {error}")
}

/// The server's greeting and EHLO through a proxy, over TLS from the start if `tls`.
async fn connect_through(
    proxy: &crate::net_proxy::Endpoint,
    cfg: &ServerConfig,
    tls: bool,
    hello_name: &ClientId,
) -> Result<AsyncSmtpConnection, String> {
    let host = cfg.smtp_host.trim();
    let tcp = proxy.connect(host, cfg.smtp_port).await.map_err(proxy_error)?;
    let stream: Box<dyn AsyncTokioStream> = if tls {
        let name = ServerName::try_from(host.to_owned()).map_err(|_| format!("无效的 SMTP 主机名: {host}"))?;
        let stream = super::tls::connector()?
            .connect(name, tcp)
            .await
            .map_err(|e| super::tls::connection_error("SMTP", "TLS 握手失败", &e))?;
        Box::new(TlsThroughProxy(stream))
    } else {
        Box::new(tcp)
    };
    AsyncSmtpConnection::connect_with_transport(stream, hello_name).await.map_err(smtp_verification_error)
}

/// The mail code's own TLS as a transport lettre takes.
#[derive(Debug)]
struct TlsThroughProxy(tokio_rustls::client::TlsStream<TcpStream>);

impl AsyncTokioStream for TlsThroughProxy {
    fn peer_addr(&self) -> std::io::Result<std::net::SocketAddr> {
        self.0.get_ref().0.peer_addr()
    }
}

impl AsyncRead for TlsThroughProxy {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for TlsThroughProxy {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

async fn authenticate_smtp(
    mut connection: AsyncSmtpConnection,
    user: &str,
    password: &str,
) -> Result<AsyncSmtpConnection, String> {
    let credentials = Credentials::new(user.to_owned(), password.to_owned());
    let response = connection
        .auth(DEFAULT_MECHANISMS, &credentials)
        .await
        .map_err(smtp_verification_error)?;
    if !response.has_code(235) {
        return Err(format!("SMTP 验证失败: AUTH {}", response.code()));
    }
    Ok(connection)
}

async fn finish_smtp_check(mut connection: AsyncSmtpConnection, cfg: &ServerConfig) -> String {
    // AUTH already proved the credentials work. Closing the session is best effort.
    let _ = timeout(Duration::from_secs(1), connection.quit()).await;
    format!("SMTP {}:{} 握手与认证正常", cfg.smtp_host, cfg.smtp_port)
}

fn smtp_verification_error(error: lettre::transport::smtp::Error) -> String {
    super::tls::connection_error("SMTP", "验证失败", &error)
}

enum StartTlsCheckError {
    RetryWithImplicitTls(String),
    Other(String),
}

fn smtp_check_error(error: lettre::transport::smtp::Error) -> StartTlsCheckError {
    StartTlsCheckError::Other(smtp_verification_error(error))
}

fn smtp_pre_auth_error(error: lettre::transport::smtp::Error) -> StartTlsCheckError {
    // Lettre reports EOF during a reply this way. Leave malformed replies, explicit
    // rejections and TLS errors on their original paths.
    if error.is_response()
        && std::error::Error::source(&error).is_some_and(|source| source.to_string() == "incomplete response")
    {
        return StartTlsCheckError::RetryWithImplicitTls(error.to_string());
    }
    smtp_check_error(error)
}

async fn dial_smtp(host: &str, port: u16, dial_deadline: Instant) -> Result<TcpStream, StartTlsCheckError> {
    let addresses: Vec<_> = timeout_at(dial_deadline, lookup_host((host, port)))
        .await
        .map_err(|_| StartTlsCheckError::Other(format!("SMTP {host} DNS 查询超时")))?
        .map_err(|e| StartTlsCheckError::Other(format!("SMTP {host} DNS 查询失败: {e}")))?
        .collect();
    if addresses.is_empty() {
        return Err(StartTlsCheckError::Other(format!("SMTP {host} 未解析到地址")));
    }

    // Give reachable IPv4 and IPv6 addresses a chance within the same TCP deadline.
    let connects = addresses.into_iter().map(|address| Box::pin(TcpStream::connect(address)));
    let (stream, _) = timeout_at(dial_deadline, select_ok(connects))
        .await
        .map_err(|_| StartTlsCheckError::RetryWithImplicitTls("连接超时".into()))?
        .map_err(|e| StartTlsCheckError::RetryWithImplicitTls(e.to_string()))?;
    Ok(stream)
}

async fn check_smtp_starttls(
    via: Via,
    cfg: &ServerConfig,
    email: &str,
    password: &str,
) -> Result<String, StartTlsCheckError> {
    let host = &cfg.smtp_host;
    let endpoint = format!("{host}:{}", cfg.smtp_port);
    let dial_deadline = Instant::now() + SMTP_CHECK_TIMEOUT;
    let stream = match crate::net_proxy::for_mail(via, host.trim()).map_err(proxy_error).map_err(StartTlsCheckError::Other)? {
        Some(proxy) => proxy
            .connect(host.trim(), cfg.smtp_port)
            .await
            .map_err(|e| StartTlsCheckError::RetryWithImplicitTls(proxy_error(e)))?,
        None => dial_smtp(host, cfg.smtp_port, dial_deadline).await?,
    };
    let _ = stream.set_nodelay(true);

    let verification = async {
        let hello_name = ClientId::Domain("[127.0.0.1]".into());
        let mut connection = AsyncSmtpConnection::connect_with_transport(Box::new(stream), &hello_name)
            .await
            .map_err(smtp_pre_auth_error)?;
        let tls = TlsParameters::new(host.clone()).map_err(smtp_check_error)?;
        connection.starttls(tls, &hello_name).await.map_err(smtp_pre_auth_error)?;
        authenticate_smtp(connection, cfg.login(email), password)
            .await
            .map_err(StartTlsCheckError::Other)
    };
    let connection = timeout(SMTP_CHECK_TIMEOUT, verification)
        .await
        .map_err(|_| StartTlsCheckError::Other(format!("SMTP {endpoint} 验证超时")))??;
    Ok(finish_smtp_check(connection, cfg).await)
}

pub(crate) async fn test_gmail_smtp_connection(
    via: Via,
    cfg: &mut ServerConfig,
    email: &str,
    password: &str,
) -> Result<String, String> {
    if cfg.smtp_port != 587 || !cfg.smtp_host.eq_ignore_ascii_case("smtp.gmail.com") {
        return test_smtp_connection(via, cfg, email, password).await;
    }
    let primary_error = match check_smtp_starttls(via, cfg, email, password).await {
        Ok(message) => return Ok(message),
        Err(StartTlsCheckError::Other(error)) => return Err(error),
        Err(StartTlsCheckError::RetryWithImplicitTls(error)) => error,
    };
    let fallback = ServerConfig {
        smtp_port: 465,
        smtp_tls: "tls".into(),
        ..cfg.clone()
    };
    let result = timeout(
        SMTP_CHECK_TIMEOUT,
        connect_and_authenticate_smtp(via, &fallback, email, password, SMTP_CHECK_TIMEOUT),
    )
    .await
    .unwrap_or_else(|_| Err("SMTP 验证超时".into()));
    let host = &cfg.smtp_host;
    let connection = result.map_err(|error| {
        format!("SMTP {host}:587 验证失败（{primary_error}），{host}:465 验证失败（{error}）")
    })?;
    let message = finish_smtp_check(connection, &fallback).await;
    *cfg = fallback;
    Ok(message)
}

pub(crate) const SUBMISSION_HEADER: &str = "X-WaftMail-Submission-ID";
pub(crate) const BOUNDARY_PREFIX: &str = "waftmail-";

pub(crate) fn identify_message(message: &mut Message, rfc_id: &str, timestamp_ms: i64) {
    let headers = message.headers_mut();
    headers.set(header::MessageId::from(rfc_id.to_owned()));
    // Some SMTP servers replace Message-ID when filing the accepted message.
    if let Some(id) = crate::db::sent_copy_uuid(rfc_id) {
        headers.insert_raw(header::HeaderValue::new(
            header::HeaderName::new_from_ascii_str(SUBMISSION_HEADER),
            id.to_string(),
        ));
    }
    if let Some(date) = chrono::DateTime::from_timestamp_millis(timestamp_ms) {
        headers.set(header::Date::from(std::time::SystemTime::from(date)));
    }
}

pub(crate) async fn send_via_smtp(
    via: Via,
    cfg: &ServerConfig,
    from_name: &str,
    from_email: &str,
    password_or_token: &str,
    req: &ComposeRequest,
    identity: Option<(&str, i64)>,
) -> SendResponse {
    let message = match build_mime_with_identity(from_name, from_email, req, false, identity) {
        Ok(m) => m,
        Err(detail) => {
            return SendResponse {
                outcome: SendOutcome::Failed,
                message_id: None,
                detail,
            }
        }
    };

    let session = connect_and_authenticate_smtp(
        via, cfg, from_email, password_or_token, Duration::from_secs(25),
    ).await;
    match session {
        Ok(connection) => deliver_smtp(connection, message).await,
        Err(detail) => SendResponse { outcome: SendOutcome::Failed, message_id: None, detail },
    }
}

pub(crate) async fn deliver_smtp(
    mut connection: AsyncSmtpConnection,
    message: Message,
) -> SendResponse {
    let envelope = message.envelope().clone();
    let bytes = message.formatted();
    drop(message);
    let failed = |reason: String| SendResponse {
        outcome: SendOutcome::Failed,
        message_id: None,
        detail: format!("SMTP 发送失败: {reason}"),
    };
    // Nothing has been submitted until DATA is accepted. Keep all recipients
    // mandatory, including blind copies which exist only in the envelope.
    let mut options = Vec::new();
    if envelope.from().into_iter().chain(envelope.to()).any(|a| !AsRef::<str>::as_ref(a).is_ascii()) {
        if !connection.server_info().supports_feature(Extension::SmtpUtfEight) {
            return failed("Envelope contains non-ascii chars but server does not support SMTPUTF8".into());
        }
        options.push(MailParameter::SmtpUtfEight);
    }
    if !bytes.is_ascii() {
        if !connection.server_info().supports_feature(Extension::EightBitMime) {
            return failed("Message contains non-ascii chars but server does not support 8BITMIME".into());
        }
        options.push(MailParameter::Body(MailBodyParameter::EightBitMime));
    }
    let ready = async {
        let check = |response: lettre::transport::smtp::response::Response| {
            if response.code().severity == Severity::PositiveCompletion {
                Ok(())
            } else {
                Err(format!("unexpected reply code {}", response.code()))
            }
        };
        let error = |e: lettre::transport::smtp::Error| e.to_string();
        check(connection.command(Mail::new(envelope.from().cloned(), options)).await.map_err(error)?)?;
        for recipient in envelope.to() {
            check(connection.command(Rcpt::new(recipient.clone(), vec![])).await.map_err(error)?)?;
        }
        connection.command(Data).await.map_err(error)
    }.await;
    match ready {
        Ok(response) if response.has_code(354) => {}
        Ok(response) => return failed(format!("unexpected reply code {}", response.code())),
        Err(error) => return failed(error),
    }
    // Lettre dot-stuffs across chunks. Avoid another message-sized scratch
    // buffer and never treat a lost final reply as permission to resend.
    let reply = connection.message_iter(bytes.chunks(64 * 1024)).await;
    drop(bytes);
    match reply {
        Ok(resp) if resp.code().severity == Severity::PositiveCompletion => {
            // DATA is already accepted. Close the SMTP session politely, but
            // a lost QUIT reply cannot change the delivery outcome.
            let _ = timeout(Duration::from_secs(1), connection.quit()).await;
            SendResponse {
                outcome: SendOutcome::Sent,
                message_id: None,
                detail: format!("已投递 (SMTP {})", resp.code()),
            }
        }
        Err(e) if e.is_transient() || e.is_permanent() => failed(e.to_string()),
        _ => SendResponse {
            outcome: SendOutcome::Uncertain,
            message_id: None,
            detail: "投递确认超时，请先检查「已发送」确认是否已发出，避免重复发送。".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::{TcpListener, TcpSocket};

    #[tokio::test]
    async fn smtp_auth_requires_explicit_success() {
        for (reply, accepted) in [
            ("235 2.7.0 authenticated\r\n", true),
            ("250 2.0.0 command accepted\r\n", false),
            ("535 5.7.8 authentication rejected\r\n", false),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let check = async {
                let client = TcpStream::connect(address).await.unwrap();
                let hello = ClientId::Domain("[127.0.0.1]".into());
                let connection = AsyncSmtpConnection::connect_with_transport(Box::new(client), &hello)
                    .await
                    .unwrap();
                authenticate_smtp(connection, "fixture@example.test", "fixture").await
            };
            let serve = async {
                let (server, _) = listener.accept().await.unwrap();
                let mut peer = BufReader::new(server);
                peer.get_mut().write_all(b"220 localhost ESMTP\r\n").await.unwrap();
                let mut line = String::new();
                peer.read_line(&mut line).await.unwrap();
                assert_eq!(line, "EHLO [127.0.0.1]\r\n");
                peer.get_mut()
                    .write_all(b"250-localhost\r\n250 AUTH PLAIN\r\n")
                    .await
                    .unwrap();
                line.clear();
                peer.read_line(&mut line).await.unwrap();
                assert!(line.starts_with("AUTH PLAIN "));
                peer.get_mut().write_all(reply.as_bytes()).await.unwrap();
            };
            let (result, ()) = timeout(Duration::from_secs(2), async {
                tokio::join!(check, serve)
            })
            .await
            .unwrap();
            match result {
                Ok(_) => assert!(accepted, "AUTH {reply:?} was accepted"),
                Err(error) => {
                    assert!(!accepted, "{error}");
                    assert!(error.contains(&reply[..3]), "{error}");
                }
            }
        }
    }

    #[tokio::test]
    async fn distinguishes_tcp_refusal_from_smtp_rejection() {
        let socket = TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let cfg = ServerConfig {
            smtp_host: "127.0.0.1".into(),
            smtp_port: socket.local_addr().unwrap().port(),
            ..ServerConfig::default()
        };
        let check = || check_smtp_starttls(Via::General, &cfg, "fixture@example.test", "fixture");
        assert!(matches!(check().await, Err(StartTlsCheckError::RetryWithImplicitTls(_))));

        let listener = socket.listen(1).unwrap();
        let reject = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(b"421 4.3.2 fixture unavailable\r\n").await.unwrap();
        };
        let (result, ()) = tokio::join!(check(), reject);
        assert!(matches!(result, Err(StartTlsCheckError::Other(message)) if message.contains("421")));
    }

    #[tokio::test]
    async fn incomplete_smtp_greeting_qualifies_for_implicit_tls_retry() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = ServerConfig {
            smtp_host: "127.0.0.1".into(),
            smtp_port: listener.local_addr().unwrap().port(),
            ..ServerConfig::default()
        };
        let interrupt_greeting = async {
            let (mut stream, _) = listener.accept().await.unwrap();
            stream.write_all(b"220 fixture greeting without line ending").await.unwrap();
            stream.shutdown().await.unwrap();
        };
        let (result, ()) = tokio::join!(
            check_smtp_starttls(Via::General, &cfg, "fixture@example.test", "fixture"),
            interrupt_greeting,
        );
        match result {
            Err(StartTlsCheckError::RetryWithImplicitTls(message)) => assert!(message.contains("incomplete response")),
            Err(StartTlsCheckError::Other(message)) => panic!("Incomplete greeting did not allow a fallback: {message}"),
            Ok(message) => panic!("An incomplete greeting was accepted: {message}"),
        }
    }
}
