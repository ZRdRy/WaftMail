//! Clicking as a person does, for the end-to-end runs. An element given `probe("name")` records
//! where it was drawn, but only once a run has called `start` (otherwise `probe` is `None` and
//! costs nothing). `click("name")` then moves the pointer to the middle of it and presses and
//! releases the button there, through the window's own event dispatch: its hit test, as for a
//! real click, decides what is under the pointer, so a covered or missing button is not
//! pressed. A click waits for its target to stop moving first (a strip or panel that is still
//! opening would move away from the pointer, as it would from a person's). `key` sends a
//! keystroke the same way (the focused element and the key bindings decide what it does);
//! `key_down` only its key-down, as a key reaches the window while an input method composes.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{canvas, prelude::*, AnyElement, AsyncWindowContext, Bounds, Modifiers, MouseButton, Pixels, PlatformInput, SharedString};

static ON: AtomicBool = AtomicBool::new(false);

thread_local! {
    static DRAWN: RefCell<HashMap<SharedString, Bounds<Pixels>>> = RefCell::new(HashMap::new());
}

/// Elements given `probe` record where they are drawn from now on.
pub(crate) fn start() {
    ON.store(true, Ordering::SeqCst);
}

/// A child for an element to be clicked by name: it covers the element and records its bounds
/// each time the window is drawn.
pub(crate) fn probe(name: impl Into<SharedString>) -> Option<AnyElement> {
    if !ON.load(Ordering::Relaxed) {
        return None;
    }
    let name = name.into();
    Some(
        canvas(move |bounds, _, _| DRAWN.with(|d| d.borrow_mut().insert(name.clone(), bounds)), |_, _, _, _| {})
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element(),
    )
}

/// Where `name` is drawn now: what was recorded is forgotten and the window drawn again.
/// When no frame comes (the system stops asking a window hidden behind others for frames),
/// the window draws one itself; clicks are hit-tested against it as against any frame.
pub(crate) async fn bounds(cx: &mut AsyncWindowContext, name: &str, seconds: u64) -> Result<Bounds<Pixels>, String> {
    DRAWN.with(|d| d.borrow_mut().remove(name));
    cx.update(|window, _| window.refresh()).map_err(|_| "the window closed".to_owned())?;
    let started = Instant::now();
    loop {
        if let Some(bounds) = DRAWN.with(|d| d.borrow().get(name).copied()) {
            return Ok(bounds);
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("{name} is not drawn"));
        }
        cx.background_executor().timer(Duration::from_millis(30)).await;
        let unprompted = started.elapsed() > Duration::from_millis(300);
        cx.update(|window, cx| {
            window.refresh();
            if unprompted {
                window.draw(cx).clear(cx);
            }
        })
        .map_err(|_| "the window closed".to_owned())?;
    }
}

/// Where `name` was last drawn, in any window.
pub(crate) fn last(name: &str) -> Option<Bounds<Pixels>> {
    DRAWN.with(|d| d.borrow().get(name).copied())
}

/// Where `name` is drawn once it stays put: the same in frames drawn 50 ms apart.
async fn settled_bounds(cx: &mut AsyncWindowContext, name: &str, seconds: u64) -> Result<Bounds<Pixels>, String> {
    let started = Instant::now();
    let mut last = bounds(cx, name, seconds).await?;
    loop {
        cx.background_executor().timer(Duration::from_millis(50)).await;
        let now = bounds(cx, name, seconds).await?;
        if now == last {
            return Ok(now);
        }
        if started.elapsed() > Duration::from_secs(seconds) {
            return Err(format!("{name} kept moving"));
        }
        last = now;
    }
}

/// A click in the middle of `name` once it stays put: the pointer moves there, a frame is
/// drawn (hover styles and hit test), and if `name` is still where it was the button goes
/// down and up.
pub(crate) async fn click(cx: &mut AsyncWindowContext, name: &str) -> Result<(), String> {
    let closed = |_| "the window closed".to_owned();
    let modifiers = Modifiers::default();
    let started = Instant::now();
    let at = loop {
        let target = settled_bounds(cx, name, 10).await?;
        let at = target.center();
        cx.update(|window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx)
        })
        .map_err(closed)?;
        cx.background_executor().timer(Duration::from_millis(60)).await;
        if bounds(cx, name, 10).await? == target {
            break at;
        }
        if started.elapsed() > Duration::from_secs(10) {
            return Err(format!("{name} moved as the pointer reached it"));
        }
    };
    cx.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(gpui::MouseDownEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1, first_mouse: false }),
            cx,
        );
        window.dispatch_event(PlatformInput::MouseUp(gpui::MouseUpEvent { button: MouseButton::Left, position: at, modifiers, click_count: 1 }), cx);
    })
    .map_err(closed)?;
    println!("[probe] clicked {name} at {:.0},{:.0}", f32::from(at.x), f32::from(at.y));
    Ok(())
}

/// A keystroke (`cmd-k`, `escape`, `t`) as the keyboard sends it, to what the window shows
/// now (it is drawn first: the focus and key bindings are read from the last frame, and a
/// hidden window may not have been asked for one since).
pub(crate) async fn key(cx: &mut AsyncWindowContext, keys: &'static str) -> Result<(), String> {
    for stroke in keys.split(' ') {
        let keystroke = gpui::Keystroke::parse(stroke).map_err(|e| format!("{stroke}: {e}"))?;
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_keystroke(keystroke, cx)
        })
        .map_err(|_| "the window closed".to_owned())?;
        cx.background_executor().timer(Duration::from_millis(40)).await;
    }
    Ok(())
}

/// A key as the window gets it while an input method is composing: the key-down event alone.
/// On macOS the input method sees the key first (gpui_platform_macos's `handle_key_event`); a
/// key it doesn't take reaches the window as just the key-down, without the text `key` also
/// types into the focused field (Return's line break, which would replace the composition).
pub(crate) async fn key_down(cx: &mut AsyncWindowContext, stroke: &'static str) -> Result<(), String> {
    let keystroke = gpui::Keystroke::parse(stroke).map_err(|e| format!("{stroke}: {e}"))?;
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.dispatch_event(PlatformInput::KeyDown(gpui::KeyDownEvent { keystroke, is_held: false, prefer_character_input: false }), cx)
    })
    .map_err(|_| "the window closed".to_owned())?;
    cx.background_executor().timer(Duration::from_millis(40)).await;
    Ok(())
}
