//! 移到文件夹's input-method guard, the row menu's 稍后提醒 being remembered and the batch bar's
//! 恢复 in the Trash, end to end against a loopback IMAP server: the app is started on a new
//! data directory with `--demo restore-e2e` (src/app/restore_e2e.rs), which adds an account
//! there and runs the steps. After each it waits until the change has been sent and asks this
//! test, which checks where every message is on the server:
//!
//! - `ime`: Enter while text is marked moved nothing; after the commit, Enter moved the open
//!   conversation (inbox 1) to Projects;
//! - `snooze`: the snooze is the app's own (nothing moves on the server);
//! - `restore`: trash 1 and trash 2 are back in INBOX, trash 3 still in Trash.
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
const USER: &str = "restore@example.test";

fn mail(id: &str, subject: &str, minutes: i64) -> Vec<u8> {
    let date = (chrono::Utc::now() - chrono::Duration::minutes(minutes)).to_rfc2822();
    format!(
        "From: Sender <sender@example.test>\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}@example.test>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nAbout {subject}.\r\n"
    )
    .into_bytes()
}

/// Three in the Inbox, three in the Trash, an empty Projects.
fn folders() -> Vec<ImapFolder> {
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 51),
        ImapFolder::new("Sent", r"\Sent", 52),
        ImapFolder::new("Drafts", r"\Drafts", 53),
        ImapFolder::new("Trash", r"\Trash", 54),
        ImapFolder::new("Junk", r"\Junk", 55),
        ImapFolder::new("Archive", r"\Archive", 56),
        ImapFolder::new("Projects", "", 57),
    ];
    for n in 1..=3 {
        folders[0].add(mail(&format!("inbox-{n}"), &format!("inbox {n}"), n), &[r"\Seen"]);
        folders[3].add(mail(&format!("trash-{n}"), &format!("trash {n}"), 10 + n), &[r"\Seen"]);
    }
    folders[4].add(mail("junk-1", "junk 1", 20), &[r"Seen"]);
    folders
}

/// Each message's subject and the folder it is in on the server.
fn places(imap: &MockImap) -> BTreeMap<String, String> {
    let state = imap.state.lock().unwrap();
    let mut out = BTreeMap::new();
    for folder in &state.folders {
        for m in &folder.messages {
            let raw = String::from_utf8_lossy(&m.raw);
            let subject = raw.lines().find_map(|l| l.strip_prefix("Subject: ")).unwrap_or("").to_owned();
            out.insert(subject, folder.name.clone());
        }
    }
    out
}

fn expected(step: &str) -> BTreeMap<String, String> {
    let moved = step != "start";
    let filed = matches!(step, "between-folders" | "resume-folder");
    let restored = match step {
        "restore" | "not-spam" => "INBOX",
        "between-folders" | "resume-folder" => "Projects",
        _ => "Trash",
    };
    let mut out = BTreeMap::new();
    out.insert("inbox 1".into(), if moved { "Projects" } else { "INBOX" }.into());
    out.insert("inbox 2".into(), "INBOX".into());
    out.insert("inbox 3".into(), "INBOX".into());
    out.insert("trash 1".into(), restored.into());
    out.insert("trash 2".into(), restored.into());
    out.insert("trash 3".into(), "Trash".into());
    out.insert("junk 1".into(), if step == "not-spam" || filed { "INBOX" } else { "Junk" }.into());
    out
}

#[test]
fn ime_guard_snooze_memory_and_restore_reach_the_server() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("restore-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();

    let servers = tokio::runtime::Runtime::new().unwrap();
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders()));
    let (reached, waiting) = std::sync::mpsc::channel();
    let (resume, paused) = tokio::sync::oneshot::channel();
    let mut resume = Some(resume);
    imap.state.lock().unwrap().projects_fetch = Some((3, reached, paused));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let demo = format!("restore-e2e:{}:{}", imap.addr.port(), smtp.addr.port());

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--lang", "zh-CN", "--size", "1280x820", "--demo", &demo])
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
        if line == "[restore-e2e] PASS" {
            break Ok(());
        }
        if line.starts_with("[restore-e2e] FAIL") {
            break Err(line);
        }
        let Some(step) = line.strip_prefix("[restore-e2e] check ") else { continue };
        if step == "between-folders" {
            waiting.recv_timeout(Duration::from_secs(35)).expect("Projects fetch after both moves");
        } else if step == "resume-folder" {
            resume.take().unwrap().send(()).unwrap();
        }
        let have = places(&imap);
        let want = expected(step);
        let mut wrong: Vec<String> = want
            .iter()
            .filter(|(subject, folder)| have.get(*subject) != Some(folder))
            .map(|(subject, folder)| format!("{subject}: in {:?}, expected {folder}", have.get(subject)))
            .collect();
        if step == "start" && imap.state.lock().unwrap().count("UID MOVE") != 0 {
            wrong.push("a cancelled move reached the server".into());
        }
        println!("[restore-e2e test] {step}: {}", if wrong.is_empty() { "server as expected".to_owned() } else { wrong.join("; ") });
        checked.push(step.to_owned());
        writeln!(stdin, "{}", if wrong.is_empty() { "ok".to_owned() } else { wrong.join("; ") }).unwrap();
        stdin.flush().unwrap();
    };
    let status = child.wait().unwrap();
    reader.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
    if let Err(e) = outcome {
        panic!("{e}\n{log:#?}");
    }
    assert!(status.success(), "{status}: {log:#?}");
    assert_eq!(checked, ["start", "ime", "snooze", "restore", "not-spam", "between-folders", "resume-folder"]);
    for step in [
        "[restore-e2e] Enter while composing: nothing chosen",
        "[restore-e2e] committed: the list filtered to [\"Projects\"]",
        "[restore-e2e] right-click 稍后提醒 › the fourth time: remembered and saved as weekend",
        "[restore-e2e] L opens on the remembered choice",
        "[restore-e2e] batch bar 恢复: trash 1 and trash 2 left the Trash",
    ] {
        assert!(log.iter().any(|l| l.starts_with(step)), "missing {step:?}: {log:#?}");
    }
    // The picker's move and the restore both reached the server as UID MOVE.
    let moves = imap.state.lock().unwrap().count("UID MOVE");
    assert!(moves >= 2, "UID MOVE sent {moves} times");
}
