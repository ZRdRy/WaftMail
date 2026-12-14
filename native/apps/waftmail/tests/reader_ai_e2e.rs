//! The reader's AI end to end in the native window, against loopback servers only: a mail over
//! the test's IMAP server, and a stand-in OpenAI-compatible model (support/ai_model.rs). The app
//! (`--demo reader-ai-e2e`, src/app/reader/ai_e2e.rs) asks about the mail's text in the 问 AI
//! panel: an answer streamed, a question with the mail attached, a failure retried, a refused
//! key replaced in place, 停止, the panel closed mid-answer, and AI turned off.
//!
//! The test checks what the model was sent and when the app hung up on a stream; the app checks
//! what the panel shows.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;
#[path = "support/ai_model.rs"]
mod ai_model;

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ai_model::{AiModel, Asked, Reply};
use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";
const BODY: &str = "Q3 plan: we ship sync first, then search. Search lands in September.";
const ANSWER: &str = "The team ships sync first; search follows in September.";

fn mail(id: &str, subject: &str, date: &str, body: &str) -> Vec<u8> {
    format!(
        "From: Bob Example <bob@example.test>\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

const REPLY_JSON: &str = r#"{"subject":"Re: Quarterly plan","textBody":"Thanks Bob, sync first works for us.\n\nWe will plan search for September."}"#;

/// The request's payload, for AI 智能回复 (its system prompt is the desktop's reply writer's).
fn reply_payload(asked: &Asked) -> Option<serde_json::Value> {
    asked.system().starts_with("你是 Waft 的邮件代写助手").then(|| serde_json::from_str(&asked.user()).ok()).flatten()
}

/// The request's question and passage, for asks (none for the connection probe).
fn ask(asked: &Asked) -> Option<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(&asked.user()).ok().filter(|v| v.get("question").is_some())
}

#[test]
fn the_reader_asks_ai_about_selected_text() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("reader-ai-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, &tls.ca_pem).unwrap();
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
    folders[0].add(mail("plan@example.test", "Quarterly plan", &now, &format!("<p>{BODY}</p>")), &[]);
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));

    let seen: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
    let model = AiModel::start(move |asked| {
        // 发送前检查附件's question (System One): the draft speaks of a file.
        if asked.path == "/v1/systemone" {
            return Reply::Status(200, serde_json::json!({"answers": {"attachment": {"noul": 0.93}}}));
        }
        // AI 智能回复: the reply as JSON, its words streamed; "hang" never finishes.
        if let Some(reply) = reply_payload(asked) {
            if reply["userInstruction"] == "hang" {
                return Reply::Hang { pieces: vec!["{\"subject\":\"Re: Quarterly plan\",\"textBody\":\"Partial ".into(), "words ".into()] };
            }
            return Reply::Text { content: REPLY_JSON.into(), chunk: 6, pause: Duration::from_millis(40) };
        }
        let Some(request) = ask(asked) else { return Reply::text("ok") };
        let question = request["question"].as_str().unwrap_or_default().to_owned();
        let times = {
            let mut seen = seen.lock().unwrap();
            let n = seen.entry(question.clone()).or_default();
            *n += 1;
            *n
        };
        if question.contains("fail-500") && times == 1 {
            return Reply::Status(500, serde_json::json!({"error": {"message": "upstream exploded", "type": "server_error"}}));
        }
        if question.contains("fail-401") && asked.key() == Some("sk-e2e-reader") {
            return Reply::Status(401, serde_json::json!({"error": {"message": "Incorrect API key provided", "type": "invalid_request_error"}}));
        }
        if question == "hang" {
            return Reply::Hang { pieces: vec!["Partial ".into(), "answer ".into()] };
        }
        Reply::Text { content: ANSWER.into(), chunk: 4, pause: Duration::from_millis(60) }
    });

    let mut child = Command::new(env!("CARGO_BIN_EXE_waftmail-native"))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--lang", "zh-CN", "--demo", &format!("reader-ai-e2e:{}:{}:{}", imap.addr.port(), smtp.addr.port(), model.port)])
        .env("SSL_CERT_FILE", &ca)
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    // How many requests and hung-up streams the model had seen when the app reached each step.
    let marks = Arc::new(Mutex::new(Vec::<(String, usize, usize)>::new()));
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader = {
        let (stdout, lines, marks) = (child.stdout.take().unwrap(), lines.clone(), marks.clone());
        let (asked, hung) = (model.asked.clone(), model.hung_up.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                if let Some(mark) = line.strip_prefix("[ai-e2e] mark ") {
                    marks.lock().unwrap().push((mark.to_owned(), asked.lock().unwrap().len(), *hung.lock().unwrap()));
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
        if started.elapsed() > Duration::from_secs(180) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the app did not finish: {:?}", lines.lock().unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    reader.join().unwrap();
    let lines = lines.lock().unwrap().clone();
    assert!(status.success() && lines.iter().any(|l| l == "[ai-e2e] PASS"), "{status}: {lines:#?}");

    let asked = model.asked();
    let marks = marks.lock().unwrap().clone();
    println!("marks: {marks:?}");
    let at = |name: &str| marks.iter().find(|(m, _, _)| m == name).cloned().unwrap_or_else(|| panic!("no mark {name}: {marks:?}"));
    let asks: Vec<(serde_json::Value, Option<String>)> = asked.iter().filter_map(|a| ask(a).map(|v| (v, a.key().map(str::to_owned)))).collect();
    for a in asked.iter().filter(|a| a.path != "/v1/systemone") {
        assert_eq!(a.path, "/v1/chat/completions");
        assert_eq!(a.model(), "mock-chat");
    }
    // Every question is streamed, and answered in the saved interface language: a new
    // database has none saved, which the desktop's prompt takes as 简体中文.
    for a in asked.iter().filter(|a| ask(a).is_some()) {
        assert!(a.streamed(), "{a:?}");
        assert!(a.system().starts_with("You help a WaftMail reader understand a selected passage. Answer the reader's question in 简体中文 in concise plain text."), "{}", a.system());
    }

    // 1. 解释这段 about the selected text, without the mail.
    let first = &asks[0].0;
    assert_eq!(first["question"], "解释这段");
    assert_eq!(first["selectedText"].as_str().map(str::trim), Some(BODY));
    assert!(first.get("mailContext").is_none(), "{first}");
    assert_eq!(asks[0].1.as_deref(), Some("sk-e2e-reader"));
    assert_eq!(at("explained").1, 1);

    // 2. The typed question, with the mail.
    let second = &asks[1].0;
    assert_eq!(second["question"], "When does search ship?");
    assert!(second["mailContext"].as_str().is_some_and(|c| c.contains(BODY)), "{second}");
    assert_eq!(at("context").1, 2);

    // 3. Failed once (500), then asked again by 重试.
    let fails: Vec<&serde_json::Value> = asks.iter().map(|(v, _)| v).filter(|v| v["question"] == "fail-500 once").collect();
    assert_eq!(fails.len(), 2);
    assert_eq!(at("retried").1, 4);

    // 4. The refused key, the connection probe with the new key, the question again with it.
    let after_retry: Vec<(String, Option<String>)> = asked[at("retried").1..at("fixed").1]
        .iter()
        .map(|a| (ask(a).map(|v| v["question"].as_str().unwrap_or_default().to_owned()).unwrap_or_else(|| a.user()), a.key().map(str::to_owned)))
        .collect();
    assert_eq!(
        after_retry,
        [
            ("fail-401".to_owned(), Some("sk-e2e-reader".to_owned())),
            ("ping".to_owned(), Some("sk-e2e-new".to_owned())),
            ("fail-401".to_owned(), Some("sk-e2e-new".to_owned())),
        ]
    );

    // 5. and 6. Stopped, then closed, mid-answer: the app hung up on both streams.
    assert_eq!(at("stopped").2, 1, "{marks:?}");
    assert_eq!(at("closed").2, 2, "{marks:?}");

    // 7. AI 智能回复 with 礼貌确认, in the default tone, to the sender only, streamed.
    let replies: Vec<&Asked> = asked[at("closed").1..at("replied").1].iter().collect();
    assert_eq!(replies.len(), 1, "{replies:?}");
    let reply = reply_payload(replies[0]).expect("a reply request");
    assert!(replies[0].streamed());
    assert_eq!(replies[0].key(), Some("sk-e2e-new"));
    assert_eq!(reply["threadSubject"], "Quarterly plan");
    assert_eq!(reply["replyToRecipient"]["email"], "bob@example.test");
    assert_eq!(reply["requestedIntent"], "礼貌确认收到并同意/配合推进");
    assert_eq!(reply["requestedTone"], "专业、克制、礼貌");
    assert_eq!(reply["userInstruction"], "");
    assert!(reply.get("replyAudience").is_none(), "{reply}");
    assert!(reply["conversationHistory"].to_string().contains("Search lands in September"), "{reply}");

    // 8. The stopped reply: asked once, hung up on.
    let stopped: Vec<serde_json::Value> = asked[at("replied").1..at("reply-stopped").1].iter().filter_map(reply_payload).collect();
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0]["userInstruction"], "hang");
    // The popover asks with intent "custom" (AiReplyPopover.tsx); ai.rs describes it to the
    // model as its catch-all wording.
    assert_eq!(stopped[0]["requestedIntent"], "根据用户补充要求撰写回复");
    assert_eq!(at("reply-stopped").2, 3, "{marks:?}");

    // 9. One closed question about the draft, to the decision model's address, with its key.
    let checks: Vec<&Asked> = asked[at("reply-stopped").1..at("attachment-check").1].iter().collect();
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!(checks[0].path, "/v1/systemone");
    assert_eq!(checks[0].key(), Some("sk-e2e-decision"));
    assert_eq!(checks[0].body["model"], "mock-decision");
    assert_eq!(checks[0].body["state"]["subject"], "Tuesday's deck");
    assert!(checks[0].body["state"]["draft"].as_str().is_some_and(|d| d.contains("Here is the deck from Tuesday")), "{:?}", checks[0].body);
    assert_eq!(checks[0].body["questions"]["attachment"]["type"], "noul");

    // 10. With AI off nothing more was asked.
    assert_eq!(at("off").1, at("attachment-check").1);
    assert_eq!(asked.len(), at("off").1);
    drop(imap);
    drop(smtp);
}
