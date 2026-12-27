//! What a compose window asks of the mail core: the app's own `save_draft`,
//! `stage_attachment`, `queue_delivery`, `discard_drafts`, `edit_local_draft` and
//! `suggest_contacts` (through `waftmail-core`), or, in sample mode, this process's memory.
//!
//! Nothing here touches the database on a window's thread. Every write (a save, a send, a
//! discard and its undo, reopening a draft) goes to one writer thread and runs there in the
//! order it was asked for: an autosave still on its way is written before the send or the
//! discard that follows it, never after, so it can't bring back a draft that was just sent or
//! thrown away. ComposeWindow.tsx gets the same order by chaining its saves (`saves.current`)
//! and awaiting them before `queueDelivery` and `reportComposeFinished`. Reads (contact
//! suggestions) and staging a picked file run on threads of their own, so a large save never
//! holds up the suggestion list.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use futures::channel::oneshot;
use futures::future::{FutureExt, LocalBoxFuture};
use waftmail_core::models::{ComposeRequest, ContactSuggestion};

/// Where drafts go: the app's database through the mail core, or (sample mode) this process's
/// memory, gone when it quits.
#[derive(Clone)]
pub enum DraftStore {
    Core(waftmail_core::Core),
    Memory(Rc<RefCell<MemoryDrafts>>),
}

#[derive(Default)]
pub struct MemoryDrafts {
    pub drafts: HashMap<String, ComposeRequest>,
    pub staged: HashMap<String, Vec<u8>>,
    /// Who the sample mailbox has written with, for recipient suggestions.
    pub contacts: Vec<ContactSuggestion>,
}

/// What discarding a draft did (`DiscardedDrafts`), kept for the toast's undo.
#[derive(Clone, Debug, Default)]
pub struct Discarded {
    /// Drafts written here, deleted; saving them again brings them back.
    pub requests: Vec<ComposeRequest>,
    /// Server drafts moved to the Trash on their own.
    pub trashed_messages: Vec<String>,
    /// Conversations that held only drafts, moved to the Trash whole.
    pub trashed_threads: Vec<String>,
}

impl Discarded {
    pub fn anything(&self) -> bool {
        !self.requests.is_empty() || !self.trashed_messages.is_empty() || !self.trashed_threads.is_empty()
    }
}

/// A message put in the outbox: its delivery id (the draft that holds it) and when it goes out.
#[derive(Clone, Debug)]
pub struct Outboxed {
    pub delivery_id: String,
    pub send_at: i64,
}

type Job = Box<dyn FnOnce() + Send>;

/// A thread that runs jobs one after another, in the order they were handed over.
struct Lane {
    name: &'static str,
    /// Whether quitting waits for its jobs, from when they are handed over until they have
    /// run (app/saves.rs): the writes' lane, so a send or a discard asked for just before
    /// quitting, its window already gone, still reaches the database.
    waited: bool,
    jobs: OnceLock<Mutex<mpsc::Sender<Job>>>,
}

impl Lane {
    const fn new(name: &'static str, waited: bool) -> Self {
        Lane { name, waited, jobs: OnceLock::new() }
    }

    /// Held by a job of a waited lane until it has run.
    fn running(&self) -> Option<crate::app::saves::SaveRunning> {
        self.waited.then(crate::app::saves::begin)
    }

    fn sender(&self) -> mpsc::Sender<Job> {
        let jobs = self.jobs.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            std::thread::Builder::new()
                .name(self.name.to_owned())
                .spawn(move || {
                    for job in rx {
                        // One failed job must not stop the ones after it.
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    }
                })
                .expect("start the compose window's database thread");
            Mutex::new(tx)
        });
        jobs.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Runs `f` after everything handed over before it; its result arrives on the receiver
    /// (cancelled if the job could not run).
    fn run<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> oneshot::Receiver<T> {
        let (tx, rx) = oneshot::channel();
        let running = self.running();
        let _ = self.sender().send(Box::new(move || {
            let _ = tx.send(f());
            drop(running);
        }));
        rx
    }

    /// Runs `f` as [`Lane::run`] does and waits for it, up to `wait`.
    fn run_blocking<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static, wait: Duration) -> Option<T> {
        let (tx, rx) = mpsc::channel();
        let running = self.running();
        let _ = self.sender().send(Box::new(move || {
            let _ = tx.send(f());
            drop(running);
        }));
        rx.recv_timeout(wait).ok()
    }
}

/// Saves, sends, discards: one at a time, in order.
static WRITES: Lane = Lane::new("waftmail-compose-writes", true);
/// Contact suggestions.
static READS: Lane = Lane::new("waftmail-compose-reads", false);
/// Picked and pasted files written to staging.
static FILES: Lane = Lane::new("waftmail-compose-files", false);

const GONE: &str = "写信窗口的后台任务已停止";

fn answer<T: 'static>(rx: oneshot::Receiver<Result<T, String>>) -> LocalBoxFuture<'static, Result<T, String>> {
    async move { rx.await.unwrap_or_else(|_| Err(GONE.to_owned())) }.boxed_local()
}

fn ready<T: 'static>(value: T) -> LocalBoxFuture<'static, T> {
    futures::future::ready(value).boxed_local()
}

fn discarded(d: waftmail_core::DiscardedDrafts) -> Discarded {
    Discarded { requests: d.requests, trashed_messages: d.trashed_messages, trashed_threads: d.trashed_threads }
}

/// `persist_draft_checked`'s id rule for drafts written here (sample mode).
fn memory_id(req: &ComposeRequest) -> String {
    match req.draft_id.as_deref() {
        Some(id) if id.starts_with("draft:") => id.to_owned(),
        _ => format!("draft:{}", uuid::Uuid::new_v4()),
    }
}

impl DraftStore {
    /// Whether the mail code runs (sending is possible).
    pub fn mail_started(&self) -> bool {
        matches!(self, DraftStore::Core(core) if core.mail_started())
    }

    /// `save_draft`: the id the draft is stored under.
    pub fn save(&self, req: ComposeRequest, autosave: bool) -> LocalBoxFuture<'static, Result<String, String>> {
        match self {
            DraftStore::Core(core) => {
                let core = core.clone();
                answer(WRITES.run(move || {
                    let result = if autosave { core.autosave_draft(req) } else { core.save_draft(req) };
                    result.map_err(|e| e.message().to_owned())
                }))
            }
            DraftStore::Memory(memory) => {
                let id = memory_id(&req);
                let mut req = req;
                req.draft_id = Some(id.clone());
                memory.borrow_mut().drafts.insert(id.clone(), req);
                ready(Ok(id))
            }
        }
    }

    /// `save_draft` while the app quits: waits for it (and the saves before it), up to `wait`.
    pub fn save_now(&self, req: ComposeRequest, wait: Duration) -> Result<String, String> {
        match self {
            DraftStore::Core(core) => {
                let core = core.clone();
                WRITES
                    .run_blocking(move || core.save_draft(req).map_err(|e| e.message().to_owned()), wait)
                    .unwrap_or_else(|| Err("草稿保存超时".to_owned()))
            }
            DraftStore::Memory(_) => futures::executor::block_on(self.save(req, false)),
        }
    }

    /// `queue_delivery` with the 撤销发送延迟 setting (`sendDelaySeconds`), after the saves
    /// before it.
    pub fn queue(&self, req: ComposeRequest) -> LocalBoxFuture<'static, Result<Outboxed, String>> {
        match self {
            DraftStore::Core(core) => {
                let core = core.clone();
                answer(WRITES.run(move || {
                    let delay = core.settings().map(|s| u32::try_from(s.send_delay_seconds.max(0)).unwrap_or(u32::MAX)).unwrap_or(0);
                    core.queue_delivery(req, delay)
                        .map(|q| Outboxed { delivery_id: q.delivery_id, send_at: q.send_at })
                        .map_err(|e| e.message().to_owned())
                }))
            }
            DraftStore::Memory(_) => ready(Err("邮件同步尚未启动（Core::start_mail）".to_owned())),
        }
    }

    /// `discard_drafts([], draftId)`.
    pub fn discard(&self, draft_id: &str) -> LocalBoxFuture<'static, Result<Discarded, String>> {
        match self {
            DraftStore::Core(core) => {
                let (core, id) = (core.clone(), draft_id.to_owned());
                answer(WRITES.run(move || core.discard_drafts(&[], Some(&id)).map(discarded).map_err(|e| e.message().to_owned())))
            }
            DraftStore::Memory(memory) => {
                let removed = memory.borrow_mut().drafts.remove(draft_id);
                ready(Ok(Discarded { requests: removed.into_iter().collect(), ..Default::default() }))
            }
        }
    }

    /// `discard_drafts(threadIds)`: the drafts of these conversations (deleting in Drafts).
    pub fn discard_threads(&self, thread_ids: &[String]) -> LocalBoxFuture<'static, Result<Discarded, String>> {
        match self {
            DraftStore::Core(core) => {
                let (core, ids) = (core.clone(), thread_ids.to_vec());
                answer(WRITES.run(move || core.discard_drafts(&ids, None).map(discarded).map_err(|e| e.message().to_owned())))
            }
            // The sample mailbox lists no drafts, so there is no conversation to discard.
            DraftStore::Memory(_) => ready(Ok(Discarded::default())),
        }
    }

    /// `undoDiscard`: the drafts saved again, the trashed ones restored.
    pub fn undo_discard(&self, done: Discarded) -> LocalBoxFuture<'static, Result<(), String>> {
        match self {
            DraftStore::Core(core) => {
                let core = core.clone();
                answer(WRITES.run(move || {
                    let fail = |e: waftmail_core::Error| e.message().to_owned();
                    for request in done.requests {
                        core.save_draft(request).map_err(fail)?;
                    }
                    if !done.trashed_messages.is_empty() {
                        core.restore_messages(&done.trashed_messages).map_err(fail)?;
                    }
                    if !done.trashed_threads.is_empty() {
                        core.mutate_threads(&done.trashed_threads, waftmail_core::ThreadChange::Restore, false).map_err(fail)?;
                    }
                    Ok(())
                }))
            }
            DraftStore::Memory(memory) => {
                let mut memory = memory.borrow_mut();
                for request in done.requests {
                    let id = memory_id(&request);
                    memory.drafts.insert(id, request);
                }
                ready(Ok(()))
            }
        }
    }

    /// `edit_local_draft(id, confirmUncertain)`: a saved draft back in the draft state, its
    /// request; for a draft that came from the mail server, its files are staged again (read
    /// from the server if they aren't kept here). `None` when there is no such draft.
    pub fn edit(&self, message_id: &str, confirm_uncertain: bool) -> LocalBoxFuture<'static, Result<Option<ComposeRequest>, String>> {
        match self {
            DraftStore::Core(core) => {
                let (core, id) = (core.clone(), message_id.to_owned());
                answer(WRITES.run(move || {
                    let edited = if core.mail_started() {
                        futures::executor::block_on(core.edit_draft_with_attachments(&id, confirm_uncertain))
                    } else {
                        core.edit_local_draft(&id, confirm_uncertain)
                    };
                    edited.map_err(|e| e.message().to_owned())
                }))
            }
            DraftStore::Memory(memory) => ready(Ok(memory.borrow().drafts.get(message_id).cloned())),
        }
    }

    /// `stage_attachment`: the file kept once, referred to by token from then on. If staging
    /// fails the bytes come back, to travel inline instead; `Err(None)` if they were lost
    /// (the staging thread stopped), which the window reports as a failed read.
    pub fn stage(&self, bytes: Vec<u8>) -> LocalBoxFuture<'static, Result<(String, i64), Option<Vec<u8>>>> {
        match self {
            DraftStore::Core(core) => {
                let core = core.clone();
                let rx = FILES.run(move || match core.stage_attachment(&bytes) {
                    Ok(staged) => Ok((staged.staged_id, staged.size)),
                    Err(_) => Err(Some(bytes)),
                });
                async move { rx.await.unwrap_or(Err(None)) }.boxed_local()
            }
            DraftStore::Memory(memory) => {
                let id = uuid::Uuid::new_v4().as_hyphenated().to_string();
                let size = bytes.len() as i64;
                memory.borrow_mut().staged.insert(id.clone(), bytes);
                ready(Ok((id, size)))
            }
        }
    }

    /// `suggest_contacts(query)`.
    pub fn suggest(&self, query: &str) -> LocalBoxFuture<'static, Vec<ContactSuggestion>> {
        match self {
            DraftStore::Core(core) => {
                let (core, query) = (core.clone(), query.to_owned());
                let rx = READS.run(move || core.suggest_contacts(&query).unwrap_or_default());
                async move { rx.await.unwrap_or_default() }.boxed_local()
            }
            DraftStore::Memory(memory) => {
                // The database's rule: the query anywhere in the address or the name.
                let q = query.trim().to_lowercase();
                let mut found: Vec<ContactSuggestion> = memory
                    .borrow()
                    .contacts
                    .iter()
                    .filter(|c| c.email.to_lowercase().contains(&q) || c.name.to_lowercase().contains(&q))
                    .cloned()
                    .collect();
                found.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.email.cmp(&b.email)));
                found.truncate(8);
                ready(found)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_run_in_the_order_they_were_handed_over() {
        let order = std::sync::Arc::new(Mutex::new(Vec::new()));
        let receivers: Vec<_> = (0..50)
            .map(|i| {
                let order = order.clone();
                WRITES.run(move || {
                    // Earlier jobs take longer: a pool would finish them last.
                    std::thread::sleep(Duration::from_micros(50 - i as u64));
                    order.lock().unwrap().push(i);
                })
            })
            .collect();
        for rx in receivers {
            futures::executor::block_on(rx).unwrap();
        }
        assert_eq!(*order.lock().unwrap(), (0..50).collect::<Vec<_>>());
    }

    #[test]
    fn a_failed_job_does_not_stop_the_lane() {
        let failed = WRITES.run(|| -> u8 { panic!("a job that fails") });
        assert!(futures::executor::block_on(failed).is_err());
        assert_eq!(futures::executor::block_on(WRITES.run(|| 7)).unwrap(), 7);
        assert_eq!(WRITES.run_blocking(|| 8, Duration::from_secs(5)), Some(8));
    }

    #[test]
    fn sample_drafts_keep_their_id_and_come_back_after_a_discard() {
        let store = DraftStore::Memory(Rc::new(RefCell::new(MemoryDrafts::default())));
        let req = ComposeRequest {
            account_id: "acct".into(),
            to: vec!["a@example.test".into()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "A".into(),
            html_body: "<p>a</p>".into(),
            text_body: "a".into(),
            in_reply_to: None,
            references: None,
            thread_id: None,
            draft_id: Some("draft:one".into()),
            attachments: Vec::new(),
        };
        assert_eq!(futures::executor::block_on(store.save(req.clone(), true)).unwrap(), "draft:one");
        let again = ComposeRequest { subject: "B".into(), ..req };
        assert_eq!(futures::executor::block_on(store.save(again, false)).unwrap(), "draft:one");
        let DraftStore::Memory(memory) = &store else { unreachable!() };
        assert_eq!(memory.borrow().drafts.len(), 1);
        assert_eq!(memory.borrow().drafts["draft:one"].subject, "B");
        let done = futures::executor::block_on(store.discard("draft:one")).unwrap();
        assert!(done.anything() && memory.borrow().drafts.is_empty());
        futures::executor::block_on(store.undo_discard(done)).unwrap();
        assert_eq!(memory.borrow().drafts["draft:one"].subject, "B");
    }
}
