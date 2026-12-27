//! The compose windows end to end against loopback mail servers: the app is started on a new
//! data directory with `--demo compose-e2e` (src/app/compose_e2e.rs), which adds an account on
//! this test's IMAP and SMTP servers and works the compose windows as a person would. After
//! each step it asks this test, which checks what the servers hold:
//!
//! - `draft-saved`: ten edits produce one IMAP upload with the latest recipients, subject, bodies and file;
//! - `draft-sent`: the draft reopened and sent: delivered exactly once, with its last text;
//! - `attachments`: a picked file and a pasted picture arrive byte for byte; the file over
//!   20 MB and the one removed don't arrive at all;
//! - `lose-reply`, then `uncertain`: this test drops the reply to the next message; the app
//!   edits that unconfirmed send only once the user confirms, and sends it once more: two
//!   copies, the first unconfirmed, and no third;
//! - `forward-saved`, `forward-discarded`: only the forward is removed, the original stays;
//! - `archived`: the reply went out with In-Reply-To and its conversation moved to Archive;
//! - `reject-next`, then `retried`: this test refuses the next message; sent again from the
//!   draft (发送 pressed twice), it is delivered exactly once;
//! - `windows`: closing two windows at once sent nothing;
//! - `saved-and-discarded`: 存草稿 and 舍弃 (and its 撤销) sent nothing either;
//! - `receive-only`: 发送 and ⌘↩ in a window sending from a 仅收信 account sent nothing
//!   (turning its sending on in Settings, and off again, follows);
//! - `documents`: a pasted document and two dropped ones arrive byte for byte, with the text
//!   as typed.
//!
//! Nothing leaves the machine: the servers listen on 127.0.0.1 with a certificate authority
//! made for this run, which only this test build trusts (`SSL_CERT_FILE`); the password stays
//! in memory. The window opens on the screen for the length of the run.

#[path = "../../../crates/waftmail-core/tests/support/draft_revision.rs"]
mod draft_revision;
#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use mail_parser::{MessageParser, MimeHeaders};
use mock_servers::{ImapFolder, MockImap, MockSmtp, SmtpMessage, TestTls};

const USER: &str = "writer@example.test";
const PASSWORD: &str = "loopback-app-password";

fn mail(id: &str, from: &str, subject: &str, date: &str, body: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

/// Bytes that no encoding step would leave alone by chance: every value, in a scrambled order.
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

fn subject_of(message: &SmtpMessage) -> String {
    MessageParser::default().parse(&message.data).and_then(|m| m.subject().map(str::to_owned)).unwrap_or_default()
}

fn titled<'a>(messages: &'a [SmtpMessage], subject: &str) -> Vec<&'a SmtpMessage> {
    messages.iter().filter(|m| subject_of(m) == subject).collect()
}

/// The documents the run pastes and drops, in that order, and their bytes.
const DOCUMENTS: [(&str, u32); 3] = [("brief.pdf", 11), ("plan.docx", 12), ("table.xlsx", 13)];

fn document(seed: u32) -> Vec<u8> {
    scrambled(40_000 + seed as usize * 1000, seed)
}

/// What the servers should hold after `step`; the problems found, if any.
fn check(step: &str, imap: &MockImap, smtp: &MockSmtp, report: &[u8], png: &[u8]) -> Vec<String> {
    let mut wrong = Vec::new();
    let sent = smtp.state.lock().unwrap().messages.clone();
    if matches!(step, "draft-saved" | "draft-sent" | "forward-saved" | "forward-discarded") {
        // Autosave waits for 15 seconds of idle time before scheduling the IMAP upload.
        let timeout = Duration::from_secs(if step == "draft-saved" { 30 } else { 10 });
        let started = std::time::Instant::now();
        loop {
            let state = imap.state.lock().unwrap();
            let drafts = &state.folder("Drafts").unwrap().messages;
            if step == "draft-saved" && !drafts.is_empty() {
                let uploads = state.draft_appends.len();
                if uploads != 1 || drafts.len() != 1 || !drafts[0].flags.contains(r"\Draft") {
                    wrong.push(format!("after ten edits: {uploads} uploads, {} drafts, flags {:?}", drafts.len(), drafts[0].flags));
                }
                if let Err(error) = draft_revision::check(&drafts[0].raw, USER, 10, false) {
                    wrong.push(error);
                }
                break;
            }
            if step == "forward-saved" && !drafts.is_empty() {
                let forward = MessageParser::default().parse(&drafts[0].raw);
                if drafts.len() != 1 || !forward.is_some_and(|m| {
                    m.subject() == Some("Fwd: Budget question") && m.to().is_none() && m.cc().is_none() && m.bcc().is_none()
                        && m.header_raw("In-Reply-To").is_none() && m.header_raw("References").is_none()
                        && m.body_text(0).is_some_and(|s| s.contains("For review.") && s.contains("Can we go ahead?"))
                        && m.body_html(0).is_some_and(|s| s.contains("<blockquote>") && s.contains("Can we go ahead?"))
                }) {
                    wrong.push("incorrect forwarded message on IMAP".into());
                }
                break;
            }
            if matches!(step, "draft-sent" | "forward-discarded") && drafts.is_empty() {
                break;
            }
            if started.elapsed() > timeout {
                wrong.push(format!("{step}: unexpected IMAP drafts ({})", drafts.len()));
                break;
            }
            drop(state);
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let once = |subject: &str, wrong: &mut Vec<String>| -> Option<SmtpMessage> {
        let found = titled(&sent, subject);
        if found.len() != 1 || !found[0].confirmed {
            wrong.push(format!("{subject}: {} messages on the server, confirmed {:?}", found.len(), found.iter().map(|m| m.confirmed).collect::<Vec<_>>()));
            return None;
        }
        Some(found[0].clone())
    };
    match step {
        "draft-saved" => {
            if !sent.is_empty() {
                wrong.push(format!("{} messages sent while only drafting", sent.len()));
            }
        }
        "draft-sent" => {
            if let Some(mut m) = once("Draft lifecycle 10", &mut wrong) {
                m.rcpt_to.sort();
                if m.mail_from != USER || m.rcpt_to != ["bcc-10@example.test", "cc-10@example.test", "to-10@example.test"] {
                    wrong.push(format!("the draft went from {} to {:?}", m.mail_from, m.rcpt_to));
                }
                if let Err(error) = draft_revision::check(&m.data, USER, 10, true) {
                    wrong.push(error);
                }
            }
        }
        "attachments" => {
            if let Some(m) = once("Attachment bytes", &mut wrong) {
                let parsed = MessageParser::default().parse(&m.data).unwrap();
                let files: Vec<(String, Vec<u8>)> = parsed
                    .attachments()
                    .map(|a| (a.attachment_name().unwrap_or_default().to_owned(), a.contents().to_vec()))
                    .collect();
                let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
                if names != ["report.bin", "image.png"] {
                    wrong.push(format!("attachments on the server: {names:?}"));
                } else {
                    if files[0].1 != report {
                        wrong.push(format!("report.bin arrived with {} bytes, not the {} picked", files[0].1.len(), report.len()));
                    }
                    if files[1].1 != png {
                        wrong.push(format!("image.png arrived with {} bytes, not the {} pasted", files[1].1.len(), png.len()));
                    }
                }
            }
        }
        // This test makes the server keep the next message without saying so.
        "lose-reply" => smtp.state.lock().unwrap().lose_next_reply = true,
        "uncertain" => {
            let found = titled(&sent, "Unconfirmed send");
            let confirmed: Vec<bool> = found.iter().map(|m| m.confirmed).collect();
            if confirmed != [false, true] {
                wrong.push(format!("the unconfirmed send reached the server as {confirmed:?}, not once unconfirmed and once sent again"));
            }
        }
        "forward-saved" | "forward-discarded" => {
            let state = imap.state.lock().unwrap();
            if !state.folder("INBOX").unwrap().messages.iter().any(|m| subject_of_raw(&m.raw) == "Budget question") {
                wrong.push("the forward removed the original from the inbox".into());
            }
        }
        "archived" => {
            if let Some(m) = once("Re: Budget question", &mut wrong) {
                let parsed = MessageParser::default().parse(&m.data).unwrap();
                let in_reply_to = parsed.header_raw("In-Reply-To").map(|v| v.trim().to_owned());
                if m.rcpt_to != ["owner@example.test"] || in_reply_to.as_deref() != Some("<budget@example.test>")
                    || parsed.header_raw("References").map(str::trim) != Some("<budget@example.test>") {
                    wrong.push(format!("the reply went to {:?}, In-Reply-To {in_reply_to:?}", m.rcpt_to));
                }
            }
            let state = imap.state.lock().unwrap();
            let has = |folder: &str| {
                state.folder(folder).is_some_and(|f| {
                    f.messages.iter().any(|m| String::from_utf8_lossy(&m.raw).contains("Subject: Budget question"))
                })
            };
            if has("INBOX") || !has("Archive") {
                wrong.push(format!("Budget question: in INBOX {}, in Archive {}", has("INBOX"), has("Archive")));
            }
        }
        // This test makes the server refuse the next message.
        "reject-next" => smtp.state.lock().unwrap().reject_next_message = true,
        "retried" => {
            once("Retry after failure", &mut wrong);
            if smtp.state.lock().unwrap().reject_next_message {
                wrong.push("the refused send never reached the server".into());
            }
        }
        "windows" | "saved-and-discarded" => {
            if !titled(&sent, "Kept on close").is_empty() || !titled(&sent, "Saved by the button").is_empty() || !titled(&sent, "Thrown away").is_empty() {
                wrong.push("saving or closing a window sent its message".into());
            }
            if sent.len() != 6 {
                wrong.push(format!("{} messages reached the server, expected 6", sent.len()));
            }
        }
        "receive-only" => {
            if sent.len() != 6 || !titled(&sent, "Dropped documents").is_empty() {
                wrong.push(format!("the 仅收信 account's window sent: {} messages on the server", sent.len()));
            }
        }
        "documents" => {
            if let Some(m) = once("Dropped documents", &mut wrong) {
                let parsed = MessageParser::default().parse(&m.data).unwrap();
                let text = parsed.body_text(0).unwrap_or_default().into_owned();
                // The text as typed: none of the files' names or paths went into it.
                let named = DOCUMENTS.iter().any(|(name, _)| text.contains(name.split('.').next().unwrap_or(name)));
                if m.mail_from != USER || m.rcpt_to != ["kim@example.test"] || !text.contains("Three documents.") || named {
                    wrong.push(format!("the documents went from {} to {:?} saying {text:?}", m.mail_from, m.rcpt_to));
                }
                let files: Vec<(String, Vec<u8>)> = parsed
                    .attachments()
                    .map(|a| (a.attachment_name().unwrap_or_default().to_owned(), a.contents().to_vec()))
                    .collect();
                let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
                let expected: Vec<&str> = DOCUMENTS.iter().map(|(n, _)| *n).collect();
                if names != expected {
                    wrong.push(format!("documents on the server: {names:?}"));
                } else {
                    for ((name, bytes), (_, seed)) in files.iter().zip(DOCUMENTS) {
                        if *bytes != document(seed) {
                            wrong.push(format!("{name} arrived with {} bytes, not the {} attached", bytes.len(), document(seed).len()));
                        }
                    }
                }
            }
        }
        other => wrong.push(format!("unknown step {other}")),
    }
    wrong
}

/// What the IMAP server holds, and the last commands it was sent, for a failed run.
fn server_state(imap: &MockImap) -> String {
    let state = imap.state.lock().unwrap();
    let folders: Vec<String> = state
        .folders
        .iter()
        .map(|f| {
            let messages: Vec<String> = f.messages.iter().map(|m| format!("{} {}", m.uid, subject_of_raw(&m.raw))).collect();
            format!("{}: {messages:?}", f.name)
        })
        .collect();
    let commands: Vec<&String> = state.log.iter().rev().take(40).rev().filter(|c| !c.to_ascii_uppercase().starts_with("LOGIN")).collect();
    format!("IMAP folders: {folders:#?}\nlast IMAP commands: {commands:#?}")
}

fn subject_of_raw(raw: &[u8]) -> String {
    MessageParser::default().parse(raw).and_then(|m| m.subject().map(str::to_owned)).unwrap_or_default()
}

#[test]
fn compose_windows_draft_attach_and_send_against_loopback_servers() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("compose-e2e-{}", uuid::Uuid::new_v4()));
    let files = root.join("files");
    std::fs::create_dir_all(&files).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    for revision in 1..=10 {
        std::fs::write(files.join(format!("revision-{revision}.bin")), draft_revision::bytes(revision)).unwrap();
    }

    // The files the run picks and pastes: one to arrive exactly, one over the 20 MB limit, one
    // removed again, and a picture as the clipboard has it.
    let report = scrambled(300_000, 0x2545_f491);
    std::fs::write(files.join("report.bin"), &report).unwrap();
    std::fs::File::create(files.join("huge.bin")).unwrap().set_len(20 * 1024 * 1024 + 1).unwrap();
    std::fs::write(files.join("big.bin"), scrambled(3 * 1024 * 1024, 7)).unwrap();
    let mut png = Vec::new();
    let picture = image::RgbaImage::from_fn(24, 16, |x, y| image::Rgba([(x * 10) as u8, (y * 15) as u8, 200, 255]));
    image::DynamicImage::ImageRgba8(picture).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    std::fs::write(files.join("pasted.png"), &png).unwrap();
    for (name, seed) in DOCUMENTS {
        std::fs::write(files.join(name), document(seed)).unwrap();
    }

    let servers = tokio::runtime::Runtime::new().unwrap();
    let now = chrono::Utc::now().to_rfc2822();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 31),
        ImapFolder::new("Sent", r"\Sent", 32),
        ImapFolder::new("Drafts", r"\Drafts", 33),
        ImapFolder::new("Trash", r"\Trash", 34),
        ImapFolder::new("Junk", r"\Junk", 35),
        ImapFolder::new("Archive", r"\Archive", 36),
    ];
    folders[0].add(mail("budget@example.test", "Owner <owner@example.test>", "Budget question", &now, "Can we go ahead?"), &[]);
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let demo = format!("compose-e2e:{}:{}", imap.addr.port(), smtp.addr.port());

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
        if line == "[compose-e2e] PASS" {
            break Ok(());
        }
        if line.starts_with("[compose-e2e] FAIL") {
            break Err(line);
        }
        let Some(step) = line.strip_prefix("[compose-e2e] check ") else { continue };
        let wrong = check(step, &imap, &smtp, &report, &png);
        println!("[compose-e2e test] {step}: {}", if wrong.is_empty() { "servers as expected".to_owned() } else { wrong.join("; ") });
        let answer = if wrong.is_empty() { "ok".to_owned() } else { wrong.join("; ") };
        checked.push(step.to_owned());
        writeln!(stdin, "{answer}").unwrap();
        stdin.flush().unwrap();
    };
    let status = child.wait().unwrap();
    reader.join().unwrap();
    let _ = std::fs::remove_dir_all(&root);
    if let Err(e) = outcome {
        panic!("{e}\n{log:#?}\n{}", server_state(&imap));
    }
    assert!(status.success(), "{status}: {log:#?}");
    assert_eq!(
        checked,
        [
            "draft-saved",
            "draft-sent",
            "attachments",
            "lose-reply",
            "uncertain",
            "forward-saved",
            "forward-discarded",
            "archived",
            "reject-next",
            "retried",
            "windows",
            "saved-and-discarded",
            "receive-only",
            "documents"
        ]
    );
    // Everything the run sent, and nothing more: one per message, plus the unconfirmed one.
    let sent = smtp.state.lock().unwrap().messages.clone();
    let mut subjects: Vec<String> = sent.iter().map(subject_of).collect();
    subjects.sort();
    assert_eq!(
        subjects,
        ["Attachment bytes", "Draft lifecycle 10", "Dropped documents", "Re: Budget question", "Retry after failure", "Unconfirmed send", "Unconfirmed send"],
        "{log:#?}"
    );
}
