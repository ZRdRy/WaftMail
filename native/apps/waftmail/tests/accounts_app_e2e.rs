//! The native window's ways in to 添加邮箱账号, its 本地存储 panel and the changes waiting for
//! review, end to end against loopback mail servers, pressed with real clicks and keys
//! (src/app/mail/accounts_e2e.rs drives the window; src/app/mail/probe.rs clicks):
//!
//! - `ways_in_storage_and_review`: 添加邮箱账号 opens by itself on the empty data folder, then
//!   from the sidebar's 添加邮箱, the account popover, the palette ("tjzh") and Settings › 账号;
//!   本地存储's two cleanups show their three outcomes (已释放 …, 已清理本地内容…, 当前没有可清理的
//!   本地副本); an archive whose confirmation is lost waits for review and 采用服务器状态
//!   settles it, the mail left where the server put it.
//! - `review_retry_sends_a_refused_star`: a star the server refuses five times waits for
//!   review; 重新提交 sends it once the server takes flags again (about three minutes, the
//!   desktop's own retry intervals).
//! - Both add the mailbox with Return in the password field, its last word composed in an
//!   input method first (Return while composing adds nothing).
//! - `receive_only_is_stored_and_tagged`: 仅收信，不配置 SMTP ticked with a click hides the SMTP
//!   fields, 测试收信连接 passes on the IMAP server alone, clearing the box brings the fields
//!   back; the mailbox is stored receiving only (no outgoing server) and syncs, one added with
//!   the box clear keeps its SMTP server, and Settings › 账号 tags only the first. The SMTP
//!   server sees no login until the second mailbox is added.
//! - `mail_goes_through_the_proxy_set_in_general`: 通用's 网络代理 typed and saved; a mailbox
//!   whose servers only that proxy can find is added, syncs and answers 测试连接.
//! - `group_suggestions_take_return_and_click`: on the sample mailboxes (`--seed`, no servers),
//!   编辑邮箱's 邮箱分组 suggests the groups saved; Return takes the highlighted one, a click
//!   another, and 保存资料 saves it.
//!
//! Nothing leaves the machine: the servers listen on 127.0.0.1 with a certificate authority
//! made for this run, which only this test build trusts; the password stays in memory.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;
#[path = "../../../crates/waftmail-core/tests/support/test_proxy.rs"]
mod test_proxy;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mock_servers::{ImapFolder, ImapMessage, MockImap, MockSmtp, TestTls};

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";

fn mail(id: &str, from: &str, subject: &str, date: &str, body: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

/// A mail with one attachment of `data` (which may be empty).
fn mail_with_attachment(id: &str, subject: &str, date: &str, name: &str, data: &[u8]) -> Vec<u8> {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(data);
    format!(
        "From: Frank <frank@example.test>\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
         See the attachment.\r\n--b1\r\nContent-Type: application/octet-stream; name=\"{name}\"\r\n\
         Content-Disposition: attachment; filename=\"{name}\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{data}\r\n--b1--\r\n"
    )
    .into_bytes()
}

struct Servers {
    _runtime: tokio::runtime::Runtime,
    imap: MockImap,
    _smtp: MockSmtp,
    root: std::path::PathBuf,
    ca: std::path::PathBuf,
    acks: std::path::PathBuf,
}

fn servers(name: &str) -> Servers {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", uuid::Uuid::new_v4()));
    let acks = root.join("acks");
    std::fs::create_dir_all(&acks).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let now = chrono::Utc::now().to_rfc2822();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 31),
        ImapFolder::new("Sent", r"\Sent", 32),
        ImapFolder::new("Drafts", r"\Drafts", 33),
        ImapFolder::new("Trash", r"\Trash", 34),
        ImapFolder::new("Junk", r"\Junk", 35),
        ImapFolder::new("Archive", r"\Archive", 36),
    ];
    folders[0].add(mail("plan@example.test", "Alice <alice@example.test>", "Quarterly plan", &now, "Can you look at the plan?"), &[]);
    // Older than the 30-day range the run sets, with a body large enough that removing it
    // gives pages back to the file system.
    let figures: String = (0..4000).map(|i| format!("Line {i:04}: figures for the year, region {} and quarter {}\n", i % 17, i % 4)).collect();
    folders[0].add(mail("old@example.test", "Dora <dora@example.test>", "Old report", "Mon, 15 Jan 2024 09:00:00 +0000", &figures), &[]);
    folders[0].add(mail_with_attachment("empty@example.test", "Empty note", &now, "empty.txt", b""), &[]);
    folders[0].add(mail_with_attachment("budget@example.test", "Budget sheet", &now, "budget.csv", b"quarter,amount\nQ1,1200\n"), &[]);
    let imap = runtime.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = runtime.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    Servers { _runtime: runtime, imap, _smtp: smtp, root, ca, acks }
}

/// Runs the app with `demo`, doing what it asks on the servers (`answer` gets each
/// `[accounts-e2e] … now` line and returns the answer's file name), until it quits.
fn run(servers: &Servers, demo: &str, limit: Duration, answer: impl Fn(&str) -> Option<&'static str> + Send + 'static) -> Vec<String> {
    let demo = format!("{demo}:{}:{}", servers.imap.addr.port(), servers._smtp.addr.port());
    run_demo(servers, &demo, limit, answer)
}

/// `run` with the ports already in `demo`.
fn run_demo(servers: &Servers, demo: &str, limit: Duration, answer: impl Fn(&str) -> Option<&'static str> + Send + 'static) -> Vec<String> {
    let mut command = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()));
    command
        .arg("--data-dir")
        .arg(servers.root.join("data"))
        .args(["--lang", "zh-CN", "--demo", demo])
        .env("SSL_CERT_FILE", &servers.ca)
        .env("WAFT_E2E_ACK_DIR", &servers.acks);
    run_app(command, &servers.acks, Some(&servers.imap), limit, answer)
}

/// Runs the app as `command` says until it quits, answering its requests (see `run`); it
/// must print `[accounts-e2e] PASS` and exit successfully.
fn run_app(
    mut command: Command,
    acks: &Path,
    imap: Option<&MockImap>,
    limit: Duration,
    answer: impl Fn(&str) -> Option<&'static str> + Send + 'static,
) -> Vec<String> {
    // Another test's window taking focus sends FieldEvent::Blurred to 邮箱分组,
    // dismissing its suggestions even when the typed text is still in the field.
    // Keep the real windows exclusive and start each timeout after its turn begins.
    static SCREEN: Mutex<()> = Mutex::new(());
    let _screen = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    let mut child = command.stdout(Stdio::piped()).spawn().expect("start the app");
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader = {
        let (stdout, lines, acks) = (child.stdout.take().unwrap(), lines.clone(), acks.to_path_buf());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                if let Some(what) = line.strip_prefix("[accounts-e2e] ").and_then(|l| l.strip_suffix(" now")) {
                    if let Some(name) = answer(what) {
                        std::fs::write(acks.join(name), b"done").unwrap();
                    }
                }
                lines.lock().unwrap().push(line);
            }
        })
    };
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the app did not finish: {:#?}", lines.lock().unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    reader.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    if !status.success() {
        // Only counts: the loopback command log also contains LOGIN arguments.
        if let Some(state) = imap.and_then(|server| server.state.try_lock().ok()) {
            println!("[accounts-e2e] FETCH requests {} flushed {}", state.count("UID FETCH"), state.fetch_replies);
        }
    }
    assert!(status.success() && lines.iter().any(|l| l == "[accounts-e2e] PASS"), "{status}: {lines:#?}");
    lines
}

fn holds(message: &ImapMessage, id: &str) -> bool {
    String::from_utf8_lossy(&message.raw).contains(id)
}

#[test]
fn ways_in_storage_and_review() {
    let servers = servers("accounts-app-e2e");
    let state = servers.imap.state.clone();
    let lines = run(&servers, "mail-accounts-e2e", Duration::from_secs(300), move |what| {
        let mut state = state.lock().unwrap();
        match what {
            // The budget mail leaves the server (as if deleted elsewhere): its attachment can
            // no longer be downloaded again, so cleanup keeps it.
            "hide the budget mail" => {
                state.folder_mut("INBOX").unwrap().messages.retain(|m| !holds(m, "budget@example.test"));
                Some("hidden")
            }
            "drop the next move reply" => {
                state.lose_next_move_reply = true;
                Some("move")
            }
            _ => None,
        }
    });
    for way in ["the sidebar's 添加邮箱", "the popover's 添加邮箱账号…", "the palette's 添加新邮箱账号", "Settings › 账号's 添加邮箱账号"] {
        assert!(lines.iter().any(|l| l.contains(&format!("{way} opened 添加邮箱账号"))), "{way}: {lines:#?}");
    }
    let state = servers.imap.state.lock().unwrap();
    // The move went through once before the connection dropped; 采用服务器状态 sent nothing
    // more: the mail is in Archive, once.
    assert!(!state.lose_next_move_reply, "the move's confirmation was lost");
    assert_eq!(state.count("UID MOVE"), 1, "{:?}", state.log);
    assert!(!state.folder("INBOX").unwrap().messages.iter().any(|m| holds(m, "plan@example.test")));
    assert_eq!(state.folder("Archive").unwrap().messages.iter().filter(|m| holds(m, "plan@example.test")).count(), 1);
    // The cleanups asked the server which copies it still has.
    assert!(state.log.iter().any(|c| c.starts_with("UID SEARCH BEFORE")), "{:?}", state.log);
    drop(state);
    let _ = std::fs::remove_dir_all(&servers.root);
}

#[test]
fn receive_only_is_stored_and_tagged() {
    let servers = servers("receive-only-e2e");
    let smtp = servers._smtp.state.clone();
    // The SMTP logins when the app asked: after the 仅收信 mailbox, after the other one.
    let logins = Arc::new(Mutex::new(Vec::<(String, usize)>::new()));
    let seen = logins.clone();
    let lines = run(&servers, "mail-receive-only-e2e", Duration::from_secs(180), move |what| {
        seen.lock().unwrap().push((what.to_owned(), smtp.lock().unwrap().logins));
        match what {
            "the 仅收信 mailbox is added" => Some("receive-only"),
            "the mailbox that sends is added" => Some("sending"),
            "sending is turned on" => Some("sending-on"),
            "sending is turned off" => Some("sending-off"),
            _ => None,
        }
    });
    let logins = logins.lock().unwrap().clone();
    {
        let state = servers.imap.state.lock().unwrap();
        assert!(state.folder("bills/tax").is_some());
        assert!(state.folder("tax").is_none());
    }
    // 测试收信连接 and adding the 仅收信 mailbox never reached the SMTP server; adding the other
    // one checked its SMTP sign-in.
    assert_eq!(logins.first(), Some(&("the 仅收信 mailbox is added".to_owned(), 0)), "{logins:?}");
    assert!(logins.get(1).is_some_and(|(what, n)| what == "the mailbox that sends is added" && *n >= 1), "{logins:?}");
    // 开启发信 signed in to the SMTP server before it was saved; turning sending off didn't.
    let [.., (_, added), (on, verified), (off, after)] = logins.as_slice() else { panic!("{logins:?}") };
    assert_eq!((on.as_str(), off.as_str()), ("sending is turned on", "sending is turned off"), "{logins:?}");
    assert_eq!((*verified, *after), (added + 1, added + 1), "{logins:?}");
    for step in [
        "测试收信连接 passed",
        "stored without an outgoing server and synced",
        "kept its SMTP server",
        "tagged the 仅收信 mailbox and not the other",
        "an SMTP server that didn't answer was not saved",
        "开启发信 verified the SMTP server",
        "sending switched off again",
    ] {
        assert!(lines.iter().any(|l| l.contains(step)), "{step}: {lines:#?}");
    }
    assert!(servers._smtp.state.lock().unwrap().messages.is_empty());
    let _ = std::fs::remove_dir_all(&servers.root);
}

#[test]
fn mail_goes_through_the_proxy_set_in_general() {
    let servers = servers("proxy-e2e");
    let routes = [("imap.mail.test:993", servers.imap.addr.port()), ("smtp.mail.test:465", servers._smtp.addr.port())];
    let proxy = servers._runtime.block_on(test_proxy::TestProxy::start(routes.map(|(name, port)| (name.to_owned(), port)).into()));
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let lines = run_demo(&servers, &format!("mail-proxy-e2e:{}:{closed}", proxy.port), Duration::from_secs(180), |_| None);
    for step in [
        "the proxy typed is not used before 保存",
        "a mailbox was added and synced through the proxy",
        "测试连接 reached the mailbox's server",
        "a proxy that isn't there is named",
        "直接连接 and back kept the proxy's address",
        "直接连接 for one mailbox left the proxy out",
        "跟随通用设置 synced through the proxy again",
    ] {
        assert!(lines.iter().any(|l| l.contains(step)), "{step}: {lines:#?}");
    }
    assert!(proxy.asked_for("socks5 imap.mail.test:993") >= 2 && proxy.asked_for("socks5 smtp.mail.test:465") >= 1, "{:?}", proxy.asked.lock().unwrap());
    assert!(servers._smtp.state.lock().unwrap().logins >= 1);
    proxy.task.abort();
    let _ = std::fs::remove_dir_all(&servers.root);
}

#[test]
fn review_retry_sends_a_refused_star() {
    let servers = servers("review-retry-e2e");
    let state = servers.imap.state.clone();
    run(&servers, "mail-review-retry-e2e", Duration::from_secs(480), move |what| {
        let mut state = state.lock().unwrap();
        match what {
            "refuse flag changes" => {
                state.refuse_store = true;
                Some("refuse")
            }
            "take flag changes again" => {
                state.refuse_store = false;
                Some("take")
            }
            _ => None,
        }
    });
    let state = servers.imap.state.lock().unwrap();
    let refused = state.log.iter().filter(|c| c.starts_with("UID STORE") && c.contains(r"\Flagged")).count();
    assert!(refused >= 6, "five refusals and the retry: {:?}", state.log);
    let plan = state.folder("INBOX").unwrap().messages.iter().find(|m| holds(m, "plan@example.test")).unwrap();
    assert!(plan.flags.contains(r"\Flagged"), "{:?}", plan.flags);
    drop(state);
    let _ = std::fs::remove_dir_all(&servers.root);
}

#[test]
fn group_suggestions_take_return_and_click() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("groups-app-e2e-{}", uuid::Uuid::new_v4()));
    let acks = root.join("acks");
    std::fs::create_dir_all(&acks).unwrap();
    let mut command = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()));
    command.arg("--data-dir").arg(root.join("data")).args(["--seed", "--lang", "zh-CN", "--demo", "mail-groups-e2e"]);
    let lines = run_app(command, &acks, None, Duration::from_secs(120), |_| None);
    for step in ["Return took home", "a click took work", "保存资料 put"] {
        assert!(lines.iter().any(|l| l.contains(step)), "{step}: {lines:#?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
