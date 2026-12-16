//! `--demo thread-open-timing[:<n>]`: how opening mail weighs on the UI thread. For each open
//! it prints the time the UI thread spent making, laying out and preparing bodies
//! (`waftmail_mail_view::take_body_time`), the time from the open to the body's first paint,
//! and the gaps between frames while it opened (the window draws every frame for a second
//! after each open, so a frame the UI thread was too busy for shows as a longer gap).
//!
//! - With `WAFT_TIMING_FRAMES=<dir>`: the reader samples `<dir>/*.light.html` (the frames
//!   `scripts/compare.sh` compares) are shown in turn as the open conversation's last body,
//!   `n` rounds (default 1).
//! - Otherwise: the first `n` conversations of the list (default 40) are selected in turn, as
//!   a click on each row does.
//!
//! Ends with `[open-timing] summary …` and exits.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{AsyncWindowContext, WeakEntity, Window};

use crate::app::WaftApp;

/// How long frames are recorded after each open.
const WATCH: Duration = Duration::from_millis(1000);

/// Records when each frame is drawn until `until`, asking for one every frame.
fn record_frames(frames: Rc<RefCell<Vec<Instant>>>, until: Instant, window: &mut Window) {
    window.on_next_frame(move |window, _| {
        let now = Instant::now();
        frames.borrow_mut().push(now);
        if now < until {
            window.refresh();
            record_frames(frames, until, window);
        }
    });
    window.refresh();
}

/// Frames missed at `hz`: each gap longer than a frame and a half counts the frames it spans
/// beyond the first.
fn missed(gaps: &[f64], hz: f64) -> usize {
    let frame = 1000.0 / hz;
    gaps.iter().map(|g| if *g > frame * 1.5 { (g / frame).round() as usize - 1 } else { 0 }).sum()
}

fn percentile(values: &[f64], p: f64) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    if v.is_empty() {
        return 0.0;
    }
    v[((v.len() - 1) as f64 * p).round() as usize]
}

struct Open {
    ui: f64,
    paint: Option<f64>,
    worst: f64,
    missed60: usize,
    missed120: usize,
}

/// The first paint of the body opened last: the conversation's last card, or the one opened at.
fn painted_after(app: &WaftApp, since: Instant, card: Option<usize>) -> Option<Instant> {
    let view = app.reader.thread.as_ref()?;
    let card = match card {
        Some(ix) => view.cards.get(ix)?,
        None => {
            if app.selected.as_deref() != Some(view.thread_id.as_str()) {
                return None;
            }
            app.primary_card()?
        }
    };
    card.body.as_ref()?.borrow().first_painted().filter(|t| *t >= since)
}

async fn measure(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    name: &str,
    card: Option<usize>,
    open: impl FnOnce(&mut WaftApp, &mut gpui::Context<WaftApp>),
) -> Option<Open> {
    let frames = Rc::new(RefCell::new(Vec::new()));
    let started = Instant::now();
    let recorder = frames.clone();
    this.update_in(cx, move |app, window, cx| {
        waftmail_mail_view::take_body_time();
        record_frames(recorder, started + WATCH, window);
        open(app, cx);
        cx.notify();
    })
    .ok()?;
    let mut paint = None;
    while started.elapsed() < WATCH {
        cx.background_executor().timer(Duration::from_millis(4)).await;
        if paint.is_none() {
            paint = this.update_in(cx, |app, _, _| painted_after(app, started, card)).ok()?;
        }
    }
    // A body that took longer than the watch.
    while paint.is_none() && started.elapsed() < Duration::from_secs(10) {
        cx.background_executor().timer(Duration::from_millis(10)).await;
        paint = this.update_in(cx, |app, _, _| painted_after(app, started, card)).ok()?;
    }
    let ui = this.update_in(cx, |_, _, _| waftmail_mail_view::take_body_time()).ok()?;
    let frames = frames.borrow();
    let mut gaps: Vec<f64> = frames.windows(2).map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0).collect();
    // The first frame after the open counts from the open.
    if let Some(first) = frames.first() {
        gaps.insert(0, (*first - started).as_secs_f64() * 1000.0);
    }
    let result = Open {
        ui: ui.as_secs_f64() * 1000.0,
        paint: paint.map(|p| (p - started).as_secs_f64() * 1000.0),
        worst: gaps.iter().cloned().fold(0.0, f64::max),
        missed60: missed(&gaps, 60.0),
        missed120: missed(&gaps, 120.0),
    };
    println!(
        "[open-timing] {name}: ui {:.1}ms, first paint {}, worst frame {:.1}ms, missed {} at 60Hz, {} at 120Hz ({} frames)",
        result.ui,
        result.paint.map_or("none".to_owned(), |p| format!("{p:.1}ms")),
        result.worst,
        result.missed60,
        result.missed120,
        frames.len()
    );
    Some(result)
}

impl WaftApp {
    pub(super) fn open_timing(&mut self, rounds: Option<usize>, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let samples: Option<Vec<(String, String)>> = std::env::var_os("WAFT_TIMING_FRAMES").map(|dir| {
            let mut files: Vec<_> = std::fs::read_dir(dir)
                .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect())
                .unwrap_or_default();
            files.retain(|p| p.to_string_lossy().ends_with(".light.html"));
            files.sort();
            files
                .iter()
                .filter_map(|p| {
                    let name = p.file_name()?.to_string_lossy().trim_end_matches(".light.html").to_owned();
                    Some((name, std::fs::read_to_string(p).ok()?))
                })
                .collect()
        });
        let ids: Vec<String> = self.mailbox.threads.iter().map(|t| t.id.clone()).collect();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(3000)).await;
            let mut opens = Vec::new();
            match samples {
                Some(samples) => {
                    for round in 0..rounds.unwrap_or(1) {
                        for (name, html) in &samples {
                            let last = this
                                .update_in(cx, |app, _, _| app.reader.thread.as_ref().map(|v| v.cards.len().saturating_sub(1)))
                                .ok()
                                .flatten();
                            let Some(last) = last else { break };
                            let html = html.clone();
                            let label = format!("{round}/{name}");
                            let open = measure(&this, cx, &label, Some(last), move |app, _| {
                                let Some(mut view) = app.reader.thread.take() else { return };
                                if let Some(card) = view.cards.get_mut(last) {
                                    card.html = Some(html);
                                    app.rebuild_card_body(card);
                                }
                                app.reader.thread = Some(view);
                            })
                            .await;
                            opens.extend(open);
                        }
                    }
                }
                None => {
                    for id in ids.iter().take(rounds.unwrap_or(40)) {
                        let id = id.clone();
                        let label = id.clone();
                        let open = measure(&this, cx, &label, None, move |app, _| app.select_thread(&id)).await;
                        opens.extend(open);
                    }
                }
            }
            let ui: Vec<f64> = opens.iter().map(|o| o.ui).collect();
            let paint: Vec<f64> = opens.iter().filter_map(|o| o.paint).collect();
            let worst: Vec<f64> = opens.iter().map(|o| o.worst).collect();
            println!(
                "[open-timing] summary: {} opens; ui median {:.1}ms p90 {:.1}ms max {:.1}ms; first paint median {:.1}ms p90 {:.1}ms max {:.1}ms ({} painted); worst frame median {:.1}ms max {:.1}ms; missed {} frames at 60Hz, {} at 120Hz",
                opens.len(),
                percentile(&ui, 0.5),
                percentile(&ui, 0.9),
                percentile(&ui, 1.0),
                percentile(&paint, 0.5),
                percentile(&paint, 0.9),
                percentile(&paint, 1.0),
                paint.len(),
                percentile(&worst, 0.5),
                percentile(&worst, 1.0),
                opens.iter().map(|o| o.missed60).sum::<usize>(),
                opens.iter().map(|o| o.missed120).sum::<usize>(),
            );
            std::process::exit(0);
        })
        .detach();
    }
}
