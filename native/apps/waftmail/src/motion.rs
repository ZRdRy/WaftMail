//! The app's motion presets (`src/lib/motion.ts`) and the curves behind them, for animations
//! drawn frame by frame: CSS cubic-bezier timing functions, and springs as motion (14.14, the
//! React app's `motion/react`) runs them.

use std::time::{Duration, Instant};

/// A CSS `cubic-bezier(x1, y1, x2, y2)` timing function.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubicBezier(pub f32, pub f32, pub f32, pub f32);

/// `EASE_APPLE`.
pub const EASE_APPLE: CubicBezier = CubicBezier(0.22, 1.0, 0.36, 1.0);
/// Tailwind's default `transition-timing-function`, which `transition-all` uses.
pub const EASE_TAILWIND: CubicBezier = CubicBezier(0.4, 0.0, 0.2, 1.0);
/// CSS's `ease` keyword (`.press-scale`'s colour transitions, for one).
pub const EASE_CSS: CubicBezier = CubicBezier(0.25, 0.1, 0.25, 1.0);

impl CubicBezier {
    /// The output progress at input progress `x` (0 to 1), as browsers solve it: the curve's
    /// parameter found by Newton's method, then by bisection if that doesn't converge.
    pub fn at(&self, x: f32) -> f32 {
        let x = x.clamp(0., 1.);
        if x == 0. || x == 1. {
            return x;
        }
        let CubicBezier(x1, y1, x2, y2) = *self;
        let (x1, y1, x2, y2) = (x1 as f64, y1 as f64, x2 as f64, y2 as f64);
        let (cx, cy) = (3. * x1, 3. * y1);
        let (bx, by) = (3. * (x2 - x1) - cx, 3. * (y2 - y1) - cy);
        let (ax, ay) = (1. - cx - bx, 1. - cy - by);
        let curve_x = |t: f64| ((ax * t + bx) * t + cx) * t;
        let slope_x = |t: f64| (3. * ax * t + 2. * bx) * t + cx;
        let target = x as f64;
        let mut t = target;
        let mut solved = false;
        for _ in 0..8 {
            let error = curve_x(t) - target;
            if error.abs() < 1e-7 {
                solved = true;
                break;
            }
            let slope = slope_x(t);
            if slope.abs() < 1e-6 {
                break;
            }
            t -= error / slope;
        }
        if !solved || !(0. ..=1.).contains(&t) {
            let (mut lo, mut hi) = (0., 1.);
            t = target;
            for _ in 0..40 {
                let value = curve_x(t);
                if (value - target).abs() < 1e-7 {
                    break;
                }
                if value < target {
                    lo = t;
                } else {
                    hi = t;
                }
                t = (lo + hi) / 2.;
            }
        }
        (((ay * t + by) * t + cy) * t) as f32
    }
}

/// A timed transition: `duration` along `ease`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    pub duration: Duration,
    pub ease: CubicBezier,
}

/// `TRANSITION_FAST`.
pub const TRANSITION_FAST: Tween = Tween { duration: Duration::from_millis(140), ease: EASE_APPLE };
/// `TRANSITION_BASE`.
pub const TRANSITION_BASE: Tween = Tween { duration: Duration::from_millis(200), ease: EASE_APPLE };

/// A spring's physics (motion's `type: "spring"` options).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

/// `SPRING_SNAPPY`.
pub const SPRING_SNAPPY: SpringConfig = SpringConfig { stiffness: 520., damping: 38., mass: 0.9 };
/// `SPRING_GENTLE`.
pub const SPRING_GENTLE: SpringConfig = SpringConfig { stiffness: 380., damping: 34., mass: 1. };
/// `SPRING_TACTILE` (motion's default mass, 1).
pub const SPRING_TACTILE: SpringConfig = SpringConfig { stiffness: 600., damping: 28., mass: 1. };

/// One value moved by a spring from where it was (and as fast as it was going) to `target`,
/// as motion's spring generator does it. It is at rest once it is within `restDelta` of the
/// target and slower than `restSpeed` per second (0.5 and 2, or 0.005 and 0.01 when it moves
/// by less than 5), and then shows the target exactly.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    config: SpringConfig,
    /// Moves a position, size, rotation or scale (motion's `positionalKeys`): Reduce Motion
    /// puts it at its target at once. An opacity spring is made with `fading`.
    positional: bool,
    start: Instant,
    target: f32,
    /// `target - origin`.
    delta: f32,
    /// Units per second, at `start`.
    velocity: f32,
}

impl Spring {
    /// At rest at `value`.
    pub fn at_rest(config: SpringConfig, value: f32) -> Self {
        Spring { config, positional: true, start: Instant::now(), target: value, delta: 0., velocity: 0. }
    }

    /// A spring of an opacity (or a colour): it still moves with Reduce Motion on.
    pub fn fading(mut self) -> Self {
        self.positional = false;
        self
    }

    /// Where it is heading.
    pub fn target(&self) -> f32 {
        self.target
    }

    /// Sets off towards `target` from where it is at `now`, keeping its speed (as motion does
    /// when an animation is interrupted).
    pub fn retarget(&mut self, target: f32, now: Instant) {
        if target == self.target {
            return;
        }
        let (value, velocity, _) = self.sample(now);
        *self = Spring { config: self.config, positional: self.positional, start: now, target, delta: target - value, velocity };
    }

    /// Its value and target `by` further on, moving as it was: what they are measured from moved.
    pub fn rebase(&mut self, by: f32) {
        self.target += by;
    }

    /// The value, its speed (units per second) and whether it is at rest, at `now`.
    pub fn sample(&self, now: Instant) -> (f32, f32, bool) {
        if (self.delta == 0. && self.velocity == 0.) || (self.positional && reduced_motion()) {
            return (self.target, 0., true);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f64();
        let SpringConfig { stiffness, damping, mass } = self.config;
        let (k, c, m) = (stiffness as f64, damping as f64, mass as f64);
        let ratio = c / (2. * (k * m).sqrt());
        let omega = (k / m).sqrt();
        let decay = ratio * omega;
        let (delta, v0) = (self.delta as f64, -(self.velocity as f64));
        let (offset, speed) = if ratio < 1. {
            let wd = omega * (1. - ratio * ratio).sqrt();
            let a = (v0 + decay * delta) / wd;
            let env = (-decay * t).exp();
            let (sin, cos) = (wd * t).sin_cos();
            let offset = env * (a * sin + delta * cos);
            let speed = env * ((decay * a + delta * wd) * sin + (decay * delta - a * wd) * cos);
            (offset, speed)
        } else if ratio == 1. {
            let env = (-omega * t).exp();
            let cc = v0 + omega * delta;
            (env * (delta + cc * t), env * (omega * cc * t - v0))
        } else {
            let wd = omega * (ratio * ratio - 1.).sqrt();
            let (slow, fast) = (decay - wd, decay + wd);
            let p = (v0 + decay * delta) / wd;
            let (s, f) = ((delta + p) / 2., (delta - p) / 2.);
            (s * (-slow * t).exp() + f * (-fast * t).exp(), slow * s * (-slow * t).exp() + fast * f * (-fast * t).exp())
        };
        let granular = self.delta.abs() < 5.;
        let (rest_speed, rest_delta) = if granular { (0.01, 0.005) } else { (2., 0.5) };
        let done = speed.abs() <= rest_speed && offset.abs() <= rest_delta;
        if done {
            (self.target, 0., true)
        } else {
            (self.target - offset as f32, speed as f32, false)
        }
    }

    /// How long after it set off it comes to rest (at most 2 s); zero at rest.
    ///
    /// The duration for a `with_animation` that draws it: the same on every render, so the
    /// animation runs to the end. GPUI counts an animation's time from its first render, which
    /// is never before the spring set off, so this covers the whole motion. (A duration taken
    /// as the time left at each render shrinks while the animation's clock runs, and so ends it
    /// about halfway, leaving the window without frames for the rest.)
    pub fn span(&self) -> Duration {
        (0..=2000u64)
            .map(Duration::from_millis)
            .find(|d| self.sample(self.start + *d).2)
            .unwrap_or(Duration::from_secs(2))
    }
}

/// ModalDialog's panel scale (`initial={{ scale: 0.96 }}` → 1 on `SPRING_GENTLE`) at `now`
/// for a dialog opened at `opened`, and whether it still moves; drawn with `gpui::scaled`
/// about the panel's centre. Positional: Reduce Motion puts it at 1 at once.
pub fn modal_scale(opened: Instant, now: Instant) -> (f32, bool) {
    let mut scale = Spring::at_rest(SPRING_GENTLE, 0.96);
    scale.retarget(1., opened);
    let (s, _, done) = scale.sample(now);
    (s, !done)
}

/// A CSS transition of one value between 0 and 1, as WebKit runs `transition` when the value
/// changes: along `tween`, and when it changes back before it has finished, from where it is
/// for the share of the duration it had covered (the spec's reversing shortening factor).
#[derive(Clone, Copy, Debug)]
pub struct Transition {
    tween: Tween,
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    distinct_endpoints: bool,
}

impl Transition {
    pub fn at_rest(tween: Tween, value: f32) -> Self {
        Transition { tween, from: value, to: value, start: Instant::now(), duration: Duration::ZERO, distinct_endpoints: false }
    }

    /// For a size that should equal an endpoint only at the start or finish.
    pub fn with_distinct_endpoints(mut self) -> Self {
        self.distinct_endpoints = true;
        self
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// Sets off towards `to` at `now` from where it is.
    pub fn retarget(&mut self, to: f32, now: Instant) {
        if to == self.to {
            return;
        }
        let (value, _) = self.sample(now);
        // The value runs from 0 to 1, so the distance left is the share of the duration.
        self.duration = self.tween.duration.mul_f32((to - value).abs().clamp(0., 1.));
        // `@media (prefers-reduced-motion: reduce) { transition-duration: .01ms }` (index.css).
        if reduced_motion() {
            self.duration = Duration::ZERO;
        }
        self.from = value;
        self.to = to;
        self.start = now;
    }

    /// Sets off towards `to` at `now` from where it is, for the tween's whole duration, as
    /// motion's `animate` runs a tween (an exit that starts halfway through an entry takes the
    /// full duration back, unlike a CSS transition).
    pub fn animate(&mut self, to: f32, now: Instant) {
        if to == self.to {
            return;
        }
        let (value, _) = self.sample(now);
        self.duration = self.tween.duration;
        self.from = value;
        self.to = to;
        self.start = now;
    }

    /// How long it moves from where it set off: the duration for a `with_animation` that draws
    /// it (see [`Spring::span`]; not `remaining`, which shrinks at each render).
    pub fn span(&self) -> Duration {
        self.duration
    }

    /// When it set off (or was put at rest).
    pub fn started(&self) -> Instant {
        self.start
    }

    /// How long it keeps moving after `now`.
    pub fn remaining(&self, now: Instant) -> Duration {
        (self.start + self.duration).saturating_duration_since(now)
    }

    /// The value at `now`, and whether it has arrived.
    pub fn sample(&self, now: Instant) -> (f32, bool) {
        let elapsed = now.saturating_duration_since(self.start);
        if elapsed >= self.duration || self.from == self.to {
            return (self.to, true);
        }
        let progress = self.tween.ease.at(elapsed.as_secs_f32() / self.duration.as_secs_f32());
        let value = self.from + (self.to - self.from) * progress;
        // Near the flat ends of the curve, f32 can round a moving frame to
        // the exact initial or final size. Use the nearest interior float if
        // one exists. Adjacent values have no representable size in between.
        if self.distinct_endpoints && !elapsed.is_zero() && (value == self.from || value == self.to) {
            let low = self.from.min(self.to).next_up();
            let high = self.from.max(self.to).next_down();
            if low <= high {
                return (value.clamp(low, high), false);
            }
        }
        (value, false)
    }
}

/// `a` moved `p` of the way to `b` as a CSS transition moves a colour: in sRGB with
/// premultiplied alpha.
pub fn mix_colors(a: gpui::Rgba, b: gpui::Rgba, p: f32) -> gpui::Rgba {
    let alpha = a.a + (b.a - a.a) * p;
    let channel = |x: f32, y: f32| if alpha > 0. { (x * a.a + (y * b.a - x * a.a) * p) / alpha } else { y };
    gpui::Rgba { r: channel(a.r, b.r), g: channel(a.g, b.g), b: channel(a.b, b.b), a: alpha }
}

// ------------------------------------------------------------------------- Reduce Motion

/// 0 before it is first read, then 1 (off) or 2 (on).
static REDUCE_MOTION: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[cfg(test)]
thread_local! {
    static TEST_REDUCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The system's 减弱动态效果 (Reduce Motion), as the app follows it: `MotionConfig
/// reducedMotion="user"` makes motion's positions, sizes, rotations and scales jump while
/// opacity and colours still move, and index.css's `prefers-reduced-motion: reduce` rule
/// makes every CSS transition and animation take 0.01 ms. `WAFT_REDUCE_MOTION=1` (or `0`)
/// says so instead of the system, for tests; unit tests read off unless they ask
/// (`with_reduced_motion`).
pub fn reduced_motion() -> bool {
    #[cfg(test)]
    {
        TEST_REDUCE.with(|r| r.get())
    }
    #[cfg(not(test))]
    {
        match REDUCE_MOTION.load(std::sync::atomic::Ordering::Relaxed) {
            0 => {
                refresh_reduced_motion();
                REDUCE_MOTION.load(std::sync::atomic::Ordering::Relaxed) == 2
            }
            v => v == 2,
        }
    }
}

/// Reads the setting again (at start and whenever the window comes to the front, as the
/// WebView's media query follows it); true when it changed.
pub fn refresh_reduced_motion() -> bool {
    let on = reduce_motion_override().unwrap_or_else(system_reduce_motion);
    let value = if on { 2 } else { 1 };
    REDUCE_MOTION.swap(value, std::sync::atomic::Ordering::Relaxed) != value
}

/// `WAFT_REDUCE_MOTION`: `1` / `true` / `on`, or `0` / `false` / `off`.
fn reduce_motion_override() -> Option<bool> {
    match std::env::var("WAFT_REDUCE_MOTION").ok()?.trim() {
        "1" | "true" | "on" => Some(true),
        "0" | "false" | "off" => Some(false),
        _ => None,
    }
}

/// System Settings › 辅助功能 › 显示 › 减弱动态效果 (`NSWorkspace
/// accessibilityDisplayShouldReduceMotion`, what WebKit's `prefers-reduced-motion` reads).
#[cfg(target_os = "macos")]
fn system_reduce_motion() -> bool {
    use std::ffi::{c_char, c_void};
    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }
    // SAFETY: plain Objective-C messages with the signatures AppKit declares:
    // `+[NSWorkspace sharedWorkspace]` returns an object, and
    // `-[NSWorkspace accessibilityDisplayShouldReduceMotion]` a BOOL (one byte).
    unsafe {
        let class = objc_getClass(c"NSWorkspace".as_ptr());
        if class.is_null() {
            return false;
        }
        let send_id: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        let workspace = send_id(class, sel_registerName(c"sharedWorkspace".as_ptr()));
        if workspace.is_null() {
            return false;
        }
        let send_bool: unsafe extern "C" fn(*mut c_void, *mut c_void) -> u8 = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        send_bool(workspace, sel_registerName(c"accessibilityDisplayShouldReduceMotion".as_ptr())) != 0
    }
}

/// 设置 › 辅助功能 › 视觉效果 › 动画效果 off (`SPI_GETCLIENTAREAANIMATION`, what Chromium's
/// and WebView2's `prefers-reduced-motion` read).
#[cfg(target_os = "windows")]
fn system_reduce_motion() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SystemParametersInfoW(action: u32, param: u32, value: *mut std::ffi::c_void, update: u32) -> i32;
    }
    const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
    let mut animate: i32 = 1;
    // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL to the pointer given.
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&mut animate as *mut i32).cast(), 0) };
    ok != 0 && animate == 0
}

/// GNOME's 动画 off (`org.gnome.desktop.interface enable-animations`, what WebKitGTK reads).
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_reduce_motion() -> bool {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "false")
}

/// Runs `f` with Reduce Motion read as `on` on this thread (unit tests).
#[cfg(test)]
pub fn with_reduced_motion<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let before = TEST_REDUCE.with(|r| r.replace(on));
    let out = f();
    TEST_REDUCE.with(|r| r.set(before));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference values from motion 14.14's own `cubicBezier` (motion-utils 14.7.0) and
    // `spring` (motion-dom 14.14.0), run with node on the React app's node_modules.
    #[test]
    fn cubic_bezier_matches_motion_and_css() {
        let xs = [0.1, 0.25, 1. / 3., 0.5, 0.75, 0.9];
        let curves = [
            (EASE_APPLE, [0.40110, 0.76486, 0.86672, 0.96138, 0.99689, 0.99984]),
            (EASE_TAILWIND, [0.02586, 0.23659, 0.45725, 0.77556, 0.95937, 0.99435]),
            // CSS `ease`.
            (CubicBezier(0.25, 0.1, 0.25, 1.), [0.09480, 0.40851, 0.57586, 0.80240, 0.96046, 0.99432]),
        ];
        for (curve, expected) in curves {
            for (x, y) in xs.iter().zip(expected) {
                assert!((curve.at(*x) - y).abs() < 2e-5, "{curve:?} at {x}: {} not {y}", curve.at(*x));
            }
            assert_eq!(curve.at(0.), 0.);
            assert_eq!(curve.at(1.), 1.);
        }
    }

    #[test]
    fn dialogs_scale_up_from_96_percent() {
        let opened = Instant::now();
        let (s, moving) = modal_scale(opened, opened);
        assert!(moving && (s - 0.96).abs() < 1e-6, "{s}");
        let (s, moving) = modal_scale(opened, opened + Duration::from_millis(60));
        assert!(moving && s > 0.96 && s < 1., "{s}");
        assert_eq!(modal_scale(opened, opened + Duration::from_secs(2)), (1., false));
        with_reduced_motion(true, || assert_eq!(modal_scale(opened, opened), (1., false)));
    }

    /// A card's chevron and body stopped getting frames about halfway through folding (the
    /// window drew nothing for 65–80 ms): their animations' durations were the time left at
    /// each render, while GPUI times an animation from its first render. A span is the same
    /// at every render and reaches past the end of the motion from any first render after the
    /// motion set off.
    #[test]
    fn an_animations_span_is_the_whole_run_at_every_render() {
        with_reduced_motion(false, || {
            let start = Instant::now();
            let mut chevron = Spring::at_rest(SPRING_SNAPPY, 0.);
            chevron.retarget(-90., start);
            let span = chevron.span();
            assert!(span > Duration::from_millis(200) && span < Duration::from_millis(400), "{span:?}");
            assert!(!chevron.sample(start + span - Duration::from_millis(1)).2);
            assert!(chevron.sample(start + span).2);
            let mut fade = Transition::at_rest(TRANSITION_BASE, 1.);
            fade.animate(0., start);
            assert_eq!(fade.span(), Duration::from_millis(200));
            // GPUI's animation ends once the time since its first render (at `first`) passes
            // the duration it is given at that render (`at`).
            let ends = |duration: &dyn Fn(Instant) -> Duration, first: Instant| {
                (0..1000u64).map(|ms| first + Duration::from_millis(ms)).find(|at| *at - first > duration(*at)).unwrap()
            };
            for first in [start, start + Duration::from_millis(16)] {
                assert!(ends(&|_| chevron.span(), first) >= start + span);
                assert!(ends(&|_| fade.span(), first) >= start + Duration::from_millis(200));
            }
            // The time left, as before: ended about halfway.
            assert!(ends(&|at| fade.remaining(at), start) <= start + Duration::from_millis(101));
        });
        with_reduced_motion(true, || {
            let mut chevron = Spring::at_rest(SPRING_SNAPPY, 0.);
            chevron.retarget(-90., Instant::now());
            assert_eq!(chevron.span(), Duration::ZERO);
        });
    }

    #[test]
    fn springs_move_as_motion_moves_them() {
        let start = Instant::now();
        let check = |config: SpringConfig, from: f32, to: f32, expected: [f32; 5], rest_ms: u64| {
            let mut spring = Spring::at_rest(config, from);
            spring.retarget(to, start);
            for (ms, value) in [0u64, 50, 100, 150, 200].iter().zip(expected) {
                let got = spring.sample(start + Duration::from_millis(*ms)).0;
                assert!((got - value).abs() < 1e-3 * (to - from).abs().max(1.), "{ms} ms: {got} not {value}");
            }
            // At rest when motion says it is done, and not a millisecond before.
            assert!(!spring.sample(start + Duration::from_millis(rest_ms - 1)).2);
            assert_eq!(spring.sample(start + Duration::from_millis(rest_ms)), (to, 0., true));
        };
        // The card chevron, folded to open (SPRING_SNAPPY).
        check(SPRING_SNAPPY, -90., 0., [-90., -57.5591, -22.7268, -6.3064, -0.9319], 264);
        // 已复制 coming in (SPRING_TACTILE): scale 0.6 → 1, opacity 0 → 1, and going.
        check(SPRING_TACTILE, 0.6, 1., [0.6, 0.7767, 0.9798, 1.0443, 1.0286], 447);
        check(SPRING_TACTILE, 0., 1., [0., 0.4418, 0.9494, 1.1107, 1.0714], 459);
        check(SPRING_TACTILE, 1., 0., [1., 0.5582, 0.0506, -0.1107, -0.0714], 459);
    }

    #[test]
    fn an_interrupted_spring_keeps_its_speed() {
        let start = Instant::now();
        let mut spring = Spring::at_rest(SPRING_SNAPPY, 0.);
        spring.retarget(-90., start);
        let mid = start + Duration::from_millis(60);
        let (value, speed, _) = spring.sample(mid);
        assert!(speed < 0.);
        spring.retarget(0., mid);
        let (again, speed_again, _) = spring.sample(mid);
        assert!((again - value).abs() < 1e-3 && (speed_again - speed).abs() < 1e-2);
        // Still moving away for a moment before turning back.
        assert!(spring.sample(mid + Duration::from_millis(5)).0 < value);
    }

    #[test]
    fn a_reversed_transition_takes_the_time_it_had_covered() {
        let start = Instant::now();
        let mut fade = Transition::at_rest(Tween { duration: Duration::from_millis(200), ease: EASE_TAILWIND }, 0.);
        fade.retarget(1., start);
        assert_eq!(fade.sample(start + Duration::from_millis(200)), (1., true));
        let mid = start + Duration::from_millis(100);
        let (value, done) = fade.sample(mid);
        assert!(!done && (value - EASE_TAILWIND.at(0.5)).abs() < 1e-4);
        fade.retarget(0., mid);
        assert_eq!(fade.sample(mid).0, value);
        let back = Duration::from_secs_f32(0.2 * value);
        assert!(!fade.sample(mid + back - Duration::from_millis(2)).1);
        assert_eq!(fade.sample(mid + back), (0., true));
        // The frames it asks for run as long as that, not the full 200 ms.
        assert!(fade.remaining(mid).abs_diff(back) < Duration::from_millis(1), "{:?}", fade.remaining(mid));
        assert_eq!(fade.remaining(mid + back), Duration::ZERO);
    }

    #[test]
    fn an_animation_turned_back_takes_the_whole_duration_as_motion_does() {
        // A card body's fade (TRANSITION_BASE): opened, then folded 50 ms in.
        let start = Instant::now();
        let mut fade = Transition::at_rest(TRANSITION_BASE, 0.);
        fade.animate(1., start);
        let mid = start + Duration::from_millis(50);
        let (value, done) = fade.sample(mid);
        assert!(!done && (value - EASE_APPLE.at(0.25)).abs() < 1e-4, "{value}");
        fade.animate(0., mid);
        // From where it was, back over the full 200 ms on the same curve.
        assert_eq!(fade.sample(mid).0, value);
        let at = |ms| fade.sample(mid + Duration::from_millis(ms));
        assert!((at(100).0 - value * (1. - EASE_APPLE.at(0.5))).abs() < 1e-4);
        assert!(!at(199).1);
        assert_eq!(at(200), (0., true));
        assert_eq!(fade.remaining(mid), Duration::from_millis(200));
        // Asked again for where it is going: nothing changes.
        fade.animate(0., mid + Duration::from_millis(100));
        assert_eq!(fade.remaining(mid), Duration::from_millis(200));
    }

    #[test]
    fn reduce_motion_puts_positions_at_once_and_lets_opacity_move() {
        with_reduced_motion(true, || {
            let start = Instant::now();
            // A rotation (the card chevron): at its target at once.
            let mut chevron = Spring::at_rest(SPRING_SNAPPY, -90.);
            chevron.retarget(0., start);
            assert_eq!(chevron.sample(start), (0., 0., true));
            // An opacity spring still moves.
            let mut fade = Spring::at_rest(SPRING_TACTILE, 0.).fading();
            fade.retarget(1., start);
            let (value, _, done) = fade.sample(start + Duration::from_millis(50));
            assert!(!done && (value - 0.4418).abs() < 1e-3, "{value}");
            // A CSS transition takes no time (`transition-duration: .01ms`).
            let mut glass = Transition::at_rest(Tween { duration: Duration::from_millis(200), ease: EASE_TAILWIND }, 0.);
            glass.retarget(1., start);
            assert_eq!(glass.sample(start), (1., true));
            // A motion tween of an opacity runs its course.
            let mut body = Transition::at_rest(TRANSITION_BASE, 0.);
            body.animate(1., start);
            assert!(!body.sample(start + Duration::from_millis(100)).1);
        });
        // Off again on this thread: the chevron moves.
        let start = Instant::now();
        let mut chevron = Spring::at_rest(SPRING_SNAPPY, -90.);
        chevron.retarget(0., start);
        assert!(!chevron.sample(start + Duration::from_millis(50)).2);
    }
}
