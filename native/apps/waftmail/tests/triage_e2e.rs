//! The decision model end to end in the native window, against loopback servers only: a
//! mailbox over the test's IMAP server and a stand-in decision model speaking the chat
//! interface (support/ai_model.rs). The app (`--demo triage-e2e`,
//! src/app/settings/decision/e2e.rs) sets the model up in 决策模型 (自定义, a refused key kept
//! with 仍然保存, a key that works, on), sorts the earlier mail with 补分拣 (stopped while the
//! model refuses, then 重试), uses the inbox's 待回复 and 分类 filters, files a conversation
//! from its menu, corrects the reader's tag, sees a new mail sorted as it arrives, asks the
//! attachment check of a draft, and turns the model off.
//!
//! After each step the app waits while the test reads the database (read-only, support/db.rs)
//! and changes how the model answers; the test checks what the model was sent, what the
//! database holds after each step, and the decision model's events.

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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ai_model::{AiModel, Asked, Reply};
use db::query;
use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

const USER: &str = "triage@example.test";
const PASSWORD: &str = "loopback-app-password";
const CONTRACT: &str = "Can you review the contract?";
const INVOICE: &str = "Your invoice is ready";
const DIGEST: &str = "Weekly digest";
const NOTICE: &str = "Your password was changed";
const LUNCH: &str = "Lunch on Friday?";

fn mail(id: &str, from: &str, subject: &str, date: &str, extra: &str, body: &str) -> Vec<u8> {
    format!(
        "From: {from}\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\n{extra}MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

/// The questions a decision request asks and the state it shows (none for other requests).
fn decision(asked: &Asked) -> Option<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(&asked.user()).ok().filter(|v| v.get("QUESTIONS").is_some())
}

fn questions(v: &serde_json::Value) -> Vec<String> {
    let mut ids: Vec<String> = v["QUESTIONS"].as_object().map(|q| q.keys().cloned().collect()).unwrap_or_default();
    ids.sort();
    ids
}

/// How the stand-in model answers each question.
fn answer(v: &serde_json::Value) -> serde_json::Value {
    let state = &v["STATE"];
    let subject = state["subject"].as_str().unwrap_or_default();
    let person = subject.contains("contract") || subject.contains("Lunch");
    let mut answers = serde_json::Map::new();
    for id in questions(v) {
        let given = match id.as_str() {
            "probe" => serde_json::json!({"p": 0.9}),
            "attachment" => serde_json::json!({"p": if state["draft"].as_str().unwrap_or_default().contains("attached") { 0.95 } else { 0.05 }}),
            "reply" => serde_json::json!({"p": if subject.contains("contract") { 0.92 } else if person { 0.88 } else { 0.05 }}),
            "category" => {
                let choice = if person { "people" } else if subject.contains("invoice") { "receipt" } else { "other" };
                serde_json::json!({"choice": choice, "p": 0.9})
            }
            _ => serde_json::json!({"p": 0.05}),
        };
        answers.insert(id, given);
    }
    serde_json::json!({ "answers": answers })
}

/// Each conversation's filing, by subject: `subject|category|needs a reply`.
fn filed(db: &Path) -> Vec<String> {
    query(db, "SELECT subject, COALESCE(triage_category,'-'), COALESCE(triage_reply>=0.6,'-') FROM threads ORDER BY subject")
}

/// Each decision stored, by subject: `subject|source|category|reply_p|phishing`.
fn decided(db: &Path) -> Vec<String> {
    query(
        db,
        "SELECT m.subject, t.source, COALESCE(t.category,'-'), COALESCE(t.reply_p,'-'), t.phishing_json IS NOT NULL
         FROM message_triage t JOIN messages m ON m.id=t.message_id ORDER BY m.subject",
    )
}

#[test]
fn the_decision_model_sorts_the_inbox_as_the_app_does() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("triage-e2e-{}", uuid::Uuid::new_v4()));
    let acks = root.join("acks");
    std::fs::create_dir_all(&acks).unwrap();
    let db = root.join("data").join("waftmail.sqlite");
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
    let servers = tokio::runtime::Runtime::new().unwrap();
    let yesterday = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc2822();
    let mut folders = vec![
        ImapFolder::new("INBOX", "", 41),
        ImapFolder::new("Sent", r"\Sent", 42),
        ImapFolder::new("Drafts", r"\Drafts", 43),
        ImapFolder::new("Trash", r"\Trash", 44),
        ImapFolder::new("Junk", r"\Junk", 45),
        ImapFolder::new("Archive", r"\Archive", 46),
    ];
    let inbox = &mut folders[0];
    inbox.add(mail("contract@example.test", "Bob Example <bob@example.test>", CONTRACT, &yesterday, "", "Hi, could you review the contract and tell me by Thursday whether it works for you?"), &[]);
    inbox.add(mail("invoice@shop.example", "Shop <billing@shop.example>", INVOICE, &yesterday, "", "Your invoice for December is ready."), &[]);
    inbox.add(
        mail("digest@news.example", "News <digest@news.example>", DIGEST, &yesterday, "List-Unsubscribe: <https://news.example/unsubscribe>\r\n", "This week in news."),
        &[],
    );
    inbox.add(mail("notice@service.example", "Service <no-reply@service.example>", NOTICE, &yesterday, "", "Your password was changed just now."), &[]);
    let imap = Arc::new(servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders)));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));

    // The model refuses the "bad" key always, and sorting while `refuse` is set (as a key that
    // was revoked would).
    let refuse = Arc::new(AtomicBool::new(false));
    let model = {
        let refuse = refuse.clone();
        AiModel::start(move |asked| {
            let refused = || Reply::Status(401, serde_json::json!({"error": {"message": "Incorrect API key provided", "type": "invalid_request_error"}}));
            let Some(v) = decision(asked) else { return Reply::text("{}") };
            if asked.key() == Some("sk-e2e-bad") {
                return refused();
            }
            if refuse.load(Ordering::SeqCst) && questions(&v).contains(&"urgent".to_owned()) {
                return refused();
            }
            Reply::text(answer(&v).to_string())
        })
    };

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args([
            "--lang",
            "zh-CN",
            "--demo",
            &format!("triage-e2e:{}:{}:{}:{}", imap.addr.port(), smtp.addr.port(), model.port, acks.display()),
        ])
        .env("SSL_CERT_FILE", &ca)
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");

    // Each step: what the app reported, the database after it, and how many requests the
    // model had had.
    let steps = Arc::new(Mutex::new(Vec::<(String, String, Vec<String>, Vec<String>, usize)>::new()));
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader = {
        let (stdout, lines, steps, refuse) = (child.stdout.take().unwrap(), lines.clone(), steps.clone(), refuse.clone());
        let (asked, db, acks) = (model.asked.clone(), db.clone(), acks.clone());
        let imap = imap.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                lines.lock().unwrap().push(line.clone());
                let Some(rest) = line.strip_prefix("[triage-e2e] step ") else { continue };
                let (name, report) = rest.split_once(": ").unwrap_or((rest, ""));
                let n = {
                    let mut steps = steps.lock().unwrap();
                    steps.push((name.to_owned(), report.to_owned(), filed(&db), decided(&db), asked.lock().unwrap().len()));
                    steps.len()
                };
                match name {
                    // The key that worked is revoked: the pass over earlier mail will stop.
                    "enabled" => refuse.store(true, Ordering::SeqCst),
                    // It works again: 重试.
                    "failure" => refuse.store(false, Ordering::SeqCst),
                    // A new mail from a person, arriving now.
                    "tag" => {
                        // Dated after 决策模型 was turned on. The automatic pass takes mail dated
                        // after that moment (`m.date > decision_auto_since`, in milliseconds),
                        // and a Date header counts whole seconds: a mail sent within the same
                        // second as turning it on is left out, here as in the desktop app. So the
                        // mail is sent once the next second has begun.
                        let into_second = chrono::Utc::now().timestamp_subsec_millis() as u64;
                        std::thread::sleep(Duration::from_millis(1000 - into_second.min(1000) + 20));
                        let now = chrono::Utc::now().to_rfc2822();
                        imap.deliver_to_inbox(mail("lunch@example.test", "Carol Example <carol@example.test>", LUNCH, &now, "", "Are you free for lunch on Friday?"));
                    }
                    _ => {}
                }
                std::fs::write(acks.join(format!("{n}.ack")), "").unwrap();
            }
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
    assert!(status.success() && lines.iter().any(|l| l == "[triage-e2e] PASS"), "{status}: {lines:#?}");
    let steps = steps.lock().unwrap().clone();
    let step = |name: &str| steps.iter().find(|s| s.0 == name).cloned().unwrap_or_else(|| panic!("no step {name}: {steps:#?}"));
    let asked = model.asked();
    let base = model.base_url();
    for a in &asked {
        assert_eq!(a.path, "/v1/chat/completions", "{a:?}");
        assert_eq!(a.model(), "mock-decision");
        assert!(a.system().starts_with("You are a decision function."), "{}", a.system());
        assert!(!a.streamed());
    }
    let asks: Vec<(Vec<String>, String, Option<String>)> = asked
        .iter()
        .map(|a| {
            let v = decision(a).expect("a decision request");
            let subject = v["STATE"]["subject"].as_str().unwrap_or_default().to_owned();
            (questions(&v), subject, a.key().map(str::to_owned))
        })
        .collect();
    let probe = vec!["probe".to_owned()];

    // Listed before anything was set up: no filters offered, nothing sorted.
    let (_, report, rows, triage, _) = step("listed");
    assert!(report.ends_with("offered (false, false)"), "{report}");
    assert!(rows.iter().all(|r| r.ends_with("|-|-")), "{rows:?}");
    assert!(triage.is_empty());

    // Opened: Jev, off, nothing saved yet.
    let (_, report, ..) = step("opened");
    assert!(report.contains("| page jev enabled false"), "{report}");
    assert!(report.contains("status Quiet \"粘贴密钥后会自动测试并保存，修改即生效\""), "{report}");

    // 自定义 with the address and the model typed: saved as each field was left.
    let (_, report, ..) = step("custom");
    assert!(report.starts_with(&format!("saved custom {base} mock-decision chat enabled false key false")), "{report}");
    assert!(report.contains("status Quiet"), "{report}");

    // The refused key: tested with that key, the service's words shown, nothing saved.
    let (_, report, _, _, n) = step("refused");
    assert_eq!(&asks[..n], &[(probe.clone(), String::new(), Some("sk-e2e-bad".to_owned()))]);
    assert!(report.starts_with(&format!("saved custom {base} mock-decision chat enabled false key false")), "{report}");
    assert!(report.contains("test Some(\"ok false 决策模型返回错误 (401 Unauthorized)"), "{report}");
    assert!(report.contains("key 10 chars"), "{report}");

    // 仍然保存: kept untested (not asked again), the field emptied, the failed test's box gone.
    let (_, report, _, _, n) = step("kept");
    assert_eq!(n, 1);
    assert!(report.starts_with(&format!("saved custom {base} mock-decision chat enabled false key true")), "{report}");
    assert!(report.contains("key 0 chars testing false test None"), "{report}");
    assert!(report.contains("密钥已保存。开启后自动分拣新邮件"), "{report}");

    // A key that works, tested as the field was left, then saved.
    let (_, report, _, _, n) = step("accepted");
    assert_eq!(&asks[1..n], &[(probe.clone(), String::new(), Some("sk-e2e-good".to_owned()))]);
    assert!(report.contains("test Some(\"ok true 连接成功（模型：mock-decision）\")"), "{report}");
    assert!(report.contains("key 0 chars"), "{report}");
    assert!(report.contains("决策模型配置已保存"), "{report}");

    // On: offered in the inbox; the first pass (over mail that arrives from now on) asked nothing.
    let (_, report, rows, triage, n) = step("enabled");
    assert_eq!(n, 2, "{asks:?}");
    assert!(report.starts_with(&format!("saved custom {base} mock-decision chat enabled true key true")), "{report}");
    assert!(report.contains("status Ready \"已就绪，新邮件会自动分拣\" failure None backfilling false | offered (true, true)"), "{report}");
    assert!(rows.iter().all(|r| r.ends_with("|-|-")), "{rows:?}");
    assert!(triage.is_empty());

    // 补分拣 while the model refuses: every message asked once, nothing stored, the banner.
    let (_, report, _, triage, n) = step("failure");
    let sorting = &asks[2..n];
    assert_eq!(sorting.len(), 4, "{sorting:?}");
    assert!(sorting.iter().all(|(_, _, key)| key.as_deref() == Some("sk-e2e-good")));
    assert!(triage.is_empty(), "{triage:?}");
    assert!(report.contains("status Error \"分拣已暂停\" failure Some(\"决策模型拒绝了 API 密钥，请更新密钥\") backfilling false"), "{report}");

    // 重试: the pass over earlier mail again; the model for the people and the bill, the rules
    // for the digest (a list) and the notice (an automated sender), every one checked for
    // phishing.
    let (_, report, rows, triage, n) = step("retried");
    let mut retried: Vec<(Vec<String>, String)> = asks[step("failure").4..n].iter().map(|(q, s, _)| (q.clone(), s.clone())).collect();
    retried.sort_by(|a, b| a.1.cmp(&b.1));
    let full: Vec<String> = ["category", "credentials", "impersonation", "reply", "urgent"].map(str::to_owned).to_vec();
    let phishing: Vec<String> = ["credentials", "impersonation", "urgent"].map(str::to_owned).to_vec();
    assert_eq!(
        retried,
        [
            (full.clone(), CONTRACT.to_owned()),
            (phishing.clone(), DIGEST.to_owned()),
            (full.clone(), INVOICE.to_owned()),
            (phishing.clone(), NOTICE.to_owned()),
        ]
    );
    assert!(report.contains("status Ready \"已就绪，") && report.contains("分拣了 4 封新邮件\" failure None backfilling false"), "{report}");
    assert_eq!(
        triage,
        [
            format!("{CONTRACT}|model|people|0.92|1"),
            format!("{DIGEST}|rule|newsletter|0.0|1"),
            format!("{INVOICE}|model|receipt|0.05|1"),
            format!("{NOTICE}|rule|notification|0.0|1"),
        ]
    );
    assert_eq!(rows, [format!("{CONTRACT}|people|1"), format!("{DIGEST}|newsletter|0"), format!("{INVOICE}|receipt|0"), format!("{NOTICE}|notification|0")]);

    // The inbox: the badge on the one that waits for a reply.
    let (_, report, ..) = step("badges");
    assert!(report.contains(&format!("{CONTRACT} +待回复 [people]")), "{report}");
    assert_eq!(report.matches("+待回复").count(), 1, "{report}");
    let (_, report, ..) = step("reply filter");
    assert!(report.starts_with("filter Some(\"reply\") rows Can you review the contract? +待回复 [people]"), "{report}");
    let (_, report, ..) = step("dropdown");
    assert_eq!(
        report,
        "counts reply 1 {\"newsletter\": 1, \"notification\": 1, \"people\": 1, \"receipt\": 1} entries [\"往来邮件\", \"通知\", \"订阅\", \"账单与订单\", \"验证码\", \"推广\", \"其他\"]"
    );
    let (_, report, ..) = step("category filter");
    assert_eq!(report, format!("filter Some(\"receipt\") rows {INVOICE} [receipt]"));
    let (_, report, ..) = step("cleared");
    assert!(report.starts_with("filter None rows "), "{report}");
    assert_eq!(report.matches(" | ").count(), 3, "{report}");

    // Filed from the menu's 分类: the person's word over the model's.
    let (_, report, rows, triage, n) = step("filed");
    assert!(report.contains(&format!("{INVOICE} +待回复 [promotion]")), "{report}");
    assert!(triage.contains(&format!("{INVOICE}|user|promotion|1.0|1")), "{triage:?}");
    assert!(rows.contains(&format!("{INVOICE}|promotion|1")), "{rows:?}");
    assert_eq!(n, step("retried").4, "filing asks the model nothing");

    // The reader's tag: 待回复 taken off the contract; the tag stays for its category.
    let (_, report, rows, triage, _) = step("tag");
    assert!(report.contains(&format!("{CONTRACT} [people]")) && report.ends_with("tag shown true"), "{report}");
    assert!(triage.contains(&format!("{CONTRACT}|user|people|0.0|1")), "{triage:?}");
    assert!(rows.contains(&format!("{CONTRACT}|people|0")), "{rows:?}");

    // The new mail, sorted as it arrived (the automatic pass, the model asked about it only).
    let (_, report, _, triage, n) = step("arrived");
    assert!(report.contains(&format!("{LUNCH} +待回复 [people]")), "{report}");
    assert_eq!(asks[step("tag").4..n].iter().map(|(q, s, _)| (q.clone(), s.clone())).collect::<Vec<_>>(), [(full.clone(), LUNCH.to_owned())]);
    assert!(triage.contains(&format!("{LUNCH}|model|people|0.88|1")), "{triage:?}");

    // 发送前查附件: the draft that says something is attached, and one that doesn't.
    let (_, report, _, _, n) = step("draft check");
    assert_eq!(report, "attached Some(0.95) plain Some(0.05)");
    assert_eq!(asks[step("arrived").4..n].iter().map(|(q, _, _)| q.clone()).collect::<Vec<_>>(), [vec!["attachment".to_owned()], vec!["attachment".to_owned()]]);

    // Off: no filters, the 待回复 filter chosen before lifted, everything listed.
    let (_, report, ..) = step("off");
    assert!(report.starts_with(&format!("saved custom {base} mock-decision chat enabled false key true")), "{report}");
    assert!(report.contains("offered (false, false)") && report.contains("filter None rows "), "{report}");
    assert_eq!(asked.len(), step("draft check").4, "nothing asked once off");

    // Filed in the moment the app quit: the filing was saved all the same (read once the app
    // had gone).
    assert!(lines.iter().any(|l| l == "[triage-e2e] filed, quitting"), "{lines:#?}");
    let after = decided(&db);
    assert!(after.iter().any(|r| r.starts_with(&format!("{LUNCH}|user|receipt|"))), "{after:?}");
    let threads = filed(&db);
    assert!(threads.iter().any(|r| r.starts_with(&format!("{LUNCH}|receipt|"))), "{threads:?}");
    // And both switches: the second save, queued behind the first, landed too.
    let switched = lines.iter().find_map(|l| l.strip_prefix("[triage-e2e] switched: ")).expect("the switches turned");
    let stored = query(&db, "SELECT 'sendCheck ' || json_extract(value_json,'$.sendCheck') || ' phishing ' || json_extract(value_json,'$.phishing') FROM kv_settings WHERE key='decision_config'");
    let switched = switched.replace("true", "1").replace("false", "0");
    assert_eq!(stored, [switched], "both decision saves stored");

    // The decision model's events: the pass that stopped, 重试's pass over earlier mail
    // (started, then over), and each pass's status.
    let events: Vec<&str> = lines.iter().filter_map(|l| l.strip_prefix("[triage-e2e] event ")).filter(|e| !e.starts_with("data-changed")).collect();
    let backfill: Vec<&str> = events.iter().copied().filter(|e| e.starts_with("waftmail://decision-backfill")).collect();
    assert_eq!(backfill, ["waftmail://decision-backfill false", "waftmail://decision-backfill true", "waftmail://decision-backfill false"], "{events:#?}");
    let status: Vec<serde_json::Value> = events
        .iter()
        .filter_map(|e| e.strip_prefix("waftmail://decision-status "))
        .map(|p| serde_json::from_str(p).unwrap())
        .collect();
    assert!(status.iter().any(|s| s["working"] == true), "{status:#?}");
    assert!(status.iter().any(|s| s["error"] == "决策模型拒绝了 API 密钥，请更新密钥" && s["detail"].as_str().is_some_and(|d| d.contains("401"))), "{status:#?}");
    assert!(status.iter().any(|s| s["decided"] == 4 && s["error"].is_null()), "{status:#?}");
    assert!(lines.iter().any(|l| l == "[triage-e2e] event data-changed"), "sorting announced its changes");
    drop(imap);
    drop(smtp);
}
