//! 逐封处理 end to end against a loopback IMAP server: the app is started on a new data
//! directory with `--demo flow-e2e` (src/app/flow/e2e.rs), which adds an account whose Inbox
//! holds "mail 1" (newest) to "mail 10", handles the first five in the flow (E, L 1, ⌫, S then
//! 完成, V Projects), presses T, R and I on the sixth card (its translation, a reply window, AI
//! 回复; none of them changes the mail) and handles the other five with the same actions from
//! the list's row menu, and
//! checks in the database that each card ended as its list twin. This test then checks the
//! server: each pair in the same folder with the same flags, none of them \Seen, and where
//! each action puts its mail.
//!
//! Nothing leaves the machine: the server listens on 127.0.0.1 with a certificate authority
//! made for this run, which only this test build trusts (`SSL_CERT_FILE`); the password stays in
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
const USER: &str = "flow@example.test";

fn mail(n: usize, date: &str) -> Vec<u8> {
    format!(
        "From: Sender {n} <sender{n}@example.test>\r\nTo: {USER}\r\nSubject: mail {n}\r\nDate: {date}\r\nMessage-ID: <flow-{n}@example.test>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nThe body of mail {n}.\r\n"
    )
    .into_bytes()
}

fn folders() -> Vec<ImapFolder> {
    let now = chrono::Utc::now();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 51),
        ImapFolder::new("Sent", r"\Sent", 52),
        ImapFolder::new("Drafts", r"\Drafts", 53),
        ImapFolder::new("Trash", r"\Trash", 54),
        ImapFolder::new("Junk", r"\Junk", 55),
        ImapFolder::new("Archive", r"\Archive", 56),
        ImapFolder::new("Projects", "", 57),
    ];
    for n in 1..=10 {
        let date = (now - chrono::Duration::minutes(n as i64)).to_rfc2822();
        folders[0].add(mail(n, &date), &[]);
    }
    folders
}

/// Where each mail is on the server and its flags.
fn places(imap: &MockImap) -> BTreeMap<String, (String, Vec<String>)> {
    let state = imap.state.lock().unwrap();
    let mut out = BTreeMap::new();
    for folder in &state.folders {
        for m in &folder.messages {
            let raw = String::from_utf8_lossy(&m.raw);
            let subject = raw.lines().find_map(|l| l.strip_prefix("Subject: ")).unwrap_or("").to_owned();
            out.insert(subject, (folder.name.clone(), m.flags.iter().cloned().collect()));
        }
    }
    out
}

#[test]
fn the_flow_changes_the_server_as_the_list_does() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("flow-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();

    let servers = tokio::runtime::Runtime::new().unwrap();
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders()));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let demo = format!("flow-e2e:{}:{}", imap.addr.port(), smtp.addr.port());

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
    let outcome = loop {
        let line = match lines_rx.recv_timeout(Duration::from_secs(240)) {
            Ok(line) => line,
            Err(e) => {
                let _ = child.kill();
                break Err(format!("no word from the app: {e}"));
            }
        };
        log.push(line.clone());
        if line == "[flow-e2e] PASS" {
            break Ok(());
        }
        if line.starts_with("[flow-e2e] FAIL") {
            break Err(line);
        }
        let Some(step) = line.strip_prefix("[flow-e2e] check ") else { continue };
        let have = places(&imap);
        let mut wrong = Vec::new();
        // E, the snooze (kept on this machine), ⌫, star then archive, the move.
        let expected = [("Archive", false), ("INBOX", false), ("Trash", false), ("Archive", true), ("Projects", false)];
        for (n, (folder, flagged)) in expected.iter().enumerate() {
            let (flow, list) = (format!("mail {}", n + 1), format!("mail {}", n + 6));
            let (a, b) = (have.get(&flow), have.get(&list));
            println!("[flow-e2e test] {flow}: {a:?}; {list}: {b:?}");
            if a != b {
                wrong.push(format!("{flow} {a:?} ≠ {list} {b:?}"));
            }
            match a {
                Some((f, flags)) => {
                    if f != folder {
                        wrong.push(format!("{flow} in {f}, expected {folder}"));
                    }
                    if flags.iter().any(|f| f == r"\Seen") {
                        wrong.push(format!("{flow} was marked \\Seen"));
                    }
                    if flags.iter().any(|f| f == r"\Flagged") != *flagged {
                        wrong.push(format!("{flow} flagged {}, expected {flagged}", !flagged));
                    }
                }
                None => wrong.push(format!("{flow} is gone from the server")),
            }
        }
        println!("[flow-e2e test] {step}: {}", if wrong.is_empty() { "server as expected".to_owned() } else { wrong.join("; ") });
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
    assert_eq!(checked, ["done"]);
    for line in [
        "[flow-e2e] E archived mail 1; handled 1",
        "[flow-e2e] ⌫ deleted mail 3; handled 2",
        "[flow-e2e] S then 完成 archived mail 4 starred; handled 3",
        "[flow-e2e] V moved mail 5; handled 3, left 5",
    ] {
        assert!(log.iter().any(|l| l == line), "{line}: {log:#?}");
    }
}
