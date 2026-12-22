//! What the mail code tells the interface: the events the desktop app's Rust side emits to
//! its window (`app.emit("waftmail://…", payload)`), delivered here to the native client.
//!
//! The desktop's mail code is compiled unchanged, so it still calls `emit`; the stand-in for
//! Tauri (`crates/waftmail-host`) hands each event to the listeners registered with
//! [`Core::subscribe`] or [`Core::events`], already as JSON, and they are decoded here into
//! [`MailEvent`]. Listeners run on the thread that emitted the event (usually a mail
//! runtime thread): keep them short and hand the work to the UI thread.

use std::pin::Pin;
use std::task::{Context, Poll};

use serde::Deserialize;

use crate::api::Core;
use crate::models::{SendResponse, SyncStatusPayload};

/// `waftmail://sync-status`: an account's sync state changed.
pub const SYNC_STATUS: &str = "waftmail://sync-status";
/// `waftmail://data-changed`: stored mail changed; read again what is shown.
pub const DATA_CHANGED: &str = "waftmail://data-changed";
/// `waftmail://delivery`: a queued send finished (sent, failed, or outcome unknown).
pub const DELIVERY: &str = crate::main_window::DELIVERY_EVENT;
/// `waftmail://new-mail`: new mail the reader should be told about (the desktop's OS
/// notification).
pub const NEW_MAIL: &str = crate::mail_notifications::NEW_MAIL_EVENT;

/// One event from the mail code.
#[derive(Debug, Clone)]
pub enum MailEvent {
    /// An account started or finished syncing, is retrying, failed, needs a new password or
    /// sign-in (`needs_reauth`), or has changes only the user can resolve (`needs_review`, see
    /// [`Core::review_sync_ops`]). The latest one per account is also kept: [`Core::sync_statuses`].
    SyncStatus(SyncStatusPayload),
    /// Stored mail changed. `None`: anything may have changed (the desktop window reloads
    /// what it shows). `Some`: only what the change names.
    DataChanged(Option<DataChange>),
    /// A send from the outbox ([`Core::queue_delivery`]) finished. `outcome` is `Sent`,
    /// `Failed` (the message is back in Drafts, nothing was delivered) or `Uncertain` (the
    /// server may have accepted it; it is never sent again by itself, see
    /// [`Core::queue_delivery`]).
    Delivery(SendResponse),
    /// New unread mail arrived in an inbox while no Waft window was in use (see
    /// [`Core::set_window_in_use`]) and new-mail notifications are on: show a notification.
    NewMail(NewMail),
    /// Any other event the desktop code emits (e.g. `waftmail://ai-config-changed`).
    Other { name: String, payload: serde_json::Value },
}

/// What a sync changed (`SyncDataChange` in `src-tauri/src/db/mod.rs`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataChange {
    pub account_id: String,
    /// The account itself (name, unread count, needs-reauth, …).
    pub account_changed: bool,
    /// Its folder list or folder counts.
    pub folders_changed: bool,
    /// The conversations that changed; `None` means too many to list: all of the account's.
    pub thread_ids: Option<Vec<String>>,
}

/// The new-mail notification: `text` is the desktop's own wording in the interface language.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct NewMail {
    /// New unread inbox messages since the last notification.
    pub count: usize,
    pub text: String,
    /// The conversation of the letter that came last, for a click.
    #[serde(default)]
    pub thread: Option<String>,
    /// What to say in place of `text` with 显示新邮件详情 on. Never of sign-in mail.
    #[serde(default)]
    pub details: Option<NewMailDetails>,
}

/// A notification that says who wrote and about what.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct NewMailDetails {
    pub title: String,
    /// One or two lines.
    pub body: String,
}

impl MailEvent {
    /// Decodes an event as the desktop code emitted it.
    pub fn decode(name: &str, payload: &serde_json::Value) -> Self {
        let other = || MailEvent::Other { name: name.to_owned(), payload: payload.clone() };
        match name {
            SYNC_STATUS => serde_json::from_value(payload.clone()).map(MailEvent::SyncStatus).unwrap_or_else(|_| other()),
            DATA_CHANGED if payload.is_null() => MailEvent::DataChanged(None),
            DATA_CHANGED => serde_json::from_value(payload.clone())
                .map(|change| MailEvent::DataChanged(Some(change)))
                .unwrap_or_else(|_| other()),
            DELIVERY => serde_json::from_value(payload.clone()).map(MailEvent::Delivery).unwrap_or_else(|_| other()),
            NEW_MAIL => serde_json::from_value(payload.clone()).map(MailEvent::NewMail).unwrap_or_else(|_| other()),
            _ => other(),
        }
    }
}

/// Keeps a listener registered; dropping it removes the listener.
#[must_use = "the listener is removed when the subscription is dropped"]
pub struct Subscription {
    app: tauri::AppHandle,
    id: Option<tauri::EventId>,
}

impl Subscription {
    /// Keeps the listener for the rest of the process.
    pub fn forever(mut self) {
        self.id = None;
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.app.unlisten(id);
        }
    }
}

/// The events of one [`Core`], as an unbounded stream (`futures::Stream`) that works on any
/// executor, GPUI's included. Dropping it unsubscribes.
pub struct Events {
    _subscription: Subscription,
    receiver: futures::channel::mpsc::UnboundedReceiver<MailEvent>,
}

impl Events {
    /// The next event if one is waiting, without waiting.
    pub fn try_next(&mut self) -> Option<MailEvent> {
        self.receiver.try_recv().ok()
    }
}

impl futures::Stream for Events {
    type Item = MailEvent;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<MailEvent>> {
        Pin::new(&mut self.receiver).poll_next(cx)
    }
}

impl Core {
    /// Calls `listener` with every event the mail code emits from now on, until the returned
    /// [`Subscription`] is dropped. It runs on the emitting thread; see the module docs.
    pub fn subscribe(&self, listener: impl Fn(&MailEvent) + Send + Sync + 'static) -> Subscription {
        let app = self.host().clone();
        let id = app.listen_any(move |name, payload| listener(&MailEvent::decode(name, payload)));
        Subscription { app, id: Some(id) }
    }

    /// The events from now on as a stream; see [`Events`].
    pub fn events(&self) -> Events {
        let (sender, receiver) = futures::channel::mpsc::unbounded();
        let subscription = self.subscribe(move |event| {
            let _ = sender.unbounded_send(event.clone());
        });
        Events { _subscription: subscription, receiver }
    }
}
