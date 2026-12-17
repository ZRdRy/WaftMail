//! The welcome scene the first time Waft opens (`src/lib/launchIntro/index.ts`): a letter carried
//! in on a breeze over the whole window, the 开始使用 button once it has arrived, then the sky
//! blown aside to uncover the mailbox. The scene is drawn by `waftmail-launch-intro` into a
//! bitmap each frame: with Core Graphics on macOS, call for call as WebKit's canvas draws
//! `drawIntro`; with tiny-skia on Windows and Linux, as their WebViews' canvas (Skia) does.
//!
//! The idle animation pauses during a stall. A click or a key before the button has come
//! plays it at 3.4 times real time, even when frames are slow. The scene leans
//! toward the pointer and the wind quickens while the button is hovered; Enter or Space presses
//! the button; with reduced motion the settled scene shows and fades. The mailbox behind takes
//! no keys while it shows. Pressing the button ends the welcome at once (`finishIntro`: the
//! window asks for a mailbox under the clearing sky), and the scene goes when the sky is clear.

use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::{FutureExt, LocalBoxFuture};
use gpui::{
    div, img, linear_color_stop, linear_gradient, prelude::*, px, AnyElement, ChannelOrder, Context, FontWeight, KeyDownEvent,
    MouseButton, MouseMoveEvent, ObjectFit, RenderImage, Rgba, SharedPixels, Window,
};
use waftmail_launch_intro as scene;

use super::tour::Phase;
use super::WaftApp;
use crate::motion::{CubicBezier, EASE_APPLE};
use crate::theme::{shadows, Shadow};

/// Someone who clicks or types before the scene has finished arriving wants it sooner.
const HURRY_RATE: f32 = 3.4;
const REDUCED_FADE: f32 = 0.28;
/// The button's transitions (`.waftmail-intro-enter`).
const BUTTON_IN: Duration = Duration::from_millis(520);
const BUTTON_HOVER: Duration = Duration::from_millis(220);
const BUTTON_FADE_OUT: Duration = Duration::from_millis(240);
const BUTTON_CARRIED: Duration = Duration::from_millis(320);
const EASE_IN: CubicBezier = CubicBezier(0.42, 0., 1., 1.);
const CARRIED: CubicBezier = CubicBezier(0.5, 0., 0.9, 0.4);

/// Changes that invalidate an in-flight scene, unlike the moving pointer and wind.
#[derive(Clone, Copy, PartialEq)]
struct FrameTarget {
    size: (f32, f32),
    dpr: f32,
    dark: bool,
    lang: crate::i18n::Lang,
    exit_at: f32,
}

type PendingBitmap = LocalBoxFuture<'static, (scene::Renderer, scene::Bitmap)>;

/// The scene while it shows.
pub struct IntroState {
    renderer: scene::Renderer,
    pending: Option<(FrameTarget, PendingBitmap)>,
    image: Option<Arc<RenderImage>>,
    time: f32,
    hurried: bool,
    exit_at: f32,
    last: Instant,
    pointer: (f32, f32),
    target: (f32, f32),
    hovering: bool,
    /// When the button was last hovered or left.
    hover_since: Option<(bool, Instant)>,
    quicken: f32,
    drift: f32,
    shown_at: Option<Instant>,
    entered_at: Option<Instant>,
    reduced: bool,
    /// `--demo first-run-seek:<at>[:<exitAt>]`: the scene held on one frame (`seek`).
    frozen: bool,
}

impl IntroState {
    fn new(reduced: bool) -> Self {
        IntroState {
            renderer: scene::Renderer::new(),
            pending: None,
            image: None,
            time: 0.,
            hurried: false,
            exit_at: f32::INFINITY,
            last: Instant::now(),
            pointer: (0., 0.),
            target: (0., 0.),
            hovering: false,
            hover_since: None,
            quicken: 0.,
            drift: 0.,
            shown_at: None,
            entered_at: None,
            reduced,
            frozen: false,
        }
    }

    pub(in crate::app) fn button_shown(&self) -> bool {
        self.shown_at.is_some()
    }

    /// A click or a key came before the button: the scene plays faster.
    pub(in crate::app) fn hurried(&self) -> bool {
        self.hurried
    }

    /// The still scene of reduced motion (its button at once, a fade at the end).
    pub(in crate::app) fn reduced(&self) -> bool {
        self.reduced
    }

    /// The button was pressed.
    pub(in crate::app) fn entered(&self) -> bool {
        self.entered_at.is_some()
    }

    fn hurry(&mut self, now: Instant) {
        if !self.button_shown() && !self.hurried && !self.frozen && !self.reduced {
            self.hurried = true;
            self.last = now;
        }
    }

    /// Poll once per animation frame. The single worker owns the cached renderer until it
    /// finishes. While busy, keep the last image and let the button and its clock advance.
    fn draw_ahead(&mut self, target: FrameTarget, start: impl FnOnce(scene::Renderer) -> PendingBitmap) -> Option<scene::Bitmap> {
        let ready = if let Some((previous, task)) = self.pending.as_mut() {
            let (renderer, bitmap) = task.as_mut().now_or_never()?;
            self.renderer = renderer;
            (*previous == target).then_some(bitmap)
        } else {
            None
        };
        self.pending = Some((target, start(std::mem::take(&mut self.renderer))));
        ready
    }

    /// The clock and the eased pointer and wind, by the time since the last frame (`step`).
    fn advance(&mut self, now: Instant) {
        if self.frozen {
            return;
        }
        let elapsed = now.saturating_duration_since(self.last).as_secs_f32();
        self.last = now;
        // Keep the idle scene and pointer smoothing bounded across stalls. Once the user
        // acts, a slow renderer must not stretch the wait for the button or the exit.
        let dt = elapsed.min(0.05);
        if let Some(entered) = self.entered_at {
            self.time = self.exit_at + now.saturating_duration_since(entered).as_secs_f32();
        } else if self.hurried && !self.button_shown() {
            self.time = (self.time + elapsed * HURRY_RATE).min(scene::BUTTON_AT);
        } else {
            self.time += dt;
        }
        let follow = 1. - (-dt * 4.5).exp();
        self.pointer.0 += (self.target.0 - self.pointer.0) * follow;
        self.pointer.1 += (self.target.1 - self.pointer.1) * follow;
        let hovered = if self.hovering && self.entered_at.is_none() { 1. } else { 0. };
        self.quicken += (hovered - self.quicken) * (1. - (-dt * 3.5).exp());
        self.drift += dt * self.quicken * 1.5;
        if (self.reduced || self.time >= scene::BUTTON_AT) && self.shown_at.is_none() {
            self.shown_at = Some(now);
        }
    }

    /// The scene is over: the sky has cleared (or faded).
    fn finished(&self) -> bool {
        self.time >= self.exit_at + if self.reduced { REDUCED_FADE } else { scene::EXIT_DURATION }
    }
}

fn eased(curve: CubicBezier, since: Instant, over: Duration, now: Instant) -> f32 {
    curve.at((now.saturating_duration_since(since).as_secs_f32() / over.as_secs_f32()).clamp(0., 1.))
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Rgba {
    Rgba { r: r as f32 / 255., g: g as f32 / 255., b: b as f32 / 255., a }
}

impl WaftApp {
    /// The first run's part of each frame: the welcome scene while its phase lasts, then the
    /// tour's (app/tour.rs).
    pub(super) fn sync_first_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tour.phase == Phase::Intro && self.intro.is_none() {
            self.intro = Some(IntroState::new(crate::motion::reduced_motion()));
        }
        self.sync_tour(window, cx);
    }

    /// The welcome scene or the tour over the window.
    pub(super) fn render_first_run(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        match self.render_intro(window, cx) {
            Some(intro) => Some(intro),
            None => self.render_tour(window, cx),
        }
    }

    /// The keys of whichever covers the window: true when it took the key.
    pub(super) fn first_run_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.intro.is_some() {
            return self.intro_key(e, cx);
        }
        self.tour_key(e, window, cx)
    }

    /// The window's key context while the scene or the tour covers it: none of the mailbox's.
    pub(super) fn first_run_key_context(&self) -> Option<&'static str> {
        (self.intro.is_some() || self.tour.showing()).then_some("Onboarding")
    }

    /// `onKey`: Enter and Space press the button (or hurry the scene before it), Tab keeps to
    /// the button, anything else hurries; nothing reaches the mailbox but ⌘Q.
    fn intro_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let m = &e.keystroke.modifiers;
        if m.platform || m.control || m.alt {
            return !(m.platform && e.keystroke.key == "q");
        }
        let Some(intro) = self.intro.as_mut() else { return false };
        match e.keystroke.key.as_str() {
            "tab" => {}
            "enter" | "space" => {
                if e.is_held {
                    return true;
                }
                if intro.button_shown() {
                    self.enter_intro(cx);
                } else {
                    intro.hurry(Instant::now());
                }
            }
            _ => intro.hurry(Instant::now()),
        }
        true
    }

    /// The button pressed (`enter`): the sky starts to clear and the welcome is over.
    fn enter_intro(&mut self, cx: &mut Context<Self>) {
        let Some(intro) = self.intro.as_mut() else { return };
        if intro.frozen || intro.entered_at.is_some() || !intro.button_shown() {
            return;
        }
        intro.entered_at = Some(Instant::now());
        intro.exit_at = intro.time;
        self.finish_intro(cx);
    }

    fn render_intro(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let now = Instant::now();
        let lang = self.lang;
        let dark = self.theme().dark;
        let intro = self.intro.as_mut()?;
        intro.advance(now);
        if intro.finished() {
            if let Some(image) = self.intro.take().and_then(|i| i.image) {
                let _ = window.drop_image(image);
            }
            return None;
        }
        let size = window.viewport_size();
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let tagline = lang.t("让邮件轻一点");
        let frame = if intro.reduced {
            scene::Frame {
                width,
                height,
                dpr: window.scale_factor().min(2.),
                time: scene::SETTLED_AT,
                exit_at: f32::INFINITY,
                drift: 0.,
                pointer_x: 0.,
                pointer_y: 0.,
                tagline: &tagline,
                dark,
            }
        } else {
            scene::Frame {
                width,
                height,
                dpr: window.scale_factor().min(2.),
                time: intro.time,
                exit_at: intro.exit_at,
                drift: intro.drift,
                pointer_x: intro.pointer.0,
                pointer_y: intro.pointer.1,
                tagline: &tagline,
                dark,
            }
        };
        if intro.image.is_none() {
            super::list_perf::phase("welcome bitmap requested");
        }
        // On Windows a full-window software paint can stall input during the hurried scene.
        // The first frame is still synchronous. Only the pixels are produced off the UI thread.
        let bitmap = if cfg!(target_os = "windows") && intro.hurried && intro.image.is_some() && !intro.reduced && !intro.frozen {
            let scene::Frame { dpr, time, exit_at, drift, pointer_x, pointer_y, .. } = frame;
            let target = FrameTarget { size: (width, height), dpr, dark, lang, exit_at };
            intro.draw_ahead(target, |mut renderer| {
                cx.background_spawn(async move {
                    let bitmap = renderer.render(&scene::Frame {
                        width, height, dpr, time, exit_at, drift, pointer_x, pointer_y, tagline: &tagline, dark,
                    });
                    (renderer, bitmap)
                })
                .boxed_local()
            })
        } else {
            Some(intro.renderer.render(&frame))
        };
        if let Some(pixels) = bitmap.and_then(|b| SharedPixels::new(b.width, b.height, Arc::new(b.bgra), ChannelOrder::Bgra, true)) {
            if let Some(old) = intro.image.replace(Arc::new(RenderImage::from_shared(pixels))) {
                let _ = window.drop_image(old);
            } else {
                super::list_perf::phase("welcome bitmap ready");
                if std::env::var_os("WAFT_LIST_PERF").is_some() {
                    window.on_next_frame(|_, _| super::list_perf::phase("frame after welcome bitmap"));
                }
            }
        }
        // With reduced motion the settled scene fades out instead of blowing away.
        let host_opacity = if intro.reduced { 1. - ((intro.time - intro.exit_at) / REDUCED_FADE).clamp(0., 1.) } else { 1. };
        if !intro.frozen {
            window.request_animation_frame();
        }

        // The button (`.waftmail-intro-enter`): in from 12px below, lifted 2px while hovered,
        // carried 64px downwind when pressed.
        let layout = scene::layout(width, height);
        let font = (15. * layout.unit).max(13.);
        let latin = !lang.is_cjk();
        let (mut opacity, mut dx, mut dy) = (0., 0., 12.);
        // Its CSS transitions end at once under Reduce Motion (index.css's rule).
        let reduce = crate::motion::reduced_motion();
        if let Some(shown) = intro.shown_at {
            let p = if intro.frozen || reduce { 1. } else { eased(EASE_APPLE, shown, BUTTON_IN, now) };
            opacity = p;
            dy = 12. * (1. - p);
        }
        let hover = match intro.hover_since {
            Some((on, since)) => {
                let p = if reduce { 1. } else { eased(EASE_APPLE, since, BUTTON_HOVER, now) };
                if on { p } else { 1. - p }
            }
            None => 0.,
        };
        if intro.shown_at.is_some() && intro.entered_at.is_none() {
            dy -= 2. * hover;
        }
        if let Some(gone) = intro.entered_at {
            opacity = if reduce { 0. } else { 1. - eased(EASE_IN, gone, BUTTON_FADE_OUT, now) };
            dx = if reduce { 64. } else { 64. * eased(CARRIED, gone, BUTTON_CARRIED, now) };
            dy = 0.;
        }
        let shadow = if hover > 0.5 && intro.entered_at.is_none() {
            [Shadow(0., 18., 40., 0., rgba(0, 18, 100, 0.4), false), Shadow(0., 3., 8., 0., rgba(0, 18, 100, 0.2), false), Shadow(0., 1., 0., 0., rgba(255, 255, 255, 1.), true)]
        } else {
            [Shadow(0., 12., 30., 0., rgba(0, 18, 100, 0.34), false), Shadow(0., 2., 6., 0., rgba(0, 18, 100, 0.18), false), Shadow(0., 1., 0., 0., rgba(255, 255, 255, 1.), true)]
        };
        let ink = scene::palette(dark).button_text.to_f32();
        let ink = Rgba { r: ink[0], g: ink[1], b: ink[2], a: ink[3] };
        let button_h = 3.05 * font;
        let clickable = intro.shown_at.is_some() && intro.entered_at.is_none();
        let image = intro.image.clone();
        let button = div()
            .id("intro-enter")
            .flex()
            .items_center()
            .h(px(button_h))
            .px(px(2.1 * font))
            // `text-indent: 0.1em` before the first character of a CJK label.
            .when(!latin, |d| d.pl(px(2.1 * font + 0.1 * font)))
            .rounded(px(999.))
            .bg(linear_gradient(180., linear_color_stop(rgba(255, 255, 255, 1.), 0.), linear_color_stop(rgba(0xed, 0xf3, 0xff, 1.), 1.)))
            .shadow(shadows(&shadow))
            .text_size(px(font))
            .line_height(px(font))
            .font_weight(FontWeight::SEMIBOLD)
            .letter_spacing(px(if latin { 0.02 * font } else { 0.1 * font }))
            .whitespace_nowrap()
            .text_color(ink)
            .opacity(opacity)
            .child(lang.t("开始使用"))
            .when(clickable, |d| {
                d.on_hover(cx.listener(|app, hovered: &bool, _, cx| {
                    if let Some(intro) = app.intro.as_mut() {
                        intro.hovering = *hovered;
                        intro.hover_since = Some((*hovered, Instant::now()));
                    }
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|app, _, _, cx| app.enter_intro(cx)))
            });
        Some(
            div()
                .id("launch-intro")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .opacity(host_opacity)
                .on_mouse_move(cx.listener(move |app, e: &MouseMoveEvent, _, _| {
                    if let Some(intro) = app.intro.as_mut() {
                        let x = f32::from(e.position.x) / width * 2. - 1.;
                        let y = f32::from(e.position.y) / height * 2. - 1.;
                        intro.target = (x.clamp(-1., 1.), y.clamp(-1., 1.));
                    }
                }))
                .on_hover(cx.listener(|app, hovered: &bool, _, _| {
                    if !*hovered {
                        if let Some(intro) = app.intro.as_mut() {
                            intro.target = (0., 0.);
                        }
                    }
                }))
                .on_mouse_down(MouseButton::Left, cx.listener(|app, _, _, _| {
                    if let Some(intro) = app.intro.as_mut() {
                        intro.hurry(Instant::now());
                    }
                }))
                .children(image.map(|image| img(image).absolute().top_0().left_0().size_full().object_fit(ObjectFit::Fill)))
                // The title-bar strip still moves the window.
                .child(div().absolute().top_0().left_0().right_0().h(px(52.)).on_mouse_down(MouseButton::Left, |e, window, cx| {
                    cx.stop_propagation();
                    super::flow::drag(e, window, cx);
                }))
                .child(
                    div()
                        .absolute()
                        .left(px(dx))
                        .w_full()
                        .top(px(layout.button_y - button_h / 2. + dy))
                        .flex()
                        .justify_center()
                        .child(button),
                )
                .into_any_element(),
        )
    }

    /// `--demo tour…` / `first-run…`:
    /// - `tour` or `tour-<n>`: the tour at step n (1 to 6), drawn at rest;
    /// - `first-run`: the first run from the welcome scene, live;
    /// - `first-run-seek:<at>[:<exitAt>]`: the scene held at `at` seconds (`__waftIntro.seek`);
    /// - `first-run-e2e:<imap>:<smtp>`, `first-run-check`: tests/first_run_e2e.rs (tour/e2e.rs).
    pub(super) fn first_run_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo.starts_with("first-run-e2e") {
            return self.first_run_e2e(demo, window, cx);
        }
        if demo == "first-run-check" {
            return self.first_run_check(window, cx);
        }
        if let Some(step) = demo.strip_prefix("tour") {
            let n = step.trim_start_matches('-').parse::<usize>().unwrap_or(1).clamp(1, super::tour::STEP_COUNT);
            self.run_tour_action(super::tour::TourAction::Replay, window, cx);
            self.tour_demo_step(n - 1);
            return;
        }
        self.tour.phase = Phase::Intro;
        if let Some(seek) = demo.strip_prefix("first-run-seek:") {
            let mut parts = seek.split(':').map(|v| v.parse::<f32>().ok());
            let at = parts.next().flatten().unwrap_or(scene::SETTLED_AT);
            let exit_at = parts.next().flatten().unwrap_or(f32::INFINITY);
            let mut intro = IntroState::new(false);
            intro.frozen = true;
            intro.time = at;
            intro.exit_at = exit_at;
            if exit_at.is_finite() {
                intro.entered_at = Some(Instant::now() - Duration::from_secs(1));
            }
            if at >= scene::BUTTON_AT {
                intro.shown_at = Some(Instant::now() - Duration::from_secs(1));
            }
            self.intro = Some(intro);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The scene `secs` of frames at 60 a second after `from`.
    fn play(intro: &mut IntroState, from: Instant, secs: f32) -> Instant {
        let mut now = from;
        for _ in 0..(secs * 60.).round() as usize {
            now += Duration::from_micros(16_667);
            intro.advance(now);
        }
        now
    }

    #[test]
    fn the_button_comes_at_its_time_and_sooner_when_hurried() {
        let start = Instant::now();
        let mut intro = IntroState::new(false);
        intro.last = start;
        let now = play(&mut intro, start, 2.7);
        assert!(!intro.button_shown(), "at {}", intro.time);
        play(&mut intro, now, 0.15);
        assert!(intro.button_shown(), "at {}", intro.time);

        let mut hurried = IntroState::new(false);
        hurried.last = start;
        hurried.hurry(start);
        assert!(hurried.hurried());
        let now = play(&mut hurried, start, 2.8 / HURRY_RATE + 0.05);
        assert!(hurried.button_shown(), "hurried, at {}", hurried.time);
        // Once the button is there the scene keeps its own pace.
        let before = hurried.time;
        play(&mut hurried, now, 1.);
        assert!((hurried.time - before - 1.).abs() < 0.01, "{} after {before}", hurried.time);
    }

    #[test]
    fn a_busy_welcome_paint_cannot_queue_frames_or_delay_the_hurried_button() {
        let mut intro = IntroState::new(false);
        let pressed = intro.last;
        intro.hurry(pressed);
        let target = FrameTarget {
            size: (800., 600.), dpr: 1., dark: false, lang: crate::i18n::Lang::En, exit_at: intro.exit_at,
        };
        let (release, wait) = futures::channel::oneshot::channel::<()>();
        assert!(intro.draw_ahead(target, |renderer| async move {
            wait.await.unwrap();
            (renderer, scene::Bitmap::default())
        }.boxed_local()).is_none());
        intro.advance(pressed + Duration::from_millis(900));
        assert!(intro.draw_ahead(target, |_| panic!("a second paint was queued")).is_none());
        assert!(intro.button_shown());
        release.send(()).unwrap();
        let changed = FrameTarget { dark: true, ..target };
        let paint = |renderer| futures::future::ready((renderer, scene::Bitmap::default())).boxed_local();
        assert!(intro.draw_ahead(changed, paint).is_none(), "the old theme must not replace the current image");
        assert!(intro.draw_ahead(changed, paint).is_some());
    }

    #[test]
    fn slow_frames_do_not_delay_the_hurried_button_or_restart_it_on_another_key() {
        let mut intro = IntroState::new(false);
        let pressed = intro.last + Duration::from_secs(2);
        intro.hurry(pressed);
        intro.advance(pressed + Duration::from_millis(400));
        assert!(!intro.button_shown());
        intro.hurry(pressed + Duration::from_millis(750));
        intro.advance(pressed + Duration::from_millis(800));
        assert!(!intro.button_shown());
        intro.advance(pressed + Duration::from_millis(1200));
        assert!(intro.button_shown());
        assert_eq!(intro.time, scene::BUTTON_AT);
    }

    #[test]
    fn slow_frames_do_not_hold_the_mailbox_behind_the_exit() {
        for reduced in [false, true] {
            let mut intro = IntroState::new(reduced);
            intro.time = scene::BUTTON_AT;
            intro.advance(intro.last);
            assert!(intro.button_shown());
            let pressed = intro.last + Duration::from_secs(2);
            intro.entered_at = Some(pressed);
            intro.exit_at = intro.time;
            intro.advance(pressed);
            assert!(!intro.finished());
            let duration = if reduced { REDUCED_FADE } else { scene::EXIT_DURATION };
            intro.advance(pressed + Duration::from_secs_f32(duration + 0.01));
            assert!(intro.finished());
        }
    }

    #[test]
    fn a_stalled_frame_pauses_the_scene() {
        let start = Instant::now();
        let mut intro = IntroState::new(false);
        intro.last = start;
        intro.advance(start + Duration::from_secs(2));
        assert!((intro.time - 0.05).abs() < 1e-4, "{}", intro.time);
    }

    #[test]
    fn the_scene_ends_when_the_sky_has_cleared() {
        let mut intro = IntroState::new(false);
        intro.time = 4.;
        intro.exit_at = 4.;
        assert!(!intro.finished());
        intro.time = 4. + scene::EXIT_DURATION;
        assert!(intro.finished());
        let mut reduced = IntroState::new(true);
        reduced.last = Instant::now();
        reduced.advance(reduced.last + Duration::from_millis(16));
        assert!(reduced.button_shown(), "with reduced motion the button is there at once");
        reduced.exit_at = reduced.time;
        reduced.time += REDUCED_FADE;
        assert!(reduced.finished());
    }
}
