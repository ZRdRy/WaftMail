//! Clicking as a person does, for the end-to-end runs. An element given `probe("name")` records
//! where it was drawn, but only once a run has called `start` (otherwise `probe` is `None` and
//! costs nothing). `click("name")` then moves the pointer to the middle of it and presses and
//! releases the button there, through the window's own event dispatch: its hit test, as for a
//! real click, decides what is under the pointer, so a covered or missing button is not
//! pressed. `key` sends a keystroke the same way (the focused element and the key bindings
//! decide what it does).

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
        cx.update(|window, _| window.refresh()).map_err(|_| "the window closed".to_owned())?;
    }
}

/// A click in the middle of `name`: the pointer moves there, a frame is drawn (hover styles
/// and hit test), then the button goes down and up.
pub(crate) async fn click(cx: &mut AsyncWindowContext, name: &str) -> Result<(), String> {
    let at = bounds(cx, name, 10).await?.center();
    let closed = |_| "the window closed".to_owned();
    let modifiers = Modifiers::default();
    cx.update(|window, cx| {
        window.dispatch_event(PlatformInput::MouseMove(gpui::MouseMoveEvent { position: at, pressed_button: None, modifiers }), cx)
    })
    .map_err(closed)?;
    cx.background_executor().timer(Duration::from_millis(60)).await;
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

/// A keystroke (`cmd-k`, `escape`, `t`) as the keyboard sends it.
pub(crate) async fn key(cx: &mut AsyncWindowContext, keys: &'static str) -> Result<(), String> {
    for stroke in keys.split(' ') {
        let keystroke = gpui::Keystroke::parse(stroke).map_err(|e| format!("{stroke}: {e}"))?;
        cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx)).map_err(|_| "the window closed".to_owned())?;
        cx.background_executor().timer(Duration::from_millis(40)).await;
    }
    Ok(())
}
