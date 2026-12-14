//! WebView2's and WebKitGTK's field menus (src/text_menu.rs's `webview2_entries` and
//! `gtk_entries`, shown on Windows and Linux): `--demo text-menu-engine-e2e` presses the
//! secondary button on the command palette's field and a compose window's body, takes each menu
//! as made, chooses in it without showing it, and checks what that did to the field. On the Mac
//! it runs once as each engine (`WAFT_TEXT_MENU_ENGINE`); elsewhere as the system's.
//!
//! The expected items, their order, mnemonics, shortcuts and enabled states are Chromium's
//! (`RenderViewContextMenu` for an editable target on Windows, `GetAcceleratorForCommandId`,
//! generated_resources.grd) and WebKitGTK's (`ContextMenuController` for GTK, its
//! LocalizedStrings). The engines speak English here (an English system, the C locale).

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn run_demo(engine: Option<&str>) -> String {
    let mut command = Command::new(std::env::var_os("WAFT_E2E_APP").unwrap_or_else(|| env!("CARGO_BIN_EXE_waftmail-native").into()));
    command.args(["--lang", "en", "--theme", "light", "--demo", "text-menu-engine-e2e"]);
    if let Some(engine) = engine {
        command.env("WAFT_TEXT_MENU_ENGINE", engine);
    }
    // WebKitGTK's language is the locale's.
    command.env("LANG", "C.UTF-8").env_remove("LANGUAGE").env_remove("LC_ALL").env_remove("LC_MESSAGES");
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("start the app");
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
    let Some(status) = status else { panic!("--demo text-menu-engine-e2e did not finish in 90s; it printed:\n{out}{err}") };
    assert!(status.success(), "the client failed: {status}");
    assert!(out.contains("[engine-menu] PASS"), "the demo failed");
    out
}

/// The menu the demo printed for `step`, a line per item.
fn menu<'a>(out: &'a str, step: &str) -> Vec<&'a str> {
    let head = format!("[engine-menu] menu {step}:");
    out.lines().skip_while(|l| *l != head).skip(1).map_while(|l| l.strip_prefix("[engine-menu] | ")).collect()
}

fn check_webview2(out: &str) {
    // A press beside the text: the caret only, so nothing to cut or copy; nothing typed to undo.
    let caret = menu(out, "caret");
    assert_eq!(
        caret[..7],
        ["Emoji\tWin+.", "----", "&Undo\tCtrl+Z [disabled]", "&Redo\tCtrl+Shift+Z [disabled]", "----", "Cu&t\tCtrl+X [disabled]", "&Copy\tCtrl+C [disabled]"],
        "{caret:?}"
    );
    assert!(caret[7].starts_with("&Paste\tCtrl+V") && caret[8].starts_with("Paste as plain text\tCtrl+Shift+V"), "{caret:?}");
    assert_eq!(caret[9..], ["Select &all\tCtrl+A"], "{caret:?}");
    // On the selection: it stays, and can be cut and copied.
    let selection = menu(out, "selection");
    assert_eq!(selection[5..7], ["Cu&t\tCtrl+X", "&Copy\tCtrl+C"], "{selection:?}");
    // What was copied can be pasted.
    assert!(menu(out, "end").contains(&"&Paste\tCtrl+V"));
    // The body: the same items.
    assert_eq!(menu(out, "body caret").len(), 10);
    assert!(out.contains("[engine-menu] field plain: \"hello worldhello world\" 22..22"));
    assert!(out.contains("[engine-menu] body undo: <p>hello world</p>"));
}

fn check_gtk(out: &str) {
    let unicode = [
        "_Insert Unicode Control Character",
        "  LRM _Left-to-right mark",
        "  RLM _Right-to-left mark",
        "  LRE Left-to-right _embedding",
        "  RLE Right-to-left e_mbedding",
        "  LRO Left-to-right _override",
        "  RLO Right-to-left o_verride",
        "  PDF _Pop directional formatting",
        "  ZWS _Zero width space",
        "  ZWJ Zero width _joiner",
        "  ZWNJ Zero width _non-joiner",
    ];
    let caret = menu(out, "caret");
    let mut expected = vec!["Cu_t [disabled]", "_Copy [disabled]", "_Paste", "_Delete [disabled]", "----", "Select _All", "Insert _Emoji", "----"];
    expected.extend(unicode);
    assert_eq!(caret, expected, "{caret:?}");
    let selection = menu(out, "selection");
    assert_eq!(selection[..4], ["Cu_t", "_Copy", "_Paste", "_Delete"], "{selection:?}");
    // Rich text adds Paste As Plain Text and Font.
    let body = menu(out, "body caret");
    let mut expected = vec![
        "Cu_t [disabled]",
        "_Copy [disabled]",
        "_Paste",
        "Paste As Plain _Text",
        "_Delete [disabled]",
        "----",
        "Select _All",
        "Insert _Emoji",
        "_Font",
        "  _Bold",
        "  _Italic",
        "  _Underline",
        "  ----",
        "  _Outline [disabled]",
        "----",
    ];
    expected.extend(unicode);
    assert_eq!(body, expected, "{body:?}");
    // The field's text as Rust debug-prints it: the joiner escaped.
    assert!(out.contains("[engine-menu] field control: \"\\u{200d}\" 3..3"), "no joiner inserted");
    assert!(out.contains("[engine-menu] body bold: <p><strong>hello world</strong></p>"));
}

#[test]
fn webview2s_and_webkitgtks_field_menus_edit_as_theirs_do() {
    if cfg!(target_os = "macos") {
        check_webview2(&run_demo(Some("webview2")));
        check_gtk(&run_demo(Some("gtk")));
    } else if cfg!(target_os = "windows") {
        check_webview2(&run_demo(None));
    } else {
        check_gtk(&run_demo(None));
    }
}
