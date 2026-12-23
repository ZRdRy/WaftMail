//! 网络代理 end to end through `Core`: the mail servers have names nobody can look up
//! (`imap.mail.test`), which only the test's proxies know, so whatever arrives went through one.
//! Receiving (IMAP with IDLE, POP3), sending (TLS and STARTTLS), a request to a web service,
//! switching between proxies while mail is waited for, and what is said when the proxy is gone.
//! Then 网络连接 of one mailbox: directly or through the computer's proxy (the test's, given in
//! the environment) while the rest goes another way, and with it from the moment it is added.
//!
//! Nothing leaves the machine: servers and proxies listen on 127.0.0.1. The choice of proxy is
//! the process's, so everything runs in this one test.

#[path = "support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;
#[path = "support/test_proxy.rs"]
mod test_proxy;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use futures::executor::block_on;
use mock_servers::{ImapFolder, MockImap, MockPop3, MockSmtp, TestTls};
use test_proxy::TestProxy;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use waftmail_core::models::{
    AddPasswordAccountRequest, ComposeRequest, NetworkProxy, Pop3Config, Pop3Security, ProviderKind, SendOutcome, ServerConfig,
};
use waftmail_core::{Core, MailOptions, ThreadQuery};

const USER: &str = "reader@mail.test";
const POP_USER: &str = "pop-reader@mail.test";
const PASSWORD: &str = "loopback-app-password";
const WAIT: Duration = Duration::from_secs(30);

fn mail(id: &str, subject: &str) -> Vec<u8> {
    let date = chrono::Utc::now().to_rfc2822();
    format!(
        "From: Alice <alice@mail.test>\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nHello.\r\n"
    )
    .into_bytes()
}

fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(started.elapsed() < WAIT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// 手动设置 with `proxy`'s address.
fn choice(proxy: &TestProxy, kind: &str) -> NetworkProxy {
    NetworkProxy { mode: "manual".into(), kind: kind.into(), host: "127.0.0.1".into(), port: proxy.port }
}

/// An SMTP server that starts in the clear and wants STARTTLS: enough of one to sign in.
async fn starttls_smtp(tls: &TestTls) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let acceptor = tls.acceptor_for(&["smtp.mail.test"]);
    tokio::spawn(async move {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { return };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let mut plain = BufReader::new(tcp);
                plain.write_all(b"220 mock ESMTP\r\n").await?;
                loop {
                    let mut line = String::new();
                    if plain.read_line(&mut line).await? == 0 {
                        return Ok(());
                    }
                    if line.starts_with("STARTTLS") {
                        plain.write_all(b"220 go ahead\r\n").await?;
                        break;
                    }
                    assert!(!line.starts_with("AUTH"), "no password before TLS");
                    plain.write_all(b"250-mock\r\n250 STARTTLS\r\n").await?;
                }
                let mut secure = BufReader::new(acceptor.accept(plain.into_inner()).await?);
                loop {
                    let mut line = String::new();
                    if secure.read_line(&mut line).await? == 0 {
                        return std::io::Result::Ok(());
                    }
                    let answer: &[u8] = match line.split(' ').next().unwrap_or_default().trim() {
                        "EHLO" => b"250-mock\r\n250 AUTH PLAIN\r\n",
                        "AUTH" => b"235 welcome\r\n",
                        _ => b"221 bye\r\n",
                    };
                    secure.write_all(answer).await?;
                }
            });
        }
    });
    port
}

#[test]
fn mail_goes_through_the_proxy_chosen_and_never_around_it() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("network-proxy-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    // Before any TLS connection: the mail code reads its trust anchors once.
    std::env::set_var("SSL_CERT_FILE", &ca);

    let servers = tokio::runtime::Runtime::new().unwrap();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 11),
        ImapFolder::new("Sent", r"\Sent", 12),
        ImapFolder::new("Drafts", r"\Drafts", 13),
        ImapFolder::new("Trash", r"\Trash", 14),
    ];
    folders[0].add(mail("m1@mail.test", "Through the proxy"), &[]);
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let pop_smtp = servers.block_on(MockSmtp::start(&tls, POP_USER, PASSWORD));
    let pop3 = servers.block_on(MockPop3::start(&tls, POP_USER, PASSWORD, vec![("uidl-1".into(), mail("p1@mail.test", "Kept there"))]));
    let submission = servers.block_on(starttls_smtp(&tls));
    let routes: HashMap<String, u16> = [
        ("imap.mail.test:993", imap.addr.port()),
        ("smtp.mail.test:465", smtp.addr.port()),
        ("smtp.mail.test:587", submission),
        ("pop.mail.test:995", pop3.addr.port()),
        ("smtp.mail.test:2465", pop_smtp.addr.port()),
    ]
    .map(|(name, port)| (name.to_owned(), port))
    .into();
    let one = servers.block_on(TestProxy::start(routes.clone()));
    let two = servers.block_on(TestProxy::start(routes));

    let core = Core::open(root.join("data")).unwrap();
    core.start_mail(MailOptions::default()).unwrap();
    let choose = |choice: NetworkProxy| core.update_settings(move |s| s.network_proxy = choice).unwrap();
    let config = ServerConfig {
        imap_host: "imap.mail.test".into(),
        imap_port: 993,
        imap_tls: true,
        pop3: None,
        receive_only: false,
        smtp_host: "smtp.mail.test".into(),
        smtp_port: 465,
        smtp_tls: "tls".into(),
        needs_imap_id: false,
        oauth_client_id: None,
        login_name: None,
    };
    let test = |config: &ServerConfig| {
        block_on(core.test_connection(config.clone(), USER, PASSWORD, Some(ProviderKind::CustomImap))).unwrap()
    };

    // Directly, as every installation starts: nobody asks the proxies, and the names are unknown.
    assert_eq!(core.settings().unwrap().network_proxy, NetworkProxy::default());
    let direct = test(&config);
    assert!(!direct.ok && !direct.message.contains("代理 127"), "{}", direct.message);
    assert!(one.asked.lock().unwrap().is_empty());

    // SOCKS5: the connection test, with SMTP over TLS and with STARTTLS.
    choose(choice(&one, "socks5"));
    let checked = test(&config);
    assert!(checked.ok, "{}", checked.message);
    assert_eq!((one.asked_for("socks5 imap.mail.test:993"), one.asked_for("socks5 smtp.mail.test:465")), (1, 1));
    let checked = test(&ServerConfig { smtp_port: 587, smtp_tls: "starttls".into(), ..config.clone() });
    assert!(checked.ok, "{}", checked.message);
    assert_eq!(one.asked_for("socks5 smtp.mail.test:587"), 1);

    // An account added, synced and sent from.
    let add = |email: &str, config: ServerConfig| {
        block_on(core.add_password_account(AddPasswordAccountRequest {
            provider: ProviderKind::CustomImap,
            email: email.into(),
            display_name: Some("Reader".into()),
            password: PASSWORD.into(),
            color: None,
            server_config: config,
        }))
    };
    let account = add(USER, config.clone()).unwrap();
    let listed = |subject: &str| {
        let threads = core.list_threads(&ThreadQuery::role("inbox")).unwrap();
        threads.iter().any(|t| t.subject == subject).then_some(())
    };
    wait_for("the first sync", || listed("Through the proxy"));
    let letter = |subject: &str| ComposeRequest {
        account_id: account.id.clone(),
        to: vec!["alice@mail.test".into()],
        cc: vec![],
        bcc: vec![],
        subject: subject.into(),
        html_body: "<p>Hi</p>".into(),
        text_body: "Hi".into(),
        in_reply_to: None,
        references: None,
        thread_id: None,
        draft_id: None,
        attachments: vec![],
    };
    let before = one.asked_for("socks5 smtp.mail.test:465");
    let sent = block_on(core.send_message(letter("Sent through SOCKS5"))).unwrap();
    assert_eq!(sent.outcome, SendOutcome::Sent, "{}", sent.detail);
    assert_eq!(one.asked_for("socks5 smtp.mail.test:465"), before + 1);
    assert_eq!(smtp.state.lock().unwrap().messages.len(), 1);

    // The other proxy, over HTTP, while the first holds the connection new mail is waited on:
    // that one is made again at once, and new mail is heard through it.
    wait_for("the wait for new mail", || (imap.idling.load(std::sync::atomic::Ordering::SeqCst) > 0).then_some(()));
    let asked_before = one.asked.lock().unwrap().len();
    choose(choice(&two, "http"));
    wait_for("the connection made again", || (two.asked_for("http imap.mail.test:993") >= 2).then_some(()));
    std::thread::sleep(Duration::from_millis(500));
    imap.deliver_to_inbox(mail("m2@mail.test", "Heard through the other proxy"));
    wait_for("the new mail", || listed("Heard through the other proxy"));
    assert_eq!(one.asked.lock().unwrap().len(), asked_before, "nothing more through the first proxy");

    // POP3 through it.
    let pop_config = ServerConfig {
        imap_host: String::new(),
        imap_port: 0,
        pop3: Some(Pop3Config { host: "pop.mail.test".into(), port: 995, security: Pop3Security::Tls }),
        smtp_port: 2465,
        ..config.clone()
    };
    let pop_account = add(POP_USER, pop_config).unwrap();
    wait_for("the POP3 mail", || listed("Kept there"));
    assert!(two.asked_for("http pop.mail.test:995") > 0 && two.asked_for("http smtp.mail.test:2465") > 0);

    // 测试连接: every mailbox's server answers through a working proxy…
    let answers = block_on(core.try_proxy(choice(&one, "socks5"))).unwrap();
    let mut hosts: Vec<_> = answers.iter().map(|a| (a.host.as_str(), a.answered.is_ok())).collect();
    hosts.sort();
    assert_eq!(hosts, [("imap.mail.test", true), ("pop.mail.test", true)], "{answers:?}");
    // …trying it doesn't choose it…
    assert_eq!(core.settings().unwrap().network_proxy, choice(&two, "http"));
    // …and a port nothing listens on is named.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let nowhere = NetworkProxy { port: closed, ..choice(&one, "socks5") };
    for answer in block_on(core.try_proxy(nowhere)).unwrap() {
        let error = answer.answered.unwrap_err();
        assert!(error.starts_with(&format!("无法连接代理 127.0.0.1:{closed}")), "{error}");
    }

    // The proxy stops: receiving and sending say so, and nothing goes around it.
    block_on(core.remove_account(&pop_account.id)).unwrap();
    two.task.abort();
    wait_for("the proxy to stop", || std::net::TcpStream::connect(("127.0.0.1", two.port)).is_err().then_some(()));
    let failed = test(&config);
    let gone = format!("无法连接代理 127.0.0.1:{}", two.port);
    assert!(!failed.ok && failed.message.contains(&gone), "{}", failed.message);
    let unsent = block_on(core.send_message(letter("Not sent"))).unwrap();
    assert_eq!(unsent.outcome, SendOutcome::Failed, "known not to have been sent: {}", unsent.detail);
    assert!(unsent.detail.contains(&gone), "{}", unsent.detail);
    assert_eq!(smtp.state.lock().unwrap().messages.len(), 1);

    // Back to the first: mail comes in again, without a restart.
    choose(choice(&one, "http"));
    imap.deliver_to_inbox(mail("m3@mail.test", "Back again"));
    wait_for("mail through the first proxy again", || listed("Back again"));
    assert!(one.asked_for("http imap.mail.test:993") > 0);

    // 网络连接, one mailbox at a time. The computer's proxy is a third one.
    let computers = {
        let routes = [("imap.mail.test:993", imap.addr.port()), ("smtp.mail.test:465", smtp.addr.port()), ("pop.mail.test:995", pop3.addr.port()), ("smtp.mail.test:2465", pop_smtp.addr.port())];
        servers.block_on(TestProxy::start(routes.map(|(name, port)| (name.to_owned(), port)).into()))
    };
    for name in ["ALL_PROXY", "all_proxy"] {
        std::env::set_var(name, format!("socks5://127.0.0.1:{}", computers.port));
    }
    let own = |id: &str, network: &'static str| {
        let id = id.to_owned();
        core.update_settings(move |s| s.choose_account_network(&id, network)).unwrap()
    };
    let asked = |proxy: &TestProxy| proxy.asked.lock().unwrap().len();
    // Directly: nobody is asked any more, and the names are unknown again. The connection new
    // mail was waited on is given up too.
    own(&account.id, "direct");
    std::thread::sleep(Duration::from_millis(500));
    let before = asked(&one);
    block_on(core.sync_account(Some(&account.id))).unwrap_err();
    let unsent = block_on(core.send_message(letter("Not sent directly"))).unwrap();
    assert_eq!(unsent.outcome, SendOutcome::Failed, "{}", unsent.detail);
    assert!(!unsent.detail.contains("代理"), "{}", unsent.detail);
    assert_eq!((asked(&one), asked(&computers)), (before, 0));
    // Long enough for the sync in the background to fail too, which makes it wait for minutes.
    std::thread::sleep(Duration::from_secs(3));
    // The rest still goes as 通用 says, and 测试连接 there leaves this mailbox out.
    assert!(test(&config).ok);
    assert!(asked(&one) > before);
    assert!(block_on(core.try_proxy(choice(&one, "http"))).unwrap().is_empty());

    // Through the computer's proxy: receiving, the wait for new mail, and sending.
    own(&account.id, "system");
    let before = asked(&one);
    block_on(core.sync_account(Some(&account.id))).unwrap();
    wait_for("the wait for new mail through the computer's proxy", || (imap.idling.load(std::sync::atomic::Ordering::SeqCst) > 0).then_some(()));
    imap.deliver_to_inbox(mail("m4@mail.test", "Through the computer's proxy"));
    wait_for("mail through the computer's proxy", || listed("Through the computer's proxy"));
    let sent = block_on(core.send_message(letter("Sent through the computer's proxy"))).unwrap();
    assert_eq!(sent.outcome, SendOutcome::Sent, "{}", sent.detail);
    assert!(computers.asked_for("socks5 smtp.mail.test:465") >= 1);
    assert_eq!(asked(&one), before, "nothing through the proxy in 通用");

    // One added with a choice of its own: tried, checked and synced that way, while mail in
    // general goes directly, which would not find it.
    choose(NetworkProxy::default());
    let quiet = asked(&one);
    let pop_config = ServerConfig {
        imap_host: String::new(),
        imap_port: 0,
        pop3: Some(Pop3Config { host: "pop.mail.test".into(), port: 995, security: Pop3Security::Tls }),
        smtp_port: 2465,
        ..config.clone()
    };
    let over = |network: &str| {
        block_on(core.test_connection_over(network, pop_config.clone(), POP_USER, PASSWORD, Some(ProviderKind::CustomImap))).unwrap()
    };
    assert!(!over("").ok && !over("direct").ok);
    let checked = over("system");
    assert!(checked.ok, "{}", checked.message);
    let request = || AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: POP_USER.into(),
        display_name: Some("Reader".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: pop_config.clone(),
    };
    block_on(core.add_password_account_over("", request())).unwrap_err();
    assert_eq!(core.settings().unwrap().account_network.len(), 1, "nothing kept of the one refused");
    let before = computers.asked_for("socks5 pop.mail.test:995");
    let added = block_on(core.add_password_account_over("system", request())).unwrap();
    assert_eq!(core.settings().unwrap().account_network.get(&added.id).map(String::as_str), Some("system"));
    wait_for("the sync of the one added", || {
        let synced = core.list_accounts().unwrap().iter().any(|a| a.id == added.id && a.last_synced_at.is_some());
        (synced && computers.asked_for("socks5 pop.mail.test:995") > before + 1).then_some(())
    });
    assert_eq!(asked(&one), quiet);

    // Its choice goes with the mailbox; the other's stays.
    block_on(core.remove_account(&added.id)).unwrap();
    let left = core.settings().unwrap().account_network;
    assert_eq!(left.into_iter().collect::<Vec<_>>(), [(account.id.clone(), "system".to_owned())]);

    block_on(core.remove_account(&account.id)).unwrap();
    assert!(core.settings().unwrap().account_network.is_empty());
    drop(core);
    let _ = std::fs::remove_dir_all(&root);
}
