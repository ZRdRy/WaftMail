//! The compose body's / menu (src/compose/window/slash.rs): `--demo compose:slash-e2e` types
//! into a new message's body through the window's text input and presses its keys, on the
//! sample mailbox in a data directory of its own. Nothing is sent.
//!
//! What it checks, a step a line: `/` on the empty body opens every row with AI first, ↓ and ↑
//! move and wrap, typing narrows by name, English or pinyin, Enter runs the row and removes
//! the command's text (a heading, a template, today's date), a `/` inside a word opens
//! nothing, Esc closes and keeps what was typed, and the body saved as a template is listed,
//! kept in the store and removed again.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn run_demo() -> String {
    let data = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("slash-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--data-dir", data.to_str().unwrap(), "--seed", "--lang", "zh-CN", "--theme", "light", "--demo", "compose:slash-e2e"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the app");
    // Read as it comes, so a demo that stalls still shows how far it got.
    let read = |mut pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = pipe.read_to_string(&mut text);
            text
        })
    };
    let out = read(Box::new(child.stdout.take().unwrap()));
    let err = read(Box::new(child.stderr.take().unwrap()));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if started.elapsed() > Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let (out, err) = (out.join().unwrap(), err.join().unwrap());
    println!("{out}{err}");
    let _ = std::fs::remove_dir_all(&data);
    let Some(status) = status else { panic!("--demo compose:slash-e2e did not finish in 90s; it printed:\n{out}{err}") };
    assert!(status.success(), "the client failed: {status}");
    out
}

#[test]
fn the_slash_menu_opens_narrows_runs_and_keeps_templates() {
    let out = run_demo();
    let line = |step: &str| {
        let prefix = format!("[slash-e2e] {step}: ");
        out.lines().find_map(|l| l.strip_prefix(&prefix)).unwrap_or_else(|| panic!("no `{step}` step")).to_owned()
    };
    assert!(out.contains("[slash-e2e] PASS"), "the demo failed");
    // The menu itself: four AI rows, four to insert, five of format, two of the mail.
    assert_eq!(line("opened"), "menu 15 rows from \"AI 帮我写\" on 0 | body \"/\"");
    assert_eq!(line("moved"), "menu 15 rows from \"AI 帮我写\" on 14 | body \"/\"");
    // A family's row opens its list in the menu's place; ← and Escape come back to the row.
    assert_eq!(line("改写 opened"), "menu [\"更简洁\", \"更详尽\", \"更专业\", \"更友好\", \"整理结构\", \"纠错排版\"] on 0 | body \"/\"");
    assert_eq!(line("back"), "menu 15 rows from \"AI 帮我写\" on 2 | body \"/\"");
    assert_eq!(line("翻译 opened"), "menu [\"译英文\", \"译中文\"] on 0 | body \"/\"");
    assert_eq!(line("escaped back"), "menu 15 rows from \"AI 帮我写\" on 3 | body \"/\"");
    assert_eq!(line("narrowed"), "menu [\"标题 2\"] on 0 | body \"/h2\"");
    assert!(line("heading").starts_with("menu closed | "), "{}", line("heading"));
    assert!(line("templates").starts_with("menu [\"跟进提醒\", \"会议邀请\", \"感谢回复\", \"把正文存为模板\"] on 0 | "), "{}", line("templates"));
    assert!(line("template").contains("你好，") && !line("template").contains('/'), "{}", line("template"));
    assert!(line("inside a word").starts_with("menu closed | "), "{}", line("inside a word"));
    assert!(line("模板 opened").starts_with("menu [\"Plan\", \"跟进提醒\", \"会议邀请\", \"感谢回复\", \"把正文存为模板\"] on 0 | "), "{}", line("模板 opened"));
    assert!(out.contains("[slash-e2e] kept: \"Plan\""), "the template is named after the body's first line");
    assert!(line("removed").starts_with("menu [\"跟进提醒\", \"会议邀请\", \"感谢回复\", \"把正文存为模板\"] on 0 | "), "{}", line("removed"));
}
