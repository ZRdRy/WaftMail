//! Model requests against a stand-in service on this computer: answers that stream, stop,
//! fail, or arrive whole.

use super::*;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// How the stand-in answers one request.
#[derive(Clone)]
enum Reply {
    /// Server-sent events, each after a pause.
    Events(Vec<String>, Duration),
    /// One body with a status and content type.
    Whole(u16, &'static str, String),
}

struct Service {
    base: String,
    seen: Arc<Mutex<Vec<Value>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Service {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn service(replies: Vec<Reply>) -> Service {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let task = tokio::spawn(async move {
        let mut replies = replies.into_iter();
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let Some(reply) = replies.next() else { return };
            let mut data = Vec::new();
            let mut buf = [0; 4096];
            let head_end = loop {
                if let Some(at) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    break at + 4;
                }
                match socket.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => data.extend_from_slice(&buf[..n]),
                }
            };
            let head = String::from_utf8_lossy(&data[..head_end]).to_ascii_lowercase();
            let length: usize = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            while data.len() < head_end + length {
                match socket.read(&mut buf).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => data.extend_from_slice(&buf[..n]),
                }
            }
            log.lock().unwrap().push(serde_json::from_slice(&data[head_end..head_end + length]).unwrap_or(Value::Null));
            match reply {
                Reply::Whole(status, kind, body) => {
                    let _ = socket
                        .write_all(
                            format!(
                                "HTTP/1.1 {status} Reply\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            )
                            .as_bytes(),
                        )
                        .await;
                }
                Reply::Events(events, pause) => {
                    let _ = socket
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n")
                        .await;
                    for event in events {
                        tokio::time::sleep(pause).await;
                        if socket.write_all(event.as_bytes()).await.is_err() {
                            break;
                        }
                    }
                }
            }
        }
    });
    Service { base, seen, task }
}

fn piece(text: &str) -> String {
    format!("data: {}\n\n", json!({ "choices": [{ "delta": { "content": text } }] }))
}

fn pieces(parts: &[&str]) -> Vec<String> {
    let mut events: Vec<String> = parts.iter().map(|p| piece(p)).collect();
    events.push("data: [DONE]\n\n".into());
    events
}

struct Watched {
    shown: Arc<Mutex<String>>,
    stop: Arc<Notify>,
}

impl Watched {
    fn new() -> Self {
        Self { shown: Default::default(), stop: Arc::new(Notify::new()) }
    }
}

#[tokio::test]
async fn a_reply_is_shown_as_it_is_written_and_kept_whole() {
    let svc = service(vec![Reply::Events(
        pieces(&["{\"subject\":\"Re: 周五\",", "\"textBody\":\"王经理，", "您好！\\n\\n周五见", "。\"}"]),
        Duration::from_millis(5),
    )])
    .await;
    let watched = Watched::new();
    let shown = watched.shown.clone();
    let mut on_text = move |delta: &str| shown.lock().unwrap().push_str(delta);
    let live = Live { on_text: &mut on_text, stop: &watched.stop };
    let raw = chat_showing("textBody", &svc.base, None, "stand-in", "system", "user", Some(live)).await.unwrap();
    assert_eq!(*watched.shown.lock().unwrap(), "王经理，您好！\n\n周五见。");
    assert_eq!(answer_object(&raw, "textBody").unwrap()["subject"], "Re: 周五");
    let seen = svc.seen.lock().unwrap();
    assert_eq!(seen[0]["stream"], true);
    assert_eq!(seen[0]["response_format"]["type"], "json_object");
    assert!(seen[0].get("thinking").is_none());
}

#[tokio::test]
async fn stop_ends_an_answer_still_being_written() {
    let svc = service(vec![Reply::Events(pieces(&["第一句", "第二句"]), Duration::from_secs(5))]).await;
    let watched = Watched::new();
    let stop = watched.stop.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        stop.notify_one();
    });
    let mut on_text = |_: &str| {};
    let started = Instant::now();
    let live = Live { on_text: &mut on_text, stop: &watched.stop };
    let failure = chat(&svc.base, None, "stand-in", "s", "u", false, Some(live)).await.unwrap_err();
    assert_eq!(failure.kind, AiFailureKind::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[tokio::test]
async fn a_service_that_does_not_stream_still_shows_its_answer() {
    let whole = json!({ "choices": [{ "message": { "content": "整段回答" } }] }).to_string();
    let svc = service(vec![Reply::Whole(200, "application/json", whole)]).await;
    let watched = Watched::new();
    let shown = watched.shown.clone();
    let mut on_text = move |delta: &str| shown.lock().unwrap().push_str(delta);
    let live = Live { on_text: &mut on_text, stop: &watched.stop };
    assert_eq!(chat(&svc.base, None, "stand-in", "s", "u", false, Some(live)).await.unwrap(), "整段回答");
    assert_eq!(*watched.shown.lock().unwrap(), "整段回答");
}

#[tokio::test]
async fn refusals_are_explained_and_a_refused_json_format_is_asked_again_without_it() {
    let format = json!({ "error": { "message": "response_format type json_object is not supported" } }).to_string();
    let answer = json!({ "choices": [{ "message": { "content": "{\"ok\":true}" } }] }).to_string();
    let svc = service(vec![
        Reply::Whole(400, "application/json", format),
        Reply::Whole(200, "application/json", answer),
    ])
    .await;
    assert_eq!(chat(&svc.base, None, "stand-in", "s", "u", true, None).await.unwrap(), "{\"ok\":true}");
    let seen = svc.seen.lock().unwrap();
    assert!(seen[0].get("response_format").is_some());
    assert!(seen[1].get("response_format").is_none());
    drop(seen);

    let key = json!({ "error": { "message": "Incorrect API key provided", "code": "invalid_api_key" } }).to_string();
    let svc = service(vec![Reply::Whole(401, "application/json", key)]).await;
    let failure = chat(&svc.base, Some("sk-wrong"), "stand-in", "s", "u", true, None).await.unwrap_err();
    assert_eq!(failure.kind, AiFailureKind::Key);
    assert!(failure.detail.contains("Incorrect API key"));
    assert_eq!(svc.seen.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn an_error_in_the_middle_of_an_answer_is_reported() {
    let events = vec![
        piece("开头"),
        format!("data: {}\n\n", json!({ "error": { "message": "Insufficient Balance" } })),
    ];
    let svc = service(vec![Reply::Events(events, Duration::from_millis(5))]).await;
    let watched = Watched::new();
    let mut on_text = |_: &str| {};
    let live = Live { on_text: &mut on_text, stop: &watched.stop };
    let failure = chat(&svc.base, None, "stand-in", "s", "u", false, Some(live)).await.unwrap_err();
    assert_eq!(failure.kind, AiFailureKind::Quota);
}

#[tokio::test]
async fn an_unreachable_service_and_missing_setup_say_what_to_check() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    drop(listener);
    assert_eq!(chat(&base, None, "m", "s", "u", false, None).await.unwrap_err().kind, AiFailureKind::Network);
    assert_eq!(chat("http://example.com/v1", None, "m", "s", "u", false, None).await.unwrap_err().kind, AiFailureKind::Setup);
    assert_eq!(chat(&base, None, " ", "s", "u", false, None).await.unwrap_err().kind, AiFailureKind::Setup);
}

#[test]
fn retired_deepseek_models_move_to_the_current_one_only_on_deepseek() {
    assert_eq!(current_model("https://api.deepseek.com/v1", "deepseek-chat"), "deepseek-flash");
    assert_eq!(current_model("https://api.deepseek.com", "deepseek-reasoner"), "deepseek-flash");
    assert_eq!(current_model("https://api.deepseek.com/v1", "deepseek-v4-flash"), "deepseek-v4-flash");
    // Other services host models under the same names and keep them.
    assert_eq!(current_model("https://openrouter.ai/api/v1", "deepseek-chat"), "deepseek-chat");
    assert_eq!(current_model("http://localhost:11434/v1", "deepseek-chat"), "deepseek-chat");
}

#[test]
fn each_service_gets_the_options_it_takes() {
    let deepseek = chat_body("api.deepseek.com", "deepseek-flash", "s", "u", true, true);
    assert_eq!(deepseek["thinking"]["type"], "disabled");
    assert_eq!(deepseek["response_format"]["type"], "json_object");
    let other = chat_body("api.openai.com", "gpt", "s", "u", false, false);
    assert!(other.get("thinking").is_none() && other.get("stream").is_none() && other.get("response_format").is_none());
    assert!(!accepts_json_object("api.anthropic.com"));
    assert!(!accepts_json_object("generativelanguage.googleapis.com"));
    assert!(accepts_json_object("api.openai.com"));
}

#[test]
fn a_polished_draft_keeps_its_links_and_falls_back_to_text() {
    let html = r#"{"revisedHtml":"<p>请查看<a href=\"https://example.com/plan\">方案</a>，<strong>周五</strong>前回复。</p>","revisedSubject":null,"changeSummary":"更简洁"}"#;
    let polished = polish_answer(html).unwrap();
    assert!(polished.revised_html.contains(r#"<a href="https://example.com/plan">方案</a>"#));
    assert!(polished.revised_text.contains("请查看") && !polished.revised_text.contains('<'));
    assert_eq!(polished.revised_subject, None);
    assert_eq!(polished.change_summary, "更简洁");

    let text = polish_answer(r#"{"revisedText":"第一段\n\n第二段 <b>"}"#).unwrap();
    assert_eq!(text.revised_html, "<p>第一段</p><p>第二段 &lt;b&gt;</p>");
    let plain = polish_answer("模型直接写了正文").unwrap();
    assert_eq!(plain.revised_html, "<p>模型直接写了正文</p>");
    assert_eq!(polish_answer(r#"{"revisedHtml":""}"#).unwrap_err().kind, AiFailureKind::Output);
    assert_eq!(polish_answer(r#"{"revisedHtml": "<p>未写完"#).unwrap_err().kind, AiFailureKind::Output);
}

#[test]
fn settings_saved_with_a_retired_deepseek_model_open_on_the_current_one() {
    let db = crate::db::Database::open_in_memory().unwrap();
    let saved = AiConfig { enabled: true, model: "deepseek-chat".into(), ..AiConfig::default() };
    db.save_ai_config(&saved).unwrap();
    assert_eq!(db.read_ai_config().unwrap().model, "deepseek-flash");
    let custom = AiConfig { base_url: "https://openrouter.ai/api/v1".into(), ..saved };
    db.save_ai_config(&custom).unwrap();
    assert_eq!(db.read_ai_config().unwrap().model, "deepseek-chat");
}

#[test]
fn provider_models_survive_switching_and_reopening_a_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.sqlite");
    let db = crate::db::Database::open(&path).unwrap();
    let silicon = AiConfig {
        provider_preset: "siliconflow".into(),
        base_url: "https://api.siliconflow.cn/v1".into(),
        model: "Qwen/Qwen3.5-27B".into(),
        ..Default::default()
    };
    db.save_ai_config(&silicon).unwrap();
    let gateway = AiConfig {
        provider_preset: "custom".into(),
        base_url: "https://gateway.example/v1".into(),
        model: "gateway-model".into(),
        ..Default::default()
    };
    db.save_ai_config(&gateway).unwrap();
    drop(db);
    let db = crate::db::Database::open(&path).unwrap();
    let current = db.read_ai_config().unwrap();
    let saved = &current.provider_configs["siliconflow"];
    assert_eq!((&saved.base_url, &saved.model), (&silicon.base_url, &silicon.model));
    db.save_ai_config(&silicon).unwrap();
    let current = db.read_ai_config().unwrap();
    assert_eq!(current.provider_configs["custom"].model, gateway.model);
    assert!(!current.provider_configs.contains_key("siliconflow"));
}
