//! `--demo text-menu-e2e` (tests/text_menu_e2e.rs): a text field's menu (src/text_menu.rs),
//! opened by secondary clicks sent through the window on the command palette's field. Each
//! menu is an AppKit NSMenu. The demo shows the menu for Share… and chooses the other
//! items directly. It prints the menu for comparison with WebKit and the field after each
//! choice.
//!
//! 1. "hello world", a click on "hello": the word is selected, Make Upper Case;
//! 2. a click past the end: the last word, Cut;
//! 3. a click past the end again (the trailing space now): Paste;
//! 4. a click on the word: Share… opens the system's share picker, then the demo closes it;
//! 5. the field emptied: the empty field's menu;
//! 6. as a password field: Paste and Share… only;
//!
//! then in a new compose window's body (a contenteditable for WebKit), "**hello** world":
//!
//! 7. a click on "hello": the bold word, Font › Bold (now plain);
//! 8. a click on it again (inside the selection, which stays): Make Upper Case;
//! 9. a click past the end of the line: the caret there, the caret's menu.
//!
//! The clipboard is put back as it was. Prints `[text-menu] PASS` or `FAIL: …`, then exits.
//! macOS only: elsewhere the fields have no menu.

use std::time::Duration;

use gpui::{
    AsyncWindowContext, Entity, EntityInputHandler, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, Pixels, Point, WeakEntity, Window, WindowHandle,
};
use waftmail_rich_text::RichTextEditor;

use crate::app::WaftApp;
use crate::compose::input::TextInput;
use crate::compose::ComposeWindow;

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window went".to_owned()
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// A secondary click at `at`, choosing `choose` (a title path) in the menu it opens; the menu
/// as made comes back.
async fn menu(cx: &mut AsyncWindowContext, at: Point<Pixels>, choose: &str) -> Step<String> {
    // How far a run got, when one stalls in a menu.
    println!("[text-menu] opening a menu to choose {choose}");
    crate::text_menu::CHOOSE.with(|c| *c.borrow_mut() = Some(choose.to_owned()));
    crate::text_menu::LAST_MENU.with(|m| *m.borrow_mut() = None);
    cx.update(|window, cx| {
        let modifiers = Modifiers::default();
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1, first_mouse: false }),
            cx,
        );
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1 }), cx);
        // Capture the actual selection before the AppKit menu takes over. Keep
        // the post-action assertion below even when this early snapshot matches.
        if choose == "Share…" {
            if let Some(input) = crate::compose::input::focused(window, cx) {
                let field = input.read(cx);
                eprintln!("[text-menu] share on press: fixture_match={} selected={:?}", field.text() == "HELLOworld", field.selected_range());
            }
        }
    })
    .map_err(gone)?;
    pause(cx, 250).await;
    crate::text_menu::LAST_MENU.with(|m| m.borrow_mut().take()).ok_or_else(|| format!("no menu opened for {choose}"))
}

fn print_menu(step: &str, described: &str) {
    println!("[text-menu] menu {step}:");
    for line in described.lines().filter(|line| !line.starts_with("(not chosen")) {
        println!("[text-menu] | {line}");
    }
}

async fn field(cx: &mut AsyncWindowContext, input: &Entity<TextInput>, step: &str) -> Step<(String, std::ops::Range<usize>)> {
    let (text, selected) = cx.update(|_, cx| (input.read(cx).text().to_owned(), input.read(cx).selected_range())).map_err(gone)?;
    println!("[text-menu] field {step}: {text:?} {}..{}", selected.start, selected.end);
    Ok((text, selected))
}

async fn expect(cx: &mut AsyncWindowContext, input: &Entity<TextInput>, step: &str, text: &str, selected: std::ops::Range<usize>) -> Step<()> {
    let got = field(cx, input, step).await?;
    if got != (text.to_owned(), selected.clone()) {
        return Err(format!("{step}: the field is {got:?}, not {:?}", (text, selected)));
    }
    Ok(())
}

/// A secondary click at `at` in the compose window `handle`, as `menu` in the main window.
async fn menu_in(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, at: Point<Pixels>, choose: &str) -> Step<String> {
    println!("[text-menu] opening a compose menu to choose {choose}");
    crate::text_menu::CHOOSE.with(|c| *c.borrow_mut() = Some(choose.to_owned()));
    crate::text_menu::LAST_MENU.with(|m| *m.borrow_mut() = None);
    handle
        .update(cx, |_, window, cx| {
            let modifiers = Modifiers::default();
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1, first_mouse: false }),
                cx,
            );
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1 }), cx);
        })
        .map_err(|_| "the compose window closed".to_owned())?;
    pause(cx, 250).await;
    crate::text_menu::LAST_MENU.with(|m| m.borrow_mut().take()).ok_or_else(|| format!("no menu opened in the body for {choose}"))
}

/// The body's HTML and its selection as the platform text input sees it (UTF-16 offsets).
fn body(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, editor: &Entity<RichTextEditor>, step: &str) -> Step<(String, std::ops::Range<usize>)> {
    let got = handle
        .update(cx, |_, window, cx| {
            editor.update(cx, |e, cx| (e.html(), e.selected_text_range(false, window, cx).map(|s| s.range).unwrap_or_default()))
        })
        .map_err(|_| "the compose window closed".to_owned())?;
    println!("[text-menu] body {step}: {} {}..{}", got.0, got.1.start, got.1.end);
    Ok(got)
}

async fn compose_body(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    let before = cx.update(|_, cx| crate::compose::open_windows(cx)).map_err(gone)?;
    this.update_in(cx, |app, window, cx| app.open_compose(crate::compose::demo_partial(None), None, window, cx)).map_err(gone)?;
    let mut opened = None;
    for _ in 0..100 {
        pause(cx, 100).await;
        let now = cx.update(|_, cx| crate::compose::open_windows(cx)).map_err(gone)?;
        opened = now.into_iter().find(|h| !before.iter().any(|b| b.window_id() == h.window_id()));
        if opened.is_some() {
            break;
        }
    }
    let handle = opened.ok_or("no compose window opened")?;
    pause(cx, 600).await;
    let closed = |_| "the compose window closed".to_owned();
    let editor = handle
        .update(cx, |view, window, cx| {
            let editor = view.body_editor();
            editor.update(cx, |e, cx| {
                e.set_html("<p><strong>hello</strong> world</p>", window, cx);
                e.focus(window, cx);
            });
            editor
        })
        .map_err(closed)?;
    pause(cx, 400).await;
    // Where "hello" and the line's end are drawn.
    let (hello, line) = handle
        .update(cx, |_, window, cx| {
            editor.update(cx, |e, cx| {
                let drawn = e.bounds()?;
                Some((e.bounds_for_range(1..2, drawn, window, cx)?, e.bounds_for_range(11..11, drawn, window, cx)?, drawn))
            })
        })
        .map_err(closed)?
        .map(|(hello, end, drawn)| (hello, (end, drawn)))
        .ok_or("the body wasn't drawn")?;
    let on_hello = gpui::point(hello.left() + gpui::px(2.), hello.center().y);
    let past_end = gpui::point(line.1.right() - gpui::px(8.), line.0.center().y);

    print_menu("rich word", &menu_in(cx, handle, on_hello, "Font/Bold").await?);
    let (html, selected) = body(cx, handle, &editor, "rich word")?;
    if (html.as_str(), selected.clone()) != ("<p>hello world</p>", 0..5) {
        return Err(format!("rich word: the body is {html} {selected:?}"));
    }
    print_menu("rich again", &menu_in(cx, handle, on_hello, "Transformations/Make Upper Case").await?);
    let (html, selected) = body(cx, handle, &editor, "rich again")?;
    if (html.as_str(), selected.clone()) != ("<p>HELLO world</p>", 0..5) {
        return Err(format!("rich again: the body is {html} {selected:?}"));
    }
    print_menu("rich caret", &menu_in(cx, handle, past_end, "-").await?);
    let (html, selected) = body(cx, handle, &editor, "rich caret")?;
    if (html.as_str(), selected.clone()) != ("<p>HELLO world</p>", 11..11) {
        return Err(format!("rich caret: the body is {html} {selected:?}"));
    }
    handle.update(cx, |_, window, _| window.remove_window()).map_err(closed)?;
    Ok(())
}

// Only performing the real item can tell us whether ShareKit works. Enumerating
// NSSharingService on a worker thread could time out before the picker was even asked.
// The test process bounds the whole run, including a stuck main-thread service call.
async fn share(cx: &mut AsyncWindowContext, input: &Entity<TextInput>, at: Point<Pixels>) -> Step<()> {
    if crate::text_menu::mac::popovers(false) != 0 {
        return Err("an unrelated popover was already open".into());
    }
    let described = menu(cx, at, "Share…").await?;
    print_menu("share", &described);
    if described.contains("(not chosen") {
        return Err("the Share… action was unavailable".into());
    }
    expect(cx, input, "share", "HELLOworld", 0..10).await?;
    for _ in 0..100 {
        pause(cx, 100).await;
        let shown = cx.update(|_, _| crate::text_menu::mac::popovers(false)).map_err(gone)?;
        if shown > 0 {
            println!("[text-menu] share pickers: {shown}");
            cx.update(|_, _| crate::text_menu::mac::popovers(true)).map_err(gone)?;
            for _ in 0..30 {
                pause(cx, 100).await;
                if cx.update(|_, _| crate::text_menu::mac::popovers(false)).map_err(gone)? == 0 {
                    println!("[text-menu] share picker dismissed");
                    return Ok(());
                }
            }
            return Err("the share picker did not close".into());
        }
    }
    Err("Share… opened no share picker".into())
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    pause(cx, 600).await;
    this.update_in(cx, |app, window, cx| app.open_palette(window, cx)).map_err(gone)?;
    pause(cx, 400).await;
    let input = cx.update(|window, cx| crate::compose::input::focused(window, cx)).map_err(gone)?.ok_or("the palette's field has no focus")?;
    let share_only = std::env::var_os("WAFT_E2E_SHARE_ONLY").is_some();
    let text = if share_only { "HELLOworld" } else { "hello world" };
    cx.update(|_, cx| input.update(cx, |input, cx| input.set_text(text, cx))).map_err(gone)?;
    pause(cx, 300).await;
    let bounds = cx.update(|_, cx| input.read(cx).bounds()).map_err(gone)?.ok_or("the palette's field wasn't drawn")?;
    let middle = bounds.center().y;
    let on_hello = gpui::point(bounds.left() + gpui::px(4.), middle);
    if share_only {
        return share(cx, &input, on_hello).await;
    }
    let past_end = gpui::point(bounds.right() - gpui::px(3.), middle);
    println!("[text-menu] engine: {}", crate::text_menu::mac::search_engine());

    print_menu("word", &menu(cx, on_hello, "Transformations/Make Upper Case").await?);
    expect(cx, &input, "word", "HELLO world", 0..5).await?;

    print_menu("last word", &menu(cx, past_end, "Cut").await?);
    expect(cx, &input, "last word", "HELLO ", 6..6).await?;
    let copied = crate::system::macos::clipboard_text();
    if copied != "world" {
        return Err(format!("Cut left {copied:?} on the clipboard"));
    }

    print_menu("space", &menu(cx, past_end, "Paste").await?);
    expect(cx, &input, "space", "HELLOworld", 10..10).await?;

    // The hosted Intel window suite still checks the real menu and word selection.
    // As in the empty-field step, "-" inspects the menu without invoking an item.
    // The explicit share-only scenario above always presents the picker.
    if cfg!(target_arch = "x86_64") && std::env::var("WAFT_INTEL_MENU_ONLY").as_deref() == Ok("1") {
        print_menu("share", &menu(cx, on_hello, "-").await?);
        expect(cx, &input, "menu selection", "HELLOworld", 0..10).await?;
    } else {
        share(cx, &input, on_hello).await?;
    }
    pause(cx, 300).await;

    cx.update(|_, cx| input.update(cx, |input, cx| input.set_text("", cx))).map_err(gone)?;
    pause(cx, 200).await;
    print_menu("empty", &menu(cx, on_hello, "-").await?);
    expect(cx, &input, "empty", "", 0..0).await?;

    cx.update(|_, cx| {
        input.update(cx, |input, cx| {
            input.secret = true;
            input.set_text("secret", cx);
        })
    })
    .map_err(gone)?;
    pause(cx, 200).await;
    print_menu("password", &menu(cx, on_hello, "Copy").await?);
    expect(cx, &input, "password", "secret", 0..6).await?;
    if crate::system::macos::clipboard_text() != "world" {
        return Err("Copy took a password".into());
    }
    cx.update(|_, cx| {
        input.update(cx, |input, cx| {
            input.secret = false;
            input.set_text("", cx);
        })
    })
    .map_err(gone)?;
    compose_body(this, cx).await
}

impl WaftApp {
    pub(super) fn text_menu_demo(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        crate::system::macos::clipboard_save();
        cx.spawn_in(window, async move |this, cx| {
            let result = run(&this, cx).await;
            crate::system::macos::clipboard_restore();
            match result {
                Ok(()) => {
                    println!("[text-menu] PASS");
                    std::process::exit(0);
                }
                Err(e) => {
                    println!("[text-menu] FAIL: {e}");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    }
}
