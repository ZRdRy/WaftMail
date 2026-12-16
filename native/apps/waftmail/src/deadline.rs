//! Waiting until a moment has passed, as `Instant` counts it.
//!
//! A gpui timer can go off a little before its time as `Instant` sees it: Windows' thread-pool
//! timers run on the system clock tick (15.6 ms), `Instant` on the performance counter. Code
//! that sleeps for a span and then does nothing because `Instant::now()` says the deadline has
//! not come yet is left waiting for good (a toast that never closes, CI run 49231525414).
//! [`until`] waits again for what is left, so what follows runs once the deadline has really
//! passed: as a browser's `setTimeout`, never before it.

use std::future::Future;
use std::time::{Duration, Instant};

use gpui::BackgroundExecutor;

/// How long is left until `due` at `now`, or `None` once it has come.
pub(crate) fn left(due: Instant, now: Instant) -> Option<Duration> {
    (now < due).then(|| due - now)
}

/// Resolves once `due` has passed as `Instant` counts it (at once if it has).
pub(crate) fn until(executor: &BackgroundExecutor, due: Instant) -> impl Future<Output = ()> {
    let executor = executor.clone();
    async move { wait_until(due, Instant::now, |wait| executor.timer(wait)).await }
}

/// A countdown that stops while paused and goes on with the time it had left: sonner's toast
/// timer (`remainingTime`, less the time it ran before each pause; started again for what
/// remains when the pause ends). Sonner pauses while the stack is expanded (hovered), while
/// the pointer is down on a toast, and while the page is hidden (`visibilitychange`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Countdown {
    /// What was left when it last stopped (or its whole length if it never ran).
    left: Duration,
    /// When it last started, while it runs.
    since: Option<Instant>,
}

impl Countdown {
    /// One of `length`, running from `now` unless it starts paused (a toast shown while the
    /// stack is hovered or the window hidden waits with its whole time).
    pub(crate) fn new(length: Duration, now: Instant, paused: bool) -> Countdown {
        Countdown { left: length, since: (!paused).then_some(now) }
    }

    /// When it runs out, while it runs.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.since.map(|since| since + self.left)
    }

    /// What is left at `now`.
    pub(crate) fn left(&self, now: Instant) -> Duration {
        match self.since {
            Some(since) => self.left.saturating_sub(now.saturating_duration_since(since)),
            None => self.left,
        }
    }

    /// Whether it has run out by `now` (never while paused).
    pub(crate) fn is_up(&self, now: Instant) -> bool {
        self.due().is_some_and(|due| now >= due)
    }

    pub(crate) fn pause(&mut self, now: Instant) {
        if self.since.is_some() {
            self.left = self.left(now);
            self.since = None;
        }
    }

    pub(crate) fn resume(&mut self, now: Instant) {
        if self.since.is_none() {
            self.since = Some(now);
        }
    }
}

/// [`until`] with its clock and timer given, for the tests.
async fn wait_until<T: Future<Output = ()>>(due: Instant, now: impl Fn() -> Instant, mut timer: impl FnMut(Duration) -> T) {
    while let Some(wait) = left(due, now()) {
        timer(wait).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[test]
    fn left_is_what_remains_until_the_deadline() {
        let due = Instant::now() + Duration::from_millis(7000);
        assert_eq!(left(due, due - Duration::from_micros(15_600)), Some(Duration::from_micros(15_600)));
        assert_eq!(left(due, due), None);
        assert_eq!(left(due, due + Duration::from_millis(3)), None);
    }

    /// A clock that only moves when the fake timer goes off, and a timer that goes off one
    /// Windows clock tick early the first time.
    fn run(due: Instant, start: Instant) -> (Instant, Vec<Duration>) {
        let clock = Cell::new(start);
        let waits = RefCell::new(Vec::new());
        futures::executor::block_on(wait_until(
            due,
            || clock.get(),
            |wait| {
                let early = if waits.borrow().is_empty() { Duration::from_micros(15_600).min(wait) } else { Duration::ZERO };
                waits.borrow_mut().push(wait);
                clock.set(clock.get() + wait - early);
                std::future::ready(())
            },
        ));
        (clock.get(), waits.into_inner())
    }

    #[test]
    fn a_timer_that_goes_off_early_is_waited_on_again() {
        let start = Instant::now();
        let due = start + Duration::from_millis(7000);
        let (ended, waits) = run(due, start);
        assert!(ended >= due, "resolved {:?} before the deadline", due - ended);
        assert_eq!(waits, [Duration::from_millis(7000), Duration::from_micros(15_600)]);
    }

    #[test]
    fn a_deadline_already_passed_resolves_at_once() {
        let start = Instant::now();
        let (ended, waits) = run(start - Duration::from_millis(1), start);
        assert_eq!((ended, waits), (start, vec![]));
        let (ended, waits) = run(start, start);
        assert_eq!((ended, waits), (start, vec![]));
    }

    #[test]
    fn a_countdown_keeps_what_was_left_through_a_pause() {
        let start = Instant::now();
        let s = Duration::from_secs;
        let mut c = Countdown::new(s(7), start, false);
        assert_eq!(c.due(), Some(start + s(7)));
        // 3 s shown, then hidden for a minute: 4 s left, never up while hidden.
        c.pause(start + s(3));
        assert_eq!((c.due(), c.left(start + s(63))), (None, s(4)));
        assert!(!c.is_up(start + s(63)));
        // A second pause or start changes nothing.
        c.pause(start + s(10));
        c.resume(start + s(63));
        c.resume(start + s(64));
        assert_eq!(c.due(), Some(start + s(67)));
        assert!(!c.is_up(start + s(66)) && c.is_up(start + s(67)));
    }

    #[test]
    fn a_countdown_begun_in_a_pause_waits_with_all_its_time() {
        let start = Instant::now();
        let s = Duration::from_secs;
        let mut c = Countdown::new(s(4), start, true);
        assert_eq!((c.due(), c.left(start + s(30))), (None, s(4)));
        c.resume(start + s(30));
        assert_eq!(c.due(), Some(start + s(34)));
    }

    #[test]
    fn a_timer_on_time_is_waited_on_once() {
        let start = Instant::now();
        let due = start + Duration::from_millis(10);
        let clock = Cell::new(start);
        let mut waits = 0;
        futures::executor::block_on(wait_until(
            due,
            || clock.get(),
            |wait| {
                waits += 1;
                clock.set(clock.get() + wait);
                std::future::ready(())
            },
        ));
        assert_eq!((clock.get(), waits), (due, 1));
    }
}
