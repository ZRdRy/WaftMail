//! Writing: drafts, attachments, and the outbox.

use serde_json::{json, Value};
use waftmail_core::models::ComposeRequest;
use waftmail_core::Core;

use super::Work::{Later, Now};
use super::{later, Methods};
use crate::params::{json, Answer, Failure, Params};

pub const METHODS: Methods = &[
    ("save_draft", Now(save_draft)),
    ("draft_request", Now(|core, p| json(core.draft_request(&p.text("id")?)?))),
    ("edit_local_draft", Now(|core, p| json(core.edit_local_draft(&p.text("id")?, p.flag("confirmUncertain")?)?))),
    (
        "edit_draft_with_attachments",
        Later(|core, p| later(core.edit_draft_with_attachments(&p.text("id")?, p.flag("confirmUncertain")?))),
    ),
    ("discard_drafts", Now(discard_drafts)),
    ("restore_messages", Now(|core, p| json(core.restore_messages(&p.get::<Vec<String>>("ids")?)?))),
    ("stage_attachment", Now(stage_attachment)),
    ("prepare_forward_attachments", Later(|core, p| later(core.prepare_forward_attachments(&p.text("messageId")?)))),
    ("queue_delivery", Now(queue_delivery)),
    // What waits to go out or is going out: the app asks for time in the background meanwhile.
    ("outbox_count", Now(|core, _| json(core.outbox_count()?))),
    // The same mail, and what came back unsent, each with what became of it.
    ("deliveries", Now(|core, _| json(core.deliveries()?))),
    ("undo_scheduled_delivery", Now(|core, p| json(core.undo_scheduled_delivery(&p.text("deliveryId")?)?))),
    ("send_message", Later(|core, p| later(core.send_message(message(p)?)))),
];

/// The message being written; only `accountId` is needed.
pub fn message(p: &Params) -> Result<ComposeRequest, Failure> {
    let empty = json!({
        "to": [], "cc": [], "bcc": [], "subject": "", "htmlBody": "", "textBody": "", "attachments": [],
    });
    p.with_defaults("req", empty)
}

/// `typing`: kept in a pause while the message is being written. The mail server gets it once
/// typing has rested for a while, and with the next save without it, as when its page closes.
fn save_draft(core: &Core, p: &Params) -> Answer {
    let draft = message(p)?;
    json(if p.flag("typing")? { core.autosave_draft(draft)? } else { core.save_draft(draft)? })
}

/// What was discarded, with what is needed to take it back.
fn discard_drafts(core: &Core, p: &Params) -> Answer {
    let threads: Vec<String> = p.optional("threadIds")?.unwrap_or_default();
    json(core.discard_drafts(&threads, p.maybe("messageId")?.as_deref())?)
}

/// Takes the path of the picked file, not its bytes.
fn stage_attachment(core: &Core, p: &Params) -> Answer {
    let path = p.text("path")?;
    let bytes = std::fs::read(&path).map_err(|e| format!("无法读取附件：{e}"))?;
    json(core.stage_attachment(&bytes)?)
}

fn queue_delivery(core: &Core, p: &Params) -> Answer {
    let queued = core.queue_delivery(message(p)?, p.get("delaySeconds")?)?;
    Ok(json!({ "deliveryId": Value::String(queued.delivery_id), "sendAt": queued.send_at }))
}
