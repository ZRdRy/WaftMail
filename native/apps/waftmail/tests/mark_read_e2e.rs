//! 全部已读 end to end against two loopback IMAP servers: the app is started on a new data
//! directory with `--demo mark-read-e2e` (src/app/mark_read_e2e.rs), which adds an account on
//! each and presses 全部已读 in one scope after another (A's Inbox, its 撤销, A's label
//! "Projects", the Inbox of both, then again with nothing left). At last it opens the mail of
//! B's label one by one and watches the number beside it. After each step it waits until the
//! change has been sent and asks this test, which checks the \Seen flag of every message on both
//! servers: exactly that scope changed, nothing else.
//!
//! Nothing leaves the machine: the servers listen on 127.0.0.1 with a certificate authority
//! made for this run, which only this test build trusts (`SSL_CERT_FILE`); the passwords stay in
//! memory. The window opens on the screen for the length of the run.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

const PASSWORD: &str = "loopback-app-password";
const USERS: [&str; 2] = ["alpha@example.test", "beta@example.test"];

fn mail(user: &str, id: &str, subject: &str, date: &str) -> Vec<u8> {
    format!(
        "From: Sender <sender@example.test>\r\nTo: {user}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nAbout {subject}.\r\n"
    )
    .into_bytes()
}

/// Each server's folders: three unread and one read in the Inbox, one unread in the archive,
/// two unread in the folder "Projects" (a label in the app).
fn folders(user: &str, tag: &str) -> Vec<ImapFolder> {
    let now = chrono::Utc::now();
    let date = |minutes: i64| (now - chrono::Duration::minutes(minutes)).to_rfc2822();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 41),
        ImapFolder::new("Sent", r"\Sent", 42),
        ImapFolder::new("Drafts", r"\Drafts", 43),
        ImapFolder::new("Trash", r"\Trash", 44),
        ImapFolder::new("Junk", r"\Junk", 45),
        ImapFolder::new("Archive", r"\Archive", 46),
        ImapFolder::new("Projects", "", 47),
    ];
    for n in 1..=3 {
        folders[0].add(mail(user, &format!("{tag}-inbox-{n}@example.test"), &format!("{tag} inbox {n}"), &date(n)), &[]);
    }
    folders[0].add(mail(user, &format!("{tag}-inbox-read@example.test"), &format!("{tag} inbox read"), &date(4)), &[r"\Seen"]);
    folders[5].add(mail(user, &format!("{tag}-archive@example.test"), &format!("{tag} archive"), &date(5)), &[]);
    for n in 1..=2 {
        folders[6].add(mail(user, &format!("{tag}-project-{n}@example.test"), &format!("{tag} project {n}"), &date(5 + n)), &[]);
    }
    folders
}

/// Every message's subject on a server, by folder, and whether it is \Seen there.
fn seen(imap: &MockImap) -> BTreeMap<String, bool> {
    let state = imap.state.lock().unwrap();
    let mut out = BTreeMap::new();
    for folder in &state.folders {
        for m in &folder.messages {
            let raw = String::from_utf8_lossy(&m.raw);
            let subject = raw.lines().find_map(|l| l.strip_prefix("Subject: ")).unwrap_or("").to_owned();
            out.insert(format!("{}/{subject}", folder.name), m.flags.contains(r"\Seen"));
        }
    }
    out
}

/// What each step should leave \Seen, by server: the read one from the start, plus the scope.
fn expected(step: &str, tag: &str) -> BTreeMap<String, bool> {
    let a = tag == "A";
    let inbox_read = match step {
        "account-inbox" => a,
        "unified" | "nothing" | "opened" => true,
        _ => false,
    };
    let projects_read = step == "opened" || (a && matches!(step, "label" | "unified" | "nothing"));
    let mut out = BTreeMap::new();
    for n in 1..=3 {
        out.insert(format!("INBOX/{tag} inbox {n}"), inbox_read);
    }
    out.insert(format!("INBOX/{tag} inbox read"), true);
    out.insert(format!("Archive/{tag} archive"), false);
    for n in 1..=2 {
        out.insert(format!("Projects/{tag} project {n}"), projects_read);
    }
    out
}

#[test]
fn mark_all_read_reaches_the_servers_for_exactly_its_scope() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mark-read-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();

    let servers = tokio::runtime::Runtime::new().unwrap();
    let imap_a = servers.block_on(MockImap::start(&tls, USERS[0], PASSWORD, folders(USERS[0], "A")));
    let smtp_a = servers.block_on(MockSmtp::start(&tls, USERS[0], PASSWORD));
    let imap_b = servers.block_on(MockImap::start(&tls, USERS[1], PASSWORD, folders(USERS[1], "B")));
    let smtp_b = servers.block_on(MockSmtp::start(&tls, USERS[1], PASSWORD));
    let demo = format!(
        "mark-read-e2e:{}:{}:{}:{}",
        imap_a.addr.port(),
        smtp_a.addr.port(),
        imap_b.addr.port(),
        smtp_b.addr.port()
    );

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--lang", "zh-CN", "--demo", &demo])
        .env("SSL_CERT_FILE", &ca)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let mut stdin = child.stdin.take().unwrap();
    let (lines_tx, lines_rx) = mpsc::channel::<String>();
    let reader = {
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                if lines_tx.send(line).is_err() {
                    break;
                }
            }
        })
    };

    let mut log = Vec::new();
    let mut checked = Vec::new();
    let mut store_commands = 0;
    let outcome = loop {
        let line = match lines_rx.recv_timeout(Duration::from_secs(240)) {
            Ok(line) => line,
            Err(e) => {
                let _ = child.kill();
                break Err(format!("no word from the app: {e}"));
            }
        };
        log.push(line.clone());
        if line == "[mark-read-e2e] PASS" {
            break Ok(());
        }
        if line.starts_with("[mark-read-e2e] FAIL") {
            break Err(line);
        }
        let Some(step) = line.strip_prefix("[mark-read-e2e] check ") else { continue };
        let mut wrong = Vec::new();
        for (imap, tag) in [(&imap_a, "A"), (&imap_b, "B")] {
            let have = seen(imap);
            let want = expected(step, tag);
            for (message, read) in &want {
                if have.get(message) != Some(read) {
                    wrong.push(format!("{tag} {message}: seen {:?}, expected {read}", have.get(message)));
                }
            }
        }
        // Pressed with nothing unread, nothing is sent.
        let stores = imap_a.state.lock().unwrap().count("UID STORE") + imap_b.state.lock().unwrap().count("UID STORE");
        if step == "nothing" && stores != store_commands {
            wrong.push(format!("{} UID STORE sent with nothing to mark", stores - store_commands));
        }
        store_commands = stores;
        println!("[mark-read-e2e test] {step}: {}", if wrong.is_empty() { "servers as expected".to_owned() } else { wrong.join("; ") });
        let answer = if wrong.is_empty() { "ok".to_owned() } else { wrong.join("; ") };
        checked.push(step.to_owned());
        writeln!(stdin, "{answer}").unwrap();
        stdin.flush().unwrap();
    };
    let status = child.wait().unwrap();
    reader.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
    if let Err(e) = outcome {
        panic!("{e}\n{log:#?}");
    }
    assert!(status.success(), "{status}: {log:#?}");
    assert_eq!(checked, ["start", "account-inbox", "undo", "label", "unified", "nothing", "opened"]);
    for toast in ["已将 3 个会话标为已读", "已将 2 个会话标为已读", "已将 6 个会话标为已读", "没有未读邮件"] {
        assert!(log.iter().any(|l| l == &format!("[mark-read-e2e] toast: {toast}")), "{toast}: {log:#?}");
    }
    // Each server was told \Seen for its own mail only, and the undo took it back.
    for imap in [&imap_a, &imap_b] {
        let state = imap.state.lock().unwrap();
        assert!(state.log.iter().any(|c| c.starts_with("UID STORE") && c.contains(r"+FLAGS")), "{:?}", state.log);
    }
    assert!(imap_a.state.lock().unwrap().log.iter().any(|c| c.starts_with("UID STORE") && c.contains(r"-FLAGS")), "the undo");
}
