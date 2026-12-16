//! `--demo bench:<scenario>`: the benchmark driver that `scripts/bench/run.py` launches, the
//! native half of `scripts/bench/PROTOCOL.md` (the desktop app gets the same driver from the
//! benchmark copy's patch). Benchmark-only: it does what a user's input does (J, T, ⌘N, ⌘,
//! through the keymap; a row or sidebar pick through the same calls a click makes) and prints
//! `[bench] <epoch ms> <event> k=v …` lines on stderr. It never quits by itself.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::channel::oneshot;
use gpui::{px, App, AsyncApp, AsyncWindowContext, Context, WeakEntity, Window, WindowId};

use super::WaftApp;

type Step<T> = Result<T, String>;

fn epoch_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0., |d| d.as_secs_f64() * 1000.)
}

/// An `Instant` of the past on the wall clock.
fn epoch_of(at: Instant) -> f64 {
    epoch_ms() - at.elapsed().as_secs_f64() * 1000.
}

fn log_at(at: f64, event: &str, fields: &str) {
    if fields.is_empty() {
        eprintln!("[bench] {at:.1} {event}");
    } else {
        eprintln!("[bench] {at:.1} {event} {fields}");
    }
}

fn log(event: &str, fields: &str) {
    log_at(epoch_ms(), event, fields);
}

#[derive(Default, Clone)]
struct Plan {
    complex: String,
    simple: String,
    images: Vec<String>,
    translate: Vec<String>,
    accounts: Vec<String>,
}

fn read_plan() -> Plan {
    let Some(path) = std::env::var_os("WAFT_BENCH_PLAN") else { return Plan::default() };
    let json: serde_json::Value = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let list = |key: &str| -> Vec<String> {
        json[key].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default()
    };
    Plan {
        complex: json["complex"].as_str().unwrap_or_default().to_owned(),
        simple: json["simple"].as_str().unwrap_or_default().to_owned(),
        images: list("images"),
        translate: list("translate"),
        accounts: list("accounts"),
    }
}

/// What a frame watch looks for: the event's time once it is there.
type Probe = Rc<dyn Fn(&WaftApp, &Window, f64) -> Option<f64>>;

/// Checks `probe` at the start of every frame of this window until it answers.
fn watch(window: &Window, this: WeakEntity<WaftApp>, probe: Probe, tx: oneshot::Sender<f64>) {
    window.on_next_frame(move |window, cx| {
        let now = epoch_ms();
        let Some(app) = this.upgrade() else { return };
        match probe(app.read(cx), window, now) {
            Some(at) => {
                let _ = tx.send(at);
            }
            None if tx.is_canceled() => {}
            None => watch(window, this, probe, tx),
        }
    });
}

async fn pause(cx: &mut AsyncWindowContext, ms: u64) {
    cx.background_executor().timer(Duration::from_millis(ms)).await;
}

/// The time of the first frame at which `probe` answers, or an error after `limit`.
async fn frame_when(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    limit: Duration,
    probe: impl Fn(&WaftApp, &Window, f64) -> Option<f64> + 'static,
) -> Step<f64> {
    let (tx, mut rx) = oneshot::channel();
    let probe: Probe = Rc::new(probe);
    let weak = this.clone();
    cx.update(|window, _| watch(window, weak, probe, tx)).map_err(|_| "the window closed".to_owned())?;
    let started = Instant::now();
    loop {
        if let Ok(Some(at)) = rx.try_recv() {
            return Ok(at);
        }
        if started.elapsed() > limit {
            return Err(format!("{what}: not after {} s", limit.as_secs()));
        }
        pause(cx, 1).await;
    }
}

/// The first frame at which `probe` answers in the app's main window, whichever window that is
/// by then (it may have been let go and built again), and that window.
async fn main_frame_when(
    app: &mut AsyncApp,
    what: &str,
    probe: impl Fn(&WaftApp, &Window, f64) -> Option<f64> + 'static,
) -> Step<(f64, WindowId)> {
    let probe: Probe = Rc::new(probe);
    let (tx, mut rx) = oneshot::channel();
    let mut tx = Some(tx);
    let mut watched = None;
    let executor = app.background_executor().clone();
    let started = Instant::now();
    loop {
        if watched.is_none() {
            if let Some(main) = app.update(|cx| cx.windows().into_iter().find_map(|w| w.downcast::<WaftApp>())) {
                let (probe, tx) = (probe.clone(), tx.take().ok_or("watched twice")?);
                main.update(app, |_, window, cx| watch(window, cx.entity().downgrade(), probe, tx))
                    .map_err(|_| "the window closed".to_owned())?;
                watched = Some(main.window_id());
            }
        }
        if let (Ok(Some(at)), Some(id)) = (rx.try_recv(), watched) {
            return Ok((at, id));
        }
        if started.elapsed() > LIMIT {
            return Err(format!("{what}: not after {} s", LIMIT.as_secs()));
        }
        executor.timer(Duration::from_millis(1)).await;
    }
}

async fn key(cx: &mut AsyncWindowContext, stroke: &'static str) -> Step<()> {
    let keystroke = gpui::Keystroke::parse(stroke).map_err(|e| format!("{stroke}: {e}"))?;
    cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx)).map_err(|_| "the window closed".to_owned())?;
    Ok(())
}

/// When the open conversation `id` was first painted with its newest body (or this frame, if
/// that body was painted before `t0`, as a body kept from an earlier open is).
fn shown(app: &WaftApp, id: &str, t0: f64, now: f64) -> Option<f64> {
    let view = app.reader.thread.as_ref().filter(|v| v.thread_id == id)?;
    let body = view.cards.iter().rev().find_map(|c| c.body.clone())?;
    let painted = body.borrow().first_painted()?;
    let at = epoch_of(painted);
    Some(if at >= t0 { at } else { now })
}

fn newest_translated(app: &WaftApp) -> bool {
    app.reader
        .thread
        .as_ref()
        .and_then(|v| v.cards.iter().rev().find_map(|c| c.body.clone()))
        .is_some_and(|b| b.borrow().doc.is_translated())
}

fn image_count(app: &WaftApp, id: &str) -> usize {
    app.reader
        .thread
        .as_ref()
        .filter(|v| v.thread_id == id)
        .and_then(|v| v.cards.iter().rev().find_map(|c| c.html.clone()))
        .map_or(0, |html| html.matches("<img").count())
}

const LIMIT: Duration = Duration::from_secs(20);

/// The main window is on screen: visible and not minimized.
fn on_screen(window: &Window) -> bool {
    #[cfg(target_os = "macos")]
    {
        let view = crate::system::window::native_view(window) as *mut std::ffi::c_void;
        crate::system::macos::window_visible(view) && !crate::system::macos::window_minimized(view)
    }
    #[cfg(not(target_os = "macos"))]
    window.is_window_active()
}

/// The frame-to-frame intervals' summary, as the `scroll` event prints it.
fn frame_stats(intervals: &mut [f64], seconds: f64) -> String {
    intervals.sort_by(f64::total_cmp);
    let n = intervals.len();
    let at = |q: f64| intervals.get(((n as f64 - 1.) * q).round() as usize).copied().unwrap_or(0.);
    let p50 = at(0.5);
    let over2x = intervals.iter().filter(|&&d| d > 2. * p50).count();
    let stalls = intervals.iter().filter(|&&d| d > 50.).count();
    format!(
        "frames={} seconds={seconds:.1} p50={p50:.2} p95={:.2} p99={:.2} max={:.2} over2x={over2x} stalls50={stalls}",
        n + 1,
        at(0.95),
        at(0.99),
        intervals.last().copied().unwrap_or(0.)
    )
}

struct Driver {
    this: WeakEntity<WaftApp>,
    plan: Plan,
    /// The next mail of `plan.translate` and `plan.images` to open.
    next_translate: usize,
    next_image: usize,
}

impl Driver {
    fn app<R>(&self, cx: &mut AsyncWindowContext, f: impl FnOnce(&mut WaftApp, &mut Window, &mut Context<WaftApp>) -> R) -> Step<R> {
        self.this.update_in(cx, f).map_err(|_| "the window closed".to_owned())
    }

    /// Opens `id` as a click on its row does, and logs the open.
    async fn open(&self, cx: &mut AsyncWindowContext, id: &str, kind: &str) -> Step<f64> {
        let t0 = epoch_ms();
        self.app(cx, |app, _, cx| {
            app.select_thread(id);
            cx.notify();
        })?;
        let wanted = id.to_owned();
        let t1 = frame_when(&self.this, cx, "the conversation shown", LIMIT, move |app, _, now| shown(app, &wanted, t0, now)).await?;
        log_at(t1, "open", &format!("id={id} ms={:.1} kind={kind}", t1 - t0));
        if kind == "image" {
            // The body's pictures are decoded with the document, before its first paint.
            let count = self.app(cx, |app, _, _| image_count(app, id))?;
            log_at(t1, "images", &format!("id={id} ms={:.1} count={count}", t1 - t0));
        }
        Ok(t1 - t0)
    }

    /// J `n` times, each time until the next conversation is shown.
    async fn read(&self, cx: &mut AsyncWindowContext, n: usize, marks: bool) -> Step<()> {
        let mut done = 0;
        while done < n {
            let before = self.app(cx, |app, _, _| (app.selected.clone(), app.mailbox.threads.len()))?;
            let t0 = epoch_ms();
            key(cx, "j").await?;
            let after = self.app(cx, |app, _, _| app.selected.clone())?;
            let Some(id) = after.clone().filter(|a| Some(a) != before.0.as_ref()) else {
                // At the end of what is loaded: the list reads its next page (it asks for it
                // as J nears the end); press again once it is there.
                let grew = frame_when(&self.this, cx, "the next page", Duration::from_secs(10), move |app, _, now| {
                    (app.mailbox.threads.len() > before.1).then_some(now)
                })
                .await;
                if grew.is_err() {
                    log("mark", "label=end-of-list");
                    return Ok(());
                }
                continue;
            };
            let wanted = id.clone();
            let t1 = frame_when(&self.this, cx, "the next conversation shown", LIMIT, move |app, _, now| shown(app, &wanted, t0, now)).await?;
            log_at(t1, "open", &format!("id={id} ms={:.1} kind=read", t1 - t0));
            done += 1;
            if marks && matches!(done, 100 | 500 | 1000) {
                log("mark", &format!("label=read-{done}"));
            }
            pause(cx, 150).await;
        }
        Ok(())
    }

    async fn complex(&self, cx: &mut AsyncWindowContext, n: usize) -> Step<()> {
        let (complex, simple) = (self.plan.complex.clone(), self.plan.simple.clone());
        for _ in 0..n {
            self.open(cx, &complex, "complex").await?;
            pause(cx, 300).await;
            self.open(cx, &simple, "simple").await?;
            pause(cx, 300).await;
        }
        Ok(())
    }

    async fn images(&mut self, cx: &mut AsyncWindowContext, n: Option<usize>) -> Step<()> {
        let count = n.unwrap_or(self.plan.images.len());
        for _ in 0..count {
            let Some(id) = self.plan.images.get(self.next_image % self.plan.images.len().max(1)).cloned() else { break };
            self.next_image += 1;
            self.open(cx, &id, "image").await?;
            pause(cx, 300).await;
        }
        Ok(())
    }

    /// Picks each account and then all of them, as the sidebar's rows do.
    async fn accounts(&self, cx: &mut AsyncWindowContext, rounds: usize) -> Step<()> {
        let scopes: Vec<Option<String>> = self.plan.accounts.iter().cloned().map(Some).chain([None]).collect();
        for _ in 0..rounds {
            for scope in &scopes {
                let t0 = epoch_ms();
                let pick = scope.clone();
                self.app(cx, move |app, window, cx| app.select_account(pick, window, cx))?;
                let wanted = scope.clone();
                let t1 = frame_when(&self.this, cx, "the account's list", LIMIT, move |app, _, now| {
                    let scope_ok = app.sidebar.active_account == wanted;
                    let rows_ok = app.mailbox.threads.first().is_some_and(|t| wanted.as_ref().is_none_or(|a| &t.account_id == a));
                    (scope_ok && rows_ok && app.list_settled()).then_some(now)
                })
                .await?;
                log_at(t1, "account", &format!("id={} ms={:.1}", scope.as_deref().unwrap_or("all"), t1 - t0));
                pause(cx, 300).await;
            }
        }
        Ok(())
    }

    async fn compose(&self, cx: &mut AsyncWindowContext, n: usize) -> Step<()> {
        for _ in 0..n {
            let before: Vec<_> = cx.update(|_, cx| crate::compose::open_windows(cx)).map_err(|_| "closed")?;
            let t0 = epoch_ms();
            key(cx, "cmd-n").await?;
            let started = Instant::now();
            let handle = loop {
                let now: Vec<_> = cx.update(|_, cx| crate::compose::open_windows(cx)).map_err(|_| "closed")?;
                if let Some(h) = now.into_iter().find(|h| !before.iter().any(|b| b.window_id() == h.window_id())) {
                    break h;
                }
                if started.elapsed() > LIMIT {
                    return Err("no compose window".into());
                }
                pause(cx, 1).await;
            };
            // Its first frame.
            let (tx, mut rx) = oneshot::channel();
            cx.update(|_, cx| {
                let _ = handle.update(cx, |_, window, _| {
                    window.on_next_frame(move |_, _| {
                        let _ = tx.send(epoch_ms());
                    })
                });
            })
            .map_err(|_| "closed")?;
            let t1 = loop {
                if let Ok(Some(at)) = rx.try_recv() {
                    break at;
                }
                if started.elapsed() > LIMIT {
                    return Err("the compose window drew no frame".into());
                }
                pause(cx, 1).await;
            };
            log_at(t1, "compose-open", &format!("ms={:.1}", t1 - t0));
            pause(cx, 500).await;
            // Its close button (⌘W): an empty draft closes without asking.
            let t0 = epoch_ms();
            cx.update(|_, cx| {
                let _ = handle.update(cx, |view, window, cx| view.close(window, cx));
            })
            .map_err(|_| "closed")?;
            let started = Instant::now();
            loop {
                let open = cx
                    .update(|_, cx| crate::compose::open_windows(cx).iter().any(|h| h.window_id() == handle.window_id()))
                    .map_err(|_| "closed")?;
                if !open {
                    break;
                }
                if started.elapsed() > LIMIT {
                    return Err("the compose window stayed open".into());
                }
                pause(cx, 5).await;
            }
            log("compose-close", &format!("ms={:.1}", epoch_ms() - t0));
            pause(cx, 500).await;
        }
        Ok(())
    }

    async fn settings(&self, cx: &mut AsyncWindowContext, n: usize) -> Step<()> {
        for _ in 0..n {
            for (open, event) in [(true, "settings-open"), (false, "settings-close")] {
                let t0 = epoch_ms();
                key(cx, "cmd-,").await?;
                let t1 = frame_when(&self.this, cx, event, LIMIT, move |app, _, now| (app.settings.open == open).then_some(now)).await?;
                log_at(t1, event, &format!("ms={:.1}", t1 - t0));
                pause(cx, 300).await;
            }
        }
        Ok(())
    }

    async fn settings_hold(&self, cx: &mut AsyncWindowContext, secs: f64) -> Step<()> {
        pause(cx, (secs * 1000.) as u64).await;
        log("mark", "label=before-held");
        for (open, event) in [(true, "settings-open"), (false, "settings-close")] {
            let t0 = epoch_ms();
            key(cx, "cmd-,").await?;
            let t1 = frame_when(&self.this, cx, event, LIMIT, move |app, _, now| (app.settings.open == open).then_some(now)).await?;
            log_at(t1, event, &format!("ms={:.1}", t1 - t0));
            pause(cx, (secs * 1000.) as u64).await;
            log("mark", &format!("label={event}-held"));
        }
        Ok(())
    }

    /// Sets the stand-in model as the custom engine, as Settings › 翻译 saves it, unless the
    /// database already names it.
    async fn engine(&self, cx: &mut AsyncWindowContext) -> Step<()> {
        let Ok(url) = std::env::var("WAFT_BENCH_MOCK_LLM") else { return Ok(()) };
        let core = self.app(cx, |app, _, _| app.mailbox.core.clone())?.ok_or("no mail core")?;
        let request = waftmail_core::models::SaveTranslationConfigRequest {
            provider: "custom_llm".into(),
            target_language: String::new(),
            auto_translate: "manual".into(),
            deepl_endpoint: String::new(),
            microsoft_region: "global".into(),
            custom_base_url: url.clone(),
            custom_model: "mock-translate".into(),
            api_key: None,
        };
        let current = self.app(cx, |app, _, _| app.reader.translation.config.clone())?;
        if current.as_ref().is_some_and(|c| c.provider == "custom_llm" && c.custom_base_url == url) {
            return Ok(());
        }
        let saved = cx.background_executor().spawn(async move { core.save_translation_config(request) }).await.map_err(|e| e.to_string())?;
        self.app(cx, |app, _, _| app.reader.translation.config = Some(saved))?;
        log("mark", "label=translation-engine-set");
        Ok(())
    }

    async fn translate(&mut self, cx: &mut AsyncWindowContext, n: usize) -> Step<()> {
        for _ in 0..n {
            let Some(id) = self.plan.translate.get(self.next_translate % self.plan.translate.len().max(1)).cloned() else { break };
            self.next_translate += 1;
            self.open(cx, &id, "translate").await?;
            pause(cx, 300).await;
            let t0 = epoch_ms();
            key(cx, "t").await?;
            let failed = Rc::new(Cell::new(false));
            let seen = failed.clone();
            let t1 = frame_when(&self.this, cx, "the translation", Duration::from_secs(60), move |app, _, now| {
                match app.translation_summary().map(|s| s.status) {
                    Some(super::reader::translation::Status::Done) if newest_translated(app) => Some(now),
                    Some(super::reader::translation::Status::Failed) => {
                        seen.set(true);
                        Some(now)
                    }
                    _ => None,
                }
            })
            .await?;
            let status = if failed.get() { " status=failed" } else { "" };
            log_at(t1, "translate", &format!("id={id} ms={:.1} dir=on{status}", t1 - t0));
            pause(cx, 300).await;
            let t0 = epoch_ms();
            key(cx, "t").await?;
            let t1 = frame_when(&self.this, cx, "the original", LIMIT, move |app, _, now| {
                (app.translation_target().is_none() && !newest_translated(app)).then_some(now)
            })
            .await?;
            log_at(t1, "translate", &format!("id={id} ms={:.1} dir=off", t1 - t0));
            pause(cx, 300).await;
        }
        Ok(())
    }

    /// The list scrolled down at 2000 px/s, its offset set from the elapsed time each frame.
    async fn scroll(&self, cx: &mut AsyncWindowContext, seconds: f64) -> Step<()> {
        let times: Rc<std::cell::RefCell<Vec<f64>>> = Rc::default();
        let (tx, mut rx) = oneshot::channel::<()>();
        fn tick(window: &mut Window, cx: &mut App, this: WeakEntity<WaftApp>, start: f64, applied: f64, seconds: f64, times: Rc<std::cell::RefCell<Vec<f64>>>, tx: oneshot::Sender<()>) {
            let now = epoch_ms();
            times.borrow_mut().push(now);
            let elapsed = (now - start) / 1000.;
            let target = 2000. * elapsed;
            let Some(app) = this.upgrade() else { return };
            app.update(cx, |app, cx| {
                app.list_state.scroll_by(px((target - applied) as f32));
                cx.notify();
            });
            if elapsed >= seconds {
                let _ = tx.send(());
                return;
            }
            window.on_next_frame(move |window, cx| tick(window, cx, this, start, target, seconds, times, tx));
        }
        let weak = self.this.clone();
        let t = times.clone();
        cx.update(|window, _| {
            window.on_next_frame(move |window, cx| {
                let start = epoch_ms();
                tick(window, cx, weak, start, 0., seconds, t, tx)
            })
        })
        .map_err(|_| "closed")?;
        let started = Instant::now();
        loop {
            if let Ok(Some(())) = rx.try_recv() {
                break;
            }
            if started.elapsed() > Duration::from_secs_f64(seconds + 20.) {
                return Err("scrolling did not finish".into());
            }
            pause(cx, 5).await;
        }
        let times = times.borrow().clone();
        let mut intervals: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).collect();
        let span = (times.last().copied().unwrap_or(0.) - times.first().copied().unwrap_or(0.)) / 1000.;
        log("scroll", &frame_stats(&mut intervals, span));
        Ok(())
    }

    /// Minimized, restored; closed to the background, shown again as the Dock icon does.
    async fn background(&self, cx: &mut AsyncWindowContext) -> Step<()> {
        let secs = |name: &str, default: u64| -> u64 {
            std::env::var("WAFT_BENCH_BACKGROUND")
                .ok()
                .and_then(|v| {
                    let parts: Vec<u64> = v.split(',').filter_map(|p| p.parse().ok()).collect();
                    match name {
                        "min" => parts.first().copied(),
                        "hidden" => parts.get(1).copied(),
                        _ => parts.get(2).copied(),
                    }
                })
                .unwrap_or(default)
        };
        let (minimized, hidden, after) = (secs("min", 60), secs("hidden", 180), secs("after", 30));
        // On screen again (not in the Dock, not hidden), with its list.
        let listed = |app: &WaftApp, window: &Window, now: f64| (on_screen(window) && !app.mailbox.threads.is_empty()).then_some(now);
        cx.update(|window, _| window.minimize_window()).map_err(|_| "closed")?;
        log("minimize", "");
        pause(cx, minimized * 1000).await;
        let t0 = epoch_ms();
        cx.update(|_, cx| crate::system::show_main(cx)).map_err(|_| "closed")?;
        let t1 = frame_when(&self.this, cx, "the restored window", LIMIT, listed).await?;
        log_at(t1, "restore", &format!("ms={:.1}", t1 - t0));
        pause(cx, after * 1000).await;
        cx.update(|window, cx| {
            if crate::system::window::should_close_main(window, cx) {
                window.remove_window();
            }
        })
        .map_err(|_| "closed")?;
        log("hide", "");
        // Hidden longer than system/release.rs's wait, the window is let go, and this context
        // with it: the show comes from the app, and the frame from whichever main window is
        // there then (`rebuilt=1` when it is a new one).
        let hidden_window = cx.window_handle().window_id();
        let mut app = cx.update(|_, cx| cx.to_async()).map_err(|_| "closed")?;
        let executor = cx.background_executor().clone();
        executor.timer(Duration::from_secs(hidden)).await;
        let t0 = epoch_ms();
        app.update(crate::system::show_main);
        let (t1, shown) = main_frame_when(&mut app, "the shown window", listed).await?;
        log_at(t1, "show", &format!("ms={:.1} rebuilt={}", t1 - t0, u8::from(shown != hidden_window)));
        executor.timer(Duration::from_secs(after)).await;
        Ok(())
    }

    async fn run(&mut self, cx: &mut AsyncWindowContext, scenario: &str) -> Step<()> {
        let mut parts = scenario.split(':');
        let name = parts.next().unwrap_or_default();
        let arg = parts.next().and_then(|n| n.parse::<f64>().ok());
        let count = arg.map(|n| n as usize);
        match name {
            "idle" => {}
            "read" => self.read(cx, count.unwrap_or(100), true).await?,
            "complex" => self.complex(cx, count.unwrap_or(20)).await?,
            "images" => self.images(cx, None).await?,
            "accounts" => self.accounts(cx, count.unwrap_or(10)).await?,
            "compose" => self.compose(cx, count.unwrap_or(20)).await?,
            "settings" => self.settings(cx, count.unwrap_or(30)).await?,
            // Settings held open, then closed, for `arg` seconds each (GPU memory with the
            // sheet's backdrop blur on screen and after it).
            "settings-hold" => self.settings_hold(cx, arg.unwrap_or(20.)).await?,
            "translate" => {
                self.engine(cx).await?;
                self.translate(cx, count.unwrap_or(20)).await?
            }
            "scroll" => self.scroll(cx, arg.unwrap_or(10.)).await?,
            "background" => self.background(cx).await?,
            "stability" => {
                self.engine(cx).await?;
                let until = Instant::now() + Duration::from_secs_f64(arg.unwrap_or(30.) * 60.);
                let mut round = 0;
                while Instant::now() < until {
                    round += 1;
                    log("mark", &format!("label=loop-{round}"));
                    self.read(cx, 40, false).await?;
                    self.complex(cx, 3).await?;
                    self.accounts(cx, 1).await?;
                    self.compose(cx, 2).await?;
                    self.settings(cx, 2).await?;
                    self.translate(cx, 2).await?;
                    self.images(cx, Some(5)).await?;
                    self.scroll(cx, 3.).await?;
                }
            }
            other => return Err(format!("unknown scenario {other}")),
        }
        Ok(())
    }
}

impl WaftApp {
    /// `--demo bench:<scenario>` (scripts/bench/PROTOCOL.md).
    pub(super) fn bench_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let scenario = demo.trim_start_matches("bench:").to_owned();
        let plan = read_plan();
        cx.spawn_in(window, async move |this, cx| {
            let first = frame_when(&this, cx, "the first list frame", Duration::from_secs(120), |app, _, now| {
                (!app.mailbox.threads.is_empty() && !app.rows.is_empty()).then_some(now)
            })
            .await;
            match first {
                Ok(at) => {
                    let rows = this.update(cx, |app, _| app.mailbox.threads.len()).unwrap_or(0);
                    log_at(at, "first-list-frame", &format!("rows={rows}"));
                }
                Err(e) => {
                    log("error", &format!("what={e:?}"));
                    return;
                }
            }
            pause(cx, 3000).await;
            let selected = this.update(cx, |app, _| app.selected.clone()).ok().flatten();
            log("mark", &format!("label=selected-at-start id={}", selected.as_deref().unwrap_or("none")));
            log("scenario-start", &format!("name={scenario}"));
            let mut driver = Driver { this, plan, next_translate: 0, next_image: 0 };
            match driver.run(cx, &scenario).await {
                Ok(()) => log("done", ""),
                Err(e) => log("error", &format!("what={e:?}")),
            }
        })
        .detach();
    }
}
