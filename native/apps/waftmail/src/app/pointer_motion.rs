//! Transitions that follow the pointer, as WebKit runs the React app's CSS transitions:
//! - [`Pointer`]: an element's `:hover` and `:active` as WebKit keeps them;
//! - [`PressPill`]: the toolbar's search pill (`PressButton` with `.press-scale` in index.css):
//!   its label's colour eases between ink-2 and ink over 120 ms (`color 120ms ease`) as the
//!   pointer comes and goes (the ghost variant's `hover:text-ink`), and while it is held it
//!   shrinks to 97% about its centre (`:active` `scale(0.97)`, `transform 150ms
//!   cubic-bezier(0.22, 1, 0.36, 1)`). Its background stays: `.waftmail-liquid-pill`'s
//!   background is outside Tailwind's cascade layers, so it beats
//!   `hover:bg-[var(--waftmail-liquid-hover)]` (WebKit's frame trace shows it unchanged);
//! - the `--demo motion-settings-nav` and `--demo motion-search-pill` frame traces, which time
//!   these and the settings sidebar's label fade (app/settings/nav_pill.rs) against WebKit.
//!
//! Each is a CSS transition (`crate::motion::Transition`): set off at the frame after the
//! change, as WebKit starts one at the next style update, and turned back before it has
//! finished, it returns from where it is in the share of the time it had covered.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{point, px, AsyncWindowContext, Bounds, Context, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Pixels, Point, Window};

use super::WaftApp;
use crate::motion::{Transition, Tween, EASE_APPLE, EASE_CSS};

/// An element's `:hover` and `:active` as WebKit keeps them, from GPUI's pointer events.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pointer {
    pub hovered: bool,
    pub pressed: bool,
}

impl Pointer {
    /// GPUI's hover listener. It reports the pointer gone whenever it moves while a button is
    /// held on the element, even over it; WebKit keeps `:hover` then, so during a press only
    /// an arrival counts (the release says where the pointer is).
    pub fn hover(&mut self, on: bool) {
        if on || !self.pressed {
            self.hovered = on;
        }
    }

    /// The left button went down on it: `:active` until it comes up, wherever that is.
    pub fn down(&mut self) {
        self.pressed = true;
        self.hovered = true;
    }

    /// The left button came up, over it (`inside`) or anywhere else.
    pub fn up(&mut self, inside: bool) {
        self.pressed = false;
        self.hovered = inside;
    }
}

/// `.press-scale`'s `color 120ms ease`.
pub(crate) const PILL_INK: Tween = Tween { duration: Duration::from_millis(120), ease: EASE_CSS };
/// `.press-scale`'s `transform 150ms cubic-bezier(0.22, 1, 0.36, 1)`.
pub(crate) const PILL_PRESS: Tween = Tween { duration: Duration::from_millis(150), ease: EASE_APPLE };
/// `.press-scale:active:not(:disabled)`'s `scale(0.97)`.
pub(crate) const PRESSED_SCALE: f32 = 0.97;

/// The search pill's pointer and its two transitions: the label's ink (0 ink-2, 1 ink) and
/// the press (0 at full size, 1 at [`PRESSED_SCALE`]).
pub(crate) struct PressPill {
    pointer: Cell<Pointer>,
    ink: Cell<Transition>,
    press: Cell<Transition>,
    /// Counts the times either set off, to name each run's animation afresh.
    generation: Cell<u32>,
    /// When they last set off.
    since: Cell<Instant>,
    /// Where the pill was last laid out (window coordinates), for the frame trace's pointer.
    pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Default for PressPill {
    fn default() -> Self {
        PressPill {
            pointer: Cell::default(),
            ink: Cell::new(Transition::at_rest(PILL_INK, 0.)),
            press: Cell::new(Transition::at_rest(PILL_PRESS, 0.)),
            generation: Cell::new(0),
            since: Cell::new(Instant::now()),
            bounds: Rc::default(),
        }
    }
}

/// The pill's transitions as they are at one frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PillFrame {
    pub ink: Transition,
    pub press: Transition,
    pub generation: u32,
    /// When this run set off.
    pub since: Instant,
}

impl PillFrame {
    /// The label's ink (0 ink-2, 1 ink) and the pill's scale at `now`.
    pub fn at(&self, now: Instant) -> (f32, f32) {
        let (ink, _) = self.ink.sample(now);
        let (press, _) = self.press.sample(now);
        (ink, 1. - (1. - PRESSED_SCALE) * press)
    }

    /// How long either keeps moving after `now` (None at rest).
    pub fn moving(&self, now: Instant) -> Option<Duration> {
        let left = self.ink.remaining(now).max(self.press.remaining(now));
        (!left.is_zero()).then_some(left)
    }

    /// How long this run moves for, from when it set off: an animation named for the run
    /// counts from its first frame, so a frame drawn again part of the way through must not
    /// shorten it (it would stop short of the end).
    pub fn span(&self) -> Duration {
        self.ink.remaining(self.since).max(self.press.remaining(self.since))
    }
}

impl PressPill {
    /// Changes the pointer; true when that changed it.
    pub fn pointer(&self, change: impl FnOnce(&mut Pointer)) -> bool {
        let before = self.pointer.get();
        let mut pointer = before;
        change(&mut pointer);
        self.pointer.set(pointer);
        pointer != before
    }

    /// Sets the transitions off at `now` towards what the pointer says (the frame after the
    /// change, as WebKit's next style update), and returns them.
    pub fn frame(&self, now: Instant) -> PillFrame {
        let pointer = self.pointer.get();
        let (mut ink, mut press) = (self.ink.get(), self.press.get());
        let targets = (if pointer.hovered { 1. } else { 0. }, if pointer.pressed { 1. } else { 0. });
        if ink.target() != targets.0 || press.target() != targets.1 {
            ink.retarget(targets.0, now);
            press.retarget(targets.1, now);
            self.ink.set(ink);
            self.press.set(press);
            self.generation.set(self.generation.get().wrapping_add(1));
            self.since.set(now);
        }
        PillFrame { ink, press, generation: self.generation.get(), since: self.since.get() }
    }
}

// ------------------------------------------------------------------ the frame traces

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// What the trace's pointer does at one step, as webkit-interact's `--move`, `--down`, `--up`
/// and `--click` do on the WebKit side.
#[derive(Clone, Copy)]
enum Act {
    Move(Point<Pixels>),
    Down(Point<Pixels>),
    Up(Point<Pixels>),
    Click(Point<Pixels>),
}

fn dispatch(window: &mut Window, cx: &mut gpui::App, act: Act) {
    let modifiers = Modifiers::default();
    let down = |position| PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position, modifiers, click_count: 1, first_mouse: false });
    let up = |position| PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position, modifiers, click_count: 1 });
    match act {
        Act::Move(position) => {
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }), cx);
        }
        Act::Down(position) => {
            window.dispatch_event(down(position), cx);
        }
        Act::Up(position) => {
            window.dispatch_event(up(position), cx);
        }
        Act::Click(position) => {
            window.dispatch_event(down(position), cx);
            window.dispatch_event(up(position), cx);
        }
    }
}

fn centre(b: Bounds<Pixels>) -> Point<Pixels> {
    b.center()
}

impl WaftApp {
    /// `--demo motion-settings-nav` / `--demo motion-search-pill`, run with
    /// `WAFT_MOTION_TRACE`: the pointer steps of the WebKit frame traces, each printed as
    /// `[motion] step <name> <ms>`, with the frames after them (`[motion] nav <ms> <r> <r> <r>`,
    /// the first three settings items' label red channel, from settings_nav, or
    /// `[motion] search-pill <ms> <r> <g> <b> <scale>` from layout.rs). 1.5 s in:
    /// - nav: Settings › 通用 open; the pointer onto 账号, off the column, onto 联系人, and a
    ///   click there (通用's label fades out);
    /// - pill: the pointer onto the pill, pressed for 0.6 s and released beside it, again with
    ///   a release straight away, then pressed and released on it (the palette opens).
    ///
    /// The app quits 0.7 s after the last step.
    pub(super) fn pointer_motion_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let nav = demo == "motion-settings-nav";
        if nav {
            self.open_settings(Some("general"), window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            pause(cx, 1500).await;
            // The places the steps use, as laid out now.
            let Ok(places) = this.update(cx, |app, _| {
                if nav {
                    app.settings.nav_pill.window_items()
                } else {
                    app.layout.search_pill.bounds.get().into_iter().collect()
                }
            }) else {
                return;
            };
            let steps: Vec<(&str, Act, u64)> = if nav {
                let (Some(accounts), Some(contacts)) = (places.get(1).copied(), places.get(2).copied()) else {
                    eprintln!("[motion] the settings column isn't laid out");
                    return;
                };
                // Below the items, in the page beside them (WebKit's 328,600).
                let off = point(centre(accounts).x, px(600.));
                vec![
                    ("hover", Act::Move(centre(accounts)), 600),
                    ("away", Act::Move(off), 600),
                    ("hover-next", Act::Move(centre(contacts)), 600),
                    ("click", Act::Click(centre(contacts)), 700),
                ]
            } else {
                let Some(pill) = places.first().copied() else {
                    eprintln!("[motion] the search pill isn't laid out");
                    return;
                };
                // Released 70px right of the pill, on the toolbar (WebKit's 934,25 or 949,25).
                let (on, beside) = (centre(pill), point(pill.right() + px(70.), centre(pill).y));
                vec![
                    ("hover", Act::Move(on), 600),
                    ("down", Act::Down(on), 600),
                    ("up-beside", Act::Up(beside), 600),
                    ("hover", Act::Move(on), 400),
                    ("down", Act::Down(on), 60),
                    ("up-beside", Act::Up(beside), 600),
                    ("hover", Act::Move(on), 400),
                    ("down", Act::Down(on), 600),
                    ("up", Act::Up(on), 700),
                ]
            };
            for (step, act, wait) in steps {
                let _ = cx.update(|window, cx| {
                    println!("[motion] step {step} {:.1}", super::mail::controls::motion_clock());
                    dispatch(window, cx, act);
                });
                pause(cx, wait).await;
            }
            let _ = cx.update(|_, cx| cx.quit());
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_keeps_the_hover_and_the_release_says_where_the_pointer_is() {
        let mut p = Pointer::default();
        p.hover(true);
        p.down();
        // GPUI reports the pointer gone as it moves during the press; CSS keeps `:hover`.
        p.hover(false);
        assert_eq!(p, Pointer { hovered: true, pressed: true });
        p.up(false);
        assert_eq!(p, Pointer { hovered: false, pressed: false });
        p.hover(true);
        p.down();
        p.up(true);
        assert_eq!(p, Pointer { hovered: true, pressed: false });
        p.hover(false);
        assert_eq!(p, Pointer::default());
    }

    // WebKit's frame trace of the pill (scratch recording, light en): the label's red
    // channel 88 → 24 over 120 ms of `ease` (77 17 ms in, 42 51 ms in, rounded to whole
    // channel values); the press 1 → 0.97 over 150 ms of EASE_APPLE, timed from the start
    // the trace fits to (0.986644 17 ms in, 0.978228 34 ms in, 0.973998 50 ms in), and back
    // the same way.
    #[test]
    fn the_pill_moves_as_webkit_runs_press_scale() {
        let pill = PressPill::default();
        let t0 = Instant::now();
        let ms = |n: u64| t0 + Duration::from_millis(n);
        pill.pointer(|p| p.hover(true));
        let frame = pill.frame(t0);
        let red = |ink: f32| 88. + (24. - 88.) * ink;
        let (ink, scale) = frame.at(ms(17));
        assert!((red(ink) - 77.).abs() < 1.5 && scale == 1., "{ink} {scale}");
        assert!((red(frame.at(ms(51)).0) - 42.).abs() < 1.5);
        assert_eq!(frame.at(ms(120)), (1., 1.));
        assert_eq!(frame.moving(ms(120)), None);

        pill.pointer(Pointer::down);
        let t1 = ms(500);
        let frame = pill.frame(t1);
        let at = |n: u64| frame.at(t1 + Duration::from_millis(n)).1;
        assert!((at(17) - 0.986644).abs() < 2e-5, "{}", at(17));
        assert!((at(34) - 0.978228).abs() < 2e-5, "{}", at(34));
        assert!((at(50) - 0.973998).abs() < 2e-5, "{}", at(50));
        assert!((at(150) - PRESSED_SCALE).abs() < 1e-6);

        // Let go 60 ms in: back from where it is, in the share of the time it had covered.
        pill.pointer(|p| p.up(true));
        let t2 = t1 + Duration::from_millis(60);
        let frame = pill.frame(t2);
        let (_, from) = frame.at(t2);
        let covered = (1. - from) / (1. - PRESSED_SCALE);
        let back = frame.moving(t2).expect("moving back");
        assert!((back.as_secs_f32() - 0.150 * covered).abs() < 1e-3, "{back:?} {covered}");
        assert_eq!(frame.at(t2 + back).1, 1.);
    }

    // The search pill's animation counts from its first frame, so a frame drawn again part of
    // the way through (the trace saw one 70 ms into a hover) asks for the whole run, not for
    // what is left of it, or the label stops short of ink until something else draws.
    #[test]
    fn a_frame_drawn_again_part_of_the_way_keeps_the_whole_run() {
        let pill = PressPill::default();
        let t0 = Instant::now();
        pill.pointer(|p| p.hover(true));
        let first = pill.frame(t0);
        assert_eq!(first.span(), PILL_INK.duration);
        let again = pill.frame(t0 + Duration::from_millis(70));
        assert_eq!(again.generation, first.generation);
        assert_eq!(again.span(), PILL_INK.duration);
        pill.pointer(Pointer::down);
        let pressed = pill.frame(t0 + Duration::from_millis(300));
        assert_ne!(pressed.generation, first.generation);
        assert_eq!(pressed.span(), PILL_PRESS.duration);
    }
}
