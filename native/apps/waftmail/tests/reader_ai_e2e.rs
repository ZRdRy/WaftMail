//! The reader's AI end to end in the native window, against loopback servers only: a mail over
//! the test's IMAP server, and a stand-in OpenAI-compatible model (support/ai_model.rs). The app
//! (`--demo reader-ai-e2e`, src/app/reader/ai_e2e.rs) asks about the mail's text in the 问 AI
//! panel: an answer streamed, a question with the mail attached, a failure retried, a refused
//! key replaced in place, 停止, the panel closed mid-answer, and AI turned off. Then the panel is
//! opened on mails whose picture the test's loopback picture server
//! (crates/remote-images/tests/support/server.rs) holds until then, so the body grows under it.
//!
//! The test checks what the model was sent and when the app hung up on a stream, and lets the
//! held pictures go; the app checks what the panel and the body show.

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;
#[path = "support/ai_model.rs"]
mod ai_model;
#[path = "../../../crates/remote-images/tests/support/server.rs"]
#[allow(dead_code)]
mod server;

use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use ai_model::{AiModel, Asked, Progress, Reply};
use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};
use server::ImageServer;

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
const REDO_JSON: &str = r#"{"subject":"Re: Quarterly plan","textBody":"Agreed, Bob: sync goes first.\n\nSearch follows in September."}"#;
const POLISH_JSON: &str = r#"{"revisedHtml":"<p>Agreed, Bob: sync first, then search.</p><p>Search follows in <a href=\"javascript:alert(1)\">September</a> <img src=\"https://track.example/p.gif\"><a href=\"https://plan.example/q3\">plan</a>.</p>","revisedSubject":"Re: Quarterly plan, agreed","changeSummary":"Smoothed the wording"}"#;

/// The request's payload, for 润色 in the compose window (its system prompt is the desktop's
/// co-writer's).
fn polish_payload(asked: &Asked) -> Option<serde_json::Value> {
    asked.system().starts_with("你是 Waft 内置的 AI 协同写信助手").then(|| serde_json::from_str(&asked.user()).ok()).flatten()
}

/// The request's payload, for AI 智能回复 (its system prompt is the desktop's reply writer's).
fn reply_payload(asked: &Asked) -> Option<serde_json::Value> {
    asked.system().starts_with("你是 Waft 的邮件代写助手").then(|| serde_json::from_str(&asked.user()).ok()).flatten()
}

/// The request's question and passage, for asks (none for the connection probe).
fn ask(asked: &Asked) -> Option<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(&asked.user()).ok().filter(|v| v.get("question").is_some())
}

// A slow window can miss a whole stream between polls. At word boundaries
// in the first plain ASCII sentence, wait for the window to expose the prefix.
// Offsets on the wire include the JSON/HTML prefix, visible lengths do not.
fn draft_progress(json: &str, words: [&str; 4], visible: Arc<Mutex<mpsc::Receiver<usize>>>) -> Progress {
    let start = json.find(words[0]).unwrap();
    let checkpoints = words.map(|word| {
        let end = start + json[start..].find(word).unwrap() + word.len();
        (end, end - start)
    });
    Progress { checkpoints: checkpoints.into(), visible, deadline: Instant::now() + Duration::from_secs(30) }
}

#[test]
fn the_reader_asks_ai_about_selected_text() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("reader-ai-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let tls = TestTls::new();
    let servers = tokio::runtime::Runtime::new().unwrap();
    let pictures = Arc::new(servers.block_on(ImageServer::start()));
    let ca = root.join("loopback-ca.pem");
    std::fs::write(&ca, format!("{}\n{}", tls.ca_pem, pictures.ca_pem)).unwrap();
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
    // Step 11's long mails, laid out while the panel is open on them.
    let long: String = (1..=240).map(|n| format!("<p>Paragraph {n}: the layout check goes on so the body takes a while to lay out.</p>\r\n")).collect();
    for (id, subject) in [("layout@example.test", "Layout check"), ("layout-scrolled@example.test", "Layout check, scrolled")] {
        folders[0].add(mail(id, subject, &now, &long), &[]);
    }
    // Step 12's: a 400×300 picture (no size given, so it takes a line until it comes) that the
    // picture server holds until the panel is open, above 60 paragraphs.
    let paragraphs: String = (1..=60).map(|n| format!("<p>Paragraph {n}: the words under the panel move down when the picture comes.</p>\r\n")).collect();
    // An hour older than the rest: the app opens the newest conversation at launch, and one of
    // these opened then would ask for its held picture before its step (and again when opened
    // after it was left, as WebKit asks again for a frame made anew), so each must be asked
    // for only by its step.
    let earlier = (chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc2822();
    for (id, subject, hold) in [("grow@example.test", "Pictures arrive", "grow-top"), ("grow-scrolled@example.test", "Pictures arrive, scrolled", "grow-scrolled")] {
        let picture = pictures.url(&format!("/png/400x300/{hold}?hold={hold}"));
        folders[0].add(mail(id, subject, &earlier, &format!("<p>The chart for the quarter:</p>\r\n<p><img src=\"{picture}\" alt=\"chart\"></p>\r\n{paragraphs}")), &[]);
    }
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));

    let seen: Arc<Mutex<HashMap<String, usize>>> = Arc::default();
    // A late observation of the rewrite must never advance the polish stream.
    let (redo_visible, redo_rx) = mpsc::channel::<usize>();
    let redo_rx = Arc::new(Mutex::new(redo_rx));
    let (polish_visible, polish_rx) = mpsc::channel::<usize>();
    let polish_rx = Arc::new(Mutex::new(polish_rx));
    let model = AiModel::start(move |asked| {
        // 发送前检查附件's question (System One): the draft speaks of a file.
        if asked.path == "/v1/systemone" {
            return Reply::Status(200, serde_json::json!({"answers": {"attachment": {"noul": 0.93}}}));
        }
        // 润色: the revised draft as JSON, its HTML streamed; an instruction with "fail-500"
        // fails the first time.
        if let Some(polish) = polish_payload(asked) {
            let instruction = polish["customInstruction"].as_str().unwrap_or_default().to_owned();
            let times = {
                let mut seen = seen.lock().unwrap();
                let n = seen.entry(format!("polish:{instruction}")).or_default();
                *n += 1;
                *n
            };
            if instruction.contains("fail-500") && times == 1 {
                return Reply::Status(500, serde_json::json!({"error": {"message": "upstream exploded", "type": "server_error"}}));
            }
            let progress = (instruction.is_empty() && times == 1)
                .then(|| draft_progress(POLISH_JSON, ["Agreed,", "Bob:", "sync first,", "then search."], polish_rx.clone()));
            return Reply::Text { content: POLISH_JSON.into(), chunk: 6, pause: Duration::from_millis(30), progress };
        }
        // AI 智能回复: the reply as JSON, its words streamed; "hang" never finishes. Written again
        // from the compose window: 换一版 another version, 更短 never finishes (ai.rs words the
        // bar's "different" and "shorter" as 换一版 and 更短 for the model).
        if let Some(reply) = reply_payload(asked) {
            if reply["revision"] == "更短" {
                return Reply::Hang { pieces: vec!["{\"subject\":\"Re: Quarterly plan\",\"textBody\":\"Partial ".into(), "words ".into()] };
            }
            if reply["revision"] == "换一版" {
                let progress = draft_progress(REDO_JSON, ["Agreed,", "Bob:", "sync goes", "first."], redo_rx.clone());
                return Reply::Text { content: REDO_JSON.into(), chunk: 6, pause: Duration::from_millis(40), progress: Some(progress) };
            }
            if reply["userInstruction"] == "hang" {
                return Reply::Hang { pieces: vec!["{\"subject\":\"Re: Quarterly plan\",\"textBody\":\"Partial ".into(), "words ".into()] };
            }
            return Reply::Text { content: REPLY_JSON.into(), chunk: 6, pause: Duration::from_millis(40), progress: None };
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
        Reply::Text { content: ANSWER.into(), chunk: 4, pause: Duration::from_millis(60), progress: None }
    });

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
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
        let (asked, hung, pictures) = (model.asked.clone(), model.hung_up.clone(), pictures.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                if let Some(bytes) = line.strip_prefix("[ai-e2e] redo visible bytes ").and_then(|s| s.parse().ok()) {
                    let _ = redo_visible.send(bytes);
                }
                if let Some(bytes) = line.strip_prefix("[ai-e2e] polish visible bytes ").and_then(|s| s.parse().ok()) {
                    let _ = polish_visible.send(bytes);
                }
                if let Some(mark) = line.strip_prefix("[ai-e2e] mark ") {
                    marks.lock().unwrap().push((mark.to_owned(), asked.lock().unwrap().len(), *hung.lock().unwrap()));
                }
                // Step 12: the panel is open on the mail, so its picture may come.
                if let Some(hold) = line.strip_prefix("[ai-e2e] hold ").and_then(|l| l.strip_suffix(": panel open")) {
                    // Which pictures were asked for by then, for a count that comes out wrong.
                    let asked: Vec<String> = pictures.seen().into_iter().map(|s| s.path).filter(|p| p.starts_with("/png/")).collect();
                    eprintln!("[reader-ai-e2e] pictures asked for before {hold} was let go: {asked:?}");
                    pictures.release(hold);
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
    // Every question is streamed, and answered in the saved interface language: a first run
    // saves the one the window opens in (`adoptSettings`), here `--lang zh-CN`, which the
    // desktop's prompt names 简体中文 (Simplified Chinese).
    for a in asked.iter().filter(|a| ask(a).is_some()) {
        assert!(a.streamed(), "{a:?}");
        assert!(
            a.system().starts_with("You help a WaftMail reader understand a selected passage. Answer the reader's question in 简体中文 (Simplified Chinese) in concise plain text."),
            "{}",
            a.system()
        );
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
    let replies: Vec<&Asked> = asked[at("closed").1..at("reply-opened").1].iter().collect();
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

    // 7b. 换一版 from the compose window: the same request, with the version on screen and how
    // to redo it.
    let redone: Vec<&Asked> = asked[at("reply-opened").1..at("redone").1].iter().collect();
    assert_eq!(redone.len(), 1, "{redone:?}");
    let again = reply_payload(redone[0]).expect("a reply request");
    assert!(redone[0].streamed());
    // AiDraftBar asks with revision "different"; ai.rs describes it to the model as 换一版.
    assert_eq!(again["revision"], "换一版");
    assert_eq!(again["previousVersion"], "Thanks Bob, sync first works for us.\n\nWe will plan search for September.");
    assert_eq!(again["requestedIntent"], reply["requestedIntent"]);
    assert_eq!(again["requestedTone"], reply["requestedTone"]);
    assert_eq!(again["threadSubject"], "Quarterly plan");

    // 7c. 更短, asked with the second version and hung up on.
    let shorter: Vec<serde_json::Value> = asked[at("redone").1..at("redo-stopped").1].iter().filter_map(reply_payload).collect();
    assert_eq!(shorter.len(), 1);
    assert_eq!(shorter[0]["revision"], "更短");
    assert_eq!(shorter[0]["previousVersion"], "Agreed, Bob: sync goes first.\n\nSearch follows in September.");
    assert_eq!(at("redo-stopped").2, at("redone").2 + 1, "{marks:?}");

    // 7d. 润色优化: the draft (its HTML and text) and subject, the desktop's wording of the
    // action, streamed, with the saved key.
    let polished: Vec<&Asked> = asked[at("redo-stopped").1..at("polished").1].iter().collect();
    assert_eq!(polished.len(), 1, "{polished:?}");
    let polish = polish_payload(polished[0]).expect("a polish request");
    assert!(polished[0].streamed());
    assert_eq!(polished[0].key(), Some("sk-e2e-new"));
    assert_eq!(polish["subject"], "Re: Quarterly plan");
    assert_eq!(polish["draftText"], "Agreed, Bob: sync goes first.\n\nSearch follows in September.");
    assert!(polish["draftHtml"].as_str().is_some_and(|h| h.contains("<p>Agreed, Bob: sync goes first.</p>")), "{polish}");
    assert!(polish["action"].as_str().is_some_and(|a| a.starts_with("全面润色表达")), "{polish}");
    assert_eq!(polish["customInstruction"], "");
    assert_eq!(polish["tone"], "professional");

    // 7e. The instruction, failed once and asked again the same way.
    let retried: Vec<serde_json::Value> = asked[at("polished").1..at("polish-retried").1].iter().filter_map(polish_payload).collect();
    assert_eq!(retried.len(), 2);
    for r in &retried {
        assert_eq!(r["customInstruction"], "fail-500 then tighten it");
        assert!(r["action"].as_str().is_some_and(|a| a.starts_with("严格按照用户的自定义协同修改指令")), "{r}");
        assert!(r["draftText"].as_str().is_some_and(|t| t.starts_with("Agreed, Bob: sync first, then search.")), "{r}");
    }
    assert_eq!(at("replied").1, at("polish-retried").1);

    // 8. The stopped reply: asked once, hung up on.
    let stopped: Vec<serde_json::Value> = asked[at("replied").1..at("reply-stopped").1].iter().filter_map(reply_payload).collect();
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0]["userInstruction"], "hang");
    // The popover asks with intent "custom" (AiReplyPopover.tsx); ai.rs describes it to the
    // model as its catch-all wording.
    assert_eq!(stopped[0]["requestedIntent"], "根据用户补充要求撰写回复");
    assert_eq!(at("reply-stopped").2, at("redo-stopped").2 + 1, "{marks:?}");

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

    // 11. The panel opened on long mails still being laid out stayed open, at the top and
    // scrolled (the app fails the step if it closes), and asked nothing with AI off.
    assert_eq!(at("layout").1, at("off").1);
    for which in ["top", "scrolled"] {
        assert!(lines.iter().any(|l| l.starts_with(&format!("[ai-e2e] layout {which}: open through "))), "{lines:#?}");
    }

    // 12. The held pictures came after the panel opened on their mails (the app checks it was
    // open with none come yet, stayed where it was, and the body grew by all of it), each
    // asked for once, and nothing was asked of the model.
    assert_eq!(at("grow").1, at("off").1);
    for (which, hold) in [("top", "grow-top"), ("scrolled", "grow-scrolled")] {
        assert!(lines.iter().any(|l| l.starts_with(&format!("[ai-e2e] grow {which}: "))), "{lines:#?}");
        let asked_for = pictures.seen().iter().filter(|s| s.path.starts_with(&format!("/png/400x300/{hold}"))).count();
        assert_eq!(asked_for, 1, "{hold}: {:?}", pictures.seen());
    }
    drop(imap);
    drop(smtp);
}
