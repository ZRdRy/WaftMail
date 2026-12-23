use super::connector;
use crate::mail::{imap, pop3, smtp};
use crate::models::{ComposeRequest, Pop3Config, Pop3Security, SendOutcome, ServerConfig};
use crate::net_proxy::Via;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{CertificateError, Error};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_rustls::{TlsAcceptor, TlsConnector};

const EMAIL: &str = "fixture@example.test";
const PASSWORD: &str = "fixture";

#[derive(Clone, Copy, Debug)]
enum Flow {
    Imap,
    Pop3,
    SmtpCheck,
    SmtpSend,
}

impl Flow {
    fn protocol(self) -> &'static str {
        match self {
            Self::Imap => "IMAP",
            Self::Pop3 => "POP3",
            Self::SmtpCheck | Self::SmtpSend => "SMTP",
        }
    }
}

fn acceptor(dir: &Path, name: &str) -> TlsAcceptor {
    let leaf = CertificateDer::from(std::fs::read(dir.join(format!("{name}.der"))).unwrap());
    let root = CertificateDer::from(std::fs::read(dir.join("root.der")).unwrap());
    let key = PrivatePkcs8KeyDer::from(std::fs::read(dir.join(format!("{name}.key"))).unwrap());
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(vec![leaf, root], key.into())
    .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

// The bundled verifier used by the previous build. It must still reject the
// same synthetic issuer even while the runner's Windows store trusts it.
fn bundled_connector() -> TlsConnector {
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    TlsConnector::from(Arc::new(config))
}

async fn handshake(acceptor: &TlsAcceptor, connector: TlsConnector) -> Result<(), Error> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let serve = async { acceptor.accept(listener.accept().await.unwrap().0).await };
    let check = async {
        let stream = TcpStream::connect(addr).await.unwrap();
        connector
            .connect(ServerName::try_from("localhost").unwrap(), stream)
            .await
    };
    let (client, server) = timeout(Duration::from_secs(10), async {
        tokio::join!(check, serve)
    })
    .await
    .unwrap();
    assert_eq!(client.is_ok(), server.is_ok());
    client.map(|_| ()).map_err(|error| {
        *error
            .into_inner()
            .expect("TLS error")
            .downcast::<Error>()
            .expect("rustls error")
    })
}

async fn read_line<S: AsyncRead + Unpin>(peer: &mut BufReader<S>) -> String {
    let mut line = String::new();
    assert_ne!(peer.read_line(&mut line).await.unwrap(), 0, "client closed");
    line.truncate(line.trim_end_matches(['\r', '\n']).len());
    line
}

async fn reply<S: AsyncRead + AsyncWrite + Unpin>(peer: &mut BufReader<S>, response: &str) {
    peer.get_mut().write_all(response.as_bytes()).await.unwrap();
    peer.get_mut().flush().await.unwrap();
}

async fn exchange<S: AsyncRead + AsyncWrite + Unpin>(
    peer: &mut BufReader<S>,
    command: &str,
    response: &str,
) {
    assert_eq!(read_line(peer).await, command);
    reply(peer, response).await;
}

async fn imap_exchange<S: AsyncRead + AsyncWrite + Unpin>(
    peer: &mut BufReader<S>,
    command: &str,
    response: &str,
) {
    let line = read_line(peer).await;
    let (tag, actual) = line.split_once(' ').expect("tagged IMAP command");
    assert_eq!(actual, command);
    reply(peer, &format!("{tag} {response}\r\n")).await;
}

async fn serve(
    listener: TcpListener,
    acceptor: &TlsAcceptor,
    flow: Flow,
    starttls: bool,
    valid: bool,
) {
    let (socket, _) = listener.accept().await.unwrap();
    let mut plain = BufReader::new(socket);
    let greeting = match flow {
        Flow::Imap => "* OK fixture IMAP ready\r\n",
        Flow::Pop3 => "+OK fixture POP3 ready\r\n",
        _ => "220 localhost ESMTP fixture ready\r\n",
    };
    if starttls {
        reply(&mut plain, greeting).await;
        match flow {
            Flow::Imap => imap_exchange(&mut plain, "STARTTLS", "OK begin TLS").await,
            Flow::Pop3 => exchange(&mut plain, "STLS", "+OK begin TLS\r\n").await,
            _ => {
                exchange(
                    &mut plain,
                    "EHLO [127.0.0.1]",
                    "250-localhost\r\n250 STARTTLS\r\n",
                )
                .await;
                exchange(&mut plain, "STARTTLS", "220 begin TLS\r\n").await;
            }
        }
        assert!(plain.buffer().is_empty());
    }
    let handshake = acceptor.accept(plain.into_inner()).await;
    if !valid {
        assert!(
            handshake.is_err(),
            "{flow:?} accepted an invalid certificate"
        );
        return;
    }
    let mut peer = BufReader::new(handshake.unwrap());
    if !starttls {
        reply(&mut peer, greeting).await;
    }
    match flow {
        Flow::Imap => {
            imap_exchange(
                &mut peer,
                "LOGIN \"fixture@example.test\" \"fixture\"",
                "OK authenticated",
            )
            .await;
            reply(&mut peer, "* CAPABILITY IMAP4rev1\r\n").await;
            imap_exchange(&mut peer, "CAPABILITY", "OK capabilities").await;
            reply(&mut peer, "* BYE closing\r\n").await;
            imap_exchange(&mut peer, "LOGOUT", "OK goodbye").await;
        }
        Flow::Pop3 => {
            exchange(&mut peer, "USER fixture@example.test", "+OK\r\n").await;
            exchange(&mut peer, "PASS fixture", "+OK\r\n").await;
            exchange(&mut peer, "STAT", "+OK 1 350\r\n").await;
            exchange(&mut peer, "UIDL 1", "+OK 1 stable-fixture\r\n").await;
            exchange(&mut peer, "QUIT", "+OK\r\n").await;
        }
        Flow::SmtpCheck | Flow::SmtpSend => {
            use base64::{engine::general_purpose::STANDARD, Engine};
            exchange(
                &mut peer,
                "EHLO [127.0.0.1]",
                "250-localhost\r\n250 AUTH PLAIN\r\n",
            )
            .await;
            let auth = format!(
                "AUTH PLAIN {}",
                STANDARD.encode(format!("\0{EMAIL}\0{PASSWORD}"))
            );
            exchange(&mut peer, &auth, "235 2.7.0 authenticated\r\n").await;
            if matches!(flow, Flow::SmtpSend) {
                exchange(&mut peer, "MAIL FROM:<fixture@example.test>", "250 OK\r\n").await;
                exchange(&mut peer, "RCPT TO:<recipient@example.test>", "250 OK\r\n").await;
                exchange(&mut peer, "DATA", "354 send message\r\n").await;
                let mut received = Vec::new();
                loop {
                    let line = read_line(&mut peer).await;
                    if line == "." {
                        break;
                    }
                    received.push(line);
                }
                assert!(received
                    .iter()
                    .any(|line| line == "Subject: Fixture message"));
                assert!(received.iter().any(|line| line == "Fixture body."));
                reply(&mut peer, "250 2.0.0 accepted\r\n").await;
                exchange(&mut peer, "QUIT", "221 goodbye\r\n").await;
            } else {
                // Some submission servers can authenticate and send even though NOOP fails.
                // Respond as such so the verifier result, not the fixture, exposes the regression.
                let mut command = read_line(&mut peer).await;
                if command == "NOOP" {
                    reply(&mut peer, "502 5.5.1 NOOP not implemented\r\n").await;
                    command = read_line(&mut peer).await;
                }
                assert_eq!(command, "QUIT");
                reply(&mut peer, "221 goodbye\r\n").await;
            }
        }
    }
}

async fn check(flow: Flow, port: u16, starttls: bool) -> Result<(), String> {
    let config = ServerConfig {
        smtp_host: "localhost".into(),
        smtp_port: port,
        smtp_tls: if starttls { "starttls" } else { "tls" }.into(),
        ..Default::default()
    };
    match flow {
        Flow::Imap => {
            let incoming = ServerConfig {
                imap_host: "localhost".into(),
                imap_port: port,
                imap_tls: !starttls,
                receive_only: true,
                ..Default::default()
            };
            let result = crate::commands::check_password_connection(Via::General, &incoming, EMAIL, PASSWORD).await;
            if result.ok {
                assert_eq!(result.capabilities, ["Imap4rev1"]);
                Ok(())
            } else {
                assert!(!imap::login_rejected(&result.message));
                Err(result.message)
            }
        }
        Flow::Pop3 => {
            let pop = Pop3Config {
                host: "localhost".into(),
                port,
                security: if starttls {
                    Pop3Security::StartTls
                } else {
                    Pop3Security::Tls
                },
            };
            let incoming = ServerConfig {
                pop3: Some(pop),
                receive_only: true,
                ..Default::default()
            };
            let result = crate::commands::check_password_connection(Via::General, &incoming, EMAIL, PASSWORD).await;
            if result.ok {
                assert_eq!(result.capabilities, ["UIDL"]);
                Ok(())
            } else {
                assert!(!pop3::login_rejected(&result.message));
                Err(result.message)
            }
        }
        Flow::SmtpCheck => smtp::test_smtp_connection(Via::General, &config, EMAIL, PASSWORD)
            .await
            .map(|_| ()),
        Flow::SmtpSend => {
            let request = ComposeRequest {
                account_id: "fixture".into(),
                to: vec!["recipient@example.test".into()],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: "Fixture message".into(),
                html_body: String::new(),
                text_body: "Fixture body.".into(),
                in_reply_to: None,
                references: None,
                thread_id: None,
                draft_id: None,
                attachments: Vec::new(),
            };
            let sent = smtp::send_via_smtp(Via::General, &config, "Fixture", EMAIL, PASSWORD, &request, None).await;
            match sent.outcome {
                SendOutcome::Sent => Ok(()),
                SendOutcome::Failed => Err(sent.detail),
                other => panic!("unexpected SMTP outcome {other:?}: {}", sent.detail),
            }
        }
    }
}

#[tokio::test]
#[ignore = "uses short-lived loopback certificate fixtures prepared by CI"]
async fn mail_tls_trust_policy() {
    let dir = PathBuf::from(std::env::var_os("WAFT_TEST_MAIL_TLS_DIR").expect("fixture directory"));
    let trusted = std::env::var("WAFT_TEST_MAIL_TLS_TRUSTED").as_deref() == Ok("1");
    let valid_cert = acceptor(&dir, "valid");
    assert_eq!(
        handshake(&valid_cert, bundled_connector()).await,
        Err(Error::InvalidCertificate(CertificateError::UnknownIssuer))
    );

    let cases: &[(&str, bool)] = if trusted {
        assert!(cfg!(windows));
        &[("valid", true), ("wrong-name", false), ("expired", false)]
    } else {
        &[("valid", false)]
    };
    for &(name, valid) in cases {
        let acceptor = acceptor(&dir, name);
        let tls = handshake(&acceptor, connector().unwrap()).await;
        match (name, valid, tls) {
            ("valid", true, Ok(()))
            | ("valid", false, Err(Error::InvalidCertificate(CertificateError::UnknownIssuer)))
            | ("expired", false, Err(Error::InvalidCertificate(CertificateError::Expired))) => {}
            (
                "wrong-name",
                false,
                Err(Error::InvalidCertificate(CertificateError::NotValidForNameContext {
                    presented,
                    ..
                })),
            ) => {
                assert!(
                    presented.iter().any(|name| {
                        crate::providers::discovery::presented_dns_name(name).as_deref()
                            == Some("mail.fixture.invalid")
                    }),
                    "{presented:?}"
                );
            }
            (_, _, actual) => panic!("{name}, trusted root {trusted}: {actual:?}"),
        }
        for starttls in [false, true] {
            for flow in [Flow::Imap, Flow::Pop3, Flow::SmtpCheck, Flow::SmtpSend] {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let port = listener.local_addr().unwrap().port();
                let (result, ()) = timeout(Duration::from_secs(12), async {
                    tokio::join!(
                        check(flow, port, starttls),
                        serve(listener, &acceptor, flow, starttls, valid)
                    )
                })
                .await
                .expect("mail TLS fixture timed out");
                let case = format!("{flow:?} {name} trusted={trusted} STARTTLS={starttls}");
                if valid {
                    assert_eq!(result, Ok(()), "{case}");
                } else {
                    let error = result.expect_err(&case);
                    if cfg!(windows) {
                        assert_eq!(
                            error,
                            format!(
                                "无法验证 {} 服务器的证书。请检查网络或联系邮箱管理员。",
                                flow.protocol()
                            ),
                            "{case}"
                        );
                    } else {
                        assert!(error.contains("UnknownIssuer"), "{case}: {error}");
                    }
                }
                println!("{case}: {}", if valid { "verified" } else { "rejected" });
            }
        }
    }
}

#[test]
fn cipher_mismatch_retries_with_platform_tls() {
    use rustls::{AlertDescription, PeerIncompatible};
    let io = |error: Error| std::io::Error::new(std::io::ErrorKind::InvalidData, error);
    for error in [
        Error::AlertReceived(AlertDescription::HandshakeFailure),
        Error::AlertReceived(AlertDescription::ProtocolVersion),
        Error::PeerIncompatible(PeerIncompatible::NoCipherSuitesInCommon),
    ] {
        assert!(super::needs_platform_tls(&io(error)));
    }
    for error in [
        Error::InvalidCertificate(CertificateError::Expired),
        Error::InvalidCertificate(CertificateError::UnknownIssuer),
        Error::AlertReceived(AlertDescription::BadCertificate),
    ] {
        assert!(!super::needs_platform_tls(&io(error)));
    }
    let reset = std::io::Error::from(std::io::ErrorKind::ConnectionReset);
    assert!(!super::needs_platform_tls(&reset));
}

#[tokio::test]
#[ignore = "talks to a public mail server; run by hand or from a verification workflow"]
async fn platform_tls_reaches_a_server_rustls_shares_no_suite_with() {
    // This server offers RSA and DHE key exchange only. A system that has both turned off by
    // policy (hardened servers do) cannot reach it either.
    use tokio::io::AsyncReadExt;
    use tokio::net::TcpStream;
    let host = "imap.sina.com";
    let _ = rustls::crypto::ring::default_provider().install_default();

    let tcp = TcpStream::connect((host, 993)).await.unwrap();
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).unwrap();
    let error = super::connector().unwrap().connect(name, tcp).await.err().expect("rustls has neither key exchange");
    assert!(super::needs_platform_tls(&error), "{error}");

    let tcp = TcpStream::connect((host, 993)).await.unwrap();
    let mut stream = super::connect_platform(host, tcp).await.unwrap();
    let mut greeting = [0u8; 64];
    let read = stream.read(&mut greeting).await.unwrap();
    assert!(greeting[..read].starts_with(b"* OK"), "{:?}", String::from_utf8_lossy(&greeting[..read]));

    // The retry still checks whose certificate it is.
    let tcp = TcpStream::connect((host, 993)).await.unwrap();
    let refused = super::connect_platform("mail.example.com", tcp).await;
    assert!(refused.is_err(), "a certificate for another name must be refused");
}
