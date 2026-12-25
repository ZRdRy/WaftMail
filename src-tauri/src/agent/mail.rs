use super::{Failure, Request, MAX_DRAFT_BYTES, MAX_RESULTS};
use crate::commands::persist_draft_checked;
use crate::db::{Database, DraftWrite};
use crate::models::{Account, ComposeRequest, MessageDetail, Participant, SearchRequest};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

const DRAFT_PREFIX: &str = "draft:agent-";
const BODY_PAGE_CHARS: usize = 12_000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct InboxItem {
    pub account_id: String,
    pub message_id: String,
    pub thread_id: String,
    pub from: Participant,
    pub subject: String,
    pub snippet: String,
    pub date: i64,
    pub is_unread: bool,
    pub has_attachments: bool,
}

impl InboxItem {
    fn compact(&mut self) {
        self.subject = self.subject.chars().take(300).collect();
        self.snippet = self
            .snippet
            .chars()
            .filter(|c| !c.is_control())
            .take(280)
            .collect();
    }
}

pub(super) enum Action {
    Data(Value),
    Saved(Value),
    Open(ComposeRequest),
}

fn unavailable(_: String) -> Failure {
    Failure::new("storage_error", "Waft could not read the local mailbox.")
}

fn message_in_scope(db: &Database, account: &Account, id: &str) -> Result<MessageDetail, Failure> {
    db.agent_message(&account.id, id)
        .map_err(unavailable)?
        .ok_or(Failure::new(
            "not_found",
            "The message was not found in the authorized mailbox.",
        ))
}

fn account_info(db: &Database, account: &Account, allow_drafts: bool) -> Result<Value, Failure> {
    Ok(json!({
        "id": account.id,
        "email": account.email,
        "displayName": account.display_name,
        "lastSyncedAt": account.last_synced_at,
        "needsReauth": account.needs_reauth,
        "syncWindowDays": db.get_settings().map_err(unavailable)?.sync_window_days,
        "allowDrafts": allow_drafts,
        "source": "localCache",
    }))
}

pub(super) fn handle(
    db: &Database,
    request: Request,
    draft_is_open: impl FnOnce(&str) -> bool,
) -> Result<Action, Failure> {
    request.validate()?;
    let access = db.agent_access().map_err(unavailable)?;
    if !access.enabled {
        return Err(Failure::new(
            "disabled",
            "Enable Agent Access in Waft settings.",
        ));
    }
    if request.is_draft_action() && !access.allow_drafts {
        return Err(Failure::new(
            "draft_access_denied",
            "Allow drafts in Waft's Agent Access settings.",
        ));
    }

    // The message or draft determines the mailbox. The caller cannot override it.
    let owner = |item_id: &str, missing: Failure| {
        let id = db
            .agent_message_account(item_id)
            .map_err(unavailable)?
            .filter(|id| access.includes(id))
            .ok_or(missing)?;
        db.get_account(&id)
            .map_err(unavailable)?
            .ok_or_else(account_unavailable)
    };
    let message_owner = |id: &str| {
        owner(
            id,
            Failure::new(
                "not_found",
                "The message was not found in the authorized mailboxes.",
            ),
        )
    };
    let draft_owner = |id: &str| {
        owner(
            id,
            Failure::new(
                "draft_unavailable",
                "The Agent draft is no longer editable in this mailbox.",
            ),
        )
    };
    match request {
        Request::Accounts | Request::List { .. } | Request::Search { .. } => {
            collection(db, request, &access)
        }
        Request::Read { message_id, offset } => {
            let account = message_owner(&message_id)?;
            let msg = message_in_scope(db, &account, &message_id)?;
            let body = if msg.text_body.trim().is_empty() {
                mail_parser::decoders::html::html_to_text(&msg.html_body)
            } else {
                msg.text_body
            };
            let mut chars = body.chars().skip(offset).peekable();
            let text: String = chars.by_ref().take(BODY_PAGE_CHARS).collect();
            let next_offset = chars.peek().map(|_| offset + BODY_PAGE_CHARS);
            let attachments: Vec<_> = msg
                .attachments
                .iter()
                .map(|a| {
                    json!({
                        "filename": a.filename, "mimeType": a.mime_type, "size": a.size,
                    })
                })
                .collect();
            Ok(Action::Data(json!({
                "account": account_info(db, &account, access.allow_drafts)?,
                "message": {
                    "messageId": msg.id, "threadId": msg.thread_id, "date": msg.date,
                    "subject": msg.subject, "from": msg.from, "replyTo": msg.reply_to,
                    "to": msg.to, "cc": msg.cc, "isUnread": msg.is_unread,
                    "bodyText": text, "bodyAvailable": !body.trim().is_empty(),
                    "nextOffset": next_offset, "attachments": attachments,
                },
            })))
        }
        Request::DraftReply { message_id, body } => {
            let account = message_owner(&message_id)?;
            let msg = message_in_scope(db, &account, &message_id)?;
            let id = format!(
                "{DRAFT_PREFIX}{}",
                digest(
                    &serde_json::to_vec(&(&account.id, &message_id, &body))
                        .map_err(|_| Failure::invalid())?
                )
            );
            if let Some(saved) = db.agent_draft(&account.id, &id).map_err(unavailable)? {
                return Ok(Action::Data(receipt(&id, &saved, &account)?));
            }
            let draft = reply_request(&account, msg, id.clone(), body)?;
            let _activity = crate::desktop_update::begin_activity().map_err(|_| Failure::busy())?;
            persist_draft_checked(db, draft, None, DraftWrite::Create)
                .map_err(|_| Failure::draft_conflict())?;
            Ok(Action::Saved(receipt(
                &id,
                &draft_snapshot(db, &account.id, &id)?,
                &account,
            )?))
        }
        Request::DraftShow { draft_id } => {
            let account = draft_owner(&draft_id)?;
            let saved = draft_snapshot(db, &account.id, &draft_id)?;
            Ok(Action::Data(receipt(&draft_id, &saved, &account)?))
        }
        Request::DraftUpdate {
            draft_id,
            revision,
            body,
        } => {
            let account = draft_owner(&draft_id)?;
            let saved = draft_snapshot(db, &account.id, &draft_id)?;
            let mut draft = deserialize_draft(&saved)?;
            if digest(saved.as_bytes()) != revision || draft_is_open(&draft_id) {
                return Err(Failure::draft_conflict());
            }
            draft.html_body = plain_html(&body);
            draft.text_body = body;
            let _activity = crate::desktop_update::begin_activity().map_err(|_| Failure::busy())?;
            persist_draft_checked(db, draft, None, DraftWrite::Update(&saved))
                .map_err(|_| Failure::draft_conflict())?;
            Ok(Action::Saved(receipt(
                &draft_id,
                &draft_snapshot(db, &account.id, &draft_id)?,
                &account,
            )?))
        }
        Request::DraftOpen { draft_id } => {
            let account = draft_owner(&draft_id)?;
            let saved = draft_snapshot(db, &account.id, &draft_id)?;
            Ok(Action::Open(deserialize_draft(&saved)?))
        }
    }
}

fn account_unavailable() -> Failure {
    Failure::new(
        "account_unavailable",
        "Choose a mailbox in Waft's Agent Access settings.",
    )
}

fn collection(db: &Database, request: Request, access: &super::Access) -> Result<Action, Failure> {
    // Resolve All on each request so additions and removals take effect without a restart.
    let mut accounts = Vec::new();
    let mut ids = Vec::new();
    for account in db.list_accounts().map_err(unavailable)? {
        if access.includes(&account.id) {
            accounts.push(account_info(db, &account, access.allow_drafts)?);
            ids.push(account.id);
        }
    }
    if matches!(request, Request::Accounts) {
        return Ok(Action::Data(json!({ "accounts": accounts })));
    }
    // Preserve the single-mailbox response for existing clients.
    let mut result = match accounts.as_slice() {
        [account] => json!({ "account": account }),
        _ => json!({ "accounts": accounts }),
    };
    match request {
        Request::List {
            limit,
            unread,
            before,
        } => {
            let cursor = before.as_deref().map(parse_cursor).transpose()?;
            let mut items = db
                .agent_inbox(&ids, unread, i64::from(limit) + 1, cursor)
                .map_err(unavailable)?;
            let next = if items.len() > limit as usize {
                items.pop();
                items.last().map(|m| format!("{}:{}", m.date, m.message_id))
            } else {
                None
            };
            items.iter_mut().for_each(InboxItem::compact);
            result["messages"] = json!(items);
            result["nextCursor"] = json!(next);
        }
        Request::Search {
            query,
            limit,
            unread,
        } => {
            let mut items = db
                .search_messages_scoped(
                    &SearchRequest {
                        query,
                        account_id: None,
                        only_unread: unread,
                        has_attachment: false,
                        limit: Some(i64::from(limit) + 1),
                    },
                    Some(&ids),
                )
                .map_err(unavailable)?;
            let has_more = items.len() > limit as usize;
            items.truncate(limit as usize);
            let messages: Vec<_> = items
                .into_iter()
                .map(|row| {
                    let mut item = InboxItem {
                        account_id: row.account_id,
                        message_id: row.message_id,
                        thread_id: row.thread_id,
                        from: Participant {
                            name: row.from_name,
                            email: row.from_email,
                        },
                        subject: row.subject,
                        snippet: row.highlighted_snippet,
                        date: row.date,
                        is_unread: row.is_unread,
                        has_attachments: row.has_attachments,
                    };
                    item.compact();
                    item
                })
                .collect();
            result["messages"] = json!(messages);
            result["hasMore"] = json!(has_more);
        }
        _ => return Err(Failure::invalid()),
    }
    Ok(Action::Data(result))
}

fn parse_cursor(cursor: &str) -> Result<(i64, &str), Failure> {
    let (date, id) = cursor.split_once(':').ok_or(Failure::invalid())?;
    if id.is_empty() {
        return Err(Failure::invalid());
    }
    Ok((date.parse().map_err(|_| Failure::invalid())?, id))
}

impl Request {
    pub(super) fn validate(&self) -> Result<(), Failure> {
        let valid_id =
            |id: &str| !id.is_empty() && id.len() <= 2_048 && !id.chars().any(char::is_control);
        let valid_limit = |limit: u32| (1..=MAX_RESULTS).contains(&limit);
        let valid_body = |body: &str| {
            !body.trim().is_empty()
                && body.len() <= MAX_DRAFT_BYTES
                && !body
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        };
        let valid = match self {
            Self::Accounts => true,
            Self::List { limit, before, .. } => {
                valid_limit(*limit) && before.as_deref().is_none_or(valid_id)
            }
            Self::Search { query, limit, .. } => {
                valid_limit(*limit) && !query.trim().is_empty() && query.len() <= 1_024
            }
            Self::Read { message_id, .. } => valid_id(message_id),
            Self::DraftReply { message_id, body } => valid_id(message_id) && valid_body(body),
            Self::DraftShow { draft_id } | Self::DraftOpen { draft_id } => valid_id(draft_id),
            Self::DraftUpdate {
                draft_id,
                revision,
                body,
            } => valid_id(draft_id) && revision.len() == 64 && valid_body(body),
        };
        if valid {
            Ok(())
        } else {
            Err(Failure::invalid())
        }
    }

    fn is_draft_action(&self) -> bool {
        matches!(
            self,
            Self::DraftReply { .. }
                | Self::DraftShow { .. }
                | Self::DraftUpdate { .. }
                | Self::DraftOpen { .. }
        )
    }
}

fn draft_snapshot(db: &Database, account: &str, id: &str) -> Result<String, Failure> {
    if let Some(hash) = id.strip_prefix(DRAFT_PREFIX) {
        if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            if let Some(saved) = db.agent_draft(account, id).map_err(unavailable)? {
                return Ok(saved);
            }
        }
    }
    Err(Failure::new(
        "draft_unavailable",
        "The Agent draft is no longer editable in this mailbox.",
    ))
}

fn deserialize_draft(saved: &str) -> Result<ComposeRequest, Failure> {
    serde_json::from_str(saved)
        .map_err(|_| Failure::new("storage_error", "Waft could not open the saved draft."))
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn receipt(id: &str, saved: &str, account: &Account) -> Result<Value, Failure> {
    let draft = deserialize_draft(saved)?;
    Ok(json!({
        "draftId": id, "revision": digest(saved.as_bytes()),
        "status": "draft", "accountId": account.id, "from": account.email,
        "to": draft.to, "cc": draft.cc, "bcc": draft.bcc, "subject": draft.subject,
    }))
}

fn reply_request(
    account: &Account,
    msg: MessageDetail,
    id: String,
    body: String,
) -> Result<ComposeRequest, Failure> {
    let needs_recipient = || {
        Failure::new(
            "reply_target_unavailable",
            "Open the original message in Waft and review its reply address.",
        )
    };
    if msg.is_draft || msg.is_spam || msg.rfc_message_id.is_empty() {
        return Err(needs_recipient());
    }
    let own_address = account.email.trim();
    let from_self = msg.from.email.trim().eq_ignore_ascii_case(own_address);
    let to = if from_self {
        msg.to
    } else {
        let reply_to = msg.reply_to.ok_or_else(needs_recipient)?;
        if reply_to.is_empty() {
            vec![msg.from]
        } else {
            reply_to
        }
    };
    let mut seen = HashSet::from([own_address.to_ascii_lowercase()]);
    let recipients = to
        .into_iter()
        .map(|p| p.email.trim().to_owned())
        .filter(|email| !email.is_empty() && seen.insert(email.to_ascii_lowercase()))
        .collect();
    let subject = if msg
        .subject
        .get(..3)
        .is_some_and(|s| s.eq_ignore_ascii_case("re:"))
    {
        msg.subject
    } else {
        format!("Re: {}", msg.subject)
    };
    let request = ComposeRequest {
        account_id: account.id.clone(),
        to: recipients,
        cc: vec![],
        bcc: vec![],
        subject,
        html_body: plain_html(&body),
        text_body: body,
        attachments: vec![],
        in_reply_to: Some(msg.rfc_message_id.clone()),
        references: Some(msg.rfc_message_id),
        thread_id: Some(msg.thread_id),
        draft_id: Some(id),
    };
    request
        .validate_recipients()
        .map_err(|_| needs_recipient())?;
    Ok(request)
}

fn plain_html(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let escaped = line
                .trim_end_matches('\r')
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            format!("<p>{escaped}</p>")
        })
        .collect()
}
