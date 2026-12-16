//! 待办事项 and 提取待办 end to end in the native window, against loopback servers only: a
//! mailbox over the test's IMAP server and a stand-in AI model (support/ai_model.rs). The app
//! (`--demo todos-e2e`, src/app/todos/e2e.rs) asks for a mail's to-dos from the reader's menu
//! (first with AI off), works the to-dos view (add, Escape, rename, tick, open again, remove),
//! turns on 自动提取待办 with a rule of its own, and opens a mail from its to-do.
//!
//! After each step the app waits while the test reads the database (read-only, support/db.rs);
//! the test checks what the model was sent and what the database holds after each step.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;
#[path = "support/ai_model.rs"]
mod ai_model;
#[path = "support/db.rs"]
mod db;

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ai_model::{AiModel, Asked, Reply};
use db::query;
use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

const USER: &str = "todos@example.test";
const PASSWORD: &str = "loopback-app-password";
const PLANNING: &str = "Q1 planning";
const OFFSITE: &str = "Team offsite";
const OLD: &str = "An older request";

fn mail(id: &str, from: &str, subject: &str, date: &str, body: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

/// The sources an extraction request sends (none for other requests).
fn sources(asked: &Asked) -> Option<Vec<serde_json::Value>> {
    let v = serde_json::from_str::<serde_json::Value>(&asked.user()).ok()?;
    v.get("sources")?.as_array().cloned()
}

fn subjects(asked: &Asked) -> Vec<String> {
    sources(asked).unwrap_or_default().iter().map(|s| s["subject"].as_str().unwrap_or_default().to_owned()).collect()
}

/// What the stand-in model finds in each mail.
fn answer(sources: &[serde_json::Value]) -> serde_json::Value {
    let found: Vec<serde_json::Value> = sources
        .iter()
        .map(|s| {
            let items = match s["subject"].as_str().unwrap_or_default() {
                PLANNING => serde_json::json!([
                    {"title": "Send Bob the slides", "dueOn": "2030-01-04"},
                    {"title": "Book the meeting room", "dueOn": null},
                ]),
                OFFSITE => serde_json::json!([{"title": "Book flights for the offsite", "dueOn": null}]),
                _ => serde_json::json!([{"title": "Renew the domain", "dueOn": null}]),
            };
            serde_json::json!({"index": s["index"], "items": items})
        })
        .collect();
    serde_json::json!({ "sources": found })
}

/// Unread messages in the inboxes (the app's own count, `unread_inbox_count`).
const UNREAD: &str = "SELECT COUNT(*) FROM messages WHERE in_inbox=1 AND is_unread=1 AND is_spam=0 AND is_trash=0 AND is_draft=0 AND is_sent=0";

/// Every to-do: `title|the mail's subject|due|done|mailbox`.
fn todos(db: &Path) -> Vec<String> {
    query(
        db,
        "SELECT t.title, COALESCE(m.subject,'-'), COALESCE(t.due_on,'-'), t.completed, COALESCE(t.account_id,'-')
         FROM mail_todos t LEFT JOIN messages m ON m.id=t.message_id ORDER BY t.title",
    )
}

/// The mail looked at for to-dos.
fn scanned(db: &Path) -> Vec<String> {
    query(db, "SELECT m.subject FROM mail_todo_scans s JOIN messages m ON m.id=s.message_id ORDER BY m.subject")
}

#[test]
fn to_dos_are_extracted_and_worked_as_the_app_does() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("todos-e2e-{}", uuid::Uuid::new_v4()));
    let acks = root.join("acks");
    std::fs::create_dir_all(&acks).unwrap();
    let db = root.join("data").join("waftmail.sqlite");
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    let servers = tokio::runtime::Runtime::new().unwrap();
    let ago = |hours: i64| (chrono::Utc::now() - chrono::Duration::hours(hours)).to_rfc2822();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 51),
        ImapFolder::new("Sent", r"\Sent", 52),
        ImapFolder::new("Drafts", r"\Drafts", 53),
        ImapFolder::new("Trash", r"\Trash", 54),
        ImapFolder::new("Junk", r"\Junk", 55),
        ImapFolder::new("Archive", r"\Archive", 56),
    ];
    folders[0].add(mail("planning@example.test", "Bob Example <bob@example.test>", PLANNING, &ago(20), "Please send me the slides by Friday and book the meeting room for Monday."), &[]);
    folders[0].add(mail("offsite@example.test", "Carol Example <carol@example.test>", OFFSITE, &ago(2), "Could you book flights for the offsite next month?"), &[]);
    folders[0].add(mail("old@example.test", "Dan Example <dan@example.test>", OLD, &ago(120), "Please renew the domain before it lapses."), &[]);
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let model = AiModel::start(|asked| match sources(asked) {
        Some(sources) => Reply::text(answer(&sources).to_string()),
        None => Reply::text("ok"),
    });

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args([
            "--lang",
            "zh-CN",
            "--demo",
            &format!("todos-e2e:{}:{}:{}:{}", imap.addr.port(), smtp.addr.port(), model.port, acks.display()),
        ])
        .env("SSL_CERT_FILE", &ca)
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");

    // Each step: what the app reported, the to-dos and the scans after it, and how many
    // requests the model had had.
    let steps = Arc::new(Mutex::new(Vec::<(String, String, Vec<String>, Vec<String>, usize)>::new()));
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    // The unread mail in the inboxes when the last step was reported (the app waits for the
    // answer), and how long the app took to end once it had asked for its last writes and
    // quit (until its output closed, as the process ended).
    let unread_before = Arc::new(Mutex::new(Vec::<String>::new()));
    let quit_took = Arc::new(Mutex::new(None::<Duration>));
    let reader = {
        let (stdout, lines, steps) = (child.stdout.take().unwrap(), lines.clone(), steps.clone());
        let (asked, db, acks) = (model.asked.clone(), db.clone(), acks.clone());
        let (unread_before, quit_took) = (unread_before.clone(), quit_took.clone());
        std::thread::spawn(move || {
            let mut quitting = None;
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                lines.lock().unwrap().push(line.clone());
                if line == "[todos-e2e] queued, quitting" {
                    quitting = Some(Instant::now());
                }
                let Some(rest) = line.strip_prefix("[todos-e2e] step ") else { continue };
                let (name, report) = rest.split_once(": ").unwrap_or((rest, ""));
                let n = {
                    let mut steps = steps.lock().unwrap();
                    steps.push((name.to_owned(), report.to_owned(), todos(&db), scanned(&db), asked.lock().unwrap().len()));
                    steps.len()
                };
                if name == "jump" {
                    *unread_before.lock().unwrap() = query(&db, UNREAD);
                }
                std::fs::write(acks.join(format!("{n}.ack")), "").unwrap();
            }
            *quit_took.lock().unwrap() = quitting.map(|at| at.elapsed());
        })
    };
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(300) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the app did not finish: {:#?}", lines.lock().unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    reader.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    assert!(status.success() && lines.iter().any(|l| l == "[todos-e2e] PASS"), "{status}: {lines:#?}");
    let steps = steps.lock().unwrap().clone();
    let step = |name: &str| steps.iter().find(|s| s.0 == name).cloned().unwrap_or_else(|| panic!("no step {name}: {steps:#?}"));
    let asked = model.asked();
    for a in &asked {
        assert_eq!(a.path, "/v1/chat/completions", "{a:?}");
        assert_eq!(a.model(), "mock-chat");
        assert_eq!(a.key(), Some("sk-e2e-todos"));
        assert!(a.system().starts_with("Extract actionable requests that the recipient is clearly expected to do."), "{}", a.system());
    }

    // With AI off, 提取待办 opened the AI settings and asked nothing.
    let (_, report, todo_rows, scans, n) = step("ai off");
    assert_eq!(report, "settings open tab ai | toasts []");
    assert_eq!((todo_rows.len(), scans.len(), n), (0, 0, 0));

    // Then the mail's to-dos, with 正在提取… while the model was asked.
    let (_, report, todo_rows, scans, n) = step("extracted");
    assert_eq!(report, "while [\"正在提取…\"] after [\"新增 2 项待办\"]");
    assert_eq!(n, 1);
    assert_eq!(subjects(&asked[0]), [PLANNING]);
    assert!(sources(&asked[0]).unwrap()[0]["body"].as_str().is_some_and(|b| b.contains("send me the slides")), "{:?}", asked[0].user());
    assert!(!asked[0].system().contains("The recipient's own rules"), "no rules of one's own yet");
    assert_eq!(todo_rows, [format!("Book the meeting room|{PLANNING}|-|0|-"), format!("Send Bob the slides|{PLANNING}|2030-01-04|0|-")]);
    assert_eq!(scans, [PLANNING]);

    // Again: the mail read again, nothing new.
    let (_, report, todo_rows, _, n) = step("again");
    // Read again once 新增 2 项待办 had left on its own: one toast, its own.
    assert_eq!(report, "first left true | [\"没有发现新的待办\"]");
    assert_eq!((n, subjects(&asked[1])), (2, vec![PLANNING.to_owned()]));
    assert_eq!(todo_rows.len(), 2);

    // 待办事项: the dated one first.
    let (_, report, ..) = step("view");
    assert_eq!(
        report,
        format!("folder todos completed-tab false items [\"Send Bob the slides|{PLANNING}|2030-01-04|false\", \"Book the meeting room|{PLANNING}|-|false\"] editing false finishing false | toasts []")
    );

    // Escape dropped what was typed; Return added it (with single spaces), the line emptied.
    let (_, report, todo_rows, ..) = step("added");
    assert!(report.starts_with("escape (\"\", 2) | "), "{report}");
    assert!(report.contains("\"Buy milk||-|false\""), "{report}");
    assert!(todo_rows.contains(&"Buy milk|-|-|0|-".to_owned()), "{todo_rows:?}");

    // The title changed.
    let (_, report, todo_rows, ..) = step("renamed");
    assert!(report.starts_with("field showed \"Buy milk\" | "), "{report}");
    assert!(todo_rows.contains(&"Buy oat milk|-|-|0|-".to_owned()) && !todo_rows.iter().any(|r| r.starts_with("Buy milk|")), "{todo_rows:?}");

    // Ticked: the tick showed first, then it was done and left the tab.
    let (_, report, todo_rows, ..) = step("completed");
    assert!(report.starts_with("ticked folder todos completed-tab false") && report.contains("finishing true"), "{report}");
    let then = report.split(" | then ").nth(1).unwrap();
    assert!(!then.contains("Send Bob the slides"), "{report}");
    assert!(todo_rows.contains(&format!("Send Bob the slides|{PLANNING}|2030-01-04|1|-")), "{todo_rows:?}");

    // Opened again from 已完成.
    let (_, report, todo_rows, ..) = step("reopened");
    assert!(report.starts_with("folder todos completed-tab true items []"), "{report}");
    assert!(todo_rows.contains(&format!("Send Bob the slides|{PLANNING}|2030-01-04|0|-")), "{todo_rows:?}");

    // Removed for good.
    let (_, report, todo_rows, ..) = step("removed");
    assert!(!report.contains("Buy oat milk"), "{report}");
    assert!(!todo_rows.iter().any(|r| r.starts_with("Buy oat milk|")), "{todo_rows:?}");

    // 自动提取待办 over 48 hours: the recent unread mail only, asked with the rule.
    let (_, _, todo_rows, scans, n) = step("auto");
    let auto = &asked[step("removed").4..n];
    assert_eq!(auto.len(), 1, "{auto:?}");
    assert_eq!(subjects(&auto[0]), [OFFSITE]);
    assert!(auto[0].system().contains("The recipient's own rules") && auto[0].system().ends_with("会议邀请也算一项待办"), "{}", auto[0].system());
    assert!(todo_rows.contains(&format!("Book flights for the offsite|{OFFSITE}|-|0|-")), "{todo_rows:?}");
    assert_eq!(scans, [PLANNING, OFFSITE]);
    assert!(!todo_rows.iter().any(|r| r.contains(OLD)), "the mail older than the window was left alone");

    // The to-do's mail opened at its message, the view kept.
    let (_, report, ..) = step("jump");
    assert_eq!(report, format!("folder todos selected Some(\"{PLANNING}\") source is the to-do's true extract reads it true"));
    assert_eq!(step("jump").4, step("auto").4, "nothing more asked");

    // The window widened to 168 hours: the older mail, now inside it, asked about once by
    // itself (with the rule), and its to-do added.
    let (_, _, todo_rows, scans, n) = step("wider");
    let wider = &asked[step("jump").4..n];
    assert_eq!(wider.len(), 1, "{wider:?}");
    assert_eq!(subjects(&wider[0]), [OLD]);
    assert!(wider[0].system().ends_with("会议邀请也算一项待办"), "{}", wider[0].system());
    assert!(todo_rows.contains(&format!("Renew the domain|{OLD}|-|0|-")), "{todo_rows:?}");
    assert_eq!(scans, [OLD, PLANNING, OFFSITE]);

    // Nothing asked during the quit step (narrowing the window to 24 hours asks nothing).
    assert_eq!(asked.len(), n, "nothing asked during quit: {:?}", &asked[n..]);

    // Asked for in one moment, the app quitting in it: all of it saved (read once the app had
    // gone).
    assert!(lines.iter().any(|l| l == "[todos-e2e] queued, quitting"), "the writes asked for: {lines:#?}");
    let quit_took = quit_took.lock().unwrap().expect("the app ended after asking for them");
    println!("[todos-e2e test] quit took {quit_took:?} (writes still running are waited for up to 3 s)");
    let unread = unread_before.lock().unwrap().clone();
    assert!(unread.len() == 1 && unread[0] != "0", "there was unread mail to mark read: {unread:?}");
    let after = todos(&db);
    assert!(after.contains(&format!("Book flights for the offsite|{OFFSITE}|-|1|-")), "ticked within its 280 ms: {after:?}");
    assert!(after.contains(&format!("Send Bob the final slides|{PLANNING}|2030-01-04|0|-")), "renamed: {after:?}");
    assert!(after.iter().any(|r| r.starts_with("Pack the charger|-|-|0|")), "added: {after:?}");
    let filed = query(&db, "SELECT m.subject, t.source, t.category, t.reply_p FROM message_triage t JOIN messages m ON m.id=t.message_id");
    assert!(filed.contains(&format!("{PLANNING}|user|receipt|1.0")), "filed: {filed:?}");
    assert_eq!(query(&db, UNREAD), ["0"], "all marked read");
    let hours = query(&db, "SELECT json_extract(value_json, '$.todoScanHours') FROM kv_settings WHERE key = 'app_settings'");
    assert_eq!(hours, ["24"], "the setting");
    drop(imap);
    drop(smtp);
}
