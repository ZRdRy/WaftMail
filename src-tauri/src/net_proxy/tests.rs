use super::*;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::net::TcpListener;

fn endpoint(text: &str) -> Endpoint {
    Endpoint::parse(text).unwrap()
}

fn choice_of(mode: &str, kind: &str, host: &str, port: u16) -> NetworkProxy {
    NetworkProxy { mode: mode.into(), kind: kind.into(), host: host.into(), port }
}

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

#[test]
fn addresses_are_read_with_and_without_a_scheme() {
    assert_eq!(endpoint("127.0.0.1:7890"), Endpoint { kind: Kind::Http, host: "127.0.0.1".into(), port: 7890, auth: None });
    assert_eq!(endpoint("socks5h://127.0.0.1").port, 1080);
    assert_eq!(endpoint("socks5://[::1]:1081").address(), "[::1]:1081");
    let with_name = endpoint("http://me%40work:p%3Ass@proxy.example.test:3128/");
    assert_eq!(with_name.auth, Some(("me@work".into(), "p:ss".into())));
    assert_eq!(with_name.url().unwrap().as_str(), "http://me%40work:p%3Ass@proxy.example.test:3128/");
    // Never in a log.
    assert_eq!(format!("{with_name:?}"), "Http proxy.example.test:3128");
    assert_eq!(endpoint("socks5://127.0.0.1:7891").url().unwrap().as_str(), "socks5h://127.0.0.1:7891");
    for odd in ["", "  ", "socks4://127.0.0.1:1", "http://", "ftp://127.0.0.1"] {
        assert_eq!(Endpoint::parse(odd), None, "{odd:?}");
    }
}

#[test]
fn this_computer_and_the_local_network_never_go_through_a_proxy() {
    for host in [
        "localhost", "127.0.0.1", "::1", "[::1]", "10.1.2.3", "172.16.0.9", "192.168.1.10", "169.254.7.7", "fe80::1", "fd00::5",
        "::ffff:192.168.1.10", "nas.local", "NAS.LOCAL.", "mailserver", "app.localhost",
    ] {
        assert!(stays_local(host), "{host}");
    }
    for host in ["imap.gmail.com", "8.8.8.8", "172.32.0.1", "2606:4700::1", "local.example.com"] {
        assert!(!stays_local(host), "{host}");
    }
    let manual = choice_of("manual", "socks5", "127.0.0.1", 7891);
    assert_eq!(mail_route(&manual, Via::General, "192.168.1.10", || unreachable!()).unwrap(), None);
    assert!(http_route(&manual, Traffic::Web, &url("http://127.0.0.1:11434/v1"), || unreachable!(), || unreachable!()).is_none());
}

#[test]
fn exceptions_are_read_as_each_system_writes_them() {
    let covers = |entry: Option<Except>, host: &str| entry.unwrap().covers(host);
    // macOS and Windows.
    assert!(covers(Except::of_system("*.example.com"), "imap.example.com"));
    assert!(!covers(Except::of_system("*.example.com"), "example.com"));
    assert!(!covers(Except::of_system("example.com"), "imap.example.com"));
    assert!(covers(Except::of_system("https://Mail.Example.com"), "mail.example.com"));
    assert!(covers(Except::of_system("100.64/10"), "100.100.1.1"));
    assert!(!covers(Except::of_system("100.64/10"), "100.128.1.1"));
    assert!(covers(Except::of_system("203.0.113.*"), "203.0.113.9"));
    assert!(covers(Except::of_system("*mail*.test"), "my-mail-server.test"));
    assert!(!covers(Except::of_system("a*b*c"), "acb"));
    assert_eq!(Except::of_system("<local>"), None);
    assert_eq!(Except::of_system(" "), None);
    // NO_PROXY.
    for entry in ["example.com", ".example.com", "*.example.com"] {
        assert!(covers(Except::of_environment(entry), "imap.example.com"), "{entry}");
        assert!(covers(Except::of_environment(entry), "example.com"), "{entry}");
        assert!(!covers(Except::of_environment(entry), "notexample.com"), "{entry}");
    }
    assert!(covers(Except::of_environment("*"), "anything.test"));
    assert!(covers(Except::of_environment("203.0.113.0/24"), "203.0.113.200"));
    assert!(covers(Except::of_environment("0.0.0.0/0"), "8.8.8.8"));
    assert!(covers(Except::of_environment("2001:db8::/32"), "2001:db8:1::1"));
    assert!(!covers(Except::of_environment("2001:db8::/32"), "2001:db9::1"));
}

#[test]
fn windows_settings_name_one_proxy_or_one_for_each() {
    let one = from_windows(true, "127.0.0.1:7890", "localhost;127.*;*.corp.test;<local>", "");
    assert_eq!(one.for_mail(), Some(&endpoint("http://127.0.0.1:7890")));
    assert_eq!(one.for_web(&url("https://github.com/")), Some(endpoint("http://127.0.0.1:7890")));
    assert_eq!(one.for_web(&url("https://git.corp.test/")), None);
    let each = from_windows(true, "http=10.0.0.1:80;https=https://10.0.0.2:81; socks=10.0.0.3:82", "", "");
    assert_eq!(each.for_mail(), Some(&endpoint("socks5://10.0.0.3:82")));
    assert_eq!(each.for_web(&url("https://github.com/")), Some(endpoint("http://10.0.0.2:81")));
    assert_eq!(each.for_web(&url("http://example.com/")), Some(endpoint("http://10.0.0.1:80")));
    assert!(!from_windows(false, "127.0.0.1:7890", "", "").any());
    let script = from_windows(false, "", "", "http://proxy.test/proxy.pac");
    assert!(script.script && !script.any());
}

#[test]
fn the_environment_comes_before_the_computers_settings() {
    let vars = |list: &'static [(&'static str, &'static str)]| {
        move |name: &str| list.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string())
    };
    let system = || from_windows(true, "10.9.9.9:1", "*.kept.test", "");
    let env = Found::in_environment(vars(&[("https_proxy", "http://10.0.0.1:3128"), ("NO_PROXY", "example.com, 203.0.113.0/24")])).over(system);
    assert_eq!(env.for_web(&url("https://github.com/")), Some(endpoint("10.0.0.1:3128")));
    assert_eq!(env.for_web(&url("https://api.example.com/")), None);
    assert_eq!(env.for_web(&url("http://plain.test/")), None);
    // Only exceptions in the environment: they join the system's.
    let both = Found::in_environment(vars(&[("NO_PROXY", "example.com")])).over(system);
    assert_eq!(both.for_web(&url("https://github.com/")), Some(endpoint("10.9.9.9:1")));
    assert_eq!(both.for_web(&url("https://example.com/")), None);
    assert_eq!(both.for_web(&url("https://a.kept.test/")), None);
    // A SOCKS proxy for everything carries mail before an HTTP one.
    let all = Found::in_environment(vars(&[("ALL_PROXY", "socks5://10.0.0.5:1080"), ("HTTPS_PROXY", "10.0.0.6:80")]));
    assert_eq!(all.for_mail(), Some(&endpoint("socks5://10.0.0.5:1080")));
    assert_eq!(all.for_web(&url("https://github.com/")), Some(endpoint("10.0.0.6:80")));
}

#[test]
fn the_choice_decides_for_mail_and_the_web_follows_the_computer() {
    let system = || from_windows(true, "10.9.9.9:1", "imap.kept.test", "");
    let graph = url("https://graph.microsoft.com/v1.0/me");
    let github = url("https://github.com/");

    let direct = NetworkProxy::default();
    assert_eq!(direct.mode, "direct");
    assert_eq!(mail_route(&direct, Via::General, "imap.gmail.com", system).unwrap(), None);
    // Outlook's service, too; only a proxy given in the environment counts, as before.
    assert_eq!(http_route(&direct, Traffic::Mail(Via::General), &graph, Found::default, || unreachable!()), None);
    let env = || Found { https: Some(endpoint("10.8.8.8:2")), ..Found::default() };
    assert_eq!(http_route(&direct, Traffic::Mail(Via::General), &graph, env, || unreachable!()), Some(endpoint("10.8.8.8:2")));
    assert_eq!(http_route(&direct, Traffic::Web, &github, || unreachable!(), system), Some(endpoint("10.9.9.9:1")));

    let follow = choice_of("system", "socks5", "", 0);
    assert_eq!(mail_route(&follow, Via::General, "imap.gmail.com", system).unwrap(), Some(endpoint("10.9.9.9:1")));
    assert_eq!(mail_route(&follow, Via::General, "imap.kept.test", system).unwrap(), None);
    assert_eq!(mail_route(&follow, Via::General, "imap.gmail.com", Found::default).unwrap(), None);
    assert_eq!(http_route(&follow, Traffic::Mail(Via::General), &graph, || unreachable!(), system), Some(endpoint("10.9.9.9:1")));

    let manual = choice_of("manual", "socks5", " 127.0.0.1 ", 7891);
    let typed = Some(endpoint("socks5://127.0.0.1:7891"));
    assert_eq!(mail_route(&manual, Via::General, "imap.kept.test", system).unwrap(), typed);
    assert_eq!(http_route(&manual, Traffic::Mail(Via::General), &graph, || unreachable!(), system), typed);
    assert_eq!(http_route(&manual, Traffic::Web, &github, || unreachable!(), system), typed);
    let http = choice_of("manual", "http", "[::1]", 7890);
    assert_eq!(mail_route(&http, Via::General, "imap.gmail.com", system).unwrap().unwrap().address(), "[::1]:7890");

    // Nothing typed: an error for mail, not a direct connection.
    assert!(mail_route(&choice_of("manual", "socks5", "", 0), Via::General, "imap.gmail.com", system).is_err());
    // A choice from a later version is not one of these: direct.
    assert_eq!(mail_route(&choice_of("tor", "", "", 0), Via::General, "imap.gmail.com", system).unwrap(), None);
}

#[test]
fn a_mailbox_with_a_choice_of_its_own_goes_that_way_whatever_the_rest_does() {
    let system = || from_windows(true, "10.9.9.9:1", "imap.kept.test", "");
    let graph = url("https://graph.microsoft.com/v1.0/me");
    let computers = Some(endpoint("10.9.9.9:1"));
    let env = || Found { https: Some(endpoint("10.8.8.8:2")), ..Found::default() };
    for general in [NetworkProxy::default(), choice_of("system", "", "", 0), choice_of("manual", "socks5", "127.0.0.1", 7891), choice_of("manual", "socks5", "", 0)] {
        // Directly is directly: not even a proxy given in the environment.
        assert_eq!(mail_route(&general, Via::Direct, "imap.corp.test", || unreachable!()).unwrap(), None, "{general:?}");
        assert_eq!(http_route(&general, Traffic::Mail(Via::Direct), &graph, env, system), None, "{general:?}");
        assert_eq!(mail_route(&general, Via::System, "imap.gmail.com", system).unwrap(), computers, "{general:?}");
        assert_eq!(http_route(&general, Traffic::Mail(Via::System), &graph, Found::default, system), computers, "{general:?}");
        // The computer's exceptions, this network, and no proxy at all.
        assert_eq!(mail_route(&general, Via::System, "imap.kept.test", system).unwrap(), None, "{general:?}");
        assert_eq!(mail_route(&general, Via::System, "192.168.1.10", || unreachable!()).unwrap(), None, "{general:?}");
        assert_eq!(mail_route(&general, Via::System, "imap.gmail.com", Found::default).unwrap(), None, "{general:?}");
    }
    assert_eq!([Via::named("direct"), Via::named("system"), Via::named(""), Via::named("tor")], [Via::Direct, Via::System, Via::General, Via::General]);
}

#[test]
fn a_mailboxs_choice_is_kept_until_it_is_taken_back() {
    let mut settings = crate::models::AppSettings::default();
    // Nothing in the file until one is made, and one from before reads as none.
    let saved = serde_json::to_value(&settings).unwrap();
    assert!(saved.get("accountNetwork").is_none());
    assert!(serde_json::from_value::<crate::models::AppSettings>(saved).unwrap().account_network.is_empty());
    settings.choose_account_network("acc-1", "direct");
    settings.choose_account_network("acc-2", "system");
    settings.choose_account_network("acc-1", "system");
    let read: crate::models::AppSettings = serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
    assert_eq!(read.account_network, settings.account_network);
    assert_eq!(read.account_network.get("acc-1").map(String::as_str), Some("system"));
    settings.choose_account_network("acc-1", "");
    settings.choose_account_network("acc-2", "from a later version");
    assert!(settings.account_network.is_empty());
}

#[test]
fn settings_saved_before_the_choice_existed_connect_directly() {
    let mut saved = serde_json::to_value(crate::models::AppSettings::default()).unwrap();
    saved.as_object_mut().unwrap().remove("networkProxy").unwrap();
    let read: crate::models::AppSettings = serde_json::from_value(saved.clone()).unwrap();
    assert_eq!(read.network_proxy, NetworkProxy::default());
    // Part of it, from another version.
    saved["networkProxy"] = serde_json::json!({ "mode": "manual", "host": "127.0.0.1" });
    let read: crate::models::AppSettings = serde_json::from_value(saved).unwrap();
    assert_eq!(read.network_proxy, choice_of("manual", "socks5", "127.0.0.1", 0));
}

/// A proxy that answers one connection from a script: reads as many bytes as each step says,
/// then writes its answer. Returns its address and what it read.
async fn scripted(steps: Vec<(usize, Vec<u8>)>) -> (u16, Arc<StdMutex<Vec<u8>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let heard = Arc::new(StdMutex::new(Vec::new()));
    let kept = heard.clone();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        for (count, answer) in steps {
            let mut read = vec![0; count];
            if socket.read_exact(&mut read).await.is_err() {
                return;
            }
            kept.lock().unwrap().extend_from_slice(&read);
            socket.write_all(&answer).await.unwrap();
        }
    });
    (port, heard)
}

fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

#[tokio::test]
async fn socks5_asks_for_the_name_and_leaves_the_servers_words_alone() {
    let ask = joined(&[&[5, 1, 0, 3, 14], b"imap.gmail.com", &993u16.to_be_bytes()]);
    // The mail server's greeting comes in the same breath as the proxy's answer.
    let answer = joined(&[&[5, 0, 0, 1, 1, 2, 3, 4, 0, 9], b"* OK ready"]);
    let (port, heard) = scripted(vec![(3, vec![5, 0]), (ask.len(), answer)]).await;
    let proxy = endpoint(&format!("socks5://127.0.0.1:{port}"));
    let mut tcp = proxy.connect("imap.gmail.com", 993).await.unwrap();
    let mut greeting = [0; 10];
    tcp.read_exact(&mut greeting).await.unwrap();
    assert_eq!(&greeting, b"* OK ready");
    assert_eq!(*heard.lock().unwrap(), joined(&[&[5, 1, 0], &ask]));
}

#[tokio::test]
async fn socks5_gives_the_name_and_password_and_reads_a_named_answer() {
    let login = joined(&[&[1, 2], b"me", &[3], b"p:s"]);
    let ask = joined(&[&[5, 1, 0, 1, 8, 8, 8, 8], &25u16.to_be_bytes()]);
    let (port, heard) = scripted(vec![
        (4, vec![5, 2]),
        (login.len(), vec![1, 0]),
        (ask.len(), joined(&[&[5, 0, 0, 3, 5], b"proxy", &[0, 1]])),
    ])
    .await;
    let proxy = endpoint(&format!("socks5://me:p%3As@127.0.0.1:{port}"));
    proxy.connect("8.8.8.8", 25).await.unwrap();
    assert_eq!(*heard.lock().unwrap(), joined(&[&[5, 2, 0, 2], &login, &ask]));
}

#[tokio::test]
async fn an_http_proxy_is_asked_to_connect() {
    let ask = b"CONNECT smtp.gmail.com:465 HTTP/1.1\r\nHost: smtp.gmail.com:465\r\nProxy-Authorization: Basic bWU6cHc=\r\n\r\n";
    let answer = b"HTTP/1.1 200 Connection established\r\nVia: test\r\n\r\n220 ready".to_vec();
    let (port, heard) = scripted(vec![(ask.len(), answer)]).await;
    let mut tcp = endpoint(&format!("http://me:pw@127.0.0.1:{port}")).connect("smtp.gmail.com", 465).await.unwrap();
    let mut greeting = [0; 9];
    tcp.read_exact(&mut greeting).await.unwrap();
    assert_eq!(&greeting, b"220 ready");
    assert_eq!(*heard.lock().unwrap(), ask);
}

#[tokio::test]
async fn what_went_wrong_names_the_proxy() {
    // Each request is read whole before the answer. Windows resets a connection that is closed
    // with something unread, and drops an answer that has already arrived.
    let whole = "CONNECT imap.gmail.com:993 HTTP/1.1\r\nHost: imap.gmail.com:993\r\n\r\n".len();
    let said = |text: &str, answer: &'static [u8], read: usize| {
        let text = text.to_owned();
        async move {
            let (port, _) = scripted(vec![(read, answer.to_vec())]).await;
            let error = endpoint(&format!("{text}://127.0.0.1:{port}")).connect("imap.gmail.com", 993).await.unwrap_err();
            error.replace(&port.to_string(), "PORT")
        }
    };
    assert_eq!(said("http", b"HTTP/1.1 403 Forbidden\r\n\r\n", whole).await, "代理 127.0.0.1:PORT 没有连上 imap.gmail.com:993（403）");
    assert_eq!(said("http", b"HTTP/1.1 407 Auth\r\n\r\n", whole).await, "代理 127.0.0.1:PORT 要求用户名和密码，或者拒绝了它们");
    assert_eq!(said("http", b"\x05\xff\x00\x00\x00", whole).await, "代理 127.0.0.1:PORT 不是 HTTP 代理，请检查代理类型和端口");
    assert_eq!(said("socks5", b"HTTP/1.1 400 Bad Request\r\n\r\n", 3).await, "代理 127.0.0.1:PORT 不是 SOCKS5 代理，请检查代理类型和端口");
    assert_eq!(said("socks5", b"\x05\xff", 3).await, "代理 127.0.0.1:PORT 要求用户名和密码，或者拒绝了它们");
    assert_eq!(said("socks5", b"", 3).await, "代理 127.0.0.1:PORT 断开了连接，请检查代理类型是否选对");
    // Nothing listens there.
    let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let error = endpoint(&format!("127.0.0.1:{port}")).connect("imap.gmail.com", 993).await.unwrap_err();
    assert_eq!(error, format!("无法连接代理 127.0.0.1:{port}，请确认代理软件正在运行，地址和端口正确"));
}

#[tokio::test]
async fn socks5_says_why_it_did_not_connect() {
    let ask = 3 + 2 + 14 + 2;
    let (port, _) = scripted(vec![(3, vec![5, 0]), (ask, vec![5, 5, 0, 1])]).await;
    let error = endpoint(&format!("socks5://127.0.0.1:{port}")).connect("imap.gmail.com", 993).await.unwrap_err();
    assert_eq!(error, format!("代理 127.0.0.1:{port} 没有连上 imap.gmail.com:993（SOCKS 5）"));
}

/// The computer's own settings are read without an error, whatever they are.
#[test]
fn the_computers_settings_can_be_read() {
    let found = system::read();
    for proxy in [&found.https, &found.http, &found.all].into_iter().flatten() {
        assert!(!proxy.host.is_empty() && proxy.port != 0);
    }
}
