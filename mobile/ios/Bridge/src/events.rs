//! What the mail code reports on its own, as `{"name", "payload"}`: the names without the
//! `waftmail://` they carry in Rust, the payloads as the mail code emits them.

use serde_json::{json, Value};
use waftmail_core::MailEvent;

/// A page to open in the browser (signing in with a provider).
pub const OPEN_URL: &str = "open-url";
/// A file to show (an attachment the reader opens).
pub const OPEN_FILE: &str = "open-file";

pub fn event(name: &str, payload: Value) -> Value {
    json!({ "name": name.strip_prefix("waftmail://").unwrap_or(name), "payload": payload })
}

pub fn encode(mail_event: &MailEvent) -> Value {
    match mail_event {
        MailEvent::SyncStatus(status) => event(waftmail_core::SYNC_STATUS, json!(status)),
        MailEvent::DataChanged(None) => event(waftmail_core::DATA_CHANGED, Value::Null),
        MailEvent::DataChanged(Some(change)) => event(
            waftmail_core::DATA_CHANGED,
            json!({
                "accountId": change.account_id,
                "accountChanged": change.account_changed,
                "foldersChanged": change.folders_changed,
                "threadIds": change.thread_ids,
            }),
        ),
        MailEvent::Delivery(response) => event(waftmail_core::DELIVERY, json!(response)),
        MailEvent::NewMail(mail) => event(
            waftmail_core::NEW_MAIL,
            json!({ "count": mail.count, "text": mail.text, "thread": mail.thread, "details": mail.details }),
        ),
        MailEvent::Other { name, payload } => event(name, payload.clone()),
    }
}
