//! `--demo text-menu-engine-e2e` (tests/text_menu_engine_e2e.rs): WebView2's and WebKitGTK's
//! field menus (text_menu.rs's `webview2_entries` and `gtk_entries`), made for secondary
//! presses on the command palette's field and a compose window's body and chosen in without
//! being shown, as the menus of the engine `text_menu::engine()` names: the system's on
//! Windows and Linux, `WAFT_TEXT_MENU_ENGINE` (`webview2`, `gtk`) on the Mac.
//!
//! A press only moves the caret (on the selection, it stays); Select all, Copy, Paste, Delete,
//! Paste as plain text, WebKitGTK's control characters and Font, and in the body Cut and
//! WebView2's Undo change the field as the engines' do. Prints `[engine-menu] …` lines and PASS
//! or FAIL: …, then exits. The clipboard is put back as it was on the Mac.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    AsyncWindowContext, Entity, EntityInputHandler, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, Pixels, Point, WeakEntity, Window, WindowHandle,
};
use waftmail_rich_text::RichTextEditor;

use crate::app::WaftApp;
use crate::compose::input::TextInput;
use crate::compose::ComposeWindow;
use crate::text_menu::Engine;

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the main window closed".to_owned()
}

fn closed<E>(_: E) -> String {
    "the compose window closed".to_owned()
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

fn press(window: &mut Window, cx: &mut gpui::App, at: Point<Pixels>) {
    let modifiers = Modifiers::default();
    window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1, first_mouse: false }),
        cx,
    );
    window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1 }), cx);
}

fn arm(step: &str, choose: &str) {
    println!("[engine-menu] {step}: a menu to choose {choose}");
    crate::text_menu::CHOOSE.with(|c| *c.borrow_mut() = Some(choose.to_owned()));
    crate::text_menu::LAST_MENU.with(|m| *m.borrow_mut() = None);
}

async fn taken(cx: &mut AsyncWindowContext, step: &str) -> Step<()> {
    pause(cx, 250).await;
    let made = crate::text_menu::LAST_MENU.with(|m| m.borrow_mut().take()).ok_or_else(|| format!("{step}: no menu"))?;
    println!("[engine-menu] menu {step}:");
    for line in made.lines() {
        println!("[engine-menu] | {line}");
    }
    Ok(())
}

/// A secondary press at `at` in the main window, choosing `choose` (a title path, as shown).
async fn menu(cx: &mut AsyncWindowContext, at: Point<Pixels>, step: &str, choose: &str) -> Step<()> {
    arm(step, choose);
    cx.update(|window, cx| press(window, cx, at)).map_err(gone)?;
    taken(cx, step).await
}

/// The same in the compose window `handle`.
async fn menu_in(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, at: Point<Pixels>, step: &str, choose: &str) -> Step<()> {
    arm(step, choose);
    handle.update(cx, |_, window, cx| press(window, cx, at)).map_err(closed)?;
    taken(cx, step).await
}

async fn expect(cx: &mut AsyncWindowContext, input: &Entity<TextInput>, step: &str, text: &str, selected: Range<usize>) -> Step<()> {
    let got = cx.update(|_, cx| (input.read(cx).text().to_owned(), input.read(cx).selected_range())).map_err(gone)?;
    println!("[engine-menu] field {step}: {:?} {}..{}", got.0, got.1.start, got.1.end);
    if got != (text.to_owned(), selected.clone()) {
        return Err(format!("{step}: the field is {got:?}, not {:?}", (text, selected)));
    }
    Ok(())
}

fn expect_body(cx: &mut AsyncWindowContext, handle: WindowHandle<ComposeWindow>, editor: &Entity<RichTextEditor>, step: &str, html: &str) -> Step<()> {
    let got = handle
        .update(cx, |_, window, cx| editor.update(cx, |e, cx| (e.html(), e.selected_text_range(false, window, cx).map(|s| s.range).unwrap_or_default())))
        .map_err(closed)?;
    println!("[engine-menu] body {step}: {} {}..{}", got.0, got.1.start, got.1.end);
    if got.0 != html {
        return Err(format!("{step}: the body is {}, not {html}", got.0));
    }
    Ok(())
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    let engine = crate::text_menu::engine();
    let webview2 = engine == Engine::WebView2;
    if engine == Engine::WebKitMac {
        return Err("run it with WAFT_TEXT_MENU_ENGINE=webview2 or gtk on the Mac".into());
    }
    println!("[engine-menu] engine: {}", if webview2 { "webview2" } else { "gtk" });
    let select_all = if webview2 { "Select all" } else { "Select All" };
    pause(cx, 600).await;
    this.update_in(cx, |app, window, cx| app.open_palette(window, cx)).map_err(gone)?;
    pause(cx, 400).await;
    let input = cx.update(|window, cx| crate::compose::input::focused(window, cx)).map_err(gone)?.ok_or("the palette's field has no focus")?;
    cx.update(|_, cx| input.update(cx, |input, cx| input.set_text("hello world", cx))).map_err(gone)?;
    pause(cx, 300).await;
    // The left of the "w", and past the end of the text.
    let (on_w, past_end) = cx
        .update(|window, cx| {
            input.update(cx, |input, cx| {
                let drawn = input.bounds()?;
                let w = input.bounds_for_range(6..7, drawn, window, cx)?;
                Some((gpui::point(w.left() + gpui::px(1.), drawn.center().y), gpui::point(drawn.right() - gpui::px(3.), drawn.center().y)))
            })
        })
        .map_err(gone)?
        .ok_or("the palette's field wasn't drawn")?;

    // The press moves the caret before the "w"; nothing is selected to cut or copy.
    menu(cx, on_w, "caret", select_all).await?;
    expect(cx, &input, "caret", "hello world", 0..11).await?;
    // On the selection, it stays.
    menu(cx, on_w, "selection", "Copy").await?;
    expect(cx, &input, "selection", "hello world", 0..11).await?;
    menu(cx, past_end, "end", "Paste").await?;
    expect(cx, &input, "end", "hello worldhello world", 22..22).await?;
    menu(cx, on_w, "all again", select_all).await?;
    // WebKitGTK's Delete; WebView2 has none, so Cut.
    menu(cx, on_w, "emptied", if webview2 { "Cut" } else { "Delete" }).await?;
    expect(cx, &input, "emptied", "", 0..0).await?;
    if webview2 {
        menu(cx, past_end, "plain", "Paste as plain text").await?;
        expect(cx, &input, "plain", "hello worldhello world", 22..22).await?;
    } else {
        menu(cx, past_end, "control", "Insert Unicode Control Character/ZWJ Zero width joiner").await?;
        expect(cx, &input, "control", "\u{200D}", 3..3).await?;
    }
    cx.update(|_, cx| input.update(cx, |input, cx| input.set_text("", cx))).map_err(gone)?;

    // The compose body.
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
    let editor = handle
        .update(cx, |view, window, cx| {
            let editor = view.body_editor();
            editor.update(cx, |e, cx| {
                e.set_html("<p>hello world</p>", window, cx);
                e.focus(window, cx);
            });
            editor
        })
        .map_err(closed)?;
    pause(cx, 400).await;
    let on_h = handle
        .update(cx, |_, window, cx| {
            editor.update(cx, |e, cx| {
                let drawn = e.bounds()?;
                let h = e.bounds_for_range(1..2, drawn, window, cx)?;
                Some(gpui::point(h.left() + gpui::px(2.), h.center().y))
            })
        })
        .map_err(closed)?
        .ok_or("the body wasn't drawn")?;
    menu_in(cx, handle, on_h, "body caret", select_all).await?;
    menu_in(cx, handle, on_h, "body cut", "Cut").await?;
    expect_body(cx, handle, &editor, "body cut", "<p></p>")?;
    if webview2 {
        menu_in(cx, handle, on_h, "body undo", "Undo").await?;
        expect_body(cx, handle, &editor, "body undo", "<p>hello world</p>")?;
    } else {
        menu_in(cx, handle, on_h, "body paste", "Paste As Plain Text").await?;
        expect_body(cx, handle, &editor, "body paste", "<p>hello world</p>")?;
        menu_in(cx, handle, on_h, "body all", select_all).await?;
        menu_in(cx, handle, on_h, "body bold", "Font/Bold").await?;
        expect_body(cx, handle, &editor, "body bold", "<p><strong>hello world</strong></p>")?;
    }
    handle.update(cx, |_, window, _| window.remove_window()).map_err(closed)?;
    Ok(())
}

/// `--demo text-menu-show` (`rich`: `text-menu-show-rich`), for the Windows and Linux CI
/// screenshots: the palette's field holding "hello world" (or a compose window's body holding
/// "hello world" in bold), all of it selected through the menu, then a secondary press on it that
/// leaves the engine's menu open.
async fn show(this: &WeakEntity<WaftApp>, rich: bool, cx: &mut AsyncWindowContext) -> Step<()> {
    let select_all = match crate::text_menu::engine() {
        Engine::WebView2 => Some("Select all"),
        Engine::WebKitGtk => Some("Select All"),
        Engine::WebKitMac => None,
    };
    // After the smoke scripts have found the window and brought it forward, which could
    // otherwise close the menu.
    pause(cx, 3000).await;
    if !rich {
        this.update_in(cx, |app, window, cx| app.open_palette(window, cx)).map_err(gone)?;
        pause(cx, 400).await;
        let input = cx.update(|window, cx| crate::compose::input::focused(window, cx)).map_err(gone)?.ok_or("the palette's field has no focus")?;
        cx.update(|_, cx| input.update(cx, |input, cx| input.set_text("hello world", cx))).map_err(gone)?;
        pause(cx, 300).await;
        let on_w = cx
            .update(|window, cx| {
                input.update(cx, |input, cx| {
                    let drawn = input.bounds()?;
                    let w = input.bounds_for_range(6..7, drawn, window, cx)?;
                    Some(gpui::point(w.left() + gpui::px(1.), drawn.center().y))
                })
            })
            .map_err(gone)?
            .ok_or("the palette's field wasn't drawn")?;
        if let Some(select_all) = select_all {
            menu(cx, on_w, "show", select_all).await?;
        }
        println!("[engine-menu] showing the field's menu");
        cx.update(|window, cx| press(window, cx, on_w)).map_err(gone)?;
        return Ok(());
    }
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
    let editor = handle
        .update(cx, |view, window, cx| {
            let editor = view.body_editor();
            editor.update(cx, |e, cx| {
                e.set_html("<p><strong>hello world</strong></p>", window, cx);
                e.focus(window, cx);
            });
            editor
        })
        .map_err(closed)?;
    pause(cx, 400).await;
    let on_h = handle
        .update(cx, |_, window, cx| {
            editor.update(cx, |e, cx| {
                let drawn = e.bounds()?;
                let h = e.bounds_for_range(1..2, drawn, window, cx)?;
                Some(gpui::point(h.left() + gpui::px(2.), h.center().y))
            })
        })
        .map_err(closed)?
        .ok_or("the body wasn't drawn")?;
    if let Some(select_all) = select_all {
        menu_in(cx, handle, on_h, "show", select_all).await?;
    }
    println!("[engine-menu] showing the body's menu");
    handle.update(cx, |_, window, cx| press(window, cx, on_h)).map_err(closed)?;
    Ok(())
}

impl WaftApp {
    pub(super) fn text_menu_show_demo(&mut self, rich: bool, window: &mut Window, cx: &mut gpui::Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = show(&this, rich, cx).await {
                println!("[engine-menu] FAIL: {e}");
            }
        })
        .detach();
    }

    pub(super) fn text_menu_engine_demo(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        #[cfg(target_os = "macos")]
        crate::system::macos::clipboard_save();
        cx.spawn_in(window, async move |this, cx| {
            let result = run(&this, cx).await;
            #[cfg(target_os = "macos")]
            crate::system::macos::clipboard_restore();
            match result {
                Ok(()) => {
                    println!("[engine-menu] PASS");
                    std::process::exit(0);
                }
                Err(e) => {
                    println!("[engine-menu] FAIL: {e}");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    }
}
