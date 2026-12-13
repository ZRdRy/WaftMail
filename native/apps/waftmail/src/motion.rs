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
#[allow(dead_code)]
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
        Spring { config, start: Instant::now(), target: value, delta: 0., velocity: 0. }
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
        *self = Spring { config: self.config, start: now, target, delta: target - value, velocity };
    }

    /// The value, its speed (units per second) and whether it is at rest, at `now`.
    pub fn sample(&self, now: Instant) -> (f32, f32, bool) {
        if self.delta == 0. && self.velocity == 0. {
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
}

impl Transition {
    pub fn at_rest(tween: Tween, value: f32) -> Self {
        Transition { tween, from: value, to: value, start: Instant::now(), duration: Duration::ZERO }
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
        (self.from + (self.to - self.from) * progress, false)
    }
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
}
