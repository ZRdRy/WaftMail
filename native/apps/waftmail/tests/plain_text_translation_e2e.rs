//! A plain-text mail translated end to end in the native window, against loopback servers
//! only: a plain-text mail as the mail code shows one from Gmail or Outlook (its text, escaped,
//! in one `<pre>`: `src-tauri/src/mail/gmail.rs`, `graph.rs`), with an attribution, quoted
//! lines and a signature, arrives over the test's IMAP server; the app
//! (`--demo translate-plain-e2e`, src/app/reader/plain_translation_e2e.rs) sets the custom
//! OpenAI-compatible engine to this test's stand-in model and translates it, shows the original,
//! translates again, has a request refused, and translates it by itself with 自动翻译外语邮件.
//!
//! Over IMAP the mail comes as an HTML part holding that `<pre>`: a `text/plain` part read
//! over IMAP or POP3 is turned into HTML with `<br/>` line breaks by mail-parser instead, which
//! the reader translates as HTML mail, as the WebView reader does.
//!
//! The test checks what the model was asked: the paragraphs, without the quoted lines or the
//! signature, batched as the reader batches them; nothing again once cached; and the refused
//! requests. The app checks what the window shows and that the original comes back node for
//! node with its height. Translating plain-text mail is a native improvement the user approved
//! on 2026-12-13 (the WebView reader leaves `<pre>` untranslated).

#[path = "../../../crates/waftmail-core/tests/support/mock_servers.rs"]
#[allow(dead_code)]
mod mock_servers;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mock_servers::{ImapFolder, MockImap, MockSmtp, TestTls};

const USER: &str = "reader@example.test";
const PASSWORD: &str = "loopback-app-password";

/// The plain-text mail: paragraphs, a short list kept line by line, a hard-wrapped paragraph,
/// an attribution with quoted lines, and a signature.
const PLAIN: &str = "Hi Lumen,\r\n\
\r\n\
Thanks for the update on the migration. Here is what we agreed in the call:\r\n\
- move the EU cluster on Saturday\r\n\
- keep the old nodes for a week\r\n\
\r\n\
The second paragraph is hard wrapped by the sender's mail program at\r\n\
seventy-two columns, as plain-text mail often is, so its lines end in the\r\n\
middle of a sentence and should read as one paragraph once translated.\r\n\
\r\n\
On Mon, Jan 5, 2026 at 09:00, Alice <alice@example.test> wrote:\r\n\
> Can we move the cluster this weekend?\r\n\
> The window is short.\r\n\
\r\n\
-- \r\n\
Bob Example\r\n\
Platform team, Example Ltd";

fn mail(id: &str, subject: &str, date: &str, content_type: &str, body: &str) -> Vec<u8> {
    format!(
        "From: Bob Example <bob@example.test>\r\nTo: {USER}\r\nSubject: {subject}\r\nDate: {date}\r\nMessage-ID: <{id}>\r\nMIME-Version: 1.0\r\nContent-Type: {content_type}; charset=utf-8\r\n\r\n{body}\r\n"
    )
    .into_bytes()
}

/// One request the stand-in model was sent.
#[derive(Clone, Debug)]
struct Asked {
    target: String,
    segments: Vec<String>,
    refused: bool,
}

/// A loopback OpenAI-compatible model answering as the desktop's custom engine expects (a JSON
/// object with one translation per segment), translated with the reader's stand-in translator;
/// or refusing every request with 503 while `failing` is set.
struct Model {
    port: u16,
    asked: Arc<Mutex<Vec<Asked>>>,
    failing: Arc<AtomicBool>,
}

impl Model {
    fn start() -> Model {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let failing = Arc::new(AtomicBool::new(false));
        let (log, fail) = (asked.clone(), failing.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (log, fail) = (log.clone(), fail.clone());
                std::thread::spawn(move || serve(stream, &log, &fail));
            }
        });
        Model { port, asked, failing }
    }
}

fn serve(stream: TcpStream, log: &Mutex<Vec<Asked>>, failing: &AtomicBool) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut stream = stream;
    loop {
        let mut length = 0usize;
        let mut first = String::new();
        if reader.read_line(&mut first).unwrap_or(0) == 0 {
            return;
        }
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = vec![0; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let request: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        let user = request["messages"].as_array().and_then(|m| m.last()).and_then(|m| m["content"].as_str()).unwrap_or("{}");
        let user: serde_json::Value = serde_json::from_str(user).unwrap_or_default();
        let segments: Vec<String> =
            user["segments"].as_array().map(|s| s.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        let target = user["targetLanguage"].as_str().unwrap_or_default().to_owned();
        let refused = failing.load(Ordering::SeqCst);
        log.lock().unwrap().push(Asked { target, segments: segments.clone(), refused });
        let (status, answer) = if refused {
            ("503 Service Unavailable", serde_json::json!({"error": {"message": "stand-in overloaded", "type": "server_error"}}))
        } else {
            let translations: Vec<String> = segments.iter().map(|s| waftmail_mail_html::pseudo_translate(s)).collect();
            let content = serde_json::json!({"detectedLanguage": "en", "translations": translations}).to_string();
            ("200 OK", serde_json::json!({"choices": [{"message": {"role": "assistant", "content": content}}]}))
        };
        let answer = answer.to_string();
        let head = format!("HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n", answer.len());
        if stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(answer.as_bytes())).is_err() {
            return;
        }
    }
}

#[test]
fn a_plain_text_mail_is_translated_paragraph_by_paragraph_and_comes_back() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("plain-translation-e2e-{}", uuid::Uuid::new_v4()));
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
    let plain_html = format!("<pre>{}</pre>", PLAIN.replace("\r\n", "\n").replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
    folders[0].add(mail("plain@example.test", "Plain migration notes", &now, "text/html", &plain_html), &[]);
    folders[0].add(
        mail("weekly@example.test", "本周进展", &now, "text/html", "<p>本周完成了集群迁移的准备工作，下周开始正式迁移。</p>"),
        &[],
    );
    let imap = servers.block_on(MockImap::start(&tls, USER, PASSWORD, folders));
    let smtp = servers.block_on(MockSmtp::start(&tls, USER, PASSWORD));
    let model = Model::start();

    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--lang", "zh-CN", "--demo", &format!("translate-plain-e2e:{}:{}:{}", imap.addr.port(), smtp.addr.port(), model.port)])
        .env("SSL_CERT_FILE", &ca)
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    // What the model had been asked when the app reached each step.
    let marks = Arc::new(Mutex::new(Vec::<(String, usize)>::new()));
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let reader = {
        let (stdout, lines, marks) = (child.stdout.take().unwrap(), lines.clone(), marks.clone());
        let (asked, failing) = (model.asked.clone(), model.failing.clone());
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                println!("{line}");
                if let Some(mark) = line.strip_prefix("[plain-e2e] mark ") {
                    marks.lock().unwrap().push((mark.to_owned(), asked.lock().unwrap().len()));
                }
                if line == "[plain-e2e] refuse requests now" {
                    failing.store(true, Ordering::SeqCst);
                }
                if line == "[plain-e2e] answer requests again" {
                    failing.store(false, Ordering::SeqCst);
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
    assert!(status.success() && lines.iter().any(|l| l == "[plain-e2e] PASS"), "{status}: {lines:#?}");

    let asked = model.asked.lock().unwrap().clone();
    let marks = marks.lock().unwrap().clone();
    let at = |name: &str| marks.iter().find(|(m, _)| m == name).map(|(_, n)| *n).unwrap_or_else(|| panic!("no mark {name}: {marks:?}"));
    println!("asked: {asked:#?}\nmarks: {marks:?}");

    // 1. The first translation: the subject on its own, then the body's paragraphs in one batch
    //    (the custom engine's batches hold 12), without the quoted lines or the signature; the
    //    list keeps its line breaks, the hard-wrapped paragraph is one line.
    let first = &asked[..at("translated")];
    assert!(first.iter().all(|a| a.target == "zh-CN" && !a.refused), "{first:#?}");
    assert!(first.iter().any(|a| a.segments == ["Plain migration notes"]), "{first:#?}");
    let body: Vec<&Asked> = first.iter().filter(|a| a.segments.len() > 1).collect();
    assert_eq!(body.len(), 1, "{first:#?}");
    assert_eq!(
        body[0].segments,
        [
            "Hi Lumen,",
            "Thanks for the update on the migration. Here is what we agreed in the call:<br i=\"0\">- move the EU cluster on Saturday<br i=\"1\">- keep the old nodes for a week",
            "The second paragraph is hard wrapped by the sender's mail program at seventy-two columns, as plain-text mail often is, so its lines end in the middle of a sentence and should read as one paragraph once translated.",
            "On Mon, Jan 5, 2026 at 09:00, Alice &lt;alice@example.test&gt; wrote:",
        ]
    );
    assert!(asked.iter().all(|a| a.segments.iter().all(|s| !s.contains("Can we move") && !s.contains("Bob Example"))));

    // 2. Translated again after the original was shown: all from the cache.
    assert_eq!(at("translated again"), at("translated"), "{asked:#?}");

    // 3. Into Japanese while the model refuses: the subject and the body were asked for, and
    //    both refused.
    let refused = &asked[at("translated again")..at("refused")];
    assert!(!refused.is_empty() && refused.iter().all(|a| a.refused && a.target == "ja"), "{refused:#?}");

    // 4. Translated by itself when opened again with 自动翻译外语邮件: from the cache.
    assert_eq!(at("auto"), at("refused"), "{asked:#?}");
    drop(imap);
    drop(smtp);
}
