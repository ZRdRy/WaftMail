//! Spelling and substitutions as WebKit applies them in the app's fields (src/spelling.rs):
//! `--demo spelling-e2e` types into a compose window's subject and body through the window's
//! text input, with the checks set by the demo (Check Spelling While Typing on, grammar off,
//! smart quotes and dashes on, text replacement and correction off), and the system's spelling
//! checker (NSSpellChecker) doing the checking, as it does for WebKit.
//!
//! What WebKit did in the same fields, read from a WKWebView typing the same text (a probe of
//! `<input>`, `<textarea>` and a contenteditable): `"` and `'` curl, `--` becomes an em dash,
//! a misspelt word is underlined once typing leaves it (not while it is typed), the menu on it
//! starts with the guesses, then Ignore Spelling and Learn Spelling; turning Check Spelling
//! While Typing off removes every underline and stops the checking but not the substitutions;
//! turning it on underlines nothing until the selection leaves a word.
#![cfg(target_os = "macos")]

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn run_demo() -> String {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--lang", "en", "--theme", "light", "--demo", "spelling-e2e"])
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
    let Some(status) = status else { panic!("--demo spelling-e2e did not finish in 90s; it printed:\n{out}{err}") };
    assert!(status.success(), "the client failed: {status}");
    out
}

#[test]
fn typing_is_checked_and_substituted_as_webkit_does() {
    let out = run_demo();
    assert!(out.contains("[spelling] PASS"), "the demo failed");
    // The subject: curly quotes and dashes, the misspelt word underlined once left.
    assert!(out.contains("[spelling] subject typed: \"say “hi” — it’s x—y wrold \" [30..35]"));
    // Its menu starts with the guesses ("world" among them), then Ignore and Learn.
    let menu: Vec<&str> = out
        .lines()
        .skip_while(|l| *l != "[spelling] menu for Ignore Spelling:")
        .skip(1)
        .map_while(|l| l.strip_prefix("[spelling] | "))
        .collect();
    let guesses: Vec<&str> = menu.iter().copied().take_while(|l| *l != "----").collect();
    assert!(guesses.contains(&"world"), "{menu:?}");
    assert_eq!(menu[guesses.len()..guesses.len() + 4], ["----", "Ignore Spelling", "Learn Spelling", "----"], "{menu:?}");
    assert!(out.contains("[spelling] subject ignored: \"say “hi” — it’s x—y wrold \" []"));
    // The body: the same.
    assert!(out.contains("[spelling] body typed: \"“so” wrold \" [9..14]"));
    // Check Spelling While Typing off: no underlines, quotes still curl.
    assert!(out.contains("[spelling] body unchecked: \"“so” wrold “teh” wrold \" []"));
    // On again: the word the caret left is checked, then typing is.
    assert!(out.contains("[spelling] body on again: \"“so” wrold “teh” wrold \" [25..30]"));
    assert!(out.contains("[spelling] body typed again: \"“so” wrold “teh” wrold wrold \" [25..30, 31..36]"));
}
