//! `--demo list-perf`: times the list on a large mailbox. With `WAFT_LIST_PERF=1` the first
//! frame that draws the list is reported in milliseconds since `main` started; the demo then
//! switches mailboxes and folders and scrolls to the end of the list page after page, and
//! reports how long each took until the frame that shows the result. It prints
//! `[list-perf] done` and stays open, so the process's memory can be read (`footprint`).

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use gpui::{Context, Window};

use super::WaftApp;

static STARTED: OnceLock<Instant> = OnceLock::new();

thread_local! {
    /// What is being timed, since when, and the rows the list had then.
    static MARK: RefCell<Option<(String, Instant, usize)>> = const { RefCell::new(None) };
    static FIRST_FRAME: RefCell<bool> = const { RefCell::new(false) };
    /// `--demo list-perf-scroll`: when each list frame was drawn while the list scrolls.
    static SCROLL_FRAMES: RefCell<Option<Vec<Instant>>> = const { RefCell::new(None) };
}

/// Called first thing in `main`.
pub fn started() {
    STARTED.get_or_init(Instant::now);
}

/// With `WAFT_LIST_PERF=1`: when a step of the startup ended, in milliseconds since `main`
/// started, so the time to the first list frame can be told apart.
pub fn phase(step: &str) {
    if enabled() {
        let ms = STARTED.get().map_or(0., |t| t.elapsed().as_secs_f64() * 1000.);
        eprintln!("[list-perf] startup: {step} at {ms:.1} ms");
    }
}

fn enabled() -> bool {
    std::env::var_os("WAFT_LIST_PERF").is_some()
}

impl WaftApp {
    /// From `render_list`: the first list frame, and the end of what is being timed once the
    /// list shows its result.
    pub(super) fn perf_list_frame(&self) {
        if !enabled() {
            return;
        }
        if !FIRST_FRAME.with(|f| f.replace(true)) {
            let ms = STARTED.get().map_or(0., |t| t.elapsed().as_secs_f64() * 1000.);
            eprintln!("[list-perf] first list frame {ms:.1} ms ({} rows)", self.rows.len());
        }
        SCROLL_FRAMES.with(|f| {
            if let Some(frames) = f.borrow_mut().as_mut() {
                frames.push(Instant::now());
            }
        });
        let settled = self.perf_list_settled();
        MARK.with(|m| {
            let mut m = m.borrow_mut();
            let done = m.as_ref().is_some_and(|(name, _, rows)| settled && (!name.starts_with("load-more") || self.rows.len() > *rows));
            if done {
                let (name, at, _) = m.take().unwrap_or_else(|| (String::new(), Instant::now(), 0));
                eprintln!("[list-perf] {name} {:.1} ms ({} rows)", at.elapsed().as_secs_f64() * 1000., self.rows.len());
            }
        });
    }

    /// `--demo list-perf-scroll` (with `WAFT_LIST_PERF=1`): from the first list frame on, the
    /// list scrolls 12 px every 4 ms for 2 s, down and then back up, and the longest gaps
    /// between two list frames are printed: how long the UI thread was held (by a lock, a
    /// read, a layout) while the app starts.
    pub(super) fn list_perf_scroll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let tick = |ms: u64, cx: &mut gpui::AsyncWindowContext| cx.background_executor().timer(Duration::from_millis(ms));
            while !FIRST_FRAME.with(|f| *f.borrow()) {
                tick(1, cx).await;
            }
            let start = Instant::now();
            SCROLL_FRAMES.with(|f| *f.borrow_mut() = Some(vec![start]));
            while start.elapsed() < Duration::from_secs(2) {
                let dy = if start.elapsed() < Duration::from_secs(1) { 12. } else { -12. };
                this.update(cx, |app, cx| {
                    app.list_state.scroll_by(gpui::px(dy));
                    cx.notify();
                })?;
                tick(4, cx).await;
            }
            let frames = SCROLL_FRAMES.with(|f| f.borrow_mut().take()).unwrap_or_default();
            let since_main = |at: Instant| STARTED.get().map_or(0., |t| at.duration_since(*t).as_secs_f64() * 1000.);
            let mut gaps: Vec<(f64, f64)> =
                frames.windows(2).map(|w| ((w[1] - w[0]).as_secs_f64() * 1000., since_main(w[0]))).collect();
            gaps.sort_by(|a, b| b.0.total_cmp(&a.0));
            let longest: Vec<String> = gaps.iter().take(5).map(|(gap, at)| format!("{gap:.1} ms after {at:.0} ms")).collect();
            eprintln!(
                "[list-perf] scroll for 2 s from {:.0} ms: {} list frames, {} gaps over 50 ms, longest {}",
                since_main(start),
                frames.len().saturating_sub(1),
                gaps.iter().filter(|g| g.0 > 50.).count(),
                longest.join(", "),
            );
            eprintln!("[list-perf] done");
            anyhow::Ok(())
        })
        .detach();
    }

    fn perf_mark(&self, name: String) {
        MARK.with(|m| *m.borrow_mut() = Some((name, Instant::now(), self.rows.len())));
    }

    pub(super) fn list_perf_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let pause = |ms: u64, cx: &mut gpui::AsyncWindowContext| cx.background_executor().timer(Duration::from_millis(ms));
            pause(1500, cx).await;
            // Waits for the frame that ends the timing (or gives up after `limit`).
            async fn timed(cx: &mut gpui::AsyncWindowContext, limit: Duration) -> bool {
                let at = Instant::now();
                while MARK.with(|m| m.borrow().is_some()) {
                    if at.elapsed() > limit {
                        let name = MARK.with(|m| m.borrow_mut().take()).map(|m| m.0).unwrap_or_default();
                        eprintln!("[list-perf] {name}: nothing new after {} ms", limit.as_millis());
                        return false;
                    }
                    cx.background_executor().timer(Duration::from_millis(2)).await;
                }
                true
            }
            let accounts: Vec<String> = this.update(cx, |app, _| app.mailbox.accounts.iter().map(|a| a.id.clone()).collect())?;
            let label = this.update(cx, |app, _| {
                app.mailbox.folders.iter().find(|f| f.role == "label" && f.account_id == "acct-team").map(|f| (f.account_id.clone(), f.id.clone()))
            })?;
            for round in 0..3 {
                for account in accounts.iter().map(Some).chain([None]) {
                    this.update_in(cx, |app, window, cx| {
                        app.perf_mark(format!("switch account {} (round {round})", account.map_or("all", |a| a.as_str())));
                        app.select_account(account.cloned(), window, cx);
                        cx.notify();
                    })?;
                    timed(cx, Duration::from_secs(5)).await;
                    pause(150, cx).await;
                }
                for role in ["archive", "sent", "trash", "starred", "inbox"] {
                    this.update_in(cx, |app, _, cx| {
                        app.perf_mark(format!("switch folder {role} (round {round})"));
                        app.select_folder(role, None, cx);
                        cx.notify();
                    })?;
                    timed(cx, Duration::from_secs(5)).await;
                    pause(150, cx).await;
                }
                if let Some((account, id)) = &label {
                    this.update_in(cx, |app, window, cx| {
                        app.select_account(Some(account.clone()), window, cx);
                    })?;
                    pause(300, cx).await;
                    this.update_in(cx, |app, _, cx| {
                        app.perf_mark(format!("switch label {id} (round {round})"));
                        app.select_folder("label", Some(id.clone()), cx);
                        cx.notify();
                    })?;
                    timed(cx, Duration::from_secs(5)).await;
                    pause(150, cx).await;
                    this.update_in(cx, |app, window, cx| app.select_account(None, window, cx))?;
                    pause(300, cx).await;
                }
            }
            // The unified Inbox, scrolled to its end page after page.
            let pages: usize = std::env::var("WAFT_LIST_PERF_PAGES").ok().and_then(|p| p.parse().ok()).unwrap_or(40);
            for page in 0..pages {
                this.update_in(cx, |app, _, cx| {
                    app.perf_mark(format!("load-more page {}", page + 2));
                    // The list's end at its top (rows not drawn yet have no height, so
                    // `scroll_to_reveal_item` wouldn't get there).
                    let last = app.rows.len().saturating_sub(1);
                    app.list_state.scroll_to(gpui::ListOffset { item_ix: last, offset_in_item: gpui::px(0.) });
                    cx.notify();
                })?;
                if !timed(cx, Duration::from_secs(3)).await {
                    break;
                }
                pause(60, cx).await;
            }
            // Opening conversations (app/detail.rs): the time the UI thread spends in the open
            // itself, and until the reader shows it. Every fifth conversation (so the
            // neighbours read ahead are never the next one), without marking them read; the
            // first half read in place as before the window's first frame (the old way), the
            // second half in the background.
            let opens: usize = std::env::var("WAFT_LIST_PERF_OPENS").ok().and_then(|p| p.parse().ok()).unwrap_or(60);
            let ids: Vec<(String, u32)> = this.update(cx, |app, _| {
                app.settings.values.mark_read_on_open = false;
                app.mailbox.threads.iter().step_by(5).take(opens).map(|t| (t.id.clone(), t.message_count)).collect()
            })?;
            let mut times: [Vec<(f64, f64)>; 2] = [Vec::new(), Vec::new()];
            let mut showing = (0, Duration::ZERO);
            for (ix, (id, _)) in ids.iter().enumerate() {
                let in_place = ix < ids.len() / 2;
                if ix == ids.len() / 2 {
                    showing = this.update(cx, |app, _| app.detail.stats.get())?;
                }
                let started = Instant::now();
                let ui = this.update(cx, |app, cx| {
                    let at = Instant::now();
                    app.detail.painted = !in_place;
                    app.select_thread(id);
                    app.detail.painted = true;
                    cx.notify();
                    at.elapsed()
                })?;
                let limit = Instant::now();
                while !this.update(cx, |app, _| app.reader.thread.as_ref().is_some_and(|v| &v.thread_id == id))? {
                    if limit.elapsed() > Duration::from_secs(3) {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_millis(1)).await;
                }
                times[usize::from(!in_place)].push((ui.as_secs_f64() * 1000., started.elapsed().as_secs_f64() * 1000.));
                pause(220, cx).await;
            }
            let messages: u32 = ids.iter().map(|(_, n)| n).sum();
            let (asked, spent) = this.update(cx, |app, _| app.detail.stats.get())?;
            let (asked, spent) = (asked - showing.0, spent - showing.1);
            eprintln!(
                "[list-perf] background reads: {asked}, UI thread showing their results {:.2} ms each on average",
                spent.as_secs_f64() * 1000. / asked.max(1) as f64
            );
            for (name, t) in [("in place (old)", &times[0]), ("background", &times[1])] {
                let mut ui: Vec<f64> = t.iter().map(|x| x.0).collect();
                let mut shown: Vec<f64> = t.iter().map(|x| x.1).collect();
                ui.sort_by(f64::total_cmp);
                shown.sort_by(f64::total_cmp);
                let mid = |v: &[f64]| v.get(v.len() / 2).copied().unwrap_or(0.);
                let max = |v: &[f64]| v.last().copied().unwrap_or(0.);
                eprintln!(
                    "[list-perf] open {name}: {} opens, UI thread in the open median {:.2} ms (max {:.2}), shown after median {:.2} ms (max {:.2})",
                    t.len(), mid(&ui), max(&ui), mid(&shown), max(&shown)
                );
            }
            eprintln!("[list-perf] opens: {} conversations, {messages} messages", ids.len());
            let rows = this.update(cx, |app, _| app.rows.len())?;
            eprintln!("[list-perf] done: {rows} rows; pid {}", std::process::id());
            anyhow::Ok(())
        })
        .detach();
    }

    /// Whether the list shows what was last asked of it.
    fn perf_list_settled(&self) -> bool {
        self.list_settled()
    }
}
