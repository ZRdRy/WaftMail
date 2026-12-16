//! Writes started off the window's thread and not awaited (a conversation filed, a to-do
//! added or renamed, a configuration saved, every unread mail marked read, a draft or a send
//! on the compose writer): the app waits for those still running as it quits, a few seconds
//! at most, so what the person did just before quitting is kept. The desktop app does not
//! wait for commands still running when it exits (Tauri's `RunEvent::Exit`); this is a
//! guarantee the native app adds.
//!
//! A write takes a [`SaveRunning`] as it starts ([`begin`], or [`guarded`] around its future)
//! and lets go of it as it ends. [`install`] registers the wait at quit, once per run.

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::Duration;

use gpui::App;

/// How long quitting waits for writes still running.
pub(crate) const QUIT_WAIT: Duration = Duration::from_secs(3);

/// The writes running, and a signal as the last one ends.
#[derive(Default)]
pub(crate) struct SavesRunning {
    count: Mutex<usize>,
    done: Condvar,
}

/// One write running, until it is dropped.
pub(crate) struct SaveRunning(Arc<SavesRunning>);

impl SavesRunning {
    pub(crate) fn begin(self: &Arc<Self>) -> SaveRunning {
        *self.count.lock().unwrap_or_else(|e| e.into_inner()) += 1;
        SaveRunning(self.clone())
    }

    /// `write`, counted from now (not from when it is first polled) until it has finished.
    pub(crate) fn guarded<F: Future>(self: &Arc<Self>, write: F) -> impl Future<Output = F::Output> {
        let running = self.begin();
        async move {
            let out = write.await;
            drop(running);
            out
        }
    }

    /// Waits up to `limit` for every write running to end; whether they all did.
    pub(crate) fn wait(&self, limit: Duration) -> bool {
        let count = self.count.lock().unwrap_or_else(|e| e.into_inner());
        let (count, _) = self.done.wait_timeout_while(count, limit, |n| *n > 0).unwrap_or_else(|e| e.into_inner());
        *count == 0
    }
}

impl Drop for SaveRunning {
    fn drop(&mut self) {
        let mut count = self.0.count.lock().unwrap_or_else(|e| e.into_inner());
        *count = count.saturating_sub(1);
        if *count == 0 {
            self.0.done.notify_all();
        }
    }
}

static RUNNING: LazyLock<Arc<SavesRunning>> = LazyLock::new(Default::default);

/// A write starting now, waited for at quit until the returned guard is dropped.
pub(crate) fn begin() -> SaveRunning {
    RUNNING.begin()
}

/// `write` as a write waited for at quit: counted from now (not from when it is first polled)
/// until it has finished. Only for work that needs nothing of the window's thread to finish,
/// as the wait at quit holds that thread.
pub(crate) fn guarded<F: Future>(write: F) -> impl Future<Output = F::Output> {
    RUNNING.guarded(write)
}

/// At quit, the writes still running are waited for (up to [`QUIT_WAIT`]). Registered once
/// per run, for the app rather than a window (a main window let go and built again,
/// src/system/release.rs, keeps it).
pub(crate) fn install(cx: &mut App) {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    cx.on_app_quit(|_| {
        if !RUNNING.wait(QUIT_WAIT) {
            eprintln!("[waftmail-native] writes still running after {QUIT_WAIT:?} at quit");
        }
        async {}
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn quitting_waits_for_the_writes_still_running() {
        let saves = Arc::new(SavesRunning::default());
        assert!(saves.wait(Duration::ZERO), "nothing running");
        let (first, second) = (saves.begin(), saves.begin());
        assert!(!saves.wait(Duration::from_millis(20)), "two running");
        drop(first);
        assert!(!saves.wait(Duration::from_millis(20)), "one still running");
        let started = Instant::now();
        let ending = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(second);
        });
        assert!(saves.wait(Duration::from_secs(5)), "the last one ended");
        assert!(started.elapsed() < Duration::from_secs(4), "woken as it ended, not at the limit");
        ending.join().unwrap();
    }

    #[test]
    fn a_guarded_write_counts_from_when_it_is_made() {
        let saves = Arc::new(SavesRunning::default());
        let write = saves.guarded(async { 7 });
        assert!(!saves.wait(Duration::ZERO), "counted before it is polled");
        assert_eq!(futures::executor::block_on(write), 7);
        assert!(saves.wait(Duration::ZERO), "let go once done");
    }
}
