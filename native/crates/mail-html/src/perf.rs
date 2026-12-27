//! Timing marks for the reading path, the native counterpart of `src/lib/perf.ts` (User Timing
//! marks and measures that show in the web inspector's timeline).
//!
//! Off by default: with `WAFT_PERF` and `WAFT_PERF_TRACE` unset nothing is timed, recorded or
//! printed, and each call costs one load of a cached flag. With either set, the most recent 200
//! measures of each name are kept, readable with [`measures`]
//! (`performance.getEntriesByName(name, "measure")`), and each goes to `tracing` under the
//! target [`TARGET`]: a measure as an event (`measure`, `ms`), a mark as a span open from the
//! mark until it is measured (`waft:mark`, closed by [`measure_from_mark`]). `WAFT_PERF=1` also
//! prints each measure to stderr as `[perf] <name> <ms>ms`; `WAFT_PERF_TRACE` has the app
//! write the spans and events to a file (apps/waftmail/src/perf_trace.rs). Nothing depends on
//! them.
//!
//! The names are the desktop's, so both clients' timings line up:
//! - `waft:sanitize`: the sanitizer (`sanitize_email_html`);
//! - `waft:dark-layer2`: the second of its two dark-mode passes, where a document is made as there
//!   (`MailDocument::apply_dark_luminance_inversion`);
//! - `waft:mail-measure`: fitting the body to its column and measuring its height
//!   (`MailDocument::layout`, the frame's `measureNow` and `recomputeScale`);
//! - `waft:mail-frame-load`: from the reader document being built to the body ready to paint
//!   (the frame's `srcDoc` to its `load`);
//! - `waft:thread-open-to-body`: from the `waft:thread-open` mark (a conversation selected) to
//!   its body's first paint.
//!
//! And steps the desktop has no name for, as WebKit does them out of sight:
//! `waft:mail-parse` (parsing and the first style pass), `waft:dark` (giving a mail its colours
//! for the dark reader), `waft:mail-scene` (recording the paint commands), `waft:mail-prepare`
//! (preparing them for the painter) and `waft:mail-paint` (one frame's drawing of a body).

use std::collections::{HashMap, VecDeque};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// `MAX_MEASURES_PER_NAME`.
const MAX_MEASURES_PER_NAME: usize = 200;

/// The `tracing` target of the timing spans and events, here and in the app and the core.
pub const TARGET: &str = "waft_perf";

fn env_on(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty() && v != "0")
}

/// `WAFT_PERF`: measures printed to stderr.
static PRINTED: LazyLock<bool> = LazyLock::new(|| env_on("WAFT_PERF"));
static ENABLED: LazyLock<bool> = LazyLock::new(|| *PRINTED || env_on("WAFT_PERF_TRACE"));

#[derive(Default)]
struct Timeline {
    marks: HashMap<&'static str, Instant>,
    /// Each mark's span, closed when the mark is measured or replaced.
    spans: HashMap<&'static str, tracing::Span>,
    measures: HashMap<&'static str, VecDeque<Duration>>,
}

static TIMELINE: LazyLock<Mutex<Timeline>> = LazyLock::new(Default::default);

/// Whether marks are recorded (`WAFT_PERF`).
pub fn enabled() -> bool {
    *ENABLED
}

/// `perfNow()`: the time now when marks are recorded, `None` otherwise.
pub fn now() -> Option<Instant> {
    enabled().then(Instant::now)
}

/// `perfMark(name)`: records the moment under `name`, replacing the previous one.
pub fn mark(name: &'static str) {
    if enabled() {
        if let Ok(mut t) = TIMELINE.lock() {
            t.marks.insert(name, Instant::now());
            let span = tracing::trace_span!(target: TARGET, "waft:mark", mark = name, measure = tracing::field::Empty);
            t.spans.insert(name, span);
        }
    }
}

fn record(name: &'static str, spent: Duration) {
    record_as(name, spent, true);
}

/// `event`: the measure also goes to `tracing` as an event (not when the mark's span, closed
/// with it, already stands for it).
fn record_as(name: &'static str, spent: Duration, event: bool) {
    if let Ok(mut t) = TIMELINE.lock() {
        let kept = t.measures.entry(name).or_default();
        if kept.len() == MAX_MEASURES_PER_NAME {
            kept.pop_front();
        }
        kept.push_back(spent);
    }
    let ms = spent.as_secs_f64() * 1000.0;
    if event {
        tracing::trace!(target: TARGET, measure = name, ms);
    }
    if *PRINTED {
        eprintln!("[perf] {name} {ms:.2}ms");
    }
}

/// `perfMeasureSince(name, start)`: a measure from `start` (from [`now`]) until now.
pub fn measure_since(name: &'static str, start: Option<Instant>) {
    if let Some(start) = start.filter(|_| enabled()) {
        record(name, start.elapsed());
    }
}

/// `perfMeasureFromMark(name, mark)`: a measure from the mark until now, then the mark is
/// removed, so each mark is measured once. Nothing without the mark.
pub fn measure_from_mark(name: &'static str, mark: &'static str) {
    if !enabled() {
        return;
    }
    let (start, span) = TIMELINE.lock().map(|mut t| (t.marks.remove(mark), t.spans.remove(mark))).unwrap_or_default();
    if let Some(start) = start {
        record_as(name, start.elapsed(), span.is_none());
    }
    // The mark's span ends here, named for what it measured.
    if let Some(span) = span {
        span.record("measure", name);
    }
}

/// A measure from the mark until now that leaves the mark in place, for a native step on the
/// way to the mark's own measure (`waft:thread-open-to-body-made` before the desktop's
/// `waft:thread-open-to-body`, which [`measure_from_mark`] takes). Nothing without the mark.
pub fn measure_to_here(name: &'static str, mark: &'static str) {
    if !enabled() {
        return;
    }
    let start = TIMELINE.lock().ok().and_then(|t| t.marks.get(mark).copied());
    if let Some(start) = start {
        record(name, start.elapsed());
    }
}

/// `perfTime(name, task)`: runs `task` and records how long it took.
pub fn time<T>(name: &'static str, task: impl FnOnce() -> T) -> T {
    let start = now();
    let out = task();
    measure_since(name, start);
    out
}

/// The kept measures of `name`, oldest first (empty while marks are off).
pub fn measures(name: &str) -> Vec<Duration> {
    TIMELINE.lock().map(|t| t.measures.get(name).map(|m| m.iter().copied().collect()).unwrap_or_default()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_recorded_while_off() {
        // The test runs without WAFT_PERF (the scripts never set it for tests).
        if enabled() {
            return;
        }
        mark("waft:test-open");
        assert_eq!(time("waft:test-step", || 7), 7);
        measure_since("waft:test-step", now());
        measure_from_mark("waft:test-open-to", "waft:test-open");
        assert!(measures("waft:test-step").is_empty());
        assert!(measures("waft:test-open-to").is_empty());
        measure_to_here("waft:test-open-on", "waft:test-open");
        assert!(measures("waft:test-open-on").is_empty());
        assert!(now().is_none());
    }

    #[test]
    fn measures_are_kept_per_name_up_to_the_limit() {
        for i in 0..(MAX_MEASURES_PER_NAME + 5) {
            record("waft:test-kept", Duration::from_micros(i as u64));
        }
        let kept = measures("waft:test-kept");
        assert_eq!(kept.len(), MAX_MEASURES_PER_NAME);
        assert_eq!(kept[0], Duration::from_micros(5));
    }
}
