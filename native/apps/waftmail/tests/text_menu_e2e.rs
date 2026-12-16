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

// Exercise ShareKit from an app bundle, like an installation. A bare Cargo binary
// has no bundle identifier. Keep this identity and signature local to the test.
struct ShareApp(std::path::PathBuf);

impl Drop for ShareApp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl ShareApp {
    fn new(share_only: bool) -> Self {
        let root = std::env::temp_dir().join(format!("WaftShare-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let bundle = Self(root);
        let app = bundle.0.join("WaftShare.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>WaftShare</string>
<key>CFBundleIdentifier</key><string>app.waftmail.native-dev.share-test</string>
<key>CFBundleExecutable</key><string>waftmail-native</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>1</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>"#).unwrap();
        let source = std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into());
        std::fs::copy(source, bundle.executable()).unwrap();
        assert!(Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app).status().unwrap().success());
        if share_only {
            if let Some(registrar) = std::env::var_os("WAFT_SHARE_REGISTRAR") {
                assert!(Command::new(registrar).arg("--register").arg(&app).status().unwrap().success(), "register the signed test bundle");
                println!("[text-menu] temporary application registered with LaunchServices");
            }
        }
        bundle
    }

    fn executable(&self) -> std::path::PathBuf {
        self.0.join("WaftShare.app/Contents/MacOS/waftmail-native")
    }
}

fn run_demo(share_only: bool) -> String {
    // The two GUI scenarios share the active application and pasteboard.
    static DESKTOP: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = DESKTOP.lock().unwrap_or_else(|lock| lock.into_inner());
    let bundle = ShareApp::new(share_only);
    let mut command = Command::new(bundle.executable());
    command.env_remove("WAFT_E2E_SHARE_ONLY");
    if share_only {
        command.env("WAFT_E2E_SHARE_ONLY", "1");
    }
    // A bundled binary otherwise opens the installed app's default location.
    // Keep the synthetic mailbox beside the signed bundle and clean up both.
    let mut child = command
        .arg("--data-dir")
        .arg(bundle.0.join("data"))
        .args(["--seed", "--lang", "en", "--theme", "light", "--demo", "text-menu-e2e"])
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
                let sample = String::from_utf8_lossy(&sampled.stdout);
                println!("[text-menu] timeout sharekit={} session={}", sample.contains("ShareKit"), sample.contains("requestSessionForConfiguration"));
                // The complete sample also contains worker threads and loaded images.
                // Report only flags from the identified main thread's call tree.
                let mut lines = sample.lines();
                if lines.any(|line| line.contains("Thread_") && line.contains("com.apple.main-thread")) {
                    let mut session = false;
                    let mut queue = false;
                    let mut picker = false;
                    let mut semaphore = false;
                    let mut sync_xpc = false;
                    let mut nsxpc = false;
                    let mut pluginkit = false;
                    let mut tcc = false;
                    for line in lines.take_while(|line| !line.contains("Thread_") && !line.trim().is_empty()) {
                        session |= line.contains("requestSessionForConfiguration");
                        queue |= line.contains("_dispatch_main_queue_drain");
                        picker |= line.contains("NSSharingServicePicker") || line.contains("presentSharePicker");
                        semaphore |= line.contains("dispatch_semaphore_wait");
                        sync_xpc |= line.contains("xpc_connection_send_message_with_reply_sync");
                        nsxpc |= line.contains("NSXPCConnection");
                        pluginkit |= line.contains("PlugInKit") || line.contains("PluginKit");
                        tcc |= line.contains("TCCAccess") || line.contains("(in TCC)");
                    }
                    println!("[text-menu] timeout main_session={session} main_queue_drain={queue} main_picker={picker}");
                    println!("[text-menu] timeout main_semaphore={semaphore} main_sync_xpc={sync_xpc} main_nsxpc={nsxpc}");
                    println!("[text-menu] timeout main_pluginkit={pluginkit} main_tcc={tcc}");
                } else {
                    println!("[text-menu] timeout main_thread_unidentified");
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let (out, err) = (out.join().unwrap(), err.join().unwrap());
    if status.is_none() {
        // System diagnostics can include private paths and identifiers. Match only
        // explicit connection errors in this child's stderr, without printing them.
        let mut interrupted = false;
        let mut invalid = false;
        let mut unavailable = false;
        for line in err.lines().filter(|line| !line.starts_with("[text-menu]")) {
            let line = line.to_ascii_lowercase();
            if !line.contains("xpc") && !line.contains("service") && !line.contains("sharekit") {
                continue;
            }
            interrupted |= line.contains("connection interrupted") || line.contains("connection was interrupted")
                || line.contains("connection to service") && line.contains("interrupted");
            invalid |= line.contains("connection invalid") || line.contains("connection was invalid")
                || line.contains("connection to service") && line.contains("invalidated");
            unavailable |= line.contains("service unavailable") || line.contains("service not found")
                || line.contains("no such service") || line.contains("could not connect to service");
        }
        println!("[text-menu] timeout stderr_interrupted={interrupted} stderr_invalid={invalid} stderr_unavailable={unavailable}");
    }
    let isolated = err.lines().any(|line| line == "sample mailbox: mail sync and sending are off");
    println!("[text-menu] synthetic mailbox with sync and sending off: {isolated}");
    for line in out.lines().chain(err.lines()).filter(|line| line.starts_with("[text-menu] ") && !line.starts_with("[text-menu] | ")) {
        println!("{line}");
    }
    let Some(status) = status else { panic!("--demo text-menu-e2e did not finish in 90s") };
    assert!(status.success(), "the client failed: {status}");
    assert!(isolated, "expected the isolated sample mailbox");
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

fn assert_picker(out: &str) {
    assert!(menu(out, "share").lines().any(|line| line == "Share…"), "missing Share…");
    assert!(out.contains("[text-menu] field share: \"HELLOworld\" 0..10"));
    let pickers: i32 = out.lines().find_map(|l| l.strip_prefix("[text-menu] share pickers: ")).expect("the share step").parse().unwrap();
    assert!(pickers >= 1, "Share… opened no picker");
    assert!(out.contains("[text-menu] share picker dismissed"));
}

#[test]
fn share_picker_opens_and_dismisses() {
    let out = run_demo(true);
    assert!(out.contains("[text-menu] PASS"), "the demo failed");
    assert_picker(&out);
}

#[test]
fn a_text_fields_menu_holds_webkits_items_and_edits_as_they_do() {
    let out = run_demo(false);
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

    // Check the item and word selection even on the hosted Intel runner where
    // picker presentation is explicitly excluded from the window suite.
    let share = menu(&out, "share");
    if defaults {
        assert_eq!(share, word_menu("HELLOworld", &engine));
    }
    if cfg!(target_arch = "x86_64") && std::env::var("WAFT_INTEL_MENU_ONLY").as_deref() == Ok("1") {
        assert!(share.lines().any(|line| line == "Share…"), "missing Share…");
        assert!(out.contains("[text-menu] field menu selection: \"HELLOworld\" 0..10"));
    } else {
        assert_picker(&out);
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
