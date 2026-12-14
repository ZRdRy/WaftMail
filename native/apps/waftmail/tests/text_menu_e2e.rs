//! A text field's menu (src/text_menu.rs, src/text_menu.m) against WebKit's: secondary
//! clicks on the command palette's field of the sample mailbox (`--demo text-menu-e2e`) open
//! AppKit menus that must hold WebKit's items, enabled and checked as WebKit has them, and
//! their Make Upper Case, Cut and Paste must change the field as WebKit's do, and their
//! Share… must open the system's share picker; the compose body's menu is WebKit's for a
//! contenteditable, its Bold and Make Upper Case changing the body as WebKit's do.
//!
//! The expected menus are WKWebView's own, read with `willOpenMenu:withEvent:` from a page
//! with the same fields (macOS 27; Search with … names the system's search engine). The
//! Spelling and Substitutions checks start as WebKit starts them on a system whose Keyboard
//! settings have smart quotes, smart dashes, text replacement and automatic correction on.
#![cfg(target_os = "macos")]

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SUBMENUS: &str = "Spelling and Grammar
  Show Spelling and Grammar
  Check Document Now
  ----
  Check Spelling While Typing
  Check Grammar With Spelling [on]
  Correct Spelling Automatically [on]
Substitutions
  Show Substitutions
  ----
  Smart Copy/Paste [on]
  Smart Quotes [on]
  Smart Dashes [on]
  Smart Links
  Text Replacement [on]
";

const FONT_TO_DIRECTION: &str = "Font
  Show Fonts
  ----
  Bold [disabled]
  Italic [disabled]
  Underline [disabled]
  ----
  Outline [disabled]
  Styles…
  Show Colors
Speech
  Start Speaking
  Stop Speaking [disabled]
Paragraph Direction
  Default [disabled]
  Left to Right [on]
  Right to Left
";

const SELECTION_DIRECTION: &str = "Selection Direction
  Default [disabled] [on]
  Left to Right [disabled]
  Right to Left [disabled]
";

const TRANSFORMATIONS: &str = "Transformations
  Make Upper Case
  Make Lower Case
  Capitalize
";

/// Font › to Selection Direction in a contenteditable: the styles and the selection's
/// direction apply there (Bold checked on bold text).
fn rich_font_to_direction(bold: bool) -> String {
    let bold = if bold { " [on]" } else { "" };
    format!(
        "Font
  Show Fonts
  ----
  Bold{bold}
  Italic
  Underline
  ----
  Outline [disabled]
  Styles…
  Show Colors
Speech
  Start Speaking
  Stop Speaking [disabled]
Paragraph Direction
  Default [disabled]
  Left to Right [on]
  Right to Left
Selection Direction
  Default [on]
  Left to Right
  Right to Left
"
    )
}

fn rich_word_menu(word: &str, engine: &str, bold: bool) -> String {
    format!(
        "Look Up “{word}”\nTranslate “{word}”\n----\nSearch with {engine}\n----\nCut\nCopy\nPaste\n----\n{SUBMENUS}{TRANSFORMATIONS}{}----\nShare…\n",
        rich_font_to_direction(bold)
    )
}

fn word_menu(word: &str, engine: &str) -> String {
    format!(
        "Look Up “{word}”\nTranslate “{word}”\n----\nSearch with {engine}\n----\nCut\nCopy\nPaste\n----\n{SUBMENUS}{TRANSFORMATIONS}{FONT_TO_DIRECTION}{SELECTION_DIRECTION}----\nShare…\n"
    )
}

/// The checks as this system starts them; the expected menus assume the usual defaults.
fn system_checks_are_the_defaults() -> bool {
    let read = |key: &str| {
        Command::new("defaults")
            .args(["read", "-g", key])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    ["NSAutomaticQuoteSubstitutionEnabled", "NSAutomaticDashSubstitutionEnabled", "NSAutomaticTextReplacementEnabled", "NSAutomaticSpellingCorrectionEnabled"]
        .iter()
        .all(|key| read(key).is_none_or(|v| v != "0"))
}

fn run_demo() -> String {
    let mut child = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()))
        .args(["--lang", "en", "--theme", "light", "--demo", "text-menu-e2e"])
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
            // Where the app's main thread is stuck, for the log.
            if let Ok(sampled) = Command::new("/usr/bin/sample").args([&child.id().to_string(), "2"]).output() {
                println!("sample of the stalled app:\n{}", String::from_utf8_lossy(&sampled.stdout).lines().take(120).collect::<Vec<_>>().join("\n"));
            }
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let (out, err) = (out.join().unwrap(), err.join().unwrap());
    println!("{out}{err}");
    let Some(status) = status else { panic!("--demo text-menu-e2e did not finish in 90s; it printed:\n{out}{err}") };
    assert!(status.success(), "the client failed: {status}");
    out
}

/// The menu printed for `step`.
fn menu(out: &str, step: &str) -> String {
    let head = format!("[text-menu] menu {step}:");
    let mut lines = out.lines().skip_while(|l| *l != head).skip(1);
    let mut menu = String::new();
    while let Some(line) = lines.next().and_then(|l| l.strip_prefix("[text-menu] | ")) {
        menu.push_str(line);
        menu.push('\n');
    }
    menu
}

#[test]
fn a_text_fields_menu_holds_webkits_items_and_edits_as_they_do() {
    let out = run_demo();
    assert!(out.contains("[text-menu] PASS"), "the demo failed");
    let engine = out.lines().find_map(|l| l.strip_prefix("[text-menu] engine: ")).expect("the search engine").to_owned();
    let defaults = system_checks_are_the_defaults();

    let word = menu(&out, "word");
    if defaults {
        assert_eq!(word, word_menu("hello", &engine));
    } else {
        assert!(word.starts_with(&format!("Look Up “hello”\nTranslate “hello”\n----\nSearch with {engine}\n")), "{word}");
    }
    assert!(out.contains("[text-menu] field word: \"HELLO world\" 0..5"));

    // Past the end, the last word: selected, then cut.
    assert!(menu(&out, "last word").starts_with("Look Up “world”\nTranslate “world”\n"), "{}", menu(&out, "last word"));
    assert!(out.contains("[text-menu] field last word: \"HELLO \" 6..6"));

    // Past the end of "HELLO ": the space, which WebKit selects without Look Up,
    // Transformations or Share….
    let space = menu(&out, "space");
    if defaults {
        assert_eq!(space, format!("Cut\nCopy\nPaste\n----\n{SUBMENUS}{FONT_TO_DIRECTION}{SELECTION_DIRECTION}----\n"));
    }
    assert!(out.contains("[text-menu] field space: \"HELLOworld\" 10..10"));

    // A click on "HELLOworld": the word, and Share… opens the system's share picker.
    let share = menu(&out, "share");
    if defaults {
        assert_eq!(share, word_menu("HELLOworld", &engine));
    }
    assert!(out.contains("[text-menu] field share: \"HELLOworld\" 0..10"));
    // Performing Share… needs the system's sharing service, which the app asks synchronously;
    // on a machine where it never answers the demo checks the item in the menu only, and the
    // run is marked with a warning rather than hanging.
    if out.contains("[text-menu] share service silent") {
        // Written past the test harness's capture, which hides a passing test's prints: the
        // warning for the run's page, and the line scripts/ci/results.sh lists as not verified
        // (not a pass).
        use std::io::Write;
        let mut stdout = std::io::stdout();
        let _ = writeln!(stdout, "::warning::text_menu_e2e: the sharing service didn't answer on this machine; Share… was checked in the menu but didn't open the picker");
        let _ = writeln!(stdout, "ci-skipped: text_menu_e2e share_picker: environment: the system sharing service didn't answer");
    } else {
        let pickers: i32 = out.lines().find_map(|l| l.strip_prefix("[text-menu] share pickers: ")).expect("the share step").parse().unwrap();
        assert!(pickers >= 1, "Share… opened no picker");
    }

    let empty = menu(&out, "empty");
    if defaults {
        assert_eq!(empty, format!("Cut [disabled]\nCopy [disabled]\nPaste\n----\n{SUBMENUS}{FONT_TO_DIRECTION}----\n"));
    } else {
        assert!(empty.starts_with("Cut [disabled]\nCopy [disabled]\nPaste\n----\nSpelling and Grammar\n"), "{empty}");
    }

    // A password: everything selected, nothing to copy, Share… (AppKit's own item).
    let password = menu(&out, "password");
    assert!(password.starts_with("Cut [disabled]\nCopy [disabled]\nPaste\n----\n"), "{password}");
    assert_eq!(password.lines().count(), 5, "{password}");
    assert!(password.lines().last().is_some_and(|l| l.starts_with("Share")), "{password}");
    assert!(out.contains("[text-menu] field password: \"secret\" 0..6"));

    // The compose body, a contenteditable for WebKit: the bold word with Bold checked, then
    // plain, then the caret past the end of the line.
    if defaults {
        assert_eq!(menu(&out, "rich word"), rich_word_menu("hello", &engine, true));
        assert_eq!(menu(&out, "rich again"), rich_word_menu("hello", &engine, false));
        assert_eq!(
            menu(&out, "rich caret"),
            format!("Cut [disabled]\nCopy [disabled]\nPaste\n----\n{SUBMENUS}{}----\n", rich_font_to_direction(false))
        );
    } else {
        assert!(menu(&out, "rich word").contains("  Bold [on]\n"), "{}", menu(&out, "rich word"));
        assert!(menu(&out, "rich caret").starts_with("Cut [disabled]\nCopy [disabled]\nPaste\n"), "{}", menu(&out, "rich caret"));
    }
    assert!(out.contains("[text-menu] body rich word: <p>hello world</p> 0..5"));
    assert!(out.contains("[text-menu] body rich again: <p>HELLO world</p> 0..5"));
    assert!(out.contains("[text-menu] body rich caret: <p>HELLO world</p> 11..11"));
}
