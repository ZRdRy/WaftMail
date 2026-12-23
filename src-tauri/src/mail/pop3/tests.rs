use super::*;
use crate::models::ThreadMutationRequest;
use tokio::net::TcpListener;

const FIRST_MAIL: &str = concat!(
    "+OK message follows\r\n",
    "From: Sender <sender@example.test>\r\n",
    "To: Example <fixture@example.test>\r\n",
    "Subject: First fixture\r\n",
    "Message-ID: <first@example.test>\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: multipart/mixed; boundary=fixture\r\n\r\n",
    "--fixture\r\nContent-Type: text/plain\r\n\r\n",
    "..A line starting with a dot\r\n",
    "--fixture\r\n",
    "Content-Type: application/octet-stream\r\n",
    "Content-Disposition: attachment; filename=notes.txt\r\n",
    "Content-Transfer-Encoding: base64\r\n\r\n",
    "Zml4dHVyZQo=\r\n",
    "--fixture--\r\n.\r\n",
);

const SECOND_MAIL: &str = concat!(
    "+OK message follows\r\n",
    "From: Sender <sender@example.test>\r\n",
    "Subject: Second fixture\r\n",
    "Message-ID: <second@example.test>\r\n\r\n",
    "An independent message.\r\n.\r\n",
);

fn test_config(port: u16) -> Pop3Config {
    Pop3Config {
        host: "127.0.0.1".into(),
        port,
        security: Pop3Security::StartTls,
    }
}

async fn scripted_sync(
    db: &Database,
    account: &str,
    attachments: &Path,
    dialogue: &[(&str, &str)],
) -> Result<usize, String> {
    let (client, server) = tokio::io::duplex(4096);
    let server = async {
        let mut server = BufReader::new(server);
        let mut line = String::new();
        for (command, reply) in dialogue {
            line.clear();
            server.read_line(&mut line).await.unwrap();
            assert_eq!(line, format!("{command}\r\n"));
            server.get_mut().write_all(reply.as_bytes()).await.unwrap();
        }
    };
    let mut session = Session::new(client);
    let (result, ()) = timeout(Duration::from_secs(10), async {
        tokio::join!(sync_session(db, account, attachments, &mut session), server)
    })
    .await
    .expect("synthetic POP3 round must finish");
    result
}

#[tokio::test]
async fn resumes_after_restart_and_keeps_deleted_mail_out_of_the_inbox() {
    let dir = crate::perf_tests::scratch();
    let path = dir.join("mail.sqlite");
    let attachments = dir.join("attachments");
    let mut db = Database::open(&path).unwrap();
    let id = crate::perf_tests::add_account(&db, "pop-fixture");
    let mut account = db.get_account(&id).unwrap().unwrap();
    account.server_config.pop3 = Some(test_config(110));
    db.insert_account(&account).unwrap();

    let interrupted = [
        ("UIDL", "+OK\r\n1 server-first\r\n2 server-second\r\n.\r\n"),
        ("LIST", "+OK\r\n1 600\r\n2 300\r\n.\r\n"),
        ("RETR 1", FIRST_MAIL),
        ("RETR 2", "+OK\r\nSubject: Incomplete message\r\n\r\n"),
    ];
    assert!(scripted_sync(&db, &id, &attachments, &interrupted)
        .await
        .unwrap_err()
        .contains("提前断开"));
    assert_eq!(db.downloaded_pop3_uids(&id).unwrap().len(), 1);
    drop(db);
    db = Database::open(&path).unwrap();
    assert_eq!(
        db.get_account(&id)
            .unwrap()
            .unwrap()
            .server_config
            .pop3
            .unwrap()
            .port,
        110
    );

    // The server may change message numbers between sessions.
    let changed_numbers = [
        ("UIDL", "+OK\r\n1 server-second\r\n2 server-first\r\n.\r\n"),
        ("LIST", "+OK\r\n1 300\r\n2 600\r\n.\r\n"),
        ("RETR 1", SECOND_MAIL),
        ("QUIT", "+OK\r\n"),
    ];
    assert_eq!(
        scripted_sync(&db, &id, &attachments, &changed_numbers)
            .await
            .unwrap(),
        1
    );

    let first_id = format!(
        "{id}:pop3:{}",
        super::super::files::cache_key("server-first")
    );
    let detail = db.get_message_for_security(&first_id).unwrap().unwrap();
    assert!(detail.text_body.contains(".A line starting with a dot"));
    super::super::files::set_staging_dir(crate::perf_tests::scratch());
    let forwarded = crate::commands::stage_message_files(&attachments, &db, &detail)
        .await
        .unwrap();
    assert_eq!(forwarded.len(), 1);
    assert_eq!(forwarded[0].filename, "notes.txt");
    assert_eq!(
        super::super::files::attachment_base64(&forwarded[0]).unwrap(),
        "Zml4dHVyZQo="
    );

    let thread_id = detail.thread_id;
    let change = |action: &str, target_folder_id| ThreadMutationRequest {
        thread_ids: vec![thread_id.clone()],
        action: action.into(),
        target_folder_id,
        snooze_until: None,
    };
    assert!(db.mutate_threads(&change("read", None)).unwrap().is_empty());
    assert!(
        !db.get_message_for_security(&first_id)
            .unwrap()
            .unwrap()
            .is_unread
    );
    assert!(db
        .restore_unread(std::slice::from_ref(&first_id))
        .unwrap()
        .is_empty());
    assert!(
        db.get_message_for_security(&first_id)
            .unwrap()
            .unwrap()
            .is_unread
    );
    assert!(db.set_message_spam(&first_id, true).unwrap().is_none());
    assert!(db.undo_message_spam(&first_id).unwrap());
    assert!(db
        .mutate_threads(&change("move", Some(format!("{id}:archive"))))
        .unwrap()
        .is_empty());
    let conn = rusqlite::Connection::open(&path).unwrap();
    let moved: String = conn
        .query_row(
            "SELECT folder_id FROM messages WHERE id=?1",
            [&first_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(moved, format!("{id}:archive"));
    assert!(db
        .mutate_threads(&change("trash", None))
        .unwrap()
        .is_empty());
    assert_eq!(db.count_pending_ops(Some(&id)).unwrap(), 0);
    conn.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    conn.execute("DELETE FROM messages WHERE id=?1", [&first_id])
        .unwrap();
    drop(conn);

    let steady = [
        ("UIDL", "+OK\r\n1 server-second\r\n2 server-first\r\n.\r\n"),
        ("QUIT", "+OK\r\n"),
    ];
    assert_eq!(
        scripted_sync(&db, &id, &attachments, &steady)
            .await
            .unwrap(),
        0
    );
    assert!(db.get_message_for_security(&first_id).unwrap().is_none());
    assert_eq!(db.downloaded_pop3_uids(&id).unwrap().len(), 2);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rolls_back_uidl_when_the_message_cannot_be_stored() {
    let dir = crate::perf_tests::scratch();
    let path = dir.join("rollback.sqlite");
    let db = Database::open(&path).unwrap();
    let id = crate::perf_tests::add_account(&db, "rollback-fixture");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_insert BEFORE INSERT ON messages
         BEGIN SELECT RAISE(ABORT, 'synthetic insert failure'); END;",
    )
    .unwrap();
    let mail = crate::perf_tests::mail(&id, &format!("{id}:inbox"), 1, "<p>fixture</p>".into());
    assert!(db.store_pop3_message("rollback", mail.clone()).is_err());
    assert!(db.downloaded_pop3_uids(&id).unwrap().is_empty());
    conn.execute("DROP TRIGGER fail_insert", []).unwrap();
    assert!(db.store_pop3_message("rollback", mail).unwrap());
    assert!(db.downloaded_pop3_uids(&id).unwrap().contains("rollback"));
    drop(conn);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn oversized_mail_does_not_hold_up_other_mail() {
    let db = Database::open_in_memory().unwrap();
    let id = crate::perf_tests::add_account(&db, "size-fixture");
    let sizes = format!("+OK\r\n1 {}\r\n2 300\r\n.\r\n", MAX_MESSAGE_BYTES + 1);
    let dialogue = [
        ("UIDL", "+OK\r\n1 huge\r\n2 small\r\n.\r\n"),
        ("LIST", sizes.as_str()),
        ("RETR 2", SECOND_MAIL),
        ("QUIT", "+OK\r\n"),
    ];
    let err = scripted_sync(&db, &id, Path::new("unused"), &dialogue)
        .await
        .unwrap_err();
    assert!(err.contains("64 MiB"));
    assert_eq!(
        db.downloaded_pop3_uids(&id)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        ["small"]
    );
}

#[tokio::test]
async fn sends_no_credentials_if_stls_is_rejected() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cfg = test_config(listener.local_addr().unwrap().port());
    let server = async {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = BufReader::new(socket);
        socket.get_mut().write_all(b"+OK ready\r\n").await.unwrap();
        let mut command = String::new();
        socket.read_line(&mut command).await.unwrap();
        assert_eq!(command, "STLS\r\n");
        socket
            .get_mut()
            .write_all(b"-ERR unavailable\r\n")
            .await
            .unwrap();
        command.clear();
        assert_eq!(socket.read_line(&mut command).await.unwrap(), 0);
    };
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(
            test_connection(Via::General, &cfg, "fixture@example.test", "fixture"),
            server
        )
    })
    .await
    .unwrap();
    assert!(result.unwrap_err().contains("未接受 STLS"));
}

// Public test certificate and throwaway key, valid only for the loopback endpoint.
fn tls_fixture() -> (
    tokio_rustls::TlsAcceptor,
    TlsConnector,
    rustls::pki_types::CertificateDer<'static>,
) {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
    use std::sync::Arc;
    use tokio_rustls::TlsAcceptor;

    let cert = CertificateDer::from(STANDARD.decode("MIIBrDCCAVGgAwIBAgIUMuh31qF14QzdK8BC860v7j7XrAcwCgYIKoZIzj0EAwIwKTEnMCUGA1UEAwweV2FmdE1haWwgUE9QMyBsb29wYmFjayBmaXh0dXJlMCAXDTIwMDEwMTAwMDAwMFoYDzIwOTkwMTAxMDAwMDAwWjApMScwJQYDVQQDDB5XYWZ0TWFpbCBQT1AzIGxvb3BiYWNrIGZpeHR1cmUwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAQvCHsP22WT3P4arjC/uABZXmI26CWqYoPIleKLPC5ts3iXJ7MblSFklbAtElhv92jbB9GeL/5t+e4G7wPg51aho1UwUzAdBgNVHQ4EFgQUeQXV7Hf1skd1Lz96PYn97QCIxScwDwYDVR0RBAgwBocEfwAAATAMBgNVHRMBAf8EAjAAMBMGA1UdJQQMMAoGCCsGAQUFBwMBMAoGCCqGSM49BAMCA0kAMEYCIQDOq9beDT1LnyTcFsly0Pb1Z/GKRNg6aoLxilpAL7bAtAIhANhpWdX77tHBAPotfosB9IDcPndXOMU6lo8OMlearo93").unwrap());
    let key = PrivatePkcs8KeyDer::from(STANDARD.decode("MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgmtxeOiF3w1OOw3E9wCOgXCC2lqAjYDU7pV+Q8JC3FeChRANCAAQvCHsP22WT3P4arjC/uABZXmI26CWqYoPIleKLPC5ts3iXJ7MblSFklbAtElhv92jbB9GeL/5t+e4G7wPg51ah").unwrap());
    let crypto = Arc::new(rustls::crypto::ring::default_provider());
    let server = rustls::ServerConfig::builder_with_provider(crypto.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.clone()], key.into())
        .unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.clone()).unwrap();
    let client = rustls::ClientConfig::builder_with_provider(crypto)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    (
        TlsAcceptor::from(Arc::new(server)),
        TlsConnector::from(Arc::new(client)),
        cert,
    )
}

#[tokio::test]
async fn authenticates_and_checks_uidl_over_implicit_tls_and_stls() {
    let (acceptor, connector, _) = tls_fixture();
    for security in [Pop3Security::Tls, Pop3Security::StartTls] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = Pop3Config {
            security,
            ..test_config(listener.local_addr().unwrap().port())
        };
        let serve = async {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut line = String::new();
            if security == Pop3Security::StartTls {
                let mut plain = BufReader::new(socket);
                plain
                    .get_mut()
                    .write_all(b"+OK POP3 ready\r\n")
                    .await
                    .unwrap();
                plain.read_line(&mut line).await.unwrap();
                assert_eq!(line, "STLS\r\n");
                plain.get_mut().write_all(b"+OK upgrade\r\n").await.unwrap();
                socket = plain.into_inner();
            }
            let mut stream = BufReader::new(acceptor.accept(socket).await.unwrap());
            if security == Pop3Security::Tls {
                stream
                    .get_mut()
                    .write_all(b"+OK POP3 ready\r\n")
                    .await
                    .unwrap();
            }
            for (command, reply) in [
                ("USER fixture@example.test", "+OK\r\n"),
                ("PASS fixture", "+OK\r\n"),
                ("STAT", "+OK 1 350\r\n"),
                ("UIDL 1", "+OK 1 stable-fixture\r\n"),
                ("QUIT", "+OK\r\n"),
            ] {
                line.clear();
                stream.read_line(&mut line).await.unwrap();
                assert_eq!(line, format!("{command}\r\n"));
                stream.get_mut().write_all(reply.as_bytes()).await.unwrap();
                stream.get_mut().flush().await.unwrap();
            }
        };
        let check = async {
            let mut session = connect(Via::General, &cfg, "fixture@example.test", "fixture", &connector)
                .await
                .unwrap();
            check_uidl(&mut session).await.unwrap();
            assert!(session.command("QUIT").await.unwrap());
        };
        timeout(Duration::from_secs(5), async { tokio::join!(check, serve) })
            .await
            .unwrap();
    }
}

#[test]
fn smtp_diagnostics_need_more_than_a_number_or_host_name() {
    assert_eq!(
        greeting_error(b"220-mail.example.test ESMTP ready\r\n"),
        SMTP_ON_POP3_PORT
    );
    assert_eq!(
        greeting_error(b"220 mail.example.test smtp ready\r\n"),
        SMTP_ON_POP3_PORT
    );
    assert_eq!(
        greeting_error(b"220 smtp.example.test ready\r\n"),
        UNEXPECTED_220_GREETING
    );
    assert_eq!(
        greeting_error(b"220 ftp.example.test FTP server ready\r\n"),
        UNEXPECTED_220_GREETING
    );
    assert_eq!(greeting_error(b"220\r\n"), UNEXPECTED_220_GREETING);
}

#[tokio::test]
async fn smtp_greeting_is_rejected_before_pop3_can_write_any_command() {
    let (acceptor, connector, _) = tls_fixture();
    for security in [Pop3Security::Tls, Pop3Security::StartTls] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let cfg = Pop3Config {
            security,
            ..test_config(listener.local_addr().unwrap().port())
        };
        let serve = async {
            let (socket, _) = listener.accept().await.unwrap();
            let mut peer: crate::mail::imap::BoxedStream = if security == Pop3Security::Tls {
                Box::new(acceptor.accept(socket).await.unwrap())
            } else {
                Box::new(socket)
            };
            peer.write_all(b"220-fixture.example.test ESMTP ready\r\n220 example service\r\n")
                .await
                .unwrap();
            peer.flush().await.unwrap();
            let mut first_byte = [0; 1];
            match peer.read(&mut first_byte).await {
                Ok(0) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
                    ) => {}
                other => panic!("wrong protocol sent application data: {other:?}"),
            }
        };
        let check = async {
            match connect(Via::General, &cfg, "fixture@example.test", "fixture", &connector).await {
                Err(error) => assert_eq!(error, SMTP_ON_POP3_PORT),
                Ok(_) => panic!("connected to SMTP as POP3"),
            }
        };
        timeout(Duration::from_secs(5), async { tokio::join!(check, serve) })
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn smtp_connection_test_rejects_a_pop3_port_before_any_command() {
    use crate::models::ServerConfig;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = ServerConfig {
        smtp_host: "127.0.0.1".into(),
        smtp_port: listener.local_addr().unwrap().port(),
        smtp_tls: "starttls".into(),
        ..Default::default()
    };
    let serve = async {
        let (mut peer, _) = listener.accept().await.unwrap();
        peer.write_all(b"+OK POP3 ready\r\n").await.unwrap();
        let mut byte = [0; 1];
        assert_eq!(peer.read(&mut byte).await.unwrap(), 0);
    };
    let check = crate::mail::smtp::test_smtp_connection(crate::net_proxy::Via::General, &config, "fixture@example.test", "fixture");
    let (result, ()) = timeout(Duration::from_secs(5), async { tokio::join!(check, serve) })
        .await
        .unwrap();
    assert!(result.unwrap_err().contains("SMTP 验证失败"));
}

#[tokio::test]
async fn pop3_and_smtp_can_authenticate_on_separate_ports_of_the_same_host() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use lettre::transport::smtp::{
        authentication::Credentials,
        client::{Certificate, Tls, TlsParameters},
        extension::ClientId,
    };
    use lettre::{AsyncSmtpTransport, Tokio1Executor};

    let (acceptor, pop3_tls, cert) = tls_fixture();
    let host = "127.0.0.1";
    let pop3_listener = TcpListener::bind((host, 0)).await.unwrap();
    let smtp_listener = TcpListener::bind((host, 0)).await.unwrap();
    let pop3_config = Pop3Config {
        security: Pop3Security::Tls,
        ..test_config(pop3_listener.local_addr().unwrap().port())
    };
    let smtp_tls = TlsParameters::builder(host.into())
        .add_root_certificate(Certificate::from_der(cert.as_ref().to_vec()).unwrap())
        .build_rustls()
        .unwrap();
    let smtp: AsyncSmtpTransport<Tokio1Executor> =
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
            .port(smtp_listener.local_addr().unwrap().port())
            .tls(Tls::Wrapper(smtp_tls))
            .credentials(Credentials::new(
                "fixture@example.test".into(),
                "fixture".into(),
            ))
            .hello_name(ClientId::Domain("[127.0.0.1]".into()))
            .build();

    let pop3_peer = async {
        let (socket, _) = pop3_listener.accept().await.unwrap();
        let mut stream = BufReader::new(acceptor.accept(socket).await.unwrap());
        stream
            .get_mut()
            .write_all(b"+OK POP3 ready\r\n")
            .await
            .unwrap();
        stream.get_mut().flush().await.unwrap();
        let mut line = String::new();
        for (command, response) in [
            ("USER fixture@example.test\r\n", "+OK\r\n"),
            ("PASS fixture\r\n", "+OK\r\n"),
            ("STAT\r\n", "+OK 0 0\r\n"),
            ("UIDL\r\n", "+OK\r\n.\r\n"),
            ("QUIT\r\n", "+OK\r\n"),
        ] {
            line.clear();
            stream.read_line(&mut line).await.unwrap();
            assert_eq!(line, command);
            stream
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
            stream.get_mut().flush().await.unwrap();
        }
    };
    let smtp_peer = async {
        let (socket, _) = smtp_listener.accept().await.unwrap();
        let mut stream = BufReader::new(acceptor.accept(socket).await.unwrap());
        stream
            .get_mut()
            .write_all(b"220 fixture.example.test ESMTP ready\r\n")
            .await
            .unwrap();
        stream.get_mut().flush().await.unwrap();
        let auth = format!(
            "AUTH PLAIN {}\r\n",
            STANDARD.encode("\0fixture@example.test\0fixture")
        );
        let mut line = String::new();
        for (command, response) in [
            (
                "EHLO [127.0.0.1]\r\n",
                "250-fixture.example.test\r\n250 AUTH PLAIN\r\n",
            ),
            (&auth, "235 2.7.0 authenticated\r\n"),
            ("NOOP\r\n", "250 2.0.0 OK\r\n"),
            ("QUIT\r\n", "221 2.0.0 goodbye\r\n"),
        ] {
            line.clear();
            stream.read_line(&mut line).await.unwrap();
            assert_eq!(line, command);
            stream
                .get_mut()
                .write_all(response.as_bytes())
                .await
                .unwrap();
            stream.get_mut().flush().await.unwrap();
        }
    };
    let check = async {
        let mut pop3 = connect(Via::General, &pop3_config, "fixture@example.test", "fixture", &pop3_tls)
            .await
            .unwrap();
        check_uidl(&mut pop3).await.unwrap();
        assert!(pop3.command("QUIT").await.unwrap());
        assert!(smtp.test_connection().await.unwrap());
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(check, pop3_peer, smtp_peer)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn implicit_tls_does_not_fall_back_when_the_port_speaks_plain_smtp() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = Pop3Config {
        security: Pop3Security::Tls,
        ..test_config(listener.local_addr().unwrap().port())
    };
    let serve = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        socket
            .write_all(b"220 fixture.example.test ESMTP ready\r\n")
            .await
            .unwrap();
        let mut hello = [0; 1];
        socket.read_exact(&mut hello).await.unwrap();
        assert_eq!(
            hello,
            [22],
            "the first byte should be a TLS handshake record"
        );
    };
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(
            test_connection(Via::General, &config, "fixture@example.test", "fixture"),
            serve
        )
    })
    .await
    .unwrap();
    assert!(result.unwrap_err().contains("POP3 TLS 验证失败"));
}

#[test]
fn creating_the_uidl_table_keeps_an_existing_imap_account_and_mail() {
    let dir = crate::perf_tests::scratch();
    let path = dir.join("legacy.sqlite");
    let db = Database::open(&path).unwrap();
    let id = crate::perf_tests::add_account(&db, "legacy-imap");
    let message =
        crate::perf_tests::mail(&id, &format!("{id}:inbox"), 7, "<p>Legacy mail</p>".into());
    let message_id = message.id.clone();
    db.upsert_message(message).unwrap();
    drop(db);
    // An older database has the same account JSON and no downloaded-UIDL table.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("DROP TABLE pop3_downloads", []).unwrap();
    drop(conn);

    let db = Database::open(&path).unwrap();
    assert!(db
        .get_account(&id)
        .unwrap()
        .unwrap()
        .server_config
        .pop3
        .is_none());
    assert_eq!(
        db.get_message_for_security(&message_id)
            .unwrap()
            .unwrap()
            .remote_uid,
        Some(7)
    );
    assert!(db.downloaded_pop3_uids(&id).unwrap().is_empty());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn twenty_thousand_known_messages_need_only_one_listing() {
    use std::fmt::Write;

    let dir = crate::perf_tests::scratch();
    let path = dir.join("large-pop3.sqlite");
    let db = Database::open(&path).unwrap();
    let id = crate::perf_tests::add_account(&db, "large-pop3");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO pop3_downloads(account_id, uidl)
         WITH RECURSIVE numbers(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM numbers WHERE n<20000)
         SELECT ?1, 'mail-' || n FROM numbers",
        [&id],
    )
    .unwrap();
    drop(conn);
    let mut uidl = String::from("+OK\r\n");
    for n in 1..=20_000 {
        write!(uidl, "{n} mail-{n}\r\n").unwrap();
    }
    uidl.push_str(".\r\n");
    let dialogue = [("UIDL", uidl.as_str()), ("QUIT", "+OK\r\n")];
    let start = std::time::Instant::now();
    assert_eq!(scripted_sync(&db, &id, &dir, &dialogue).await.unwrap(), 0);
    println!("20,000 known POP3 UIDs: {:?}", start.elapsed());
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

fn set_window(db: &Database, days: Option<u32>) {
    let mut settings = db.get_settings().unwrap();
    settings.sync_window_days = days;
    db.save_settings(&settings).unwrap();
}

#[tokio::test]
async fn download_range_reads_headers_newest_first_and_stops_at_old_mail() {
    let dir = crate::perf_tests::scratch();
    let db = Database::open(&dir.join("range.sqlite")).unwrap();
    let id = crate::perf_tests::add_account(&db, "range-pop3");
    set_window(&db, Some(30));
    // Twelve messages from 2020, then two from yesterday.
    let recent = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc2822();
    let date = |n: u32| if n > 12 { recent.clone() } else { format!("Wed, {n:02} Jan 2020 10:00:00 +0000") };
    let header = |n: u32| format!("+OK\r\nDate: {}\r\nSubject: Mail {n}\r\n\r\n.\r\n", date(n));
    let mail = |n: u32| format!(
        "+OK\r\nDate: {}\r\nMessage-ID: <{n}@example.test>\r\nSubject: Mail {n}\r\n\r\nBody {n}\r\n.\r\n",
        date(n)
    );
    let uidl = format!("+OK\r\n{}.\r\n", (1..=14).map(|n| format!("{n} mail-{n}\r\n")).collect::<String>());
    let list = format!("+OK\r\n{}.\r\n", (1..=14).map(|n| format!("{n} 100\r\n")).collect::<String>());
    let run = |dialogue: Vec<(String, String)>| {
        let db = &db;
        let id = &id;
        let dir = &dir;
        async move {
            let steps: Vec<(&str, &str)> = dialogue.iter().map(|(c, r)| (c.as_str(), r.as_str())).collect();
            scripted_sync(db, id, dir, &steps).await
        }
    };

    // Headers are read from the newest down; after ten old ones in a row the rest are
    // taken to be old too, and only the two recent messages are downloaded.
    let mut first = vec![("UIDL".to_owned(), uidl.clone()), ("LIST".to_owned(), list.clone())];
    for n in (3..=14).rev() {
        first.push((format!("TOP {n} 0"), header(n)));
    }
    for n in [13, 14] {
        first.push((format!("RETR {n}"), mail(n)));
    }
    first.push(("QUIT".to_owned(), "+OK\r\n".to_owned()));
    assert_eq!(run(first).await.unwrap(), 2);
    let downloaded = db.downloaded_pop3_uids(&id).unwrap();
    assert_eq!(downloaded, ["mail-13", "mail-14"].map(String::from).into_iter().collect());

    // The next sync remembers where the old mail starts and reads no headers at all.
    let steady = vec![
        ("UIDL".to_owned(), uidl.clone()),
        ("LIST".to_owned(), list.clone()),
        ("QUIT".to_owned(), "+OK\r\n".to_owned()),
    ];
    assert_eq!(run(steady).await.unwrap(), 0);

    // A longer range (ten years) checks again and downloads the older mail.
    set_window(&db, Some(3650));
    let mut wider = vec![("UIDL".to_owned(), uidl.clone()), ("LIST".to_owned(), list.clone())];
    for n in (1..=12).rev() {
        wider.push((format!("TOP {n} 0"), header(n)));
    }
    for n in 1..=12 {
        wider.push((format!("RETR {n}"), mail(n)));
    }
    wider.push(("QUIT".to_owned(), "+OK\r\n".to_owned()));
    assert_eq!(run(wider).await.unwrap(), 12);
    assert_eq!(db.downloaded_pop3_uids(&id).unwrap().len(), 14);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn a_server_without_top_downloads_everything_as_before() {
    let dir = crate::perf_tests::scratch();
    let db = Database::open(&dir.join("no-top.sqlite")).unwrap();
    let id = crate::perf_tests::add_account(&db, "no-top-pop3");
    set_window(&db, Some(30));
    let dialogue = [
        ("UIDL", "+OK\r\n1 old-one\r\n.\r\n"),
        ("LIST", "+OK\r\n1 100\r\n.\r\n"),
        ("TOP 1 0", "-ERR not supported\r\n"),
        ("RETR 1", "+OK\r\nDate: Wed, 01 Jan 2020 10:00:00 +0000\r\nSubject: Old\r\n\r\nBody\r\n.\r\n"),
        ("QUIT", "+OK\r\n"),
    ];
    assert_eq!(scripted_sync(&db, &id, &dir, &dialogue).await.unwrap(), 1);
    drop(db);
    std::fs::remove_dir_all(dir).unwrap();
}
