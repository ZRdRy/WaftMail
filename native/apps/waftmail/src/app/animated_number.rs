//! `AnimatedNumber` (src/components/motion/AnimatedNumber.tsx): a count that, when it changes,
//! slides the new value up from 6px below while fading it in, and the old one up 6px and out,
//! 160 ms along `EASE_APPLE` (`AnimatePresence mode="popLayout" initial={false}`). The old value
//! leaves the layout at once, so the count takes the new value's width, and the box clips both
//! (`overflow-hidden`). Used by the list's header and the sidebar's counts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{div, prelude::*, px, Animation, AnimationExt, AnyElement, Div};

use crate::motion::EASE_APPLE;

/// `transition={{ duration: 0.16, ease: EASE_APPLE }}`.
pub(crate) const DURATION: Duration = Duration::from_millis(160);
/// `initial={{ y: 6 }}`, `exit={{ y: -6 }}`.
const OFFSET: f32 = 6.;

/// Where one value is drawn: its offset down and its opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub y: f32,
    pub opacity: f32,
}

/// A value on its way out, from where it was when the next one came.
#[derive(Clone, Copy, Debug)]
struct Leaving {
    value: usize,
    since: Instant,
    from: Place,
}

/// One count's motion.
#[derive(Clone, Debug)]
pub(crate) struct Count {
    value: usize,
    /// When the value shown came in (`None`: it was there when the count first showed).
    since: Option<Instant>,
    leaving: Vec<Leaving>,
    /// Bumped with each change, so each change animates afresh.
    changes: u64,
}

fn progress(since: Instant, now: Instant) -> f32 {
    EASE_APPLE.at(now.saturating_duration_since(since).as_secs_f32() / DURATION.as_secs_f32())
}

impl Count {
    pub fn new(value: usize) -> Count {
        Count { value, since: None, leaving: Vec::new(), changes: 0 }
    }

    /// The value coming in: from 6px below and transparent to its place.
    pub fn entering(&self, now: Instant) -> Place {
        match self.since {
            None => Place { y: 0., opacity: 1. },
            Some(since) => {
                let p = progress(since, now);
                // Under Reduce Motion framer jumps `y` (a positional key); the opacity fades.
                let y = if crate::motion::reduced_motion() { 0. } else { OFFSET * (1. - p) };
                Place { y, opacity: p }
            }
        }
    }

    /// Shows `value` from `now`: the one shown leaves from where it is.
    pub fn show(&mut self, value: usize, now: Instant) {
        if value == self.value {
            return;
        }
        let from = self.entering(now);
        self.leaving.push(Leaving { value: self.value, since: now, from });
        self.value = value;
        self.since = Some(now);
        self.changes += 1;
    }

    /// The values leaving, and where each is at `now`; those gone are dropped.
    pub fn leaving(&mut self, now: Instant) -> Vec<(usize, Place)> {
        self.leaving.retain(|l| now.saturating_duration_since(l.since) < DURATION);
        self.leaving
            .iter()
            .map(|l| {
                let p = progress(l.since, now);
                let y = if crate::motion::reduced_motion() { -OFFSET } else { l.from.y + (-OFFSET - l.from.y) * p };
                (l.value, Place { y, opacity: l.from.opacity * (1. - p) })
            })
            .collect()
    }

    /// Still moving at `now`.
    pub fn moving(&self, now: Instant) -> bool {
        !self.leaving.is_empty() || self.since.is_some_and(|s| now.saturating_duration_since(s) < DURATION)
    }
}

/// The counts drawn, by key.
#[derive(Default)]
pub(crate) struct Numbers(RefCell<HashMap<String, Count>>);

impl Numbers {
    /// `<AnimatedNumber value={value} />` under `key`, styled by `style` (its text size, weight
    /// and colour). A count first drawn, or drawn again after it was hidden, doesn't move.
    pub fn draw(&self, key: &str, value: usize, style: impl FnOnce(Div) -> Div) -> AnyElement {
        let now = Instant::now();
        let mut counts = self.0.borrow_mut();
        let count = counts.entry(key.to_owned()).or_insert_with(|| Count::new(value));
        count.show(value, now);
        let here = count.entering(now);
        let leaving = count.leaving(now);
        let moving = count.moving(now);
        let changes = count.changes;
        drop(counts);
        let shown = div().relative().top(px(here.y)).opacity(here.opacity).child(value.to_string());
        let gone = leaving
            .into_iter()
            .map(|(value, at)| div().absolute().left_0().top(px(at.y)).opacity(at.opacity).child(value.to_string()));
        let number = style(div().relative().flex().items_center().justify_center().overflow_hidden())
            .child(shown)
            .children(gone);
        if !moving {
            return number.into_any_element();
        }
        // Drawn again every frame until it settles (each frame places it from the clock).
        number
            .with_animation(gpui::ElementId::Name(format!("number-{key}-{changes}").into()), Animation::new(DURATION), |n, _| n)
            .into_any_element()
    }

    /// The count isn't drawn (the sidebar hides a zero): it shows without moving next time.
    pub fn forget(&self, key: &str) {
        self.0.borrow_mut().remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn under_reduce_motion_the_values_fade_without_moving() {
        // framer's `reducedMotion="user"`: `y` jumps, the opacity still runs its 160 ms.
        crate::motion::with_reduced_motion(true, || {
            let start = Instant::now();
            let mut count = Count::new(1);
            count.show(2, start);
            let half = start + DURATION / 2;
            let p = EASE_APPLE.at(0.5);
            let here = count.entering(half);
            assert!(here.y == 0. && (here.opacity - p).abs() < 1e-4, "{here:?}");
            let gone = count.leaving(half);
            assert!(gone[0].1.y == -6. && (gone[0].1.opacity - (1. - p)).abs() < 1e-4, "{gone:?}");
            assert!(count.moving(half));
        });
    }

    #[test]
    fn a_new_value_slides_up_and_the_old_one_leaves_upwards() {
        let start = Instant::now();
        let mut count = Count::new(150);
        assert_eq!(count.entering(start), Place { y: 0., opacity: 1. });
        assert!(!count.moving(start));
        count.show(300, start);
        assert_eq!(count.entering(start), Place { y: 6., opacity: 0. });
        assert_eq!(count.leaving(start), vec![(150, Place { y: 0., opacity: 1. })]);
        // Half the time: EASE_APPLE (0.22, 1, 0.36, 1) at 0.5.
        let half = start + DURATION / 2;
        let p = EASE_APPLE.at(0.5);
        let here = count.entering(half);
        assert!((here.y - 6. * (1. - p)).abs() < 1e-4 && (here.opacity - p).abs() < 1e-4, "{here:?}");
        let gone = count.leaving(half);
        assert!((gone[0].1.y + 6. * p).abs() < 1e-4 && (gone[0].1.opacity - (1. - p)).abs() < 1e-4, "{gone:?}");
        // EASE_APPLE rises fast: past 80% a third of the way in.
        assert!(count.entering(start + DURATION / 3).opacity > 0.8);
        // Done after 160 ms.
        let end = start + DURATION;
        assert_eq!(count.entering(end), Place { y: 0., opacity: 1. });
        assert!(count.leaving(end).is_empty());
        assert!(!count.moving(end));
    }

    #[test]
    fn a_value_replaced_while_coming_in_leaves_from_where_it_was() {
        let start = Instant::now();
        let mut count = Count::new(1);
        count.show(2, start);
        let mid = start + Duration::from_millis(40);
        let at = count.entering(mid);
        count.show(3, mid);
        let leaving = count.leaving(mid);
        assert_eq!(leaving.len(), 2);
        assert_eq!(leaving[1], (2, at));
        // The same value again changes nothing.
        count.show(3, mid);
        assert_eq!(count.leaving(mid).len(), 2);
    }
}
