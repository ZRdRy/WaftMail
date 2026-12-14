//! `--demo reader-keys-e2e` (tests/reader_keys_e2e.rs): the focused body's keys, sent as real
//! keystrokes through the window, on the sample mailbox's open mail.
//!
//! The desktop code means these (MailTextActions.tsx's ContextMenu/Shift+F10 handler, the
//! frame's `keydown` listener in SandboxedEmailFrame.tsx for `t`), but WebKit's frame kept the
//! ContextMenu key and Shift+F10 from it. The native body honours all of them, an approved fix
//! over the desktop app (2026-12-14):
//!
//! - ⌘A selects the whole body (the menu steps then use a word near the top, as the menu
//!   anchors at the end of the selection and only opens while that end is in view, as
//!   MailTextActions.tsx's `read` requires);
//! - Shift+F10 and the ContextMenu key open the selection menu with the focus ring on its first
//!   item; the arrow keys move it; Escape closes the menu;
//! - a right click on the selection opens the same menu without the ring;
//! - `t` opens the selection's translation panel instead of translating the whole mail, which
//!   `t` does when the body doesn't have the focus.
//!
//! Prints `[reader-keys-e2e] PASS` or `[reader-keys-e2e] FAIL: …`, then exits. Sample mode
//! only: its translation is the local stand-in, so nothing is sent anywhere.

use std::time::Duration;

use gpui::{
    AsyncWindowContext, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PlatformInput, Point, Pixels, WeakEntity, Window,
};

use super::translation_panel::PanelKind;
use crate::app::WaftApp;

type Step<T> = Result<T, String>;

/// The ContextMenu key as the platform names it (AppKit's `NSMenuFunctionKey`, Windows'
/// `VK_APPS`).
fn context_menu_key() -> Keystroke {
    let key = if cfg!(target_os = "macos") { "\u{f735}" } else { "menu" };
    Keystroke { modifiers: Modifiers::default(), key: key.into(), key_char: None }
}

fn gone<E>(_: E) -> String {
    "the window went".to_owned()
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// Sends `stroke` as if typed, outside any update of the app (its listeners update it).
async fn key(cx: &mut AsyncWindowContext, stroke: Keystroke) -> Step<()> {
    cx.update(|window, cx| {
        window.dispatch_keystroke(stroke, cx);
    })
    .map_err(gone)?;
    pause(cx, 120).await;
    Ok(())
}

async fn keys(cx: &mut AsyncWindowContext, stroke: &'static str) -> Step<()> {
    key(cx, Keystroke::parse(stroke).map_err(|e| format!("{stroke}: {e}"))?).await
}

/// A double click at a window position (selects the word there).
async fn double_click(cx: &mut AsyncWindowContext, at: Point<Pixels>) -> Step<()> {
    cx.update(|window, cx| {
        let modifiers = Modifiers::default();
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
        for click_count in [1, 2] {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count, first_mouse: false }),
                cx,
            );
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count }), cx);
        }
    })
    .map_err(gone)?;
    pause(cx, 120).await;
    Ok(())
}

async fn right_click(cx: &mut AsyncWindowContext, at: Point<Pixels>) -> Step<()> {
    cx.update(|window, cx| {
        let modifiers = Modifiers::default();
        window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx);
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1, first_mouse: false }),
            cx,
        );
        window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Right, position: at, modifiers, click_count: 1 }), cx);
    })
    .map_err(gone)?;
    pause(cx, 120).await;
    Ok(())
}

/// The open menu: its focused item, whether the focus ring shows, whether it has the focus.
fn menu(app: &WaftApp, window: &Window) -> Option<(usize, bool, bool)> {
    app.reader.text_menu.as_ref().map(|m| (m.focused, m.focus_visible, m.focus.is_focused(window)))
}

fn expect(what: &str, got: Option<(usize, bool, bool)>, want: Option<(usize, bool, bool)>) -> Step<()> {
    if got == want {
        println!("[reader-keys-e2e] {what}: ok");
        Ok(())
    } else {
        Err(format!("{what}: the menu is {got:?} (item, ring, focus), not {want:?}"))
    }
}

async fn focus_body(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    this.update_in(cx, |app, window, cx| {
        let focus = app.primary_card().and_then(|c| c.focus.clone()).ok_or("no body to focus")?;
        window.focus(&focus, cx);
        Ok::<_, String>(())
    })
    .map_err(gone)??;
    pause(cx, 120).await;
    Ok(())
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext) -> Step<()> {
    let mut painted = false;
    for _ in 0..100 {
        painted = this
            .update_in(cx, |app, _, _| app.primary_card().and_then(|c| c.body.clone()).is_some_and(|b| b.borrow().to_window(0., 0.).is_some()))
            .map_err(gone)?;
        if painted {
            break;
        }
        pause(cx, 100).await;
    }
    if !painted {
        return Err("no body was shown".into());
    }

    focus_body(this, cx).await?;
    keys(cx, if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" }).await?;
    let all = this
        .update_in(cx, |app, _, _| app.primary_card().and_then(|c| c.body.clone()).and_then(|b| b.borrow().doc.selection_string()))
        .map_err(gone)?;
    let Some(all) = all.filter(|s| !s.trim().is_empty()) else { return Err("⌘A selected nothing".into()) };
    println!("[reader-keys-e2e] select all: ok ({} characters)", all.chars().count());

    // A word in view: a few pixels into the first line of text the select-all covers (a line
    // box, not a table or picture selected whole).
    let at = this
        .update_in(cx, |app, window, _| {
            let body = app.primary_card().and_then(|c| c.body.clone())?;
            let body = body.borrow();
            let bottom = f32::from(window.viewport_size().height) - 24.;
            body.doc.selection_rects().into_iter().filter(|r| r.width() > 40. && r.height() > 8. && r.height() < 40.).find_map(|line| {
                let (x, y) = (line.x0 + 6., (line.y0 + line.y1) / 2.);
                let at = body.to_window(x, y)?;
                (body.doc.text_at(x, y) && f32::from(at.y) > 0. && f32::from(at.y) < bottom).then_some(at)
            })
        })
        .map_err(gone)?
        .ok_or("no text near the top of the body")?;
    double_click(cx, at).await?;
    let selected = this.update_in(cx, |app, window, _| app.text_selection(None, window).map(|s| s.0)).map_err(gone)?;
    let Some(selected) = selected.filter(|s| !s.trim().is_empty()) else {
        let state = this
            .update_in(cx, |app, window, _| {
                let card = app.primary_card();
                let focused = card.and_then(|c| c.focus.as_ref()).is_some_and(|f| f.is_focused(window));
                let selection = card.and_then(|c| c.body.clone()).and_then(|b| b.borrow().doc.selection_string());
                (focused, selection)
            })
            .map_err(gone)?;
        return Err(format!("a double click selected nothing in view (body focused {}, the body's selection {:?})", state.0, state.1));
    };
    println!("[reader-keys-e2e] double click: ok ({selected:?})");

    keys(cx, "shift-f10").await?;
    expect("shift-f10", this.update_in(cx, |app, window, _| menu(app, window)).map_err(gone)?, Some((0, true, true)))?;
    keys(cx, "down").await?;
    expect("down", this.update_in(cx, |app, window, _| menu(app, window)).map_err(gone)?, Some((1, true, true)))?;
    keys(cx, "escape").await?;
    expect("escape", this.update_in(cx, |app, window, _| menu(app, window)).map_err(gone)?, None)?;

    focus_body(this, cx).await?;
    key(cx, context_menu_key()).await?;
    expect("context menu key", this.update_in(cx, |app, window, _| menu(app, window)).map_err(gone)?, Some((0, true, true)))?;
    keys(cx, "escape").await?;

    // A right click inside the selection's last line: the menu, no ring. (Escape gave the
    // focus back to the reader, as closeAndFocus does, so the body is read directly.)
    let at = this
        .update_in(cx, |app, _, _| {
            let body = app.primary_card().and_then(|c| c.body.clone())?;
            let body = body.borrow();
            let s = body.doc.text_action_selection(None)?;
            body.to_window(s.x + 2., (s.top + s.bottom) / 2.)
        })
        .map_err(gone)?
        .ok_or("the selection went")?;
    right_click(cx, at).await?;
    expect("right click", this.update_in(cx, |app, window, _| menu(app, window)).map_err(gone)?, Some((0, false, true)))?;
    keys(cx, "escape").await?;

    // `t` in the body: the selection's panel; the mail itself is not translated.
    focus_body(this, cx).await?;
    keys(cx, "t").await?;
    let panel = this
        .update_in(cx, |app, _, _| {
            let panel = app.reader.translation.panel.as_ref().map(|p| (p.shown().0 == PanelKind::Translate, p.shown().1.to_owned()));
            (panel, app.translation_target().is_some())
        })
        .map_err(gone)?;
    match panel {
        (Some((true, text)), false) if text == selected => println!("[reader-keys-e2e] t in the body: ok"),
        other => return Err(format!("t in the body: the panel is {:?}, the mail translated: {}", other.0.map(|p| p.0), other.1)),
    }
    let mut answered = false;
    for _ in 0..50 {
        answered = this.update_in(cx, |app, _, _| app.reader.translation.panel.as_ref().is_some_and(|p| !p.shown().2.is_empty())).map_err(gone)?;
        if answered {
            break;
        }
        pause(cx, 100).await;
    }
    if !answered {
        return Err("the selection's panel got no translation".into());
    }
    println!("[reader-keys-e2e] the panel's translation: ok");
    Ok(())
}

impl WaftApp {
    pub(super) fn reader_keys_e2e(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.mailbox.core.is_some() {
            println!("[reader-keys-e2e] FAIL: sample mode only (no --data-dir)");
            std::process::exit(1);
        }
        cx.spawn_in(window, async move |this, cx| match run(&this, cx).await {
            Ok(()) => {
                println!("[reader-keys-e2e] PASS");
                std::process::exit(0);
            }
            Err(e) => {
                println!("[reader-keys-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}
