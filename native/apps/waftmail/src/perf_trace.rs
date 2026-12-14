//! `WAFT_PERF_TRACE=<file>` (or `-` for stderr): the timing spans and events of the target
//! `waft_perf` written one JSON object per line, for the benchmark and for reading by hand.
//! The native counterpart of reading `performance.getEntriesByType("measure")` in the app.
//!
//! The spans: `waft:list-query` (a page of the list read), `waft:thread-detail` (a
//! conversation's messages read), `waft:body-read` (a stored body read), `waft:body-make` (a
//! body sanitized and laid out off the main thread), `waft:sync` (a sync asked for, until it
//! answered) and `waft:mark` (from `waft:thread-open`, a conversation selected, to its first
//! body painted, `measure` `waft:thread-open-to-body`), and `waft:sync-round` (one account's
//! sync, asked for or scheduled, from its status turning `syncing` until it is no longer
//! syncing or writing; [`sync_status`]). The events: every `waft:*` measure of
//! crates/mail-html/src/perf.rs (`waft:mail-measure`, `waft:mail-frame-load`, …).
//!
//! A line: `{"at":<epoch ms the span began>,"name":"waft:sync","ms":812.4,"fields":{…}}`.
//!
//! Unset, no subscriber is installed: `tracing` then skips each span and event at its call site
//! on one load of a static level, and crates/mail-html's measures aren't even taken.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::subscriber::Interest;
use tracing::{Event, Metadata, Subscriber};

use waftmail_mail_html::perf::TARGET;

thread_local! {
    /// The sync round under way for each account.
    static ROUNDS: RefCell<HashMap<String, tracing::Span>> = RefCell::new(HashMap::new());
}

/// An account's sync status as the mail code reported it (`waftmail://sync-status`, which
/// scheduled and asked-for syncs alike report): a `waft:sync-round` span opens as it starts
/// syncing and closes, with the state it ended in, once it is neither syncing nor writing.
pub fn sync_status(account_id: &str, state: &str) {
    if !waftmail_mail_html::perf::enabled() {
        return;
    }
    let busy = state == "syncing" || state == "writing";
    ROUNDS.with(|rounds| {
        let mut rounds = rounds.borrow_mut();
        if busy {
            rounds.entry(account_id.to_owned()).or_insert_with(|| {
                tracing::trace_span!(target: "waft_perf", "waft:sync-round", account = account_id, ended = tracing::field::Empty)
            });
        } else if let Some(span) = rounds.remove(account_id) {
            span.record("ended", state);
        }
    });
}

/// Installs the writer when `WAFT_PERF_TRACE` names where to write. Called first in `main`.
pub fn install() {
    let Some(to) = std::env::var_os("WAFT_PERF_TRACE").filter(|v| !v.is_empty() && v != "0") else { return };
    let out: Box<dyn Write + Send> = if to == "-" {
        Box::new(std::io::stderr())
    } else {
        match std::fs::OpenOptions::new().create(true).append(true).open(&to) {
            Ok(file) => Box::new(file),
            Err(e) => {
                eprintln!("[perf] WAFT_PERF_TRACE: can't write {}: {e}", to.to_string_lossy());
                return;
            }
        }
    };
    let _ = tracing::subscriber::set_global_default(PerfTrace::new(out));
}

struct Open {
    name: &'static str,
    fields: Vec<(&'static str, String)>,
    began: Instant,
    refs: usize,
}

struct PerfTrace {
    next: AtomicU64,
    open: Mutex<HashMap<u64, Open>>,
    out: Mutex<Box<dyn Write + Send>>,
}

/// The fields of a span or event, as text.
struct Fields<'a>(&'a mut Vec<(&'static str, String)>);

impl Visit for Fields<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.set(field.name(), value.to_owned());
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.set(field.name(), format!("{value:?}"));
    }
}

impl Fields<'_> {
    fn set(&mut self, name: &'static str, value: String) {
        match self.0.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => self.0.push((name, value)),
        }
    }
}

fn epoch_ms(at: Instant) -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.);
    now - at.elapsed().as_secs_f64() * 1000.
}

/// One line of the trace.
fn line(at: f64, name: &str, ms: f64, fields: &[(&'static str, String)]) -> String {
    let fields: Vec<String> = fields.iter().map(|(k, v)| format!("{}:{}", json(k), json(v))).collect();
    format!("{{\"at\":{at:.1},\"name\":{},\"ms\":{ms:.3},\"fields\":{{{}}}}}", json(name), fields.join(","))
}

fn json(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl PerfTrace {
    fn new(out: Box<dyn Write + Send>) -> PerfTrace {
        PerfTrace { next: AtomicU64::new(1), open: Mutex::new(HashMap::new()), out: Mutex::new(out) }
    }

    fn write(&self, text: String) {
        if let Ok(mut out) = self.out.lock() {
            let _ = writeln!(out, "{text}");
            let _ = out.flush();
        }
    }
}

impl Subscriber for PerfTrace {
    fn register_callsite(&self, meta: &'static Metadata<'static>) -> Interest {
        if meta.target() == TARGET {
            Interest::always()
        } else {
            Interest::never()
        }
    }

    fn enabled(&self, meta: &Metadata<'_>) -> bool {
        meta.target() == TARGET
    }

    fn max_level_hint(&self) -> Option<tracing::level_filters::LevelFilter> {
        Some(tracing::level_filters::LevelFilter::TRACE)
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut fields = Vec::new();
        span.record(&mut Fields(&mut fields));
        if let Ok(mut open) = self.open.lock() {
            open.insert(id, Open { name: span.metadata().name(), fields, began: Instant::now(), refs: 1 });
        }
        Id::from_u64(id)
    }

    fn record(&self, span: &Id, values: &Record<'_>) {
        if let Ok(mut open) = self.open.lock() {
            if let Some(o) = open.get_mut(&span.into_u64()) {
                values.record(&mut Fields(&mut o.fields));
            }
        }
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Vec::new();
        event.record(&mut Fields(&mut fields));
        // A measure taken by crates/mail-html: it ended now and lasted `ms`.
        let name = fields.iter().find(|(k, _)| *k == "measure").map(|(_, v)| v.clone());
        let ms = fields.iter().find(|(k, _)| *k == "ms").and_then(|(_, v)| v.parse::<f64>().ok());
        if let (Some(name), Some(ms)) = (name, ms) {
            let at = epoch_ms(Instant::now()) - ms;
            fields.retain(|(k, _)| *k != "measure" && *k != "ms");
            self.write(line(at, &name, ms, &fields));
        }
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}

    fn clone_span(&self, id: &Id) -> Id {
        if let Ok(mut open) = self.open.lock() {
            if let Some(o) = open.get_mut(&id.into_u64()) {
                o.refs += 1;
            }
        }
        id.clone()
    }

    fn try_close(&self, id: Id) -> bool {
        let closed = {
            let Ok(mut open) = self.open.lock() else { return false };
            let Some(o) = open.get_mut(&id.into_u64()) else { return false };
            o.refs -= 1;
            if o.refs > 0 {
                return false;
            }
            open.remove(&id.into_u64())
        };
        if let Some(o) = closed {
            let ms = o.began.elapsed().as_secs_f64() * 1000.;
            // A mark replaced before it was measured measured nothing.
            if o.name == "waft:mark" {
                if let Some((_, measure)) = o.fields.iter().find(|(k, _)| *k == "measure") {
                    let fields: Vec<_> = o.fields.iter().filter(|(k, _)| *k != "measure").cloned().collect();
                    self.write(line(epoch_ms(o.began), measure, ms, &fields));
                }
            } else {
                self.write(line(epoch_ms(o.began), o.name, ms, &o.fields));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A writer the test can read back.
    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn spans_and_measures_are_written_as_lines_and_other_targets_are_not() {
        let buffer = Buffer::default();
        let trace = PerfTrace::new(Box::new(buffer.clone()));
        tracing::subscriber::with_default(trace, || {
            {
                let _list = tracing::trace_span!(target: "waft_perf", "waft:list-query", folder = "inbox", limit = 150).entered();
            }
            // A span held by two handles ends when the last goes.
            let mark = tracing::trace_span!(target: "waft_perf", "waft:mark", mark = "waft:thread-open", measure = tracing::field::Empty);
            let copy = mark.clone();
            drop(mark);
            copy.record("measure", "waft:thread-open-to-body");
            drop(copy);
            // Replaced before it was measured: nothing.
            drop(tracing::trace_span!(target: "waft_perf", "waft:mark", mark = "waft:thread-open", measure = tracing::field::Empty));
            tracing::trace!(target: "waft_perf", measure = "waft:mail-measure", ms = 2.5);
            tracing::error!("not a timing");
            drop(tracing::info_span!("other"));
        });
        let text = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(lines[0].contains("\"name\":\"waft:list-query\"") && lines[0].contains("\"folder\":\"inbox\"") && lines[0].contains("\"limit\":\"150\""), "{text}");
        assert!(lines[1].contains("\"name\":\"waft:thread-open-to-body\"") && lines[1].contains("\"mark\":\"waft:thread-open\""), "{text}");
        assert!(lines[2].contains("\"name\":\"waft:mail-measure\"") && lines[2].contains("\"ms\":2.500"), "{text}");
    }

    #[test]
    fn text_is_escaped_for_json() {
        assert_eq!(json("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}
