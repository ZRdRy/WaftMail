//! 再次编辑 (edit a sent message as a new draft) end to end against loopback mail servers: the
//! app is started on a new data directory with `--demo compose-edit-e2e`
//! (src/app/edit_as_new_e2e.rs), which adds an account on this test's IMAP and SMTP servers.
//! The server's Sent folder holds a message the account sent, to one person with another in
//! Cc and a third in Bcc, with an HTML body (and a tracking picture) and a PDF. The run checks
//! that a received mail offers no 再次编辑, clicks 再次编辑 on the sent one, checks the new
//! draft (twice: each press is a separate draft), edits the first copy and sends it, then asks
//! this test to check the servers (`sent`):
//!
//! - exactly one new message reached the SMTP server, from the account, to all three
//!   recipients, with the subject unchanged, the edit and the original text in its body, no
//!   In-Reply-To or References, and the PDF's bytes exactly;
//! - the original in the server's Sent folder is byte for byte what it was.
//!
//! Nothing leaves the machine: the servers listen on 127.0.0.1 with a certificate authority
//! made for this run, which only this test build trusts (`SSL_CERT_FILE`); the password stays
//! in memory. The window opens on the screen for the length of the run.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use base64::Engine as _;
use mail_parser::{MessageParser, MimeHeaders};
use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

const USER: &str = "sender@example.test";
const PASSWORD: &str = "loopback-app-password";

fn received(date: &str) -> Vec<u8> {
    format!(
        "From: Owner <owner@example.test>\r\nTo: {USER}\r\nSubject: Budget question\r\nDate: {date}\r\nMessage-ID: <budget@example.test>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nCan we go ahead?\r\n"
    )
    .into_bytes()
}

/// Bytes no encoding step would leave alone by chance.
fn scrambled(len: usize, seed: u32) -> Vec<u8> {
    let mut x = seed;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 7) as u8
        })
        .collect()
}

/// The account's own sent copy: To, Cc and Bcc, an HTML body with a tracking picture, a PDF.
fn sent_copy(date: &str, pdf: &[u8]) -> Vec<u8> {
    let data = base64::engine::general_purpose::STANDARD.encode(pdf);
    let lines: Vec<&str> = data.as_bytes().chunks(76).map(|c| std::str::from_utf8(c).unwrap()).collect();
    format!(
        "From: Sender <{USER}>\r\nTo: Lin <lin@example.test>\r\nCc: cc@example.test\r\nBcc: bcc@example.test\r\n\
         Subject: Quarterly plan\r\nDate: {date}\r\nMessage-ID: <plan@example.test>\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
         <p><strong>Original</strong> plan</p><img src=\"https://tracker.example.test/pixel\">\r\n\
         --b1\r\nContent-Type: application/pdf; name=\"plan.pdf\"\r\nContent-Disposition: attachment; filename=\"plan.pdf\"\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{}\r\n--b1--\r\n",
        lines.join("\r\n")
    )
    .into_bytes()
}

/// What the servers should hold after the copy was sent; the problems found.
fn check(imap: &MockImap, smtp: &MockSmtp, original: &[u8], pdf: &[u8]) -> Vec<String> {
    let mut wrong = Vec::new();
    let sent = smtp.state.lock().unwrap().messages.clone();
    if sent.len() != 1 || !sent[0].confirmed {
        wrong.push(format!("{} messages reached the SMTP server", sent.len()));
        return wrong;
    }
    let m = &sent[0];
    let mut rcpt = m.rcpt_to.clone();
    rcpt.sort();
    if rcpt != ["bcc@example.test", "cc@example.test", "lin@example.test"] {
        wrong.push(format!("delivered to {:?}", m.rcpt_to));
    }
    if !m.mail_from.eq_ignore_ascii_case(USER) {
        wrong.push(format!("sent from {}", m.mail_from));
    }
    let parsed = MessageParser::default().parse(&m.data).unwrap();
    if parsed.subject() != Some("Quarterly plan") {
        wrong.push(format!("subject {:?}", parsed.subject()));
    }
    let text = parsed.body_text(0).unwrap_or_default().into_owned();
    let html = parsed.body_html(0).unwrap_or_default().into_owned();
    if !text.contains("Revised figures.") || !text.contains("Original plan") || !html.contains("<strong") || html.contains("tracker.example.test") {
        wrong.push(format!("body {text:?} / {html:?}"));
    }
    if parsed.header_raw("In-Reply-To").is_some() || parsed.header_raw("References").is_some() {
        wrong.push("the copy answers the original".into());
    }
    let files: Vec<(String, Vec<u8>)> =
        parsed.attachments().map(|a| (a.attachment_name().unwrap_or_default().to_owned(), a.contents().to_vec())).collect();
    match files.as_slice() {
        [(name, bytes)] if name == "plan.pdf" && bytes == pdf => {}
        other => wrong.push(format!("attachments {:?}", other.iter().map(|(n, b)| (n, b.len())).collect::<Vec<_>>())),
    }
    // Both compose windows can autosave before one is discarded and the other sent.
    let started = std::time::Instant::now();
    while imap.state.lock().unwrap().folder("Drafts").is_some_and(|f| !f.messages.is_empty()) {
        if started.elapsed() > Duration::from_secs(15) {
            wrong.push("the sent or discarded copy is still in Drafts".into());
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let state = imap.state.lock().unwrap();
    if !state.folder("Sent").is_some_and(|f| f.messages.iter().any(|m| m.raw == original)) {
        wrong.push("the original in Sent changed or is gone".into());
    }
    wrong
}

#[test]
fn a_sent_message_is_edited_again_as_a_separate_new_message() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("edit-as-new-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();

    let pdf = scrambled(40_000, 0x5eed_1234);
    let now = chrono::Utc::now();
    let original = sent_copy(&(now - chrono::Duration::hours(2)).to_rfc2822(), &pdf);
    let servers = tokio::runtime::Runtime::new().unwrap();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 41),
        ImapFolder::new("Sent", r"\Sent", 42),
        ImapFolder::new("Drafts", r"\Drafts", 43),
        ImapFolder::new("Trash", r"\Trash", 44),
        ImapFolder::new("Junk", r"\Junk", 45),
        ImapFolder::new("Archive", r"\Archive", 46),
    ];
    folders[0].add(received(&now.to_rfc2822()), &[]);
    folders[1].add(original.clone(), &[r"\Seen"]);
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let demo = format!("compose-edit-e2e:{}:{}", imap.addr.port(), smtp.addr.port());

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
        let line = match lines_rx.recv_timeout(Duration::from_secs(180)) {
            Ok(line) => line,
            Err(e) => {
                let _ = child.kill();
                break Err(format!("no word from the app: {e}"));
            }
        };
        log.push(line.clone());
        if line == "[edit-as-new-e2e] PASS" {
            break Ok(());
        }
        if line.starts_with("[edit-as-new-e2e] FAIL") {
            break Err(line);
        }
        let Some(step) = line.strip_prefix("[edit-as-new-e2e] check ") else { continue };
        let wrong = if step == "sent" {
            // The SMTP session may still be closing as the app sees the draft gone.
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            while smtp.state.lock().unwrap().messages.iter().all(|m| !m.confirmed) && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(100));
            }
            check(&imap, &smtp, &original, &pdf)
        } else {
            vec![format!("unknown step {step}")]
        };
        println!("[edit-as-new-e2e test] {step}: {}", if wrong.is_empty() { "servers as expected".to_owned() } else { wrong.join("; ") });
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
    assert_eq!(checked, ["sent"]);
    // Still exactly one message: the second copy was thrown away, never sent.
    assert_eq!(smtp.state.lock().unwrap().messages.len(), 1, "{log:#?}");
}
