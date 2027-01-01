//! AI 与安全 → AI 模型 used end to end in the native window against a loopback stand-in model
//! (`--demo settings-ai-e2e`, src/app/settings/ai.rs), with an isolated data directory and the
//! in-memory credential store: the address and model typed, a key the model refuses and kept
//! anyway, a key it accepts pasted, 测试连接 with the saved key, the review switch, 清除密钥,
//! 本地 Ollama, an address only HTTPS may use, and AI turned off.
//!
//! The test checks what the model was sent (the connection probe, with which key) and what the
//! app saved and showed after each step.

#[path = "support/ai_model.rs"]
mod ai_model;

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ai_model::{AiModel, Reply};

#[test]
fn ai_settings_save_test_and_keep_keys_as_the_app_does() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ai-settings-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let model = AiModel::start(|asked| {
        if asked.key().is_some_and(|k| k.contains("bad")) {
            Reply::Status(401, serde_json::json!({"error": {"message": "Incorrect API key provided", "type": "invalid_request_error"}}))
        } else {
            Reply::text("ok")
        }
    });
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--lang", "zh-CN", "--demo", &format!("settings-ai-e2e:{}", model.base_url())])
        .env("NO_PROXY", "127.0.0.1,localhost")
        .env("no_proxy", "127.0.0.1,localhost")
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
            .inspect(|l| println!("{l}"))
            .filter(|l| l.starts_with("settings-ai-e2e:"))
            .collect::<Vec<_>>()
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(120) {
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let lines = reader.join().unwrap();
    assert!(status.success() && lines.last().map(String::as_str) == Some("settings-ai-e2e: done"), "{status}: {lines:#?}");
    let step = |name: &str| -> &str {
        let prefix = format!("settings-ai-e2e: {name}: ");
        lines.iter().find_map(|l| l.strip_prefix(&prefix)).unwrap_or_else(|| panic!("no step {name}: {lines:#?}"))
    };
    let base = model.base_url();

    // Opened with nothing saved: DeepSeek, off, the key field focused (no key yet).
    let opened = step("opened");
    assert!(opened.starts_with("saved enabled false preset deepseek https://api.deepseek.com/v1 deepseek-flash review false key false"), "{opened}");
    assert!(opened.contains("key focused true"), "{opened}");

    // The probe with the refused key: the address and model as typed were saved first.
    let refused = step("a key the model refuses");
    assert!(refused.starts_with(&format!("saved enabled false preset custom {base} mock-chat review false key false")), "{refused}");
    assert!(refused.contains("test Some(\"ok false \\\"AI 服务不认这个密钥，可能填错了或已失效\\\"\")"), "{refused}");
    assert!(refused.contains("key 14 chars"), "{refused}");

    // 仍然保存: kept, AI on, the field emptied and the failed test's box gone.
    let kept = step("仍然保存");
    assert!(kept.starts_with(&format!("saved enabled true preset custom {base} mock-chat review false key true")), "{kept}");
    assert!(kept.contains("key 0 chars") && kept.contains("test None") && kept.contains("\"AI 配置已保存\""), "{kept}");
    assert!(kept.contains("placeholder \\\"••••••••（已保存）\\\""), "{kept}");

    // A key pasted: tested, then saved with AI on.
    let pasted = step("a key the model accepts, pasted");
    assert!(pasted.contains("test Some(\"ok true \\\"连接成功（模型：mock-chat）\\\"\")"), "{pasted}");
    assert!(pasted.contains("\"AI 已可用\"") && pasted.contains("key 0 chars"), "{pasted}");

    let tested = step("测试连接");
    assert!(tested.contains("test Some(\"ok true \\\"连接成功（模型：mock-chat）\\\"\")"), "{tested}");

    let review = step("AI 复核意见 on");
    assert!(review.starts_with(&format!("saved enabled true preset custom {base} mock-chat review true key true")), "{review}");

    let cleared = step("清除密钥");
    assert!(cleared.starts_with(&format!("saved enabled true preset custom {base} mock-chat review true key false")), "{cleared}");
    assert!(cleared.contains("\"已清除 API Key\"") && cleared.contains("placeholder \\\"sk-...\\\""), "{cleared}");
    assert!(cleared.contains("saving Some(0)"));

    // The original timer must still see the cleared configuration and field.
    // Require the toast at both reads throughout its four-second lifetime.
    let settled = step("清除后复核");
    assert!(settled.starts_with(&format!("saved enabled true preset custom {base} mock-chat review true key false")));
    assert!(settled.contains("saving Some(0)") && settled.contains("placeholder \\\"sk-...\\\""));
    match step("clear toast") {
        "active" => assert!(settled.contains("\"已清除 API Key\"")),
        ms => assert!(ms.parse::<u128>().expect("observed toast lifetime in ms") >= 4000, "clear toast closed after {ms} ms"),
    }

    let ollama = step("本地 Ollama");
    assert!(ollama.starts_with("saved enabled true preset ollama http://localhost:11434/v1 qwen3.5:9b review true key false"), "{ollama}");
    assert!(ollama.contains("placeholder \\\"本地 Ollama 可留空\\\""), "{ollama}");

    // Plain HTTP to another machine is refused, and nothing changes.
    let lan = step("an address on the network over HTTP");
    assert!(lan.starts_with("saved enabled true preset ollama http://localhost:11434/v1"), "{lan}");
    assert!(lan.contains("\"AI 服务需使用 HTTPS，本机服务可使用 HTTP\""), "{lan}");

    let off = step("AI off");
    assert!(off.starts_with("saved enabled false preset ollama http://localhost:11434/v1 qwen3.5:9b review true key false"), "{off}");

    // The model was asked three times, each the connection probe: the refused key, the pasted
    // key, then 测试连接 with the key saved.
    let restored = step("siliconflow restored");
    assert!(restored.contains("preset siliconflow https://api.siliconflow.cn/v1 Qwen/Qwen3.5-27B"), "{restored}");
    let asked = model.asked();
    let thinking: Vec<_> = asked.iter().map(|a| a.body["enable_thinking"].as_bool()).collect();
    assert_eq!(thinking, [Some(false), Some(false), Some(true)]);
    let keys: Vec<Option<&str>> = asked.iter().map(|a| a.key()).collect();
    assert_eq!(keys, [Some("sk-e2e-bad-key"), Some("sk-e2e-good-key"), Some("sk-e2e-good-key")], "{asked:#?}");
    for a in &asked {
        assert_eq!(a.path, "/v1/chat/completions");
        assert_eq!(a.model(), "mock-chat");
        assert_eq!(a.system(), "You are a connectivity probe. Reply with 'ok'.");
        assert_eq!(a.user(), "ping");
        assert!(!a.streamed());
    }
}
