//! The pointer over a conversation row, eased as the app eases it (`MessageList.tsx`):
//! - the row's wash: `hover:bg-[var(--waftmail-wash)] transition-colors duration-120` (L256);
//! - star, clip and time fading out: `group-hover:opacity-0 transition-opacity duration-120`
//!   (L367);
//! - the divider fading out: `group-hover:opacity-0 transition-opacity`, Tailwind's 150 ms
//!   (L417);
//! - the action pill fading and sliding in: `opacity-0 translate-x-1 group-hover:opacity-100
//!   group-hover:translate-x-0 transition-all duration-140 ease-[cubic-bezier(0.22,1,0.36,1)]`
//!   (L423).
//!
//! Only the pointer counts, as with CSS `:hover`: neither the keyboard focus nor a key press
//! shows or hides any of it. A row focused from the keyboard shows its actions only while the
//! pointer is over it, and pressing a key with the pointer over a row leaves them showing.
//! A change of direction midway starts from where the look is, over the part of the time it
//! has to cover, as a reversed CSS transition does. Reduced motion makes it instant (the app's
//! `transition-duration: 0.01ms`).

use std::time::Instant;

use crate::motion::{reduced_motion, CubicBezier, EASE_APPLE, EASE_TAILWIND};

/// How far each part of a row is into its hover look: 0 at rest, 1 under the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct RowHover {
    pub wash: f32,
    pub meta: f32,
    pub divider: f32,
    pub pill: f32,
}

/// Each part's duration (ms) and timing function, in [`RowHover`]'s order.
const PARTS: [(f32, CubicBezier); 4] = [(120., EASE_TAILWIND), (120., EASE_TAILWIND), (150., EASE_TAILWIND), (140., EASE_APPLE)];

impl RowHover {
    fn parts(self) -> [f32; 4] {
        [self.wash, self.meta, self.divider, self.pill]
    }

    fn from_parts([wash, meta, divider, pill]: [f32; 4]) -> RowHover {
        RowHover { wash, meta, divider, pill }
    }
}

#[derive(Clone, Debug)]
struct Track {
    id: String,
    on: bool,
    since: Instant,
    from: RowHover,
}

impl Track {
    fn sample(&self, now: Instant) -> RowHover {
        let target = if self.on { 1. } else { 0. };
        if reduced_motion() {
            return RowHover::from_parts([target; 4]);
        }
        let elapsed = now.saturating_duration_since(self.since).as_secs_f32() * 1000.;
        let mut parts = self.from.parts();
        for (value, (ms, ease)) in parts.iter_mut().zip(PARTS) {
            let span = target - *value;
            if span != 0. {
                let progress = elapsed / (ms * span.abs());
                // At the end exactly the target: `from + (target - from)` can miss it by a
                // rounding step, and the row would never count as settled.
                *value = if progress >= 1. { target } else { *value + span * ease.at(progress) };
            }
        }
        RowHover::from_parts(parts)
    }

    fn settled(&self, now: Instant) -> bool {
        let target = if self.on { 1. } else { 0. };
        self.sample(now).parts().iter().all(|v| *v == target)
    }
}

/// The row under the pointer, and the rows it left whose look hasn't settled yet.
#[derive(Clone, Debug, Default)]
pub(crate) struct RowHovers {
    tracks: Vec<Track>,
}

impl RowHovers {
    /// The pointer came onto (`on`) or left the row; false if that was already so.
    pub fn set(&mut self, id: &str, on: bool, now: Instant) -> bool {
        let current = self.tracks.iter().find(|t| t.id == id);
        if current.map_or(!on, |t| t.on == on) {
            return false;
        }
        if on {
            // One pointer: coming onto this row means leaving any other, also one that was
            // removed from under it (archived from its pill) and so never heard it left.
            let others: Vec<String> = self.tracks.iter().filter(|t| t.on && t.id != id).map(|t| t.id.clone()).collect();
            for other in others {
                self.set(&other, false, now);
            }
        }
        let from = self.at(id, now);
        self.tracks.retain(|t| t.id != id && (t.on || !t.settled(now)));
        self.tracks.push(Track { id: id.to_owned(), on, since: now, from });
        true
    }

    pub fn at(&self, id: &str, now: Instant) -> RowHover {
        self.tracks.iter().find(|t| t.id == id).map(|t| t.sample(now)).unwrap_or_default()
    }

    /// A row's look is still changing: the window draws another frame.
    pub fn moving(&self, now: Instant) -> bool {
        self.tracks.iter().any(|t| !t.settled(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn ms(at: Instant, ms: u64) -> Instant {
        at + Duration::from_millis(ms)
    }

    #[test]
    fn each_part_eases_in_with_its_own_duration_and_curve() {
        crate::motion::with_reduced_motion(false, || {
            let t0 = Instant::now();
            let mut rows = RowHovers::default();
            assert!(rows.set("a", true, t0));
            assert!(!rows.set("a", true, t0), "already under the pointer");
            assert_eq!(rows.at("a", t0), RowHover::default());
            assert_eq!(rows.at("b", t0), RowHover::default());
            let mid = rows.at("a", ms(t0, 60));
            assert!((mid.wash - EASE_TAILWIND.at(0.5)).abs() < 1e-4, "{mid:?}");
            assert!((mid.meta - EASE_TAILWIND.at(0.5)).abs() < 1e-4);
            assert!((mid.divider - EASE_TAILWIND.at(0.4)).abs() < 1e-4);
            assert!((mid.pill - EASE_APPLE.at(60. / 140.)).abs() < 1e-4);
            assert!(rows.moving(ms(t0, 149)));
            let done = rows.at("a", ms(t0, 150));
            assert_eq!(done, RowHover { wash: 1., meta: 1., divider: 1., pill: 1. });
            assert!(!rows.moving(ms(t0, 150)));
        });
    }

    #[test]
    fn leaving_midway_turns_back_from_where_the_look_is() {
        crate::motion::with_reduced_motion(false, || {
            let t0 = Instant::now();
            let mut rows = RowHovers::default();
            rows.set("a", true, t0);
            let at_leave = rows.at("a", ms(t0, 70));
            assert!(rows.set("a", false, ms(t0, 70)));
            // Starts where it was, and goes back over that part of the time.
            assert_eq!(rows.at("a", ms(t0, 70)), at_leave);
            let back = (120. * at_leave.wash).ceil() as u64;
            assert!(rows.at("a", ms(t0, 70 + back / 2)).wash < at_leave.wash);
            assert_eq!(rows.at("a", ms(t0, 70 + back)).wash, 0.);
            // Settled rows are forgotten when another row changes.
            rows.set("b", true, ms(t0, 500));
            assert!(!rows.moving(ms(t0, 700)));
            assert_eq!(rows.tracks.len(), 1);
            assert_eq!(rows.at("b", ms(t0, 700)).pill, 1.);
        });
    }

    #[test]
    fn turning_back_twice_still_settles_on_the_full_look() {
        crate::motion::with_reduced_motion(false, || {
            let t0 = Instant::now();
            let mut rows = RowHovers::default();
            // Each step starts from wherever the look is, an arbitrary fraction.
            for (at, on) in [(0, true), (37, false), (41, true), (53, false), (59, true)] {
                rows.set("a", on, ms(t0, at));
            }
            assert!(rows.moving(ms(t0, 100)));
            assert_eq!(rows.at("a", ms(t0, 59 + 150)), RowHover { wash: 1., meta: 1., divider: 1., pill: 1. });
            assert!(!rows.moving(ms(t0, 59 + 150)), "a settled row draws no more frames");
        });
    }

    #[test]
    fn the_pointer_is_over_one_row_at_a_time() {
        crate::motion::with_reduced_motion(false, || {
            let t0 = Instant::now();
            let mut rows = RowHovers::default();
            rows.set("a", true, t0);
            // "a" is archived from under the pointer: it never hears it left, "b" moves up.
            rows.set("b", true, ms(t0, 400));
            assert_eq!(rows.at("a", ms(t0, 400)).pill, 1., "fades out from where it was");
            assert_eq!(rows.at("a", ms(t0, 600)), RowHover::default());
            assert_eq!(rows.at("b", ms(t0, 600)).pill, 1.);
            assert!(!rows.moving(ms(t0, 600)));
        });
    }

    #[test]
    fn reduced_motion_shows_and_hides_at_once() {
        crate::motion::with_reduced_motion(true, || {
            let t0 = Instant::now();
            let mut rows = RowHovers::default();
            rows.set("a", true, t0);
            assert_eq!(rows.at("a", t0).pill, 1.);
            assert!(!rows.moving(t0));
        });
    }
}
