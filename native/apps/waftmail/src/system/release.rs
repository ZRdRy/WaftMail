//! The hidden main window let go, as the desktop's main_window.rs does it: 120 s after it was
//! hidden (`RELEASE_AFTER`, `WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS`), and every 120 s after
//! that while something holds it, the window is asked what holds it (releasedView.ts's
//! reasons, app/released.rs). A window at rest hands over what it shows and is closed: its
//! view, its GPU surfaces and everything they hold go. Waft runs on without a window; the
//! mail code, sending, notifications, the menu bar item and the tray carry on in the core and
//! here. The first thing that asks for the window (the Dock, 打开 Waft, a second launch, a
//! click on a notification, 写新邮件, an agent's `draft open`) builds it again where it was,
//! restores what it showed as a cold start would, and shows it or keeps it out of sight.
//!
//! Nothing in flight is lost or heard twice:
//! - a compose window keeps the main window (it reports to it when it is sent or saved);
//! - sends, 撤销发送's delayed sends and the sync go on in the core; the window's stream of
//!   the mail code's events is one for the run ([`mail_events`]): a window built again takes
//!   it over where the one let go stopped, with what came in between reduced to the send
//!   results (up to 50, as `MISSED_LIMIT`);
//! - an agent's `draft open` while there is no window builds it, out of sight, and opens the
//!   draft there;
//! - the window's own tasks (translations, AI answers, timers) hold it weakly and end with it.
//!
//! App.tsx also trims 15 s after the page was hidden (隐藏后瘦身): the database's caches
//! through `trim_memory`, here off the UI thread.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::Poll;
use std::time::Duration;

use futures::Stream;
use gpui::{App, AppContext as _, Global, Task, WeakEntity, WindowBounds, WindowHandle};
use waftmail_core::{Core, MailEvent};

use crate::app::{Options, ReleasedView, ThemeChoice, WaftApp};
use crate::i18n::Lang;
use crate::model::Mailbox;

/// How long the window stays hidden before it is asked (main_window.rs `RELEASE_AFTER`).
pub const RELEASE_AFTER: Duration = Duration::from_secs(120);
/// Shortens the wait, for a test or a measurement (main_window.rs `RELEASE_AFTER_ENV`).
pub const RELEASE_AFTER_ENV: &str = "WAFT_RELEASE_HIDDEN_WINDOW_AFTER_SECS";
/// How long the window stays hidden before the database is trimmed (App.tsx's `trimTimer`).
pub const TRIM_AFTER: Duration = Duration::from_secs(15);
/// How many send results are kept for the window built next (main_window.rs `MISSED_LIMIT`).
pub const MISSED_LIMIT: usize = 50;

/// Each hiding is a turn; a later hiding, showing or request ends the wait of the one before
/// (main_window.rs `epoch`).
static TURN: AtomicU64 = AtomicU64::new(0);
/// For the tests: database trims, windows let go, windows built again.
static TRIMS: AtomicU64 = AtomicU64::new(0);
static RELEASES: AtomicU64 = AtomicU64::new(0);
static REBUILDS: AtomicU64 = AtomicU64::new(0);

/// main_window.rs `Then`: what a window built again does once it is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Then {
    /// Stays out of sight: something other than the user needs it (写新邮件, `draft open`).
    StayHidden,
    Show,
}

/// How main.rs builds the main window, and what the command line asked of it.
pub struct Builder {
    /// Opens the main window (`show` or not) at `bounds`, or where main.rs would.
    pub open: Rc<dyn Fn(Mailbox, Options, Option<super::window::Placement>, bool, &mut App) -> Task<anyhow::Result<WindowHandle<WaftApp>>>>,
    /// The command line's language and theme; Settings' win unless `--lang` / `--theme`
    /// were given (app::settings::startup_look).
    pub lang: Lang,
    pub theme: ThemeChoice,
    pub backdrop: bool,
    pub mail: Option<waftmail_core::CredentialStore>,
}

#[derive(Default)]
struct Release {
    builder: Option<Builder>,
    /// What the window let go showed, and where it was (on which screen).
    view: Option<ReleasedView>,
    frame: Option<super::window::Placement>,
    /// The view let go, which must be gone (the tests check).
    gone: Option<WeakEntity<WaftApp>>,
    /// Why the window stayed when it was last asked.
    holds: Vec<&'static str>,
    /// Keeps only the send results of what comes in while there is no window.
    drain: Option<Task<()>>,
    /// The window is being built again; what to do with it, and what was asked of it
    /// meanwhile (main_window.rs `building`, `then`).
    building: bool,
    then: Option<Then>,
    waiting: Vec<Box<dyn FnOnce(&mut App)>>,
}

impl Global for Release {}

/// main.rs hands over how it built the main window. Without it (sample mode, the snapshot
/// renderer) the window is never let go.
pub fn set_builder(builder: Builder, cx: &mut App) {
    cx.set_global(Release { builder: Some(builder), ..Default::default() });
}

fn state(cx: &mut App) -> Option<&mut Release> {
    if cx.has_global::<Release>() {
        Some(cx.global_mut::<Release>())
    } else {
        None
    }
}

fn core(cx: &App) -> Option<Core> {
    cx.try_global::<super::System>().and_then(|s| s.core.clone())
}

/// A rebuild has its own selection, including an intentionally empty reader.
/// The handoff is consumed by `built` after the new window has been created.
pub(crate) fn restoring_view(cx: &App) -> bool {
    cx.try_global::<Release>().is_some_and(|release| release.building && release.view.is_some())
}

fn is_released(cx: &App) -> bool {
    cx.try_global::<super::System>().is_some_and(|s| s.released)
}

/// main_window.rs `release_after`: whole seconds above zero, else 120 s.
pub fn release_after(configured: Option<&str>) -> Duration {
    configured
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|secs| *secs > 0)
        .map(Duration::from_secs)
        .unwrap_or(RELEASE_AFTER)
}

/// The main window was just hidden: the database is trimmed after 15 s, and after the wait
/// the window is asked whether it can go, then again after each wait while it is held.
pub fn hidden(cx: &mut App) {
    let turn = TURN.fetch_add(1, Ordering::SeqCst) + 1;
    let Some(core) = core(cx) else { return };
    cx.spawn(async move |cx| {
        cx.background_executor().timer(TRIM_AFTER).await;
        if TURN.load(Ordering::SeqCst) == turn {
            // The reader's bodies of other conversations too (`trimInactiveCaches`).
            let _ = cx.update(|cx| super::main_window(cx).map(|m| m.handle.update(cx, |app, _, _| app.trim_inactive_caches())));
            cx.background_executor()
                .spawn(async move {
                    core.trim_memory();
                    super::memory::give_back_free_pages();
                    TRIMS.fetch_add(1, Ordering::SeqCst);
                })
                .await;
        }
    })
    .detach();
    if cx.try_global::<Release>().is_none_or(|r| r.builder.is_none()) {
        return;
    }
    let wait = release_after(std::env::var(RELEASE_AFTER_ENV).ok().as_deref());
    cx.spawn(async move |cx| loop {
        cx.background_executor().timer(wait).await;
        if TURN.load(Ordering::SeqCst) != turn {
            return;
        }
        if !cx.update(ask) {
            return;
        }
    })
    .detach();
}

/// Asks the hidden window whether it can go, and lets it go if so. Returns whether to ask
/// again after another wait.
fn ask(cx: &mut App) -> bool {
    let Some(main) = super::main_window(cx) else { return false };
    if super::window::on_screen(&main) {
        return false;
    }
    // Some holds are read off what the window shows, as pageAtRest.ts reads the document
    // (its layers). A hidden window is not drawn, so it is drawn now, without being shown,
    // and left to draw again when it is.
    let _ = cx.update_window(main.handle.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        window.refresh();
    });
    // A message being written reports back to this window when it is sent or saved.
    let holds = if !crate::compose::open_windows(cx).is_empty() {
        vec!["composing"]
    } else if crate::app::reader_window::open_count(cx) > 0 {
        // A conversation in a window of its own writes its replies through this window.
        vec!["readerWindow"]
    } else {
        main.handle.update(cx, |app, window, cx| app.release_holds(window, cx)).unwrap_or_else(|_| vec!["unreadable"])
    };
    if !holds.is_empty() {
        eprintln!("[waftmail-native] the hidden main window stays for now: {}", holds.join(", "));
        if let Some(release) = state(cx) {
            release.holds = holds;
        }
        return true;
    }
    release(&main, cx);
    false
}

/// Lets the hidden main window go: it hands over what it shows and is closed.
fn release(main: &super::MainWindow, cx: &mut App) {
    let Ok((view, frame, gone)) = main.handle.update(cx, |app, window, cx| {
        super::window::save_frame(window, cx);
        // The bodies read and laid out go with the window, as the desktop's go with its
        // WebView; the window built again reads the open conversation's again.
        app.drop_body_caches();
        (app.capture_view(), super::window::placement_of(window, cx), cx.entity().downgrade())
    }) else {
        return;
    };
    // What the window saved in the background is written now, off this thread.
    if let Some(core) = core(cx) {
        #[cfg(target_os = "macos")]
        agent::forward(&core);
        cx.background_executor()
            .spawn(async move {
                if let Err(e) = core.flush_ui_values() {
                    eprintln!("[waftmail-native] could not save interface state: {e}");
                }
            })
            .detach();
    }
    // The compose windows opened from now on report to the window built next.
    WaftApp::forget_compose_host(cx);
    end_window_stream();
    if let Some(system) = super::system_mut(cx) {
        system.released = true;
        system.main = None;
    }
    eprintln!("[waftmail-native] main window released in the background: {}", view.describe());
    let drain = cx.spawn(async |cx| loop {
        cx.background_executor().timer(Duration::from_secs(60)).await;
        if !cx.update(|cx| is_released(cx)) {
            return;
        }
        keep_send_results();
    });
    if let Some(release) = state(cx) {
        release.view = Some(view);
        release.frame = Some(frame);
        release.gone = Some(gone);
        release.holds.clear();
        release.drain = Some(drain);
    }
    let _ = main.handle.update(cx, |_, window, _| window.remove_window());
    RELEASES.fetch_add(1, Ordering::SeqCst);
    // Once the window is gone, what it leaves behind goes too (memory.rs).
    cx.defer(super::memory::after_release);
}

/// main_window.rs `open`: someone needs the main window. If it was let go, it is built again
/// and `then` is done with it once it is there, and the result is true. Otherwise the window
/// is left to the caller (false); asked for without being shown, a hidden window starts its
/// wait over.
pub fn open(then: Then, cx: &mut App) -> bool {
    TURN.fetch_add(1, Ordering::SeqCst);
    if !is_released(cx) {
        if then == Then::StayHidden && super::main_window(cx).is_some_and(|m| !super::window::on_screen(&m)) {
            hidden(cx);
        }
        return false;
    }
    let Some(release) = state(cx) else { return false };
    release.then = release.then.max(Some(then));
    if !std::mem::replace(&mut release.building, true) {
        rebuild(cx);
    }
    true
}

/// Runs `f` once the main window is there: now, or when the one being built again is.
pub fn when_built(cx: &mut App, f: impl FnOnce(&mut App) + 'static) {
    match state(cx) {
        Some(release) if release.building => release.waiting.push(Box::new(f)),
        _ => f(cx),
    }
}

fn rebuild(cx: &mut App) {
    let prepared = (|| {
        let core = core(cx)?;
        let builder = cx.try_global::<Release>()?.builder.as_ref()?;
        let (open, lang, theme, backdrop, mail) = (builder.open.clone(), builder.lang, builder.theme, builder.backdrop, builder.mail.clone());
        // The first page and the mailboxes, read as a cold start reads them.
        let mailbox = Mailbox::open(core.clone()).map_err(|e| eprintln!("[waftmail-native] could not build the main window again: {e:#}")).ok()?;
        // The language and theme saved in Settings now, as the reloaded page reads them.
        let (lang, theme) = crate::app::settings::startup_look(Some(&core), lang, theme);
        Some((open, mailbox, Options { lang, theme, backdrop, select: None, demo: None, mail }))
    })();
    let Some((open, mailbox, options)) = prepared else { return built(None, cx) };
    keep_send_results();
    let frame = state(cx).and_then(|release| {
        release.drain = None;
        release.frame
    });
    // Full screen is left before hiding; a frame from then is not reopened.
    let bounds = frame.filter(|f| !matches!(f.bounds, WindowBounds::Fullscreen(_)));
    // Built out of sight, in its place; shown (or not) once it is there.
    let opening = open(mailbox, options, bounds, false, cx);
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| match opened {
            Ok(handle) => built(Some(handle), cx),
            Err(e) => {
                eprintln!("[waftmail-native] the main window was not built again: {e:#}");
                built(None, cx);
            }
        });
    })
    .detach();
}

/// The window built again (or not): what it showed put back, then shown or kept out of
/// sight, then what was asked of it meanwhile.
fn built(handle: Option<WindowHandle<WaftApp>>, cx: &mut App) {
    let (then, waiting, view) = match state(cx) {
        Some(release) => {
            release.building = false;
            let view = if handle.is_some() { release.view.take() } else { None };
            if handle.is_some() {
                release.frame = None;
            }
            (release.then.take().unwrap_or(Then::StayHidden), std::mem::take(&mut release.waiting), view)
        }
        None => (Then::StayHidden, Vec::new(), None),
    };
    let main = handle.and_then(|_| super::main_window(cx));
    if let Some(main) = &main {
        if let Some(system) = super::system_mut(cx) {
            system.released = false;
        }
        REBUILDS.fetch_add(1, Ordering::SeqCst);
        if let Some(view) = view {
            let _ = main.handle.update(cx, |app, window, cx| app.restore_view(view, window, cx));
        }
        eprintln!("[waftmail-native] main window built again");
        match then {
            Then::Show => super::window::show(main, cx),
            Then::StayHidden => hidden(cx),
        }
    }
    for f in waiting {
        f(cx);
    }
}

// ---- The mail code's events, one stream for the run ---------------------------------------

struct Shared {
    events: waftmail_core::Events,
    /// Send results heard while there was no window, for the next one, oldest first.
    kept: VecDeque<MailEvent>,
    /// Bumped when a window is let go: its stream ends without taking anything more.
    turn: u64,
}

thread_local! {
    static SHARED: RefCell<Option<Rc<RefCell<Shared>>>> = const { RefCell::new(None) };
}

/// The main window's stream of the mail code's events (app/mail.rs): the same one for every
/// window of the run, so what one window let go of has not heard is what the next one hears.
pub fn mail_events(core: &Core) -> MailEvents {
    SHARED.with(|slot| {
        let shared = slot
            .borrow_mut()
            .get_or_insert_with(|| Rc::new(RefCell::new(Shared { events: core.events(), kept: VecDeque::new(), turn: 0 })))
            .clone();
        let turn = shared.borrow().turn;
        MailEvents { shared, turn }
    })
}

/// One window's turn of the run's stream; see [`mail_events`].
pub struct MailEvents {
    shared: Rc<RefCell<Shared>>,
    turn: u64,
}

impl Stream for MailEvents {
    type Item = MailEvent;

    fn poll_next(self: Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> Poll<Option<MailEvent>> {
        let mut shared = self.shared.borrow_mut();
        if shared.turn != self.turn {
            return Poll::Ready(None);
        }
        if let Some(event) = shared.kept.pop_front() {
            return Poll::Ready(Some(event));
        }
        Pin::new(&mut shared.events).poll_next(cx)
    }
}

/// The window let go stops taking events from the stream.
fn end_window_stream() {
    SHARED.with(|slot| {
        if let Some(shared) = slot.borrow().as_ref() {
            shared.borrow_mut().turn += 1;
        }
    });
}

/// What came in while there was no window, down to the send results (`Missed::hears`): the
/// window built next reads the mailbox, the sync statuses and its settings itself.
fn keep_send_results() {
    SHARED.with(|slot| {
        let Some(shared) = slot.borrow().as_ref().cloned() else { return };
        let mut shared = shared.borrow_mut();
        while let Some(event) = shared.events.try_next() {
            if matches!(event, MailEvent::Delivery(_)) {
                if shared.kept.len() >= MISSED_LIMIT {
                    shared.kept.pop_front();
                }
                shared.kept.push_back(event);
            }
        }
    });
}

/// How many send results wait for the next window (the tests check). Only while there is
/// no window is the stream reduced to them; a window's own events are left to it.
pub fn kept_send_results(cx: &App) -> usize {
    if is_released(cx) {
        keep_send_results();
    }
    SHARED.with(|slot| slot.borrow().as_ref().map_or(0, |shared| shared.borrow().kept.len()))
}

// ---- An agent's `draft open` with no window -------------------------------------------------

#[cfg(target_os = "macos")]
mod agent {
    use std::sync::{Arc, Mutex};

    use waftmail_core::{AgentDraftOpen, Core};

    static WAITING: Mutex<Vec<AgentDraftOpen>> = Mutex::new(Vec::new());

    /// Until a window is built again, `draft open` builds it (out of sight) and opens there.
    pub fn forward(core: &Core) {
        core.set_agent_compose_opener(Some(Arc::new(|request| {
            WAITING.lock().unwrap_or_else(|e| e.into_inner()).push(request);
            super::super::send(super::super::SystemEvent::AgentDraft);
        })));
    }

    pub fn take() -> Vec<AgentDraftOpen> {
        std::mem::take(&mut *WAITING.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// `draft open` that came with no window: the window is built (out of sight; the new one
/// listens to the bridge itself from now on) and the drafts open there.
pub fn open_agent_drafts(cx: &mut App) {
    #[cfg(target_os = "macos")]
    {
        open(Then::StayHidden, cx);
        when_built(cx, |cx| {
            let waiting = agent::take();
            match super::main_window(cx) {
                Some(main) => {
                    for request in waiting {
                        let _ = main.handle.update(cx, |app, window, cx| app.open_agent_draft_later(request, window, cx));
                    }
                }
                // Dropped: the agent hears that it could not be opened.
                None => drop(waiting),
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

// ---- For the tests and the memory probe -----------------------------------------------------

/// How many times the database was trimmed.
pub fn trims() -> u64 {
    TRIMS.load(Ordering::SeqCst)
}

/// How many times the window was let go, and built again.
pub fn counts() -> (u64, u64) {
    (RELEASES.load(Ordering::SeqCst), REBUILDS.load(Ordering::SeqCst))
}

/// Whether the view let go is still somewhere in memory (`None`: none was let go).
pub fn released_view_alive(cx: &App) -> Option<bool> {
    cx.try_global::<Release>().and_then(|r| r.gone.as_ref()).map(|gone| gone.upgrade().is_some())
}

/// What the window let go handed over, while there is no window.
pub fn held_view(cx: &App) -> Option<String> {
    cx.try_global::<Release>().and_then(|r| r.view.as_ref()).map(ReleasedView::describe)
}

/// Why the window last stayed.
pub fn last_holds(cx: &App) -> Vec<&'static str> {
    cx.try_global::<Release>().map(|r| r.holds.clone()).unwrap_or_default()
}

/// Lets the hidden window go now if nothing holds it, without the wait (the memory probe).
pub fn release_now(cx: &mut App) -> bool {
    TURN.fetch_add(1, Ordering::SeqCst);
    ask(cx);
    is_released(cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_is_the_desktops() {
        assert_eq!(release_after(None), Duration::from_secs(120));
        assert_eq!(release_after(Some(" 5 ")), Duration::from_secs(5));
        assert_eq!(release_after(Some("0")), Duration::from_secs(120), "zero would release at once");
        assert_eq!(release_after(Some("soon")), Duration::from_secs(120));
        assert_eq!(release_after(Some("-3")), Duration::from_secs(120));
    }
}
