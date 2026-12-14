//! The settings sidebar's selection (`layoutId="settings-nav-pill"`, `transition={SPRING_SNAPPY}`
//! in SettingsModal.tsx): when the page changes, the highlight slides from the item it was on
//! to the new one, resizing as it goes, instead of jumping.
//!
//! motion runs a layout animation as one spring of its progress from 0 to 1000 and lays the
//! box out between where it was (the old item, or where the highlight was drawn when a move
//! is interrupted) and where it is now, edge by edge (`mixAxis` over the box's min and max).
//! [`NavPill`] does the same with motion's spring (`crate::motion::Spring`, SPRING_SNAPPY,
//! resting within 0.5 of 1000 and slower than 2 per second, as motion's coarse thresholds for
//! a value moving by 5 or more). With Reduce Motion on, it is at the new item at once, as
//! `MotionConfig reducedMotion="user"` skips layout animations.
//!
//! Each item's label also fades between ink-2 and ink (`transition-colors`: 150 ms of
//! cubic-bezier(0.4, 0, 0.2, 1)) as it is hovered (`hover:text-ink`) or becomes or stops
//! being the page shown; its icon and weight change at once, having no transition. WebKit's
//! frame trace (pointer_motion.rs) starts the fade at the frame after the change.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{point, px, size, Bounds, Pixels};

use crate::app::pointer_motion::Pointer;
use crate::motion::{Spring, Transition, Tween, EASE_TAILWIND, SPRING_SNAPPY};

/// `transition-colors` with Tailwind 4's defaults.
pub(crate) const NAV_INK: Tween = Tween { duration: Duration::from_millis(150), ease: EASE_TAILWIND };

/// What the animation's progress runs to (motion's `animationTarget`).
const TARGET: f32 = 1000.;

#[derive(Default)]
pub(crate) struct NavPill {
    items: Rc<RefCell<LaidOut>>,
    /// The move under way: the box it started from, the item it goes to, its progress.
    moving: Option<(Bounds<Pixels>, usize, Spring)>,
    /// Each item's label ink (0 ink-2, 1 ink; set at rest the first time it is drawn) and the
    /// pointer over it.
    inks: RefCell<Vec<(Option<Transition>, Pointer)>>,
}

/// The items' boxes as last laid out.
#[derive(Default)]
pub(crate) struct LaidOut {
    /// Relative to the first item's top left.
    relative: Vec<Bounds<Pixels>>,
    /// In the window.
    window: Vec<Bounds<Pixels>>,
}

fn mix(from: f32, to: f32, p: f32) -> f32 {
    from + (to - from) * p
}

/// motion's `mixAxis` on both axes: each edge moved by `p` of the way.
pub(crate) fn mix_box(from: Bounds<Pixels>, to: Bounds<Pixels>, p: f32) -> Bounds<Pixels> {
    let (fx0, fy0) = (f32::from(from.origin.x), f32::from(from.origin.y));
    let (fx1, fy1) = (fx0 + f32::from(from.size.width), fy0 + f32::from(from.size.height));
    let (tx0, ty0) = (f32::from(to.origin.x), f32::from(to.origin.y));
    let (tx1, ty1) = (tx0 + f32::from(to.size.width), ty0 + f32::from(to.size.height));
    let (x0, y0, x1, y1) = (mix(fx0, tx0, p), mix(fy0, ty0, p), mix(fx1, tx1, p), mix(fy1, ty1, p));
    Bounds { origin: point(px(x0), px(y0)), size: size(px(x1 - x0), px(y1 - y0)) }
}

impl NavPill {
    /// Where the prepaint listener of the items' column keeps their boxes.
    pub fn items(&self) -> Rc<RefCell<LaidOut>> {
        self.items.clone()
    }

    /// The items' boxes as the column laid them out (window coordinates), kept as they are
    /// and relative to the first item's top left.
    pub fn note_items(items: &RefCell<LaidOut>, laid_out: &[Bounds<Pixels>]) {
        let Some(first) = laid_out.first() else { return };
        let origin = first.origin;
        let relative = laid_out.iter().map(|b| Bounds { origin: point(b.origin.x - origin.x, b.origin.y - origin.y), size: b.size }).collect();
        *items.borrow_mut() = LaidOut { relative, window: laid_out.to_vec() };
    }

    /// The items' boxes in the window as last laid out.
    pub fn window_items(&self) -> Vec<Bounds<Pixels>> {
        self.items.borrow().window.clone()
    }

    /// The pointer over item `ix` changed (GPUI's hover, press and release listeners); true
    /// when that changed it.
    pub fn pointer(&self, ix: usize, change: impl FnOnce(&mut Pointer)) -> bool {
        let mut inks = self.inks.borrow_mut();
        if inks.len() <= ix {
            inks.resize(ix + 1, (None, Pointer::default()));
        }
        let before = inks[ix].1;
        change(&mut inks[ix].1);
        inks[ix].1 != before
    }

    /// Item `ix`'s label ink at `now` (0 ink-2, 1 ink), set off towards ink while it is the
    /// page shown or hovered and towards ink-2 otherwise, and whether it is still fading.
    pub fn ink(&self, ix: usize, active: bool, now: Instant) -> (f32, bool) {
        let mut inks = self.inks.borrow_mut();
        if inks.len() <= ix {
            inks.resize(ix + 1, (None, Pointer::default()));
        }
        let (fade, pointer) = &mut inks[ix];
        let target = if active || pointer.hovered { 1. } else { 0. };
        let fade = fade.get_or_insert_with(|| Transition::at_rest(NAV_INK, target));
        fade.retarget(target, now);
        let (value, done) = fade.sample(now);
        (value, !done)
    }

    /// The page changed from item `from` to item `to`: the highlight sets off from where it
    /// is drawn now (the old item, or part of the way through a move) towards `to`.
    pub fn moved(&mut self, from: usize, to: usize, now: Instant) {
        let start = match self.at(now) {
            Some((drawn, _)) => Some(drawn),
            None => self.items.borrow().relative.get(from).copied(),
        };
        // Not laid out yet (the dialog's first frame): nothing to move from.
        let Some(start) = start.filter(|_| from != to) else {
            self.moving = None;
            return;
        };
        let mut progress = Spring::at_rest(SPRING_SNAPPY, 0.);
        progress.retarget(TARGET, now);
        self.moving = Some((start, to, progress));
    }

    /// The dialog opened: the highlight sits on its item, the labels in their colours.
    pub fn settle(&mut self) {
        self.moving = None;
        self.inks.borrow_mut().clear();
    }

    /// Where the highlight is drawn at `now` while it moves, and the item it is going to;
    /// `None` at rest, when the item draws its own background.
    pub fn at(&self, now: Instant) -> Option<(Bounds<Pixels>, usize)> {
        let (from, to, progress) = self.moving.as_ref()?;
        let (value, _, done) = progress.sample(now);
        if done {
            return None;
        }
        let target = self.items.borrow().relative.get(*to).copied()?;
        Some((mix_box(*from, target, value / TARGET), *to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn item(y: f32, h: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(0.), px(y)), size: size(px(176.), px(h)) }
    }

    fn laid_out() -> NavPill {
        let pill = NavPill::default();
        // The column at (210, 131): items 34px high with 2px between, the third one taller
        // (a label on two lines).
        let window: Vec<Bounds<Pixels>> = [(0., 34.), (36., 34.), (72., 50.), (124., 34.)]
            .iter()
            .map(|(y, h)| Bounds { origin: point(px(210.), px(131. + y)), size: size(px(176.), px(*h)) })
            .collect();
        NavPill::note_items(&pill.items, &window);
        pill
    }

    #[test]
    fn the_highlight_slides_with_motions_spring_and_rests_on_the_new_item() {
        let mut pill = laid_out();
        let start = Instant::now();
        pill.moved(0, 3, start);
        let at = |ms: u64| pill.at(start + Duration::from_millis(ms));
        // Leaves from the first item.
        assert_eq!(at(0).map(|(b, _)| b), Some(item(0., 34.)));
        // SPRING_SNAPPY's progress (0 → 1000) at 50, 100 and 150 ms, as motion 14.14 gives it
        // (motion.rs `springs_move_as_motion_moves_them` checks the same spring from -90 to 0:
        // -57.5591, -22.7268, -6.3064, i.e. 360.45, 747.48 and 929.93 of 1000).
        for (ms, progress) in [(50, 0.36045), (100, 0.74748), (150, 0.92993)] {
            let (b, to) = at(ms).expect("still moving");
            assert_eq!(to, 3);
            let y = f32::from(b.origin.y);
            assert!((y - 124. * progress).abs() < 0.05, "{ms} ms: y {y}, expected {}", 124. * progress);
            assert!((f32::from(b.size.height) - 34.).abs() < 1e-3);
        }
        // At rest when motion's spring is (264 ms for this spring over a distance of 90; over
        // 1000 it settles later), then the item draws its own background again.
        let rest = (200..1000).find(|ms| at(*ms).is_none()).expect("comes to rest");
        assert!(rest > 264 && rest < 600, "rests at {rest} ms");
    }

    #[test]
    fn a_move_to_an_item_of_another_height_resizes_as_it_goes() {
        let mut pill = laid_out();
        let start = Instant::now();
        pill.moved(1, 2, start);
        let (b, _) = pill.at(start + Duration::from_millis(100)).unwrap();
        let p = (f32::from(b.origin.y) - 36.) / 36.;
        assert!((f32::from(b.size.height) - (34. + 16. * p)).abs() < 1e-3, "{b:?}");
    }

    #[test]
    fn an_interrupted_move_sets_off_from_where_the_highlight_is() {
        let mut pill = laid_out();
        let start = Instant::now();
        pill.moved(0, 3, start);
        let mid = start + Duration::from_millis(60);
        let (drawn, _) = pill.at(mid).unwrap();
        pill.moved(3, 1, mid);
        let (again, to) = pill.at(mid).unwrap();
        assert_eq!(to, 1);
        let near = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() < 1e-3;
        assert!(near(again.origin.y, drawn.origin.y) && near(again.size.height, drawn.size.height), "{again:?} {drawn:?}");
    }

    // WebKit's frame trace of Settings › 通用 (scratch recording, light zh-CN): 账号's label,
    // red channel 88 → 24, at 0 / 2 / 10 / 29 / 44 / 53 / 58 / 62 / 64 in frames 7, 23, 39, 58,
    // 73, 89, 106, 124 and 140 ms after the pointer arrived, i.e. 150 ms of Tailwind's curve
    // from the frame after it (7.6 ms).
    #[test]
    fn a_label_fades_as_webkit_runs_transition_colors() {
        let pill = laid_out();
        let t0 = Instant::now();
        let ms = |n: f32| t0 + Duration::from_secs_f32(n / 1000.);
        // At rest where it starts: the page shown in ink, the others in ink-2.
        assert_eq!(pill.ink(0, true, t0), (1., false));
        assert_eq!(pill.ink(1, false, t0), (0., false));
        pill.pointer(1, |p| p.hover(true));
        let start = ms(7.6);
        assert_eq!(pill.ink(1, false, start), (0., true));
        for (at, red) in [(23., 2.), (39., 10.), (58., 29.), (73., 44.), (89., 53.), (106., 58.), (124., 62.)] {
            let (ink, moving) = pill.ink(1, false, ms(at));
            assert!(moving && (64. * ink - red).abs() < 1.6, "{at} ms: {} not {red}", 64. * ink);
        }
        assert_eq!(pill.ink(1, false, ms(7.6 + 150.)), (1., false));
        // Clicked: it stays in ink, and the page it leaves fades out.
        pill.pointer(1, Pointer::down);
        pill.pointer(1, |p| p.up(true));
        let later = ms(400.);
        assert_eq!(pill.ink(1, true, later), (1., false));
        assert_eq!(pill.ink(0, false, later), (1., true));
        assert_eq!(pill.ink(0, false, later + NAV_INK.duration), (0., false));
    }

    #[test]
    fn nothing_moves_before_the_column_is_laid_out_or_with_reduce_motion() {
        let mut pill = NavPill::default();
        pill.moved(0, 2, Instant::now());
        assert!(pill.at(Instant::now()).is_none());
        crate::motion::with_reduced_motion(true, || {
            let mut pill = laid_out();
            pill.moved(0, 2, Instant::now());
            assert!(pill.at(Instant::now()).is_none());
        });
    }
}
