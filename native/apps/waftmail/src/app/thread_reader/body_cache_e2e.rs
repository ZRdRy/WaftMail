//! `--demo thread-body-cache-e2e[:<n>]` (tests/body_cache_e2e.rs): reads `n` mails (default
//! 100) by opening the sample mailbox's conversations in turn, as clicks on their rows do, then
//! checks the bodies kept for reopening (`kept_bodies.rs`):
//!
//! - reopening the conversation shown before the last shows its bodies at once, none made
//!   again (no `BodyJob` asked for);
//! - no more than [`MAX_KEPT`] bodies are kept however many were read;
//! - trimming as 15 s after the window was hidden (`trim_inactive_caches`) keeps only the open
//!   conversation's.
//!
//! Prints the resident memory before, after the reads and after the trim, then
//! `[body-cache-e2e] PASS` or `[body-cache-e2e] FAIL: …`, and exits. Sample mode only.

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

async fn run(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, reads: usize) -> Step<()> {
    pause(cx, 2500).await;
    let ids: Vec<String> = this.update(cx, |app, _| app.mailbox.threads.iter().map(|t| t.id.clone()).collect()).map_err(gone)?;
    if ids.len() < 3 {
        return Err(format!("{} conversations in the sample mailbox; at least 3 needed", ids.len()));
    }
    let start = resident_mb();
    for i in 0..reads {
        open(this, cx, &ids[i % ids.len()]).await?;
    }
    let after = resident_mb();
    let kept = this.update(cx, |app, _| app.reader.kept_bodies.borrow().len()).map_err(gone)?;
    if kept > MAX_KEPT {
        return Err(format!("{kept} bodies kept, more than {MAX_KEPT}"));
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
    let (kept_trimmed, open_ids) = this
        .update(cx, |app, _| {
            app.trim_inactive_caches();
            let open: Vec<String> = app.reader.thread.iter().flat_map(|v| v.cards.iter().map(|c| c.msg.id.clone())).collect();
            (app.reader.kept_bodies.borrow().len(), open)
        })
        .map_err(gone)?;
    if kept_trimmed > open_ids.len() {
        return Err(format!("{kept_trimmed} bodies kept after the trim, the open conversation has {}", open_ids.len()));
    }
    pause(cx, 500).await;
    let trimmed = resident_mb();
    println!(
        "[body-cache-e2e] {reads} mails read: resident {start:.1} MB before, {after:.1} MB after ({:+.1} MB), {trimmed:.1} MB after the trim; {kept} bodies kept, {kept_trimmed} after the trim",
        after - start
    );
    Ok(())
}

impl WaftApp {
    pub(super) fn body_cache_e2e(&mut self, reads: Option<usize>, window: &mut Window, cx: &mut gpui::Context<Self>) {
        if self.mailbox.core.is_some() {
            println!("[body-cache-e2e] FAIL: sample mode only (no --data-dir)");
            std::process::exit(1);
        }
        let reads = reads.unwrap_or(100);
        cx.spawn_in(window, async move |this, cx| match run(&this, cx, reads).await {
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
