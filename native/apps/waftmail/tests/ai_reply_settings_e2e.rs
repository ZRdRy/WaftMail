//! AI 与安全 → AI 回复 used end to end in the native window (`--demo settings-aiReply-e2e`,
//! src/app/settings/ai_reply_page.rs), with an isolated data directory: a quick reply renamed
//! and rewritten, a name cut at 16 characters, a tone added and made the default, a quick
//! reply removed and brought back with 撤销, the guidance typed and the dialog closed before
//! its save was due, then 恢复默认 and its 撤销.
//!
//! The test checks what the app stored after each step (read back from the mail core, so from
//! the database the desktop app shares) and what the page and the toasts showed.

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const DEFAULT_REPLIES: &str =
    r#"replies ["礼貌确认: 礼貌确认收到并同意/配合推进", "追问细节: 礼貌追问关键细节、时间节点或下一步行动", "真诚致谢: 真诚致谢并简洁收尾", "委婉拒绝: 温和得体地婉拒或暂缓"]"#;

#[test]
fn ai_reply_choices_are_edited_saved_and_undone_as_the_app_does() {
    let root = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ai-reply-settings-e2e-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .arg("--data-dir")
        .arg(root.join("data"))
        .args(["--lang", "zh-CN", "--demo", "settings-aiReply-e2e"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the app");
    let stdout = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        BufReader::new(stdout)
            .lines()
            .map_while(Result::ok)
            .inspect(|l| println!("{l}"))
            .filter_map(|l| l.strip_prefix("settings-ai-reply-e2e: ").map(str::to_owned))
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
    assert!(status.success() && lines.last().map(String::as_str) == Some("done"), "{status}: {lines:#?}");
    let at = |step: &str| lines.iter().find(|l| l.starts_with(&format!("{step}:"))).unwrap_or_else(|| panic!("no step {step}: {lines:#?}")).clone();

    // Nothing stored yet: the page shows the defaults, the popover starts with 专业得体.
    let opened = at("opened");
    assert!(opened.contains("stored none |"), "{opened}");
    assert!(opened.contains(DEFAULT_REPLIES), "{opened}");
    assert!(opened.contains("reply popover tone Some(\"专业得体\")"), "{opened}");
    assert!(lines.contains(&"name focused true".to_owned()), "{lines:#?}");
    // Tab moves between the page's text fields in document order and stops at the last;
    // Shift-Tab goes back.
    assert!(lines.contains(&"tab order name prompt guidance guidance prompt".to_owned()), "{lines:#?}");

    // Typing shows at once and is saved 400 ms after the last change.
    let typed = at("typed");
    assert!(typed.contains("stored none |") && typed.contains("pending true"), "{typed}");
    assert!(typed.contains("\"确认收到啦: 确认收到，下周一前回复细节\""), "{typed}");
    let saved = at("400 ms later");
    assert!(saved.contains("stored replies [\"确认收到啦: 确认收到，下周一前回复细节\", \"追问细节"), "{saved}");
    assert!(saved.contains("pending false"), "{saved}");

    // `maxLength={16}`.
    let long = at("a name too long");
    assert!(long.contains("stored replies [\"一二三四五六七八九十一二三四五六: 确认收到"), "{long}");
    assert!(long.contains("editing Some((\"一二三四五六七八九十一二三四五六\", "), "{long}");

    // A tone added is stored at once and opened; made the default, the popover starts with it.
    let added = at("a tone added");
    assert!(added.contains("\"新的语气: \"] default Some(\"专业得体\")"), "{added}");
    assert!(added.contains("editing Some((\"新的语气\", \"\"))"), "{added}");
    let default = at("the new tone the default");
    assert!(default.contains("\"轻松: 轻松一点\"] default Some(\"轻松\")"), "{default}");
    assert!(default.contains("reply popover tone Some(\"轻松\")"), "{default}");

    // Removed, then 撤销 puts it back where it was.
    let removed = at("委婉拒绝 removed");
    let stored = removed.split(" | ").next().unwrap().trim_start_matches("委婉拒绝 removed: ");
    assert!(stored.starts_with("stored replies") && !stored.contains("委婉拒绝"), "{removed}");
    assert!(removed.contains("toasts [\"已删除「委婉拒绝」\"]"), "{removed}");
    assert!(lines.iter().filter(|l| *l == "pressed Some(\"撤销\")").count() == 2, "{lines:#?}");
    let undone = at("撤销");
    assert!(undone.contains("\"真诚致谢: 真诚致谢并简洁收尾\", \"委婉拒绝: 温和得体地婉拒或暂缓\"] tones"), "{undone}");

    // Closing the dialog saves what was typed (`useEffect(() => flush, [])`).
    let closed = at("closed before it was saved");
    assert!(closed.contains("guidance \"落款写「Alex」\" | page None"), "{closed}");
    let again = at("opened again");
    assert!(again.contains("guidance \"落款写「Alex」\" editing None pending false"), "{again}");

    // 恢复默认: nothing stored, the defaults shown; 撤销 brings the choices back.
    let restored = at("恢复默认");
    assert!(restored.contains("stored none |") && restored.contains(DEFAULT_REPLIES), "{restored}");
    assert!(restored.contains("\"已恢复默认的快捷回复与语气\""), "{restored}");
    assert!(restored.contains("reply popover tone Some(\"专业得体\")"), "{restored}");
    let back = at("恢复默认 undone");
    assert!(back.contains("default Some(\"轻松\") guidance \"落款写「Alex」\""), "{back}");
    assert!(back.contains("| page replies [\"一二三四五六七八九十一二三四五六: "), "{back}");
}
