//! `--demo thread-body-cache-e2e[:<n>]` (tests/body_cache_e2e.rs): reads `n` mails (default
//! 100) by opening the sample mailbox's conversations in turn, as clicks on their rows do, then
//! checks the bodies kept for reopening (`kept_bodies.rs`):
//!
//! - reopening the conversation shown before the last shows its bodies at once, none made
//!   again (no `BodyJob` asked for);
//! - no more than [`MAX_KEPT`] bodies are kept however many were read;
//! - trimming as 15 s after the window was hidden (`trim_inactive_caches`) keeps none.
//!
//! Prints the resident memory before, after the reads and after the trim, and how long the
//! last few conversations read take to show again, then `[body-cache-e2e] PASS` or
//! `[body-cache-e2e] FAIL: …`, and exits. Sample mode only.
//!
//! `<mode>` compares the memory and the reopening time without the caches: `all` (the default),
//! `nokept` (no laid-out bodies kept) or `none` (neither those nor the bodies read).

use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, WeakEntity, Window};

use super::kept_bodies::MAX_KEPT;
use crate::app::WaftApp;

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window went".to_owned()
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// This process's resident memory in MB (`ps -o rss=`, in KiB).
fn resident_mb() -> f64 {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().ok())
        .map_or(0.0, |kib| kib / 1024.0)
}

/// The heap in use in MB (every malloc zone's `size_in_use`): unlike the resident memory, it
/// goes down when memory is freed.
#[cfg(target_os = "macos")]
fn heap_mb() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct MallocStatistics {
        blocks_in_use: u32,
        size_in_use: usize,
        max_size_in_use: usize,
        size_allocated: usize,
    }
    unsafe extern "C" {
        fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut MallocStatistics);
    }
    let mut stats = MallocStatistics::default();
    // SAFETY: a null zone asks for the sum over every zone, written into `stats`.
    unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut stats) };
    stats.size_in_use as f64 / (1024. * 1024.)
}

#[cfg(not(target_os = "macos"))]
fn heap_mb() -> f64 {
    0.
}

/// Whether the conversation `id` is shown with every body it shows made.
fn shown(app: &WaftApp, id: &str) -> bool {
    app.reader.thread.as_ref().is_some_and(|v| {
        let flat = v.flat();
        v.thread_id == id && v.cards.iter().filter(|c| c.expanded || flat).all(|c| c.body.is_some() && !c.building)
    })
}

async fn open(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, id: &str) -> Step<()> {
    let target = id.to_owned();
    this.update(cx, |app, cx| {
        app.select_thread(&target);
        cx.notify();
    })
    .map_err(gone)?;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        if this.update(cx, |app, _| shown(app, id)).map_err(gone)? {
            // A frame or two to paint it, as a reader would see it.
            pause(cx, 40).await;
            return Ok(());
        }
        if Instant::now() > until {
            return Err(format!("{id} wasn't shown with its bodies within 10 s"));
        }
        pause(cx, 16).await;
    }
}

/// How long `id` takes to show again with every body made, in ms.
async fn reopen_ms(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, id: &str) -> Step<f64> {
    let target = id.to_owned();
    let started = Instant::now();
    let at_once = this
        .update(cx, |app, cx| {
            app.select_thread(&target);
            cx.notify();
            shown(app, &target)
        })
        .map_err(gone)?;
    if !at_once {
        let until = started + Duration::from_secs(10);
        while !this.update(cx, |app, _| shown(app, id)).map_err(gone)? {
            if Instant::now() > until {
                return Err(format!("{id} wasn't shown again within 10 s"));
            }
            pause(cx, 2).await;
        }
    }
    let ms = started.elapsed().as_secs_f64() * 1000.;
    pause(cx, 40).await;
    Ok(ms)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    All,
    NoKept,
    None,
}

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, reads: usize, mode: Mode) -> Step<()> {
    pause(cx, 2500).await;
    this.update(cx, |app, _| {
        if mode != Mode::All {
            app.reader.kept_bodies.borrow_mut().set_max(0);
        }
        if mode == Mode::None {
            app.mailbox.bodies.borrow_mut().set_limits(0, 0);
        }
    })
    .map_err(gone)?;
    let ids: Vec<String> = this.update(cx, |app, _| app.mailbox.threads.iter().map(|t| t.id.clone()).collect()).map_err(gone)?;
    if ids.len() < 3 {
        return Err(format!("{} conversations in the sample mailbox; at least 3 needed", ids.len()));
    }
    let (start, heap_start) = (resident_mb(), heap_mb());
    for i in 0..reads {
        open(this, cx, &ids[i % ids.len()]).await?;
    }
    pause(cx, 300).await;
    let (after, heap_after) = (resident_mb(), heap_mb());
    let kept = this.update(cx, |app, _| app.reader.kept_bodies.borrow().len()).map_err(gone)?;
    if kept > MAX_KEPT {
        return Err(format!("{kept} bodies kept, more than {MAX_KEPT}"));
    }
    // The last few conversations read, opened again newest first (the one open now aside).
    let mut times = Vec::new();
    for back in 2..=5usize.min(ids.len()) {
        let id = ids[(reads + ids.len() - back) % ids.len()].clone();
        times.push(reopen_ms(this, cx, &id).await?);
    }
    // The conversation read last, open again, so the one before it is the next check's.
    open(this, cx, &ids[(reads + ids.len() - 1) % ids.len()]).await?;
    let mut sorted = times.clone();
    sorted.sort_by(f64::total_cmp);
    let median = sorted[sorted.len() / 2];
    let label = match mode {
        Mode::All => "all",
        Mode::NoKept => "nokept",
        Mode::None => "none",
    };
    println!(
        "[body-cache-e2e] mode {label}: {reads} mails read, resident {start:.1} → {after:.1} MB ({:+.1} MB), heap {heap_start:.1} → {heap_after:.1} MB ({:+.1} MB); reopening {:?} ms, median {median:.1} ms",
        after - start,
        heap_after - heap_start,
        times.iter().map(|t| (t * 10.).round() / 10.).collect::<Vec<_>>()
    );
    if mode != Mode::All {
        return Ok(());
    }
    // The conversation before the last, opened again: its bodies at once, none made again.
    let previous = ids[(reads + ids.len() - 2) % ids.len()].clone();
    let (reused, builds) = this
        .update(cx, |app, cx| {
            let builds = app.reader.builds.get();
            app.select_thread(&previous);
            cx.notify();
            (shown(app, &previous), app.reader.builds.get() - builds)
        })
        .map_err(gone)?;
    if !reused || builds != 0 {
        return Err(format!("{previous} opened again: shown at once {reused}, {builds} bodies made again"));
    }
    pause(cx, 200).await;
    let (still_open, history) = this
        .update(cx, |app, _| {
            app.trim_reader_history();
            (shown(app, &previous), app.reader.kept_bodies.borrow().len())
        })
        .map_err(gone)?;
    if !still_open || history > 2 {
        return Err(format!("paused on {previous}: still visible {still_open}, {history} offscreen layouts"));
    }
    let (kept_trimmed, open_ids) = this
        .update(cx, |app, _| {
            app.trim_inactive_caches();
            let open: Vec<String> = app.reader.thread.iter().flat_map(|v| v.cards.iter().map(|c| c.msg.id.clone())).collect();
            (app.reader.kept_bodies.borrow().len(), open)
        })
        .map_err(gone)?;
    if kept_trimmed != 0 {
        return Err(format!("{kept_trimmed} bodies kept after the trim, none should be ({} open)", open_ids.len()));
    }
    pause(cx, 500).await;
    let (trimmed, heap_trimmed) = (resident_mb(), heap_mb());
    // Everything kept let go, as on memory pressure: what the caches held.
    this.update(cx, |app, _| app.drop_body_caches()).map_err(gone)?;
    pause(cx, 300).await;
    let heap_dropped = heap_mb();
    println!("[body-cache-e2e] heap {heap_trimmed:.1} MB after the trim, {heap_dropped:.1} MB with the caches dropped");
    println!(
        "[body-cache-e2e] {reads} mails read: resident {start:.1} MB before, {after:.1} MB after ({:+.1} MB), {trimmed:.1} MB after the trim; {kept} bodies kept, {kept_trimmed} after the trim",
        after - start
    );
    Ok(())
}

impl WaftApp {
    pub(super) fn body_cache_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let mut parts = demo.split(':').skip(1);
        let reads: Option<usize> = parts.next().and_then(|n| n.parse().ok());
        let mode = match parts.next() {
            Some("nokept") => Mode::NoKept,
            Some("none") => Mode::None,
            _ => Mode::All,
        };
        if self.mailbox.core.is_some() {
            println!("[body-cache-e2e] FAIL: sample mode only (no --data-dir)");
            std::process::exit(1);
        }
        let reads = reads.unwrap_or(100);
        cx.spawn_in(window, async move |this, cx| match run(&this, cx, reads, mode).await {
            Ok(()) => {
                println!("[body-cache-e2e] PASS");
                std::process::exit(0);
            }
            Err(e) => {
                println!("[body-cache-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}
