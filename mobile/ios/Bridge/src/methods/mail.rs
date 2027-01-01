//! Conversations: listing, reading, changing and searching them.

use serde::Deserialize;
use serde_json::json;
use waftmail_core::{Core, PageCursor, ThreadChange, ThreadFlag, ThreadQuery};

use super::Work::{Later, Now};
use super::{later, Methods};
use crate::params::{json, Answer, Params};

pub const METHODS: Methods = &[
    ("list_threads", Now(list_threads)),
    ("get_thread_detail", Now(|core, p| json(core.get_thread_detail(&p.text("threadId")?, p.flag("spam")?)?))),
    ("get_message_body", Now(|core, p| json(core.get_message_body(&p.text("messageId")?, p.get("bodyVersion")?)?))),
    ("load_message_body", Later(|core, p| later(core.load_message_body(&p.text("messageId")?, p.get("bodyVersion")?)))),
    ("is_body_evicted", Now(|core, p| json(core.is_body_evicted(&p.text("messageId")?, p.get("bodyVersion")?)?))),
    (
        "load_inline_images",
        Later(|core, p| later(core.load_inline_images(&p.text("messageId")?, p.get("bodyVersion")?, p.get("attachmentIds")?))),
    ),
    ("mutate_threads", Now(mutate_threads)),
    ("set_flag", Now(set_flag)),
    ("set_read", Now(|core, p| json(core.set_read(&p.get::<Vec<String>>("threadIds")?, p.flag("read")?)?))),
    ("set_starred", Now(|core, p| json(core.set_starred(&p.get::<Vec<String>>("threadIds")?, p.flag("starred")?)?))),
    (
        "mark_folder_read",
        Now(|core, p| {
            let (account, folder) = (p.maybe("accountId")?, p.maybe("folderId")?);
            let role = p.text("folderRole")?;
            json(core.mark_folder_read(account.as_deref(), &role, folder.as_deref(), p.flag("hasAttachment")?)?)
        }),
    ),
    ("restore_unread", Now(|core, p| json(core.restore_unread(&p.get::<Vec<String>>("messageIds")?)?))),
    // The number on the app's icon.
    ("unread_inbox_count", Now(|core, _| json(core.unread_inbox_count()?))),
    (
        "search_messages",
        Now(|core, p| {
            let req = p.with_defaults("req", json!({ "onlyUnread": false, "hasAttachment": false }))?;
            json(core.search_messages(&req)?)
        }),
    ),
    // The same, with the newest first and every filter applied before the limit.
    ("find_messages", Now(|core, p| json(core.find_messages(&p.get("req")?)?))),
    (
        "find_attachments",
        Now(|core, p| json(core.find_attachments(&p.text("query")?, p.maybe("accountId")?.as_deref(), p.optional("limit")?)?)),
    ),
];

fn list_threads(core: &Core, p: &Params) -> Answer {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Query {
        folder_role: String,
        account_id: Option<String>,
        folder_id: Option<String>,
        #[serde(default)]
        only_unread: bool,
        #[serde(default)]
        has_attachment: bool,
        limit: Option<i64>,
        before: Option<Before>,
        triage: Option<String>,
        thread_ids: Option<Vec<String>>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Before {
        last_date: i64,
        id: String,
    }
    let query: Query = p.get("query")?;
    let mut wanted = ThreadQuery::role(query.folder_role);
    wanted.account_id = query.account_id;
    wanted.folder_id = query.folder_id;
    wanted.only_unread = query.only_unread;
    wanted.has_attachment = query.has_attachment;
    wanted.limit = query.limit.unwrap_or(wanted.limit);
    wanted.before = query.before.map(|before| PageCursor { last_date: before.last_date, id: before.id });
    wanted.triage = query.triage;
    wanted.thread_ids = query.thread_ids;
    let mut threads = core.list_threads(&wanted)?;
    for thread in &mut threads {
        // Drafts and mail from Outlook have line breaks in their preview, which HTML would fold.
        thread.snippet = thread.snippet.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    json(threads)
}

/// `{"action": "archive"}`, `{"action": "snooze", "until": ms}`, `{"action": "move", "folderId"}`.
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Change {
    Archive,
    /// Each message goes back to the folder it was archived from.
    Unarchive,
    /// To the Inbox, wherever it was.
    MoveToInbox,
    Trash,
    Restore,
    Spam,
    NotSpam,
    Read,
    Unread,
    Star,
    Unstar,
    Snooze { until: i64 },
    Unsnooze,
    Move { folder_id: String },
}

fn mutate_threads(core: &Core, p: &Params) -> Answer {
    let change = match p.get("change")? {
        Change::Archive => ThreadChange::Archive,
        Change::Unarchive => ThreadChange::Unarchive,
        Change::MoveToInbox => ThreadChange::MoveToInbox,
        Change::Trash => ThreadChange::Trash,
        Change::Restore => ThreadChange::Restore,
        Change::Spam => ThreadChange::Spam,
        Change::NotSpam => ThreadChange::NotSpam,
        Change::Read => ThreadChange::Read,
        Change::Unread => ThreadChange::Unread,
        Change::Star => ThreadChange::Star,
        Change::Unstar => ThreadChange::Unstar,
        Change::Snooze { until } => ThreadChange::Snooze { until },
        Change::Unsnooze => ThreadChange::Unsnooze,
        Change::Move { folder_id } => ThreadChange::Move { folder_id },
    };
    json(core.mutate_threads(&p.get::<Vec<String>>("threadIds")?, change, p.flag("spamScope")?)?)
}

/// `{"flag": "read"}`, `"unread"`, `"star"` or `"unstar"`.
fn set_flag(core: &Core, p: &Params) -> Answer {
    let flag = match p.text("flag")?.as_str() {
        "read" => ThreadFlag::Read,
        "unread" => ThreadFlag::Unread,
        "star" => ThreadFlag::Star,
        "unstar" => ThreadFlag::Unstar,
        other => return Err(format!("parameter flag: {other}").into()),
    };
    let expected = p.maybe("expectedMessageId")?;
    json(core.set_flag(&p.get::<Vec<String>>("threadIds")?, flag, p.flag("spamScope")?, expected.as_deref())?)
}
