use crate::credentials::load_secret;
use crate::db::{Database, DraftWrite, MutationOpPayload, UpsertMessageInput, SAVE_SENT_COPY};
use crate::mail::{gmail, graph, imap, oauth, pop3, smtp};
use crate::models::{
    Account, AuthMethod, ComposeRequest, ProviderKind, SendOutcome, SendResponse,
    Participant, SyncStatusPayload,
};
use std::{
    collections::HashMap,
    future::Future,
    sync::{Arc, LazyLock, Weak},
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager};

type LockTable = LazyLock<tokio::sync::Mutex<HashMap<String, Weak<tokio::sync::Mutex<()>>>>>;

async fn keyed_lock(table: &'static LockTable, id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    let lock = {
        let mut locks = table.lock().await;
        locks.retain(|_, v| v.strong_count() > 0);
        if let Some(v) = locks.get(id).and_then(Weak::upgrade) {
            v
        } else {
            let lock = Arc::new(tokio::sync::Mutex::new(()));
            locks.insert(id.to_owned(), Arc::downgrade(&lock));
            lock
        }
    };
    lock.lock_owned().await
}

/// One sync (or removal) per account at a time. Sending does NOT take this lock: a sync can
/// run for a long while, and mail waiting to go out must not queue behind it.
pub(crate) async fn account_lock(id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    static LOCKS: LockTable = LazyLock::new(Default::default);
    keyed_lock(&LOCKS, id).await
}

pub(crate) async fn outgoing_lock(id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    static LOCKS: LockTable = LazyLock::new(Default::default);
    keyed_lock(&LOCKS, id).await
}

pub(crate) async fn attachment_cache_lock(id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    static LOCKS: LockTable = LazyLock::new(Default::default);
    keyed_lock(&LOCKS, id).await
}

/// Held only while an OAuth token is refreshed, so a sync and a send that both find the
/// token expired do not refresh it twice (which can invalidate the first result).
pub(crate) async fn auth_lock(id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    static LOCKS: LockTable = LazyLock::new(Default::default);
    keyed_lock(&LOCKS, id).await
}

fn emit_status(app: &AppHandle, account_id: &str, state: &str, detail: String, pending: i64) {
    send_status(app, account_id, state, detail, pending, false, false, None);
}

#[allow(clippy::too_many_arguments)]
fn send_status(
    app: &AppHandle,
    account_id: &str,
    state: &str,
    detail: String,
    pending: i64,
    needs_review: bool,
    needs_reauth: bool,
    progress: Option<crate::models::SyncProgress>,
) {
    let status = SyncStatusPayload {
        account_id: account_id.to_string(),
        state: state.into(),
        detail,
        pending_ops_count: pending,
        progress,
        needs_review,
        needs_reauth,
    };
    crate::main_window::remember_sync_status(app, account_id, &status);
    let _ = app.emit("waftmail://sync-status", status);
}

const IMAP_LOGIN_CHECK: &str = "imap_login_check";

pub(crate) fn imap_password_accepted(db: &Database, id: &str) -> Result<(), String> {
    db.set_account_reauth(id, false)?;
    db.clear_sync_cursor(id, IMAP_LOGIN_CHECK)
}

pub(crate) fn note_rejected_password(db: &Database, account: &Account, error: &str) {
    // Android cannot recover credentials if its platform key was lost. Ask the user to sign in again.
    #[cfg(target_os = "android")]
    if crate::credentials::account_has_secret(&account.id) == Ok(false) {
        if let Err(error) = db.set_account_reauth(&account.id, true) {
            tracing::warn!("无法记录邮箱登录状态: {error}");
        }
        return;
    }
    if account.auth_method != AuthMethod::Password {
        return;
    }
    let result = (|| {
        if pop3::login_rejected(error) {
            return db.set_account_reauth(&account.id, true);
        }
        let Some(code) = imap::login_reply_code(error) else { return Ok(()); };
        db.set_sync_cursor(&account.id, "imap_login_last_reply", code)?;
        if !imap::login_rejected(error) {
            return Ok(());
        }
        let now = chrono::Utc::now().timestamp_millis();
        let recent_failure = db.get_sync_cursor(&account.id, IMAP_LOGIN_CHECK)?
            .and_then(|value| value.parse::<i64>().ok())
            .is_some_and(|then| (0..=900_000).contains(&(now - then)));
        // In particular, a single AUTHENTICATIONFAILED can clear with the same saved password.
        if recent_failure || matches!(code, "EXPIRED" | "APP_PASSWORD_REQUIRED") {
            db.set_account_reauth(&account.id, true)?;
        }
        db.set_sync_cursor(&account.id, IMAP_LOGIN_CHECK, &now.to_string())
    })();
    if let Err(error) = result {
        tracing::warn!("无法记录邮箱登录状态: {error}");
    }
}

pub(crate) const MISSING_TARGET: &str = "目标文件夹已被移除，请重新选择目录，并在设置的邮箱页关闭旧操作。";
pub(crate) const FLAG_RETRIES_EXHAUSTED: &str = "邮件标记多次提交失败：";

/// Failures that stop an operation until the user looks at it; retrying alone cannot help.
fn is_review_reason(error: &str) -> bool {
    [
        imap::MOVE_OUTCOME_UNKNOWN,
        imap::MOVE_UNSUPPORTED,
        imap::MOVE_TARGET_UNCLEAR,
        imap::MOVED_UID_MISSING,
        imap::ARCHIVE_UNCONFIRMED,
        imap::ARCHIVED_NOT_FOUND,
        imap::CHANGED_FOLDER,
        MISSING_TARGET,
    ]
    .contains(&error)
}

/// What keeps the account from being up to date, in the words the window shows. Operations
/// paused for the user are counted with their reason, so the window can send the user to
/// settings instead of offering a retry that would skip them again.
pub(crate) fn problem_detail(
    db: &Database,
    account_id: &str,
    error: Option<String>,
    pending: i64,
) -> (String, bool) {
    let review = db.review_summary(account_id).ok().flatten();
    match (error, review) {
        (_, Some((count, reason))) => (format!("有 {count} 项邮件操作需要你处理：{reason}"), true),
        (None, None) if pending > 0 && db.waiting_for_qq_folders(account_id).unwrap_or(false) => {
            (imap::QQ_ARCHIVE_HINT.into(), false)
        }
        (Some(error), None) => (error, false),
        (None, None) => (format!("有 {pending} 项邮件操作等待提交"), false),
    }
}

fn emit_problem(
    app: &AppHandle,
    db: &Database,
    account_id: &str,
    error: Option<String>,
    pending: i64,
) -> String {
    let (detail, needs_review) = problem_detail(db, account_id, error, pending);
    let needs_reauth = db.account_needs_reauth(account_id).unwrap_or(false);
    // Both clients condense retrying statuses to a count. Keep the QQ setting visible.
    let state = if needs_reauth || needs_review || detail == imap::QQ_ARCHIVE_HINT
        || (pending == 0 && imap::login_reply_code(&detail).is_none())
    {
        "error"
    } else {
        "retrying"
    };
    send_status(app, account_id, state, detail.clone(), pending, needs_review, needs_reauth, None);
    detail
}

fn writing_status<'a>(app: &'a AppHandle, id: &'a str) -> impl FnMut(i64) + 'a {
    let mut last_update = None;
    move |count| {
        let now = std::time::Instant::now();
        if count == 0 || last_update.is_none_or(|previous| now.duration_since(previous) >= Duration::from_millis(250)) {
            emit_status(app, id, "writing", format!("正在提交邮件操作，剩余 {count} 项"), count);
            last_update = Some(now);
        }
    }
}

pub(crate) fn emit_data_changes(app: &AppHandle, db: &Database) {
    if let Some(changes) = db.take_sync_changes() {
        let _ = app.emit("waftmail://data-changed", changes);
    }
}

pub async fn sync_account_now(
    app: &AppHandle,
    db: &Database,
    account_id: &str,
) -> Result<usize, String> {
    let _guard = account_lock(account_id).await;
    let res = sync_locked(app, db, account_id).await;
    db.shrink_memory();
    res
}

pub(crate) async fn refresh_account(
    app: &AppHandle, db: &Database, account_id: &str,
) -> Result<usize, String> {
    let _guard = account_lock(account_id).await;
    db.nudge_failed_flags(account_id)?;
    sync_locked(app, db, account_id).await
}

/// A burst of arriving mail is announced message by message; give it a moment so one sync
/// collects all of it.
const NEW_MAIL_SETTLE: Duration = Duration::from_secs(1);

/// Syncs, waits `interval`, and repeats until `sync` returns `None`.
///
/// `wake` cuts the wait short: the new-mail watcher signals it when the inbox grew, so the
/// next sync runs now (after `settle`) instead of at the next interval. A signal that
/// arrives while a sync is running is kept and starts another one right after it, because
/// the running sync may already have read the inbox. After a failed sync the wait grows as
/// before and is not cut short, so a server in trouble is not contacted any sooner. Only a
/// change of `network` ends it: another proxy, or none, may be all that was wrong.
async fn poll_account<F, Fut>(
    interval: Duration,
    wake: &tokio::sync::Notify,
    mut network: tokio::sync::watch::Receiver<u64>,
    settle: Duration,
    mut sync: F,
) where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<bool>>,
{
    use futures::FutureExt;
    let mut failures = 0;
    loop {
        // Whatever was announced up to this point is covered by the sync that starts here,
        // so a burst of new mail leads to one sync, not one per message.
        let _ = wake.notified().now_or_never();
        network.borrow_and_update();
        let Some(ok) = sync().await else { break };
        failures = if ok { 0 } else { (failures + 1).min(3) };
        let delay = (interval * (1 << failures)).min(Duration::from_secs(300));
        if failures == 0 {
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                _ = wake.notified() => tokio::time::sleep(settle).await,
            }
        } else {
            tokio::select! {
                _ = tokio::time::sleep(delay) => {}
                Ok(()) = network.changed() => failures = 0,
            }
        }
    }
}

/// A network nobody changes.
#[cfg(test)]
fn same_network() -> tokio::sync::watch::Receiver<u64> {
    tokio::sync::watch::channel(0).1
}

/// Whether everything that looks for mail or changes by itself is to rest.
///
/// A phone does so only while the app is on the screen: after that its system calls for mail
/// from time to time, and open connections would only cost power. A computer never rests.
pub(crate) static RESTING: Rest = Rest(LazyLock::new(|| tokio::sync::watch::Sender::new(false)));

pub(crate) struct Rest(LazyLock<tokio::sync::watch::Sender<bool>>);

impl Rest {
    /// What is running is finished, not broken off. Whoever ends the rest looks for new mail
    /// themselves; the next look by itself follows after the usual time.
    #[cfg_attr(not(test), allow(dead_code))] // For waftmail-core (`Core::set_resting`).
    pub(crate) fn set(&self, rests: bool) {
        self.0.send_if_modified(|now| std::mem::replace(now, rests) != rests);
    }

    pub(crate) async fn until(&self, rests: bool) {
        // The sender lives as long as the app.
        let _ = self.0.subscribe().wait_for(|now| *now == rests).await;
    }

    /// One look for mail, unless it is time to rest.
    async fn look<Fut: Future<Output = Option<bool>>>(&self, sync: impl FnOnce() -> Fut) -> Option<bool> {
        if *self.0.borrow() {
            self.until(false).await;
            return Some(true);
        }
        sync().await
    }

    /// Drops `work` for the time of rest and starts it anew afterwards, until it ends by itself.
    async fn suspends<Fut: Future<Output = ()>>(&self, work: impl Fn() -> Fut) {
        loop {
            self.until(false).await;
            tokio::select! {
                () = work() => break,
                () = self.until(true) => {}
            }
        }
    }
}

pub async fn background_sync(app: AppHandle, db: Database) {
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut workers = HashMap::new();
    loop {
        RESTING.until(false).await;
        if db.release_due_snoozes().is_ok_and(|count| count > 0) {
            let _ = app.emit("waftmail://data-changed", ());
        }
        workers.retain(|_, worker: &mut tauri::async_runtime::JoinHandle<()>| !worker.inner().is_finished());
        if let Ok(ids) = db.sync_account_ids() {
            for id in ids {
                workers.entry(id.clone()).or_insert_with(|| {
                    let (app, db) = (app.clone(), db.clone());
                    tauri::async_runtime::spawn(async move {
                        let wake = tokio::sync::Notify::new();
                        let polling = poll_account(Duration::from_secs(60), &wake, crate::net_proxy::changes(), NEW_MAIL_SETTLE, || {
                            let (app, db, id) = (&app, &db, &id);
                            RESTING.look(move || async move {
                                match db.can_sync_in_background(id) {
                                    Ok(true) => Some(sync_account_now(app, db, id).await.is_ok()),
                                    Ok(false) => None,
                                    Err(_) => Some(false),
                                }
                            })
                        });
                        // The watcher lives exactly as long as this worker: when polling ends
                        // (account removed, or waiting for a new password) it is dropped and
                        // its connection closes. If watching is not possible it simply
                        // finishes and polling carries on alone.
                        let watching = async {
                            RESTING.suspends(|| super::watch::watch_account(&db, &id, &wake)).await;
                            std::future::pending::<()>().await
                        };
                        tokio::select! {
                            _ = polling => {}
                            _ = watching => {}
                        }
                    })
                });
            }
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
}

#[tokio::test]
async fn slow_account_does_not_block_repeated_polls_for_another_account() {
    let gate = std::sync::Arc::new(tokio::sync::Notify::new());
    let slow = {
        let gate = gate.clone();
        tokio::spawn(async move {
            let wake = tokio::sync::Notify::new();
            poll_account(Duration::from_millis(5), &wake, same_network(), Duration::ZERO, move || {
                let gate = gate.clone();
                async move { gate.notified().await; None }
            })
            .await
        })
    };
    let mut rounds = 0;
    let wake = tokio::sync::Notify::new();
    tokio::time::timeout(Duration::from_secs(1), poll_account(Duration::from_millis(5), &wake, same_network(), Duration::ZERO, || {
        rounds += 1;
        std::future::ready((rounds < 4).then_some(true))
    })).await.unwrap();
    assert_eq!(rounds, 4);
    assert!(!slow.is_finished());
    gate.notify_one();
    slow.await.unwrap();
}

/// Waits (on a slow machine, for seconds) until `rounds` syncs have run, then checks that
/// no further one follows.
#[cfg(test)]
async fn settles_at(rounds: &std::sync::atomic::AtomicUsize, expected: usize) {
    use std::sync::atomic::Ordering;
    tokio::time::timeout(Duration::from_secs(10), async {
        while rounds.load(Ordering::SeqCst) < expected {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("sync {expected} never ran"));
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(rounds.load(Ordering::SeqCst), expected);
}

#[tokio::test]
async fn new_mail_starts_the_next_sync_at_once_but_never_shortens_a_backoff() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // Healthy account, one sync per 30 s. Without a signal nothing happens for a while.
    let wake = Arc::new(tokio::sync::Notify::new());
    let rounds = Arc::new(AtomicUsize::new(0));
    let worker = {
        let (wake, rounds) = (wake.clone(), rounds.clone());
        tokio::spawn(async move {
            poll_account(Duration::from_secs(30), &wake, same_network(), Duration::from_millis(20), || {
                rounds.fetch_add(1, Ordering::SeqCst);
                std::future::ready(Some(true))
            })
            .await
        })
    };
    settles_at(&rounds, 1).await;
    // New mail: the next sync runs right away instead of 30 s later.
    wake.notify_one();
    settles_at(&rounds, 2).await;
    // Several announcements in one burst are one sync.
    wake.notify_one();
    wake.notify_one();
    wake.notify_one();
    settles_at(&rounds, 3).await;
    worker.abort();

    // An account whose sync fails keeps its growing wait, signal or not.
    let rounds = Arc::new(AtomicUsize::new(0));
    let (network, changes) = tokio::sync::watch::channel(0);
    let failing = {
        let (wake, rounds) = (wake.clone(), rounds.clone());
        tokio::spawn(async move {
            poll_account(Duration::from_secs(30), &wake, changes, Duration::from_millis(20), || {
                rounds.fetch_add(1, Ordering::SeqCst);
                std::future::ready(Some(false))
            })
            .await
        })
    };
    settles_at(&rounds, 1).await;
    wake.notify_one();
    settles_at(&rounds, 1).await;
    // Another way to reach the server is tried at once, each time one is chosen.
    network.send_modify(|n| *n += 1);
    settles_at(&rounds, 2).await;
    network.send_modify(|n| *n += 1);
    settles_at(&rounds, 3).await;
    failing.abort();
}

#[tokio::test]
async fn mail_announced_during_a_sync_is_fetched_by_one_more_sync_right_after() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let wake = Arc::new(tokio::sync::Notify::new());
    let rounds = Arc::new(AtomicUsize::new(0));
    let worker = {
        let (wake, rounds) = (wake.clone(), rounds.clone());
        tokio::spawn(async move {
            poll_account(Duration::from_secs(30), &wake, same_network(), Duration::from_millis(10), || {
                let (wake, rounds) = (wake.clone(), rounds.clone());
                async move {
                    // The first sync is still running when the announcement comes in.
                    if rounds.fetch_add(1, Ordering::SeqCst) == 0 {
                        wake.notify_one();
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    Some(true)
                }
            })
            .await
        })
    };
    settles_at(&rounds, 2).await;
    worker.abort();
}

#[tokio::test]
async fn a_phone_at_rest_neither_looks_for_mail_nor_keeps_a_connection() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// Counts the watchers that are alive.
    struct Alive(Arc<AtomicUsize>);
    impl Drop for Alive {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let rest = Arc::new(Rest(LazyLock::new(|| tokio::sync::watch::Sender::new(false))));
    let (rounds, watchers) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let worker = {
        let (rest, rounds, watchers) = (rest.clone(), rounds.clone(), watchers.clone());
        tokio::spawn(async move {
            let wake = tokio::sync::Notify::new();
            let polling = poll_account(Duration::from_millis(20), &wake, same_network(), Duration::ZERO, || {
                rest.look(|| {
                    rounds.fetch_add(1, Ordering::SeqCst);
                    std::future::ready(Some(true))
                })
            });
            let watching = rest.suspends(|| async {
                watchers.fetch_add(1, Ordering::SeqCst);
                let _alive = Alive(watchers.clone());
                std::future::pending::<()>().await
            });
            tokio::join!(polling, watching)
        })
    };
    let until = |what: &'static str, done: Box<dyn Fn() -> bool>| async move {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !done() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{what}"))
    };
    let (seen, alive) = (rounds.clone(), watchers.clone());
    until("it never looked for mail", Box::new(move || seen.load(Ordering::SeqCst) > 2 && alive.load(Ordering::SeqCst) == 1)).await;

    rest.set(true);
    let alive = watchers.clone();
    until("the watcher stayed", Box::new(move || alive.load(Ordering::SeqCst) == 0)).await;
    let before = rounds.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(rounds.load(Ordering::SeqCst) <= before + 1);

    rest.set(false);
    let (seen, alive) = (rounds.clone(), watchers.clone());
    until("it did not wake up", Box::new(move || seen.load(Ordering::SeqCst) > before + 2 && alive.load(Ordering::SeqCst) == 1)).await;
    worker.abort();
}

#[tokio::test]
async fn a_watcher_that_ends_by_itself_is_not_started_again() {
    let rest = Rest(LazyLock::new(|| tokio::sync::watch::Sender::new(false)));
    let starts = std::sync::atomic::AtomicUsize::new(0);
    rest.suspends(|| async {
        starts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    })
    .await;
    assert_eq!(starts.into_inner(), 1);
}

/// How long typing has to rest before a draft goes up. Every upload carries all files again,
/// so a letter with heavy ones waits longer.
fn upload_pause(req: &ComposeRequest) -> Duration {
    let size = |file: &crate::models::ComposeAttachment| file.size.unwrap_or(0).max(file.data_base64.len() as i64);
    let heavy = req.attachments.iter().map(size).sum::<i64>() / 100_000;
    Duration::from_secs(15 + heavy.clamp(0, 285) as u64)
}

/// Keep keystrokes durable locally. Only the latest pause in this editor
/// may release the upload, even if an unrelated sync runs in the meantime.
pub(crate) fn autosave_draft(app: &AppHandle, db: &Database, req: ComposeRequest) -> Result<String, String> {
    let (account, pause) = (req.account_id.clone(), upload_pause(&req));
    let token = uuid::Uuid::new_v4();
    let id = crate::commands::persist_draft_checked(db, req, None, DraftWrite::Autosave(token))?;
    let (app, db, draft) = (app.clone(), db.clone(), id.clone());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(pause).await;
        match db.release_autosave(&draft, token) {
            Ok(true) => schedule_follow_up(&app, &db, &account, false),
            Ok(false) => (),
            Err(error) => tracing::warn!("草稿同步调度失败: {error}"),
        }
    });
    Ok(id)
}

/// Follow-up work requested by local actions, per account. `true` means the action moved
/// mail between folders, which needs a pull afterwards; flag changes only need the push.
static FOLLOW_UPS: LazyLock<std::sync::Mutex<HashMap<String, bool>>> =
    LazyLock::new(Default::default);

/// Sends the user's change (read, star, archive, …) to the server soon.
///
/// Requests made while one is already waiting are folded into it, so ten quick actions end
/// up as one connection instead of ten full syncs queued behind each other.
pub fn schedule_follow_up(app: &AppHandle, db: &Database, account_id: &str, moved_mail: bool) {
    {
        let mut waiting = FOLLOW_UPS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pull) = waiting.get_mut(account_id) {
            *pull |= moved_mail;
            return;
        }
        waiting.insert(account_id.to_owned(), moved_mail);
    }
    let (app, db, account_id) = (app.clone(), db.clone(), account_id.to_owned());
    tauri::async_runtime::spawn(async move {
        // Give a burst of actions a moment to finish before going to the network.
        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
        let _guard = account_lock(&account_id).await;
        // Taken only now: whatever was requested while we waited is covered by this run.
        let moved_mail = FOLLOW_UPS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&account_id)
            .unwrap_or(false);
        let imap_style = db.get_account(&account_id).ok().flatten().is_some_and(|a| {
            !matches!(
                (&a.provider, &a.auth_method),
                (ProviderKind::Gmail, AuthMethod::Oauth) | (ProviderKind::Outlook, AuthMethod::Oauth)
            )
        });
        // Only IMAP hands out new message numbers when mail moves; there the folders have to
        // be read again. Gmail and Outlook keep their ids, the push alone is enough.
        if !moved_mail || !imap_style {
            // Even a flag can need a FETCH if the message just moved.
            let pushed = push_locked(&app, &db, &account_id).await;
            if pushed.err().as_deref() != Some(imap::MOVED_UID_PENDING) {
                return;
            }
        }
        let _ = sync_locked(&app, &db, &account_id).await;
    });
}

/// Sends queued local changes to the server without reading the mailbox back.
async fn push_locked(app: &AppHandle, db: &Database, account_id: &str) -> Result<(), String> {
    let Some(account) = db.get_account(account_id)? else {
        return Err("账号不存在".into());
    };
    let initial = db.sync_pending_count(account_id)?;
    if account.provider == ProviderKind::Demo || initial == 0 {
        return Ok(());
    }
    let mut progress = writing_status(app, account_id);
    progress(initial);
    let changes = db.track_sync_changes(account_id);
    let db = &changes;
    let res = async {
        let mut secret = load_secret(account_id)?;
        if account.auth_method == AuthMethod::Oauth {
            oauth::ensure_fresh_access_token(db, account_id, &account.provider, &mut secret)
                .await?;
        }
        let mut session = None;
        let written = drain_pending_ops(db, &account, &secret, &mut session, progress).await;
        imap::close(session).await;
        written
    }
    .await;
    let pending = db.sync_pending_count(account_id).unwrap_or(0);
    match &res {
        Ok(()) if pending == 0 => {
            emit_status(app, account_id, "idle", "已同步至最新".into(), pending)
        }
        Ok(()) => {
            emit_problem(app, db, account_id, None, pending);
        }
        Err(e) if e == imap::MOVED_UID_PENDING => {
            emit_status(app, account_id, "syncing", e.clone(), pending);
        }
        Err(e) => {
            crate::credentials::invalidate_account_secret(account_id);
            note_rejected_password(db, &account, e);
            emit_problem(app, db, account_id, Some(e.clone()), pending);
        }
    }
    emit_data_changes(app, db);
    res
}

async fn sync_locked(app: &AppHandle, db: &Database, account_id: &str) -> Result<usize, String> {
    let Some(account) = db.get_account(account_id)? else {
        return Err("账号不存在".into());
    };

    if account.provider == ProviderKind::Demo {
        let pending = db.count_pending_ops(Some(account_id)).unwrap_or(0);
        emit_status(app, account_id, "idle", "本地演示邮箱已就绪".into(), pending);
        return Ok(0);
    }

    let pending_count = db.sync_pending_count(account_id).unwrap_or(0);
    emit_status(
        app,
        account_id,
        "syncing",
        format!("正在同步 {}…", account.email),
        pending_count,
    );

    let changes = db.track_sync_changes(account_id)
        .track_inbox_notifications(account_id, account.last_synced_at);
    let db = &changes;
    let round_started = std::time::Instant::now();
    let work = tokio::time::timeout(std::time::Duration::from_secs(3600), async {
        let mut secret = load_secret(account_id)?;
        // 1. Drain pending_ops first (refresh OAuth token if needed)
        if account.auth_method == AuthMethod::Oauth {
            oauth::ensure_fresh_access_token(db, account_id, &account.provider, &mut secret)
                .await?;
        }
        // Authenticate once before touching any IMAP operation and keep the connection for receiving.
        let mut session = if uses_imap(&account) {
            Some(connect_for_sync(db, &account, &secret).await?)
        } else {
            None
        };
        emit_data_changes(app, db);
        let mut progress = writing_status(app, account_id);
        if pending_count > 0 {
            progress(pending_count);
        }
        let written = drain_pending_ops(db, &account, &secret, &mut session, progress).await;
        let before_pull = db.sync_pending_count(account_id)?;
        emit_status(app, account_id, "syncing", format!("正在同步 {}…", account.email),
            before_pull);
        let attachments_dir = app
            .path()
            .app_data_dir()
            .map_err(|e| e.to_string())?
            .join("attachments");
        if let Some(config) = &account.server_config.pop3 {
            let password = secret.password.as_deref().ok_or("钥匙串中未找到密码")?;
            let user = account.server_config.login(&account.email);
            return pop3::sync_account(db, account_id, config, user, password, &attachments_dir).await;
        }

        // 2. Pull remote changes
        let pulled = match (&account.provider, &account.auth_method) {
            (ProviderKind::Gmail, AuthMethod::Oauth) => {
                let tok = oauth::ensure_fresh_access_token(
                    db,
                    account_id,
                    &account.provider,
                    &mut secret,
                )
                .await?;
                gmail::sync_gmail_account(db, account_id, &tok).await
            }
            (ProviderKind::Outlook, AuthMethod::Oauth) => {
                let tok = oauth::ensure_fresh_access_token(
                    db,
                    account_id,
                    &account.provider,
                    &mut secret,
                )
                .await?;
                graph::sync_graph_account(db, account_id, &tok).await
            }
            _ => {
                let (cred, is_oauth) = if let Some(ref pwd) = secret.password {
                    (pwd.as_str(), false)
                } else if let Some(ref tok) = secret.access_token {
                    (tok.as_str(), true)
                } else {
                    return Err("钥匙串中未找到密码或授权令牌".into());
                };
                let mut last_progress: Option<(String, std::time::Instant)> = None;
                imap::sync_imap_account(
                    session.take(),
                    db,
                    account_id,
                    &account.email,
                    &account.server_config,
                    cred,
                    is_oauth,
                    &attachments_dir,
                    |progress| {
                        if last_progress.as_ref().is_none_or(|(folder, time)| {
                            folder != &progress.folder || time.elapsed() >= std::time::Duration::from_millis(250)
                        }) {
                            last_progress = Some((progress.folder.clone(), std::time::Instant::now()));
                            send_status(app, account_id, "syncing", format!("正在同步 {}…", account.email),
                                pending_count, false, false, Some(progress));
                        }
                    },
                )
                .await
            }
        };
        imap::close(session).await;

        let n = pulled?;
        // FETCH can supply a new UID even when SEARCH was still empty.
        // Queue a fresh round after this account lock is released. Operations
        // still in backoff stay queued for the regular background sync.
        let waiting = matches!(written.as_ref().err().map(String::as_str), Some(imap::MOVED_UID_PENDING | imap::ARCHIVE_PENDING));
        // A pull can release an entire slot without reducing its size (a
        // review became pending or a dismissed MOVE released its flags).
        let unblocked = before_pull > 0 && (written.is_ok() || db.sync_pending_count(account_id)? < before_pull);
        if before_pull > 0 && uses_imap(&account) && db.list_due_pending_ops(account_id)?.iter()
            .any(|op| unblocked || waiting || matches!(op.last_error.as_deref(), Some(imap::MOVED_UID_PENDING | imap::ARCHIVE_PENDING)))
        {
            schedule_follow_up(app, db, account_id, true);
        }
        if let Err(error) = written {
            let settled = matches!(error.as_str(), imap::SPAM_NOT_FOUND | imap::ARCHIVED_NOT_FOUND | imap::MOVED_UID_MISSING
                | imap::ARCHIVE_UNCONFIRMED | imap::ARCHIVE_CREATE_FAILED | imap::CHANGED_FOLDER)
                && db.count_pending_ops(Some(account_id))? == 0;
            if !waiting && !settled {
                return Err(error);
            }
        }
        Ok::<_, String>(n)
    });
    tokio::pin!(work);

    // A first sync can run for many minutes. Tell the window whenever new mail has been
    // stored since the last look, instead of only once at the very end.
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(1500));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut notified = false;
    let res = loop {
        tokio::select! {
            done = &mut work => break done,
            _ = tick.tick() => {
                emit_data_changes(app, db);
                crate::sign_in_notch::present(app, db);
                if !notified {
                    notified = crate::mail_notifications::announce(app, db);
                }
            }
        }
    }
    .unwrap_or_else(|_| Err("同步已到本轮时限，已保存的邮件将在下一轮继续核对".into()));
    if let Err(e) = &res {
        crate::credentials::invalidate_account_secret(account_id);
        note_rejected_password(db, &account, e);
    }
    // How long a round takes and how much it stored, for anyone measuring sync speed
    // (shown with RUST_LOG=waftmail_lib=debug). The account id is an opaque local id.
    tracing::debug!(
        account = account_id,
        stored = res.as_ref().ok().copied().unwrap_or(0),
        ok = res.is_ok(),
        elapsed_ms = round_started.elapsed().as_millis() as u64,
        "sync round finished"
    );

    let after_pending = db.sync_pending_count(account_id).unwrap_or(0);
    let result = match res {
        Ok(cnt) if after_pending == 0 => {
            emit_status(
                app,
                account_id,
                "idle",
                if cnt > 0 {
                    format!("已同步 {cnt} 封新邮件")
                } else {
                    "已同步至最新".into()
                },
                after_pending,
            );
            Ok(cnt)
        }
        Ok(cnt) => {
            emit_problem(app, db, account_id, None, after_pending);
            Ok(cnt)
        }
        Err(error) => Err(emit_problem(app, db, account_id, Some(error), after_pending)),
    };
    // Publish unannounced commits even if the provider failed partway through the sync.
    emit_data_changes(app, db);
    crate::sign_in_notch::present(app, db);
    if !notified {
        crate::mail_notifications::announce(app, db);
    }
    // New inbox mail is handed to the decision model, if the user has one turned on.
    crate::decision::schedule(app, db);
    if result.as_ref().is_ok_and(|count| *count > 0) {
        crate::todos::wake_auto_scan();
    }
    result
}

pub(crate) fn uses_imap(account: &Account) -> bool {
    account.server_config.pop3.is_none()
        && !matches!(
            (&account.provider, &account.auth_method),
            (ProviderKind::Gmail | ProviderKind::Outlook, AuthMethod::Oauth)
        )
}

pub(crate) async fn connect_for_sync(
    db: &Database,
    account: &Account,
    secret: &crate::credentials::AccountSecret,
) -> Result<imap::ImapSession, String> {
    let (credential, is_oauth) = if let Some(password) = &secret.password {
        (password.as_str(), false)
    } else if let Some(token) = &secret.access_token {
        (token.as_str(), true)
    } else {
        return Err("钥匙串中未找到密码或授权令牌".into());
    };
    let via = crate::net_proxy::via(&account.id);
    let session = imap::connect_imap(via, &account.server_config, &account.email, credential, is_oauth).await?;
    if !is_oauth {
        imap_password_accepted(db, &account.id)?;
    }
    Ok(session)
}

pub(crate) async fn drain_pending_ops(
    db: &Database,
    account: &Account,
    secret: &crate::credentials::AccountSecret,
    session: &mut Option<imap::ImapSession>,
    mut progress: impl FnMut(i64),
) -> Result<(), String> {
    if account.server_config.pop3.is_some() {
        return Ok(());
    }
    let mut moves = imap::ImapMoveContext::default();
    for _ in 0..5 {
        let ops = db.list_due_pending_ops(&account.id)?;
        if ops.is_empty() {
            break;
        }
        // A reverse move may have arrived while awaiting the server. Apply it
        // on this session before pulling the intermediate folder contents.
        drain_batch(db, account, secret, session, &mut moves, ops, &mut progress).await?;
    }
    super::drafts::drain(db, account, secret, session).await
}

fn merge_flag_write(batch: &mut MutationOpPayload, next: MutationOpPayload) -> bool {
    if batch.action != next.action
        || !batch.rebound_uids.is_empty() || !next.rebound_uids.is_empty()
        || !matches!(batch.action.as_str(), "read" | "unread" | "star" | "unstar" | "answered")
        || batch.target_folder_id.is_some()
        || next.target_folder_id.is_some()
        || next.uid_validities.iter().any(|(folder, epoch)| batch.uid_validities.get(folder).is_some_and(|old| old != epoch))
        || next.remote_uids.iter().any(|(folder, _)| {
            next.uid_validities.get(folder).is_none_or(|epoch| {
                *epoch == 0 || batch.uid_validities.get(folder).is_some_and(|old| old != epoch)
            })
        })
    {
        return false;
    }
    batch.uid_validities.extend(next.uid_validities);
    batch.remote_uids.extend(next.remote_uids);
    true
}

/// The server's name for the folder a restore puts mail back into. `None` is the Inbox:
/// that is also where mail goes when its earlier folder no longer exists.
pub(crate) fn restore_destination(db: &Database, account: &Account, folder_id: &str) -> Result<Option<String>, String> {
    let Some((remote_name, role)) = db.restore_target(&account.id, folder_id)? else {
        return Ok(None);
    };
    Ok(match (&account.provider, &account.auth_method) {
        // Trashing removes the mutually exclusive Inbox and Spam labels.
        (ProviderKind::Gmail, AuthMethod::Oauth) => match role.as_str() {
            "inbox" => Some("INBOX".to_owned()),
            "spam" => Some("SPAM".to_owned()),
            _ => None,
        },
        // Outlook's own folders are addressed by their well-known names.
        (ProviderKind::Outlook, AuthMethod::Oauth) => match role.as_str() {
            "inbox" => None,
            "sent" => Some("sentitems".to_owned()),
            "spam" => Some("junkemail".to_owned()),
            "trash" => Some("deleteditems".to_owned()),
            "drafts" => Some("drafts".to_owned()),
            "archive" => Some("archive".to_owned()),
            _ => Some(remote_name),
        },
        _ => (role != "inbox").then_some(remote_name),
    })
}

async fn drain_batch(
    db: &Database,
    account: &Account,
    secret: &crate::credentials::AccountSecret,
    session: &mut Option<imap::ImapSession>,
    moves: &mut imap::ImapMoveContext,
    ops: Vec<crate::models::PendingOp>,
    progress: &mut impl FnMut(i64),
) -> Result<(), String> {
    let mut first_error = None;
    let mut failed_slots = std::collections::HashSet::new();
    let mut narrowed_slots = std::collections::HashSet::new();
    let mut ops = ops.into_iter().peekable();
    while let Some(mut op) = ops.next() {
        if failed_slots.contains(&op.slot_key) {
            continue;
        }
        // Letters that turned out to be gone were taken out of it after this batch was read.
        if narrowed_slots.contains(&op.slot_key) {
            let Some(payload) = db.queued_payload(&op.op_id)? else { continue };
            op.payload_json = payload;
        }
        let mut payload = serde_json::from_str::<MutationOpPayload>(&op.payload_json).map_err(|e| e.to_string());
        let changes_flag = payload.as_ref().is_ok_and(|p| matches!(p.action.as_str(), "read" | "unread" | "star" | "unstar" | "answered"));
        let unarchive = payload.as_ref().is_ok_and(|p| p.action == "unarchive");
        let save_sent = payload.as_ref().is_ok_and(|p| p.action == SAVE_SENT_COPY);
        let server_filed = save_sent && matches!(sent_copy_write(account), DraftWrite::ServerFiledSent);
        let mut group = vec![op];
        if uses_imap(account) && group[0].attempt == 0 {
            if let Ok(batch) = &mut payload {
                // Opposite flags and moves are ordering barriers. A previously refused group
                // is retried one entry at a time so a stale UID cannot delay its neighbours.
                while let Some(candidate) = ops.peek() {
                    if candidate.attempt != 0 || failed_slots.contains(&candidate.slot_key) {
                        break;
                    }
                    let Ok(next) = serde_json::from_str(&candidate.payload_json) else { break };
                    if !merge_flag_write(batch, next) {
                        break;
                    }
                    group.push(ops.next().expect("peeked operation"));
                }
            }
        }
        if !server_filed && uses_imap(account) && session.is_none()
            && (save_sent || payload.as_ref().is_ok_and(|p| !p.remote_uids.is_empty()))
        {
            // Connection failures belong to the account, not to every queued message.
            *session = Some(connect_for_sync(db, account, secret).await?);
        }
        let mut move_started = false;
        let res = tokio::time::timeout(Duration::from_secs(90), async {
            let payload = payload?;
            if save_sent {
                let id = payload.message_id.as_deref().ok_or("缺少发件副本 ID")?;
                // Older versions queued APPEND even for server-filed deliveries.
                // Settle only that operation; the local message stays until sync.
                if server_filed {
                    return Ok(());
                }
                let live = session.as_mut().ok_or("IMAP 连接不可用")?;
                return imap::save_sent_copy(live, db, &account.id, id, moves).await;
            }
            let dest = match payload.target_folder_id.as_deref() {
                Some(id) if matches!(payload.action.as_str(), "notSpam" | "unarchive") && account.provider == ProviderKind::Gmail
                    && account.auth_method == AuthMethod::Oauth => {
                    let (_, role) = db.restore_target(&account.id, id)?.ok_or(MISSING_TARGET)?;
                    Some(role)
                }
                Some(id) if payload.action == "notSpam" => {
                    Some(restore_destination(db, account, id)?.ok_or(MISSING_TARGET)?)
                }
                Some(id) if matches!(payload.action.as_str(), "unarchive" | "move") && account.provider == ProviderKind::Outlook
                    && account.auth_method == AuthMethod::Oauth => restore_destination(db, account, id)?,
                Some(id) if payload.action == "restore" => restore_destination(db, account, id)?,
                Some(id) => Some(db.remote_folder(&account.id, id)?.ok_or(MISSING_TARGET)?),
                None => None,
            };
            let via = crate::net_proxy::via(&account.id);
            match (&account.provider, &account.auth_method) {
                (ProviderKind::Gmail, AuthMethod::Oauth) => {
                    let token = secret.access_token.as_deref().ok_or("missing token")?;
                    gmail::apply_gmail_action(via, token, &payload.action, &payload.provider_msg_ids, dest.as_deref()).await
                }
                (ProviderKind::Outlook, AuthMethod::Oauth) => {
                    let token = secret.access_token.as_deref().ok_or("missing token")?;
                    graph::apply_graph_action(via, token, &payload.action, &payload.provider_msg_ids, dest.as_deref()).await
                }
                _ if payload.remote_uids.is_empty() => Ok(()),
                _ => {
                    let live = session.as_mut().ok_or("IMAP 连接不可用")?;
                    imap::apply_imap_action(
                        live, db, &account.id, &group[0].op_id, &payload, dest.as_deref(), moves, &mut move_started,
                    ).await
                }
            }
        }).await.unwrap_or_else(|_| Err("远端操作超时".into()));

        match res {
            Ok(()) => {
                let receipt = std::mem::take(&mut moves.receipt);
                for op in group {
                    db.complete_with_receipt(&op.op_id, &receipt)?;
                    if !receipt.gone.is_empty() {
                        narrowed_slots.insert(op.slot_key);
                    }
                }
                progress(db.count_pending_ops(Some(&account.id))?);
            }
            Err(error) => {
                // Completed SEARCH and LIST commands leave the session usable for FETCH.
                if move_started || !matches!(error.as_str(), imap::MOVED_UID_PENDING | imap::ARCHIVE_PENDING) {
                    *session = None;
                    *moves = imap::ImapMoveContext::default();
                }
                let single = group.len() == 1;
                let error = if move_started {
                    imap::MOVE_OUTCOME_UNKNOWN.to_owned()
                } else if error == imap::ARCHIVE_PENDING && group[0].attempt >= 2 {
                    imap::ARCHIVE_UNCONFIRMED.to_owned()
                } else if single && !changes_flag && error == imap::MOVED_UID_PENDING && group[0].attempt >= 2 {
                    if unarchive { imap::ARCHIVED_NOT_FOUND } else { imap::MOVED_UID_MISSING }.to_owned()
                } else {
                    error
                };
                for op in group {
                    if single && is_review_reason(&error) {
                        db.mark_op_for_review(&op.op_id, &error)?;
                    } else if single && changes_flag && op.attempt >= 4 {
                        let reason = if error == imap::MOVED_UID_PENDING { imap::MOVED_UID_MISSING } else { &error };
                        db.mark_op_for_review(&op.op_id, &format!("{FLAG_RETRIES_EXHAUSTED}{reason}"))?;
                    } else if save_sent && op.attempt >= 4 {
                        db.mark_op_for_review(&op.op_id, &format!("服务器发件副本保存失败：{error}"))?;
                    } else {
                        db.fail_pending_op(&op.op_id, &error)?;
                    }
                    failed_slots.insert(op.slot_key);
                }
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

pub(crate) fn sent_copy_write(account: &Account) -> DraftWrite<'static> {
    if account.auth_method != AuthMethod::Password || !uses_imap(account) {
        return DraftWrite::Upsert;
    }
    // Use the same Message-ID on the wire and in the local Sent row even when
    // the provider files the SMTP submission itself. Never APPEND a second copy.
    if account.provider != ProviderKind::CustomImap || imap::is_gmail_host(&account.server_config) {
        return DraftWrite::ServerFiledSent;
    }
    // QQ and Eyou can file the message after SMTP acceptance, too late for an immediate
    // IMAP SEARCH to find it. Match the submission host, even for custom addresses.
    let host = account.server_config.smtp_host.trim().trim_end_matches('.').to_ascii_lowercase();
    if matches!(host.as_str(), "smtp.qq.com" | "smtp.exmail.qq.com" | "eyoumail.net")
        || host.ends_with(".eyoumail.net")
    {
        DraftWrite::ServerFiledSent
    } else {
        DraftWrite::SentCopy
    }
}

pub async fn send_message_now(
    app: &AppHandle, db: &Database, req: &ComposeRequest,
) -> Result<SendResponse, String> {
    req.validate_recipients()?;
    let Some(account) = db.get_account(&req.account_id)? else {
        return Err("找不到发送账号".into());
    };
    account.server_config.require_sending()?;

    let now = chrono::Utc::now().timestamp_millis();
    let send_id = uuid::Uuid::new_v4();
    let local_id = format!("{}:local-sent:{send_id}", account.id);
    let rfc_id = format!("<{send_id}@waftmail.local>");
    let sent_write = sent_copy_write(&account);
    let identify = matches!(sent_write, DraftWrite::SentCopy | DraftWrite::ServerFiledSent);
    let participants = |addresses: &[String]| addresses.iter().map(|email| Participant {
        name: email.clone(),
        email: email.clone(),
    }).collect();
    let save_local = |write| db.save_local_draft_checked(
        UpsertMessageInput {
            id: local_id.clone(),
            account_id: account.id.clone(),
            folder_id: format!("{}:sent", account.id),
            remote_uid: None,
            uid_validity: None,
            provider_msg_id: Some(local_id.clone()),
            provider_thread_id: req.thread_id.clone(),
            rfc_message_id: rfc_id.clone(),
            in_reply_to: req.in_reply_to.clone().unwrap_or_default(),
            reply_to: Vec::new(),
            references_header: req.references.clone().unwrap_or_default(),
            subject: req.subject.clone(),
            snippet: req.text_body.chars().take(140).collect(),
            from: Participant { name: account.display_name.clone(), email: account.email.clone() },
            to: participants(&req.to),
            cc: participants(&req.cc),
            bcc: participants(&req.bcc),
            date: now,
            is_unread: false,
            is_starred: false,
            is_answered: false,
            is_draft: false,
            is_sent: true,
            is_trash: false,
            is_spam: false,
            in_inbox: false,
            html_body: req.html_body.clone(),
            text_body: req.text_body.clone(),
            list_unsubscribe: None,
            list_unsubscribe_post: None,
            labels: vec![],
            attachments: req.attachment_info(&local_id),
            local_state: None,
        },
        req,
        None,
        write,
    );

    if account.provider == ProviderKind::Demo {
        save_local(DraftWrite::Upsert)?;
        db.record_confirmed_reply(req, false)?;
        return Ok(SendResponse {
            outcome: SendOutcome::Sent,
            message_id: Some(local_id),
            detail: "已发送（演示邮箱已存入「已发送」）".into(),
        });
    }

    // Attachments staged on disk are loaded only when Outlook Graph JSON upload requires base64;
    // MIME-based senders stream staged attachment bytes directly without extra base64 copies.
    if account.provider == ProviderKind::Outlook && account.auth_method == AuthMethod::Oauth {
        graph::validate_send_attachments(req)?;
    }
    let mut secret = load_secret(&account.id)?;
    let via = crate::net_proxy::via(&account.id);
    let resp = match (&account.provider, &account.auth_method) {
        (ProviderKind::Gmail, AuthMethod::Oauth) => {
            let tok = oauth::ensure_fresh_access_token(
                db,
                &account.id,
                &account.provider,
                &mut secret,
            )
            .await?;
            let thread_id = if db.reply_provider_message(req, "gmail")?.is_some() {
                let prefix = format!("{}:th:", account.id);
                req.thread_id.as_deref().and_then(|id| id.strip_prefix(&prefix))
            } else {
                None
            };
            gmail::send_gmail_message(via, &tok, &account.display_name, &account.email, req, thread_id).await
        }
        (ProviderKind::Outlook, AuthMethod::Oauth) => {
            let tok = oauth::ensure_fresh_access_token(
                db,
                &account.id,
                &account.provider,
                &mut secret,
            )
            .await?;
            if let Some(original) = db.reply_provider_message(req, "graph")? {
                graph::send_graph_reply(via, &tok, &original, &account.display_name, &account.email, req).await
            } else {
                let outgoing = super::files::hydrated(req)?;
                graph::send_graph_message(via, &tok, &outgoing).await
            }
        }
        _ => {
            let pwd = secret.password.as_deref().unwrap_or("");
            smtp::send_via_smtp(
                via,
                &account.server_config,
                &account.display_name,
                &account.email,
                pwd,
                req,
                identify.then_some((rfc_id.as_str(), now)),
            )
            .await
        }
    };

    let mut resp = resp;
    if resp.outcome == SendOutcome::Sent {
        let mut queued = match db.finish_immediate_draft(req) {
            Ok(removed) => removed,
            Err(error) => {
                resp.detail.push_str(&format!("。草稿清理失败: {error}"));
                false
            }
        };
        if account.auth_method != AuthMethod::Oauth {
            let append = matches!(sent_write, DraftWrite::SentCopy);
            match save_local(sent_write) {
                Ok(()) => queued |= append,
                Err(err) => resp.detail.push_str(&format!("。本地副本保存失败: {err}")),
            }
        }
        match db.record_confirmed_reply(req, uses_imap(&account)) {
            Ok(remote) => queued |= remote,
            Err(err) => tracing::warn!("保存回复状态失败: {err}"),
        }
        // SMTP already accepted the delivery. A failure saving the copy or flag must
        // only reschedule that IMAP write and can never enqueue another delivery.
        if queued {
            schedule_follow_up(app, db, &account.id, false);
        }
    }

    Ok(resp)
}
