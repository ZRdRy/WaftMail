//! The native window end to end against loopback mail servers: the app is started on a new
//! data directory with `--demo mail-e2e` (src/app/mail.rs), which drives the window: the
//! 添加邮箱账号 dialog (open by itself on the empty data directory) adds an IMAP+SMTP account
//! after its connection test refused a wrong password; the list fills from the mail code's
//! events; the servers then take a new password (switched here when the run asks), the strip
//! under the list offers 更新密码, which refuses a wrong one and saves the right one; storage
//! cleanup removes an older body and the reader downloads it again; a star and the read state
//! go to the server; a reply with Cc, Bcc and an attachment is queued, withdrawn with 撤销发送
//! and sent again; 立即同步 runs; a folder is renamed and deleted; a mail is forwarded with
//! its attachment; and the account is removed in Settings › 账号. This test then checks what
//! the servers received: exactly one reply and one forward, with the right envelopes, headers
//! and attachment bytes.
//!
//! Nothing leaves the machine: the servers listen on 127.0.0.1 with a certificate authority
//! made for this run, which only this test build trusts (`SSL_CERT_FILE`, the
//! `test-tls-roots` feature); the password stays in memory. The window opens on the screen
//! for the length of the run.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mail_parser::{MessageParser, MimeHeaders};
use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";
/// The password the servers take once the run asks for the change (src/app/mail.rs).
const NEW_PASSWORD: &str = "loopback-new-password";
/// The attachment of the mail the run forwards.
const BUDGET: &[u8] = b"quarter,amount\nQ1,1200\nQ2,1350\n";

/// A mail with a CSV attachment.
fn mail_with_attachment(id: &str, from: &str, subject: &str, date: &str) -> Vec<u8> {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD.encode(BUDGET);
    format!(
        "From: {from}\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
         The budget is attached.\r\n--b1\r\nContent-Type: text/csv; name=\"budget.csv\"\r\n\
         Content-Disposition: attachment; filename=\"budget.csv\"\r\nContent-Transfer-Encoding: base64\r\n\r\n{data}\r\n--b1--\r\n"
    )
    .into_bytes()
}

fn mail(id: &str, from: &str, subject: &str, date: &str, body: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

fn header(message: &mail_parser::Message<'_>, name: &str) -> Option<String> {
    message.header_raw(name).map(|value| value.trim().to_owned())
}

#[test]
fn native_window_syncs_and_sends_against_loopback_servers() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("mail-app-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();

    let servers = tokio::runtime::Runtime::new().unwrap();
    let now = chrono::Utc::now().to_rfc2822();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 21),
        ImapFolder::new("Sent", r"\Sent", 22),
        ImapFolder::new("Drafts", r"\Drafts", 23),
        ImapFolder::new("Trash", r"\Trash", 24),
        ImapFolder::new("Junk", r"\Junk", 25),
        ImapFolder::new("Archive", r"\Archive", 26),
        ImapFolder::new("Projects", "", 27),
    ];
    folders[0].add(mail("plan@example.test", "Alice <alice@example.test>", "Quarterly plan", &now, "Can you look at the plan?"), &[]);
    // Older than the sync range the run sets, so storage cleanup removes its stored body.
    folders[0].add(
        mail("old@example.test", "Dora <dora@example.test>", "Old report", "Mon, 15 Jan 2024 09:00:00 +0000", "Figures from 2024"),
        &[],
    );
    folders[0].add(mail_with_attachment("budget@example.test", "Frank <frank@example.test>", "Budget sheet", &now), &[]);
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--lang", "zh-CN", "--demo", &format!("mail-e2e:{}:{}", imap.addr.port(), smtp.addr.port())])
        .env("SSL_CERT_FILE", &ca)
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader = {
        let (stdout, lines) = (child.stdout.take().unwrap(), lines.clone());
        let (imap_state, smtp_state) = (imap.state.clone(), smtp.state.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                // The provider takes a new password from now on.
                if line == "[mail-e2e] change the password now" {
                    imap_state.lock().unwrap().password = Some(NEW_PASSWORD.into());
                    smtp_state.lock().unwrap().password = Some(NEW_PASSWORD.into());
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
        if started.elapsed() > Duration::from_secs(240) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the app did not finish: {:?}", lines.lock().unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    reader.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    assert!(status.success() && lines.iter().any(|l| l == "[mail-e2e] PASS"), "{status}: {lines:#?}");

    // Exactly one reply reached the SMTP server (the first send was withdrawn), then the
    // forward.
    let (sent, forward) = {
        let state = smtp.state.lock().unwrap();
        assert_eq!(state.messages.len(), 2, "exactly one reply and one forward were sent");
        (state.messages[0].clone(), state.messages[1].clone())
    };
    assert!(sent.confirmed);
    assert_eq!(sent.mail_from, USER);
    let mut recipients = sent.rcpt_to.clone();
    recipients.sort();
    assert_eq!(recipients, ["carol@example.test", "dave@example.test", "dora@example.test"]);
    let parsed = MessageParser::default().parse(&sent.data).unwrap();
    assert_eq!(parsed.subject(), Some("Re: Old report"));
    assert!(header(&parsed, "From").unwrap().contains(USER));
    assert!(header(&parsed, "To").unwrap().contains("dora@example.test"));
    assert!(header(&parsed, "Cc").unwrap().contains("carol@example.test"));
    assert!(header(&parsed, "Bcc").is_none(), "Bcc only in the envelope");
    assert!(!String::from_utf8_lossy(&sent.data).contains("dave@example.test"));
    assert_eq!(header(&parsed, "In-Reply-To").as_deref(), Some("<old@example.test>"));
    assert!(header(&parsed, "References").unwrap().contains("<old@example.test>"));
    let attached = parsed.attachments().next().expect("attachment sent");
    assert_eq!(attached.attachment_name(), Some("figures.csv"));
    assert_eq!(attached.contents(), b"year,total\n2024,42\n", "attachment bytes intact");
    assert!(parsed.body_text(0).unwrap().contains("Thanks, the figures are attached."));
    let message_id = header(&parsed, "Message-ID").unwrap();

    // The forward carries the original's attachment, byte for byte.
    assert!(forward.confirmed);
    assert_eq!(forward.mail_from, USER);
    assert_eq!(forward.rcpt_to, ["erin@example.test"]);
    let forwarded = MessageParser::default().parse(&forward.data).unwrap();
    assert_eq!(forwarded.subject(), Some("Fwd: Budget sheet"));
    assert!(header(&forwarded, "To").unwrap().contains("erin@example.test"));
    assert!(forwarded.body_text(0).unwrap().contains("Forwarding the budget."));
    let attachments: Vec<_> = forwarded.attachments().collect();
    assert_eq!(attachments.len(), 1, "the original's one attachment");
    assert_eq!(attachments[0].attachment_name(), Some("budget.csv"));
    assert_eq!(attachments[0].contents(), BUDGET, "forwarded attachment bytes intact");
    let forward_id = header(&forwarded, "Message-ID").unwrap();

    let state = imap.state.lock().unwrap();
    // Storage cleanup asked the server before removing the body; the reader fetched it again.
    assert!(state.log.iter().any(|c| c.starts_with("UID SEARCH BEFORE")), "{:?}", state.log);
    // Opening the old mail marked it read, the star went too, and the reply marked it answered.
    let old = state.folder("INBOX").unwrap().messages.iter().find(|m| String::from_utf8_lossy(&m.raw).contains("old@example.test")).unwrap();
    for flag in [r"\Seen", r"\Flagged", r"\Answered"] {
        assert!(old.flags.contains(flag), "{flag}: {:?}", old.flags);
    }
    // One copy of the reply, and one of the forward, in Sent.
    let copies = |id: &str| state.folder("Sent").unwrap().messages.iter().filter(|m| String::from_utf8_lossy(&m.raw).contains(id)).count();
    assert_eq!(copies(&message_id), 1);
    assert_eq!(copies(&forward_id), 1);
    assert_eq!(state.folder("Sent").unwrap().messages.len(), 2);
    // The withdrawn reply is a draft again until it is sent, long enough at times for a round
    // to store it on the server. Nothing of it stays there.
    let drafts = &state.folder("Drafts").unwrap().messages;
    assert!(drafts.is_empty(), "{:?}", state.log);
    // The wrong passwords were refused and the new one taken: the dialog's test and the
    // update both tried their password before anything was saved.
    assert!(state.log.iter().any(|c| c.starts_with("LOGIN") && c.contains("not-the-password")), "{:?}", state.log);
    assert!(state.log.iter().any(|c| c.starts_with("LOGIN") && c.contains("still-the-old-one")), "{:?}", state.log);
    assert!(state.log.iter().any(|c| c.starts_with("LOGIN") && c.contains(NEW_PASSWORD)), "{:?}", state.log);
    assert!(state.folder("Receipts").is_some());
    // The folder was renamed, then deleted, on the server.
    assert!(state.log.iter().any(|c| c.starts_with("RENAME")), "{:?}", state.log);
    assert!(state.folder("Projects").is_none() && state.folder("Projects 2026").is_none());
    drop(state);
    let _ = std::fs::remove_dir_all(&root);
}
