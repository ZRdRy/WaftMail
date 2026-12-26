use futures::StreamExt;
use crate::db::{Database, UpsertMessageInput};
use crate::mail::smtp;
use crate::models::{AttachmentInfo, ComposeRequest, Participant, SendOutcome, SendResponse};
use crate::net_proxy::Via;
use base64::{engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}, Engine};
use reqwest::Client;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GmailListResp {
    messages: Option<Vec<GmailMsgRef>>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct GmailMsgRef {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GmailMessage {
    id: String,
    thread_id: String,
    label_ids: Option<Vec<String>>,
    snippet: Option<String>,
    internal_date: Option<String>,
    payload: Option<GmailPayload>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GmailPayload {
    mime_type: Option<String>,
    filename: Option<String>,
    headers: Option<Vec<GmailHeader>>,
    body: Option<GmailBody>,
    parts: Option<Vec<GmailPayload>>,
}

impl GmailPayload {
    fn encoded_bytes(&self) -> usize {
        let data = self.body.as_ref().and_then(|b| b.data.as_ref()).map_or(0, String::len);
        self.parts.iter().flatten().fold(data, |n, child| n.saturating_add(child.encoded_bytes()))
    }
}

#[derive(Deserialize)]
struct GmailHeader {
    name: String,
    value: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GmailBody {
    attachment_id: Option<String>,
    size: Option<i64>,
    data: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GmailHistoryResp {
    history: Option<Vec<GmailHistoryItem>>,
    next_page_token: Option<String>,
    history_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GmailHistoryItem {
    messages: Option<Vec<GmailMsgRef>>,
    messages_added: Option<Vec<GmailHistoryAdded>>,
    messages_deleted: Option<Vec<GmailHistoryAdded>>,
    labels_added: Option<Vec<GmailHistoryAdded>>,
    labels_removed: Option<Vec<GmailHistoryAdded>>,
}

#[derive(Deserialize)]
struct GmailHistoryAdded {
    message: GmailMsgRef,
}

pub async fn sync_gmail_account(
    db: &Database,
    account_id: &str,
    access_token: &str,
) -> Result<usize, String> {
    sync_gmail_at(
        db,
        account_id,
        access_token,
        GMAIL_BASE,
    )
    .await
}

pub(super) const GMAIL_BASE: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
const BASELINE_SCOPE: &str = "gmail_baseline";
/// The download range the last complete listing covered (see `super::RangeFloor`).
const FLOOR_SCOPE: &str = "gmail_range_floor";
const GMAIL_PARALLEL_DOWNLOADS: usize = 6;

pub(crate) async fn edit_label(via: Via, token: &str, id: &str, name: Option<&str>) -> Result<Option<String>, String> {
    edit_label_at(via, token, id, name, GMAIL_BASE).await
}

pub(crate) async fn edit_label_at(
    via: Via, token: &str, id: &str, name: Option<&str>, base: &str,
) -> Result<Option<String>, String> {
    let client = crate::http::mail_api(via)?;
    let url = super::folders::resource_url(base, &["labels", id])?;
    let current = user_label(client, token, &url).await?;
    if let Some(name) = name {
        super::folders::check_leaf_name(name, Some("/"))?;
        let current_name = current["name"].as_str().ok_or("Gmail 标签缺少名称")?;
        let name = super::folders::replace_leaf(current_name, name, Some("/"));
        let updated: serde_json::Value = client.patch(url).bearer_auth(token)
            .json(&serde_json::json!({ "name": name })).send().await
            .and_then(|response| response.error_for_status()).map_err(|e| e.to_string())?
            .json().await.map_err(|e| e.to_string())?;
        Ok(Some(updated["name"].as_str().ok_or("Gmail 标签缺少名称")?.to_owned()))
    } else {
        client.delete(url).bearer_auth(token).send().await
            .and_then(|response| response.error_for_status()).map_err(|e| e.to_string())?;
        Ok(None)
    }
}

pub(super) async fn user_label(client: &reqwest::Client, token: &str, url: &url::Url) -> Result<serde_json::Value, String> {
    let current: serde_json::Value = client.get(url.clone()).bearer_auth(token).send().await
        .and_then(|response| response.error_for_status()).map_err(|e| e.to_string())?
        .json().await.map_err(|e| e.to_string())?;
    if current["type"] != "user" {
        return Err("系统标签只能隐藏".into());
    }
    Ok(current)
}

pub(crate) async fn sync_gmail_at(
    db: &Database,
    account_id: &str,
    token: &str,
    base: &str,
) -> Result<usize, String> {
    let client = crate::http::mail_api(crate::net_proxy::via(account_id))?;
    let label_data: serde_json::Value = client
        .get(format!("{base}/labels"))
        .bearer_auth(token)
        .timeout(std::time::Duration::from_secs(90))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;
    let mut visible_labels = Vec::new();
    for (i, label) in label_data["labels"]
        .as_array()
        .ok_or("Gmail 标签列表缺失")?
        .iter()
        .enumerate()
    {
        if label["type"] == "user" {
            visible_labels.push(db.upsert_folder(
                account_id,
                label["name"].as_str().ok_or("Gmail 标签缺少名称")?,
                label["id"].as_str().ok_or("Gmail 标签缺少编号")?,
                "label",
                None,
                i as i64 + 10,
            )?);
        }
    }
    db.reconcile_provider_folders(
        account_id,
        &visible_labels,
        crate::models::ProviderKind::Gmail,
    )?;
    let window = db.sync_window()?;
    let floor = super::RangeFloor::read(db, account_id, FLOOR_SCOPE)?;
    let mut cursor = db.get_sync_cursor(account_id, "gmail_history")?;
    // A longer download range than the last listing covered: list again, so the older mail
    // it now includes is downloaded. Following the history alone would never reach it.
    if cursor.is_some() && floor.needs_relisting(window) {
        cursor = None;
    }
    let mut seen_pages = std::collections::HashSet::new();
    let mut page = None::<String>;
    let mut synced = 0;
    let mut stale = std::collections::HashSet::new();
    // Mail already downloaded by an earlier, interrupted run of the same first sync.
    let mut fresh = std::collections::HashSet::new();
    let mut baseline = None;
    loop {
        let (ids, next, history) = if let Some(start) = cursor.as_deref() {
            let mut req = client
                .get(format!("{base}/history"))
                .query(&[("startHistoryId", start)]);
            if let Some(p) = &page {
                req = req.query(&[("pageToken", p)]);
            }
            let resp = req
                .bearer_auth(token)
                .timeout(std::time::Duration::from_secs(90))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if resp.status() == 404 {
                cursor = None;
                page = None;
                seen_pages.clear();
                continue;
            }
            let resp: GmailHistoryResp = resp
                .error_for_status()
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            let mut ids = std::collections::BTreeSet::new();
            if page.is_none() { ids.extend(db.pending_gmail_bodies(account_id)?); }
            for h in resp.history.unwrap_or_default() {
                ids.extend(h.messages.into_iter().flatten().map(|m| m.id));
                for changes in [
                    h.messages_added,
                    h.messages_deleted,
                    h.labels_added,
                    h.labels_removed,
                ] {
                    ids.extend(changes.into_iter().flatten().map(|m| m.message.id));
                }
            }
            (
                ids.into_iter().collect::<Vec<_>>(),
                resp.next_page_token,
                resp.history_id,
            )
        } else {
            if baseline.is_none() {
                // A first sync of a large mailbox rarely finishes in one go (network drops,
                // the app is closed, the hourly limit). Remember where it started, so the
                // next run keeps what is already here and only downloads the rest. Changes
                // made in the meantime are replayed from the history position taken at the
                // very start, exactly as after an uninterrupted run.
                let now = chrono::Utc::now().timestamp_millis();
                const RESUME_WINDOW_MS: i64 = 5 * 24 * 3600 * 1000;
                let resumed = db
                    .get_sync_cursor(account_id, BASELINE_SCOPE)?
                    .and_then(|raw| {
                        let mut parts = raw.split('|');
                        let history = parts.next()?.to_owned();
                        let mark = parts.next()?.parse::<i64>().ok()?;
                        let started = parts.next()?.parse::<i64>().ok()?;
                        (started <= now && now - started < RESUME_WINDOW_MS)
                            .then_some((history, mark))
                    });
                let (history_id, mark) = match resumed {
                    Some(saved) => saved,
                    None => {
                        let profile: serde_json::Value = client
                            .get(format!("{base}/profile"))
                            .bearer_auth(token)
                            .timeout(std::time::Duration::from_secs(90))
                            .send()
                            .await
                            .and_then(|r| r.error_for_status())
                            .map_err(|e| e.to_string())?
                            .json()
                            .await
                            .map_err(|e| e.to_string())?;
                        let history_id = profile["historyId"]
                            .as_str()
                            .ok_or("Gmail 未返回历史游标")?
                            .to_owned();
                        let mark = db.message_high_water()?;
                        db.set_sync_cursor(
                            account_id,
                            BASELINE_SCOPE,
                            &format!("{history_id}|{mark}|{now}"),
                        )?;
                        (history_id, mark)
                    }
                };
                fresh = db.remote_ids_stored_after(account_id, "gmail", mark)?;
                baseline = Some(history_id);
                // Mail older than the range is not listed; it stays as it is.
                stale = db.remote_ids_since(account_id, None, "gmail", window.map(|w| w.since_ms))?;
            }
            let mut req = client
                .get(format!("{base}/messages"))
                .query(&[("maxResults", "100"), ("includeSpamTrash", "true")]);
            if let Some(window) = window {
                req = req.query(&[("q", format!("after:{}", window.since_ms.div_euclid(1000)))]);
            }
            if let Some(p) = &page {
                req = req.query(&[("pageToken", p)]);
            }
            let resp: GmailListResp = req
                .bearer_auth(token)
                .timeout(std::time::Duration::from_secs(90))
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            (
                resp.messages
                    .unwrap_or_default()
                    .into_iter()
                    .map(|m| m.id)
                    .collect(),
                resp.next_page_token,
                baseline.clone(),
            )
        };
        let mut wanted = Vec::new();
        for id in ids {
            stale.remove(&id);
            if !fresh.contains(&id) {
                wanted.push(id);
            }
        }
        // A handful of requests at a time instead of one after another: the same mailbox
        // arrives several times faster while staying far below Gmail's per-user quota.
        let mut pending = Vec::new();
        let mut pending_bytes = 0usize;
        {
            let http = &client;
            let mut downloads = futures::stream::iter(wanted.into_iter().map(|id| async move {
                let resp = http
                    .get(format!("{base}/messages/{id}"))
                    .query(&[("format", "full")])
                    .bearer_auth(token)
                    .timeout(std::time::Duration::from_secs(90))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                if resp.status() == 404 {
                    return Ok::<_, String>((id, None));
                }
                let mut msg = resp
                    .error_for_status()
                    .map_err(|e| e.to_string())?
                    .json::<GmailMessage>()
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(payload) = &mut msg.payload {
                    hydrate_text_parts(http, base, token, &id, payload).await?;
                }
                Ok((id, Some(msg)))
            }))
            .buffer_unordered(GMAIL_PARALLEL_DOWNLOADS);
            while let Some(done) = downloads.next().await {
                match done {
                    Ok((id, None)) => {
                        synced += flush_gmail_page_batch(db, account_id, &mut pending).await?;
                        pending_bytes = 0;
                        db.remove_remote_message(account_id, &id, None)?;
                    }
                    Ok((_, Some(msg))) => {
                        pending_bytes = pending_bytes.saturating_add(
                            msg.payload.as_ref().map_or(0, GmailPayload::encoded_bytes)
                        );
                        pending.push(msg);
                        if pending.len() >= 16 || pending_bytes >= 8 * 1024 * 1024 {
                            synced += flush_gmail_page_batch(db, account_id, &mut pending).await?;
                            pending_bytes = 0;
                        }
                    }
                    Err(err) => {
                        let _ = flush_gmail_page_batch(db, account_id, &mut pending).await;
                        return Err(err);
                    }
                }
            }
        }
        synced += flush_gmail_page_batch(db, account_id, &mut pending).await?;
        if let Some(next) = next {
            if !seen_pages.insert(next.clone()) {
                return Err("Gmail 返回了重复的分页游标".into());
            }
            page = Some(next);
            continue;
        }
        for id in stale {
            db.remove_remote_message(account_id, &id, None)?;
        }
        if baseline.is_some() {
            super::RangeFloor::covered(window).save(db, account_id, FLOOR_SCOPE)?;
        }
        db.set_sync_cursor(
            account_id,
            "gmail_history",
            &history.ok_or("Gmail 未返回历史游标")?,
        )?;
        db.clear_sync_cursor(account_id, BASELINE_SCOPE)?;
        db.finish_inbox_notifications(account_id);
        db.mark_account_synced(account_id)?;
        return Ok(synced);
    }
}

async fn flush_gmail_page_batch(
    db: &Database,
    account_id: &str,
    pending: &mut Vec<GmailMessage>,
) -> Result<usize, String> {
    if pending.is_empty() {
        return Ok(0);
    }
    let items = std::mem::take(pending);
    let db = db.clone();
    let account_id = account_id.to_string();
    tokio::task::spawn_blocking(move || -> Result<usize, String> {
        let mut writes = Vec::with_capacity(items.len());
        for msg in items {
            writes.push((prepare_gmail_message(&account_id, msg)?, None));
        }
        db.upsert_received_messages_batch(writes)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn prepare_gmail_message(account_id: &str, msg: GmailMessage) -> Result<UpsertMessageInput, String> {
    let labels = msg.label_ids.unwrap_or_default();
    let is_unread = labels.iter().any(|l| l == "UNREAD");
    let is_starred = labels.iter().any(|l| l == "STARRED");
    let in_inbox = labels.iter().any(|l| l == "INBOX");
    let is_sent = labels.iter().any(|l| l == "SENT");
    let is_draft = labels.iter().any(|l| l == "DRAFT");
    let is_trash = labels.iter().any(|l| l == "TRASH");
    let is_spam = labels.iter().any(|l| l == "SPAM");

    let mut subject = "(无主题)".to_string();
    let mut from = Participant {
        name: String::new(),
        email: String::new(),
    };
    let mut reply_to = Vec::new();
    let mut to = Vec::new();
    let mut cc = Vec::new();
    let mut bcc = Vec::new();
    let mut rfc_id = String::new();
    let mut in_reply_to = String::new();
    let mut references = String::new();
    let mut list_unsub = None;
    let mut list_unsub_post = None;
    let mut html_body = String::new();
    let mut text_body = String::new();
    let mut attachments = Vec::new();

    if let Some(ref payload) = msg.payload {
        if let Some(ref headers) = payload.headers {
            for h in headers {
                match h.name.to_lowercase().as_str() {
                    "subject" => subject = h.value.clone(),
                    "from" => from = parse_single_mailbox(&h.value),
                    "reply-to" => reply_to.extend(parse_mailbox_list(&h.value)),
                    "to" => to = parse_mailbox_list(&h.value),
                    "cc" => cc = parse_mailbox_list(&h.value),
                    "bcc" => bcc = parse_mailbox_list(&h.value),
                    "message-id" => rfc_id = h.value.clone(),
                    "in-reply-to" => in_reply_to = h.value.clone(),
                    "references" => references = h.value.clone(),
                    "list-unsubscribe" => list_unsub = Some(h.value.clone()),
                    "list-unsubscribe-post" => list_unsub_post = Some(h.value.clone()),
                    _ => {}
                }
            }
        }
        extract_gmail_parts(
            payload,
            &format!("{account_id}:gmail:{}", msg.id),
            &mut html_body,
            &mut text_body,
            &mut attachments,
        )?;
    }

    let date = msg
        .internal_date
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());

    let html_final = if html_body.is_empty() && !text_body.is_empty() {
        format!(
            "<pre>{}</pre>",
            text_body
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        )
    } else {
        html_body
    };

    Ok(UpsertMessageInput {
        id: format!("{account_id}:gmail:{}", msg.id),
        account_id: account_id.to_string(),
        folder_id: format!(
            "{account_id}:{}",
            if is_trash {
                "trash"
            } else if is_spam {
                "spam"
            } else if is_draft {
                "drafts"
            } else if in_inbox {
                "inbox"
            } else if is_sent {
                "sent"
            } else {
                "archive"
            }
        ),
        remote_uid: None,
        uid_validity: None,
        provider_msg_id: Some(msg.id),
        provider_thread_id: Some(msg.thread_id),
        rfc_message_id: rfc_id,
        reply_to,
        in_reply_to,
        references_header: references,
        subject,
        snippet: msg.snippet.unwrap_or_default(),
        from,
        to,
        cc,
        bcc,
        date,
        is_unread,
        is_starred,
        is_answered: false,
        is_draft,
        is_sent,
        is_trash,
        is_spam,
        in_inbox,
        html_body: html_final,
        text_body,
        list_unsubscribe: list_unsub,
        list_unsubscribe_post: list_unsub_post,
        labels,
        attachments,
        local_state: None,
    })
}

pub(crate) async fn apply_gmail_action(
    via: Via,
    access_token: &str,
    action: &str,
    msg_ids: &[String],
    target: Option<&str>,
) -> Result<(), String> {
    if msg_ids.is_empty() {
        return Ok(());
    }
    let client = crate::http::mail_api(via)?;
    let (add_labels, remove_labels): (Vec<&str>, Vec<&str>) = match action {
        "move" => (vec![target.ok_or("缺少目标标签")?], vec!["INBOX", "TRASH", "SPAM"]),
        "read" => (vec![], vec!["UNREAD"]),
        "unread" => (vec!["UNREAD"], vec![]),
        "star" => (vec!["STARRED"], vec![]),
        "unstar" => (vec![], vec!["STARRED"]),
        "archive" => (vec![], vec!["INBOX", "TRASH", "SPAM"]),
        // Gmail keeps Sent, Draft and user labels. Trash and Spam are exclusive.
        "unarchive" if target == Some("spam") => (vec!["SPAM"], vec!["TRASH", "INBOX"]),
        "unarchive" if target == Some("trash") => (vec!["TRASH"], vec!["SPAM", "INBOX"]),
        "unarchive" if matches!(target, Some("sent" | "drafts" | "label")) => return Ok(()),
        "notSpam" if target == Some("trash") => (vec!["TRASH"], vec!["SPAM"]),
        "notSpam" if target.is_some() => (vec![], vec!["SPAM"]),
        "unarchive" | "notSpam" => (vec!["INBOX"], vec!["TRASH", "SPAM"]),
        // Trashed mail keeps its other labels; only the Inbox one was taken away.
        "restore" => (target.into_iter().collect(), vec!["TRASH"]),
        "trash" => (vec!["TRASH"], vec!["INBOX", "SPAM"]),
        "spam" => (vec!["SPAM"], vec!["INBOX", "TRASH"]),
        _ => return Ok(()),
    };

    let body = serde_json::json!({
        "ids": msg_ids,
        "addLabelIds": add_labels,
        "removeLabelIds": remove_labels,
    });
    let resp = client
        .post("https://gmail.googleapis.com/gmail/v1/users/me/messages/batchModify")
        .bearer_auth(access_token)
        .json(&body)
        .timeout(std::time::Duration::from_secs(90))
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("Gmail batchModify failed: {}", resp.status()));
    }
    Ok(())
}

pub(crate) async fn send_gmail_message(
    via: Via,
    access_token: &str,
    from_name: &str,
    from_email: &str,
    req: &ComposeRequest,
    provider_thread_id: Option<&str>,
) -> SendResponse {
    send_gmail_at(
        via,
        "https://gmail.googleapis.com/gmail/v1/users/me/messages/send",
        access_token,
        from_name,
        from_email,
        req,
        provider_thread_id,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn send_gmail_at(
    via: Via,
    url: &str,
    access_token: &str,
    from_name: &str,
    from_email: &str,
    req: &ComposeRequest,
    provider_thread_id: Option<&str>,
) -> SendResponse {
    let msg = match smtp::build_mime(from_name, from_email, req, true) {
        Ok(m) => m,
        Err(detail) => {
            return SendResponse {
                outcome: SendOutcome::Failed,
                message_id: None,
                detail,
            }
        }
    };
    let raw_bytes = msg.formatted();
    let encoded = URL_SAFE_NO_PAD.encode(&raw_bytes);
    let client = match crate::http::one_mail_request(via, None) {
        Ok(client) => client,
        Err(detail) => return SendResponse { outcome: SendOutcome::Failed, message_id: None, detail },
    };
    let mut payload = serde_json::json!({ "raw": encoded });
    if let Some(thread_id) = provider_thread_id {
        payload["threadId"] = thread_id.into();
    }

    let resp = client
        .post(url)
        .bearer_auth(access_token)
        .json(&payload)
        .timeout(std::time::Duration::from_secs(90))
        .send()
        .await;

    match resp {
        Ok(r) if r.status().is_success() => SendResponse {
            outcome: SendOutcome::Sent,
            message_id: None,
            detail: "已通过 Gmail API 发送".into(),
        },
        Ok(r) => SendResponse {
            outcome: if r.status().is_server_error() || r.status() == 408 {
                SendOutcome::Uncertain
            } else {
                SendOutcome::Failed
            },
            message_id: None,
            detail: format!("Gmail 发送失败: HTTP {}", r.status()),
        },
        Err(e) => SendResponse {
            outcome: SendOutcome::Uncertain,
            message_id: None,
            detail: format!("Gmail 发送连接中断，请检查已发送列表: {e}"),
        },
    }
}

#[derive(Deserialize)]
struct GmailAttachmentResp {
    data: Option<String>,
}

pub(crate) async fn download_gmail_attachment(
    via: Via,
    access_token: &str,
    provider_msg_id: &str,
    attachment_id: &str,
) -> Result<Vec<u8>, String> {
    let url = format!(
        "https://gmail.googleapis.com/gmail/v1/users/me/messages/{provider_msg_id}/attachments/{attachment_id}"
    );
    let resp = crate::http::mail_api(via)?
        .get(&url)
        .bearer_auth(access_token)
        .timeout(std::time::Duration::from_secs(90))
        .send()
        .await
        .map_err(|e| format!("下载 Gmail 附件失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Gmail 附件接口返回 HTTP {}", resp.status()));
    }
    let parsed: GmailAttachmentResp = resp.json().await.map_err(|e| e.to_string())?;
    let data = parsed.data.ok_or_else(|| "Gmail 附件数据为空".to_string())?;
    URL_SAFE_NO_PAD
        .decode(data.trim_end_matches('='))
        .or_else(|_| STANDARD.decode(&data))
        .map_err(|e| format!("解码 Gmail 附件失败: {e}"))
}

impl GmailPayload {
    fn media_type(&self) -> String {
        self.mime_type.as_deref().or_else(|| self.header("content-type"))
            .and_then(|value| value.split(';').next())
            .unwrap_or("application/octet-stream").trim().to_ascii_lowercase()
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .flatten()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.trim())
    }

    fn is_file(&self) -> bool {
        self.filename
            .as_deref()
            .is_some_and(|name| !name.is_empty())
            || self
                .header("content-disposition")
                .unwrap_or("")
                .split(';')
                .next()
                .is_some_and(|value| value.trim().eq_ignore_ascii_case("attachment"))
    }
}

// Gmail sometimes stores a text/html or text/plain body part behind a separate attachment ID.
// Complete that part before committing the message or advancing its sync cursor.
async fn hydrate_text_parts(
    client: &Client,
    base: &str,
    token: &str,
    id: &str,
    root: &mut GmailPayload,
) -> Result<(), String> {
    let mut pending = vec![root];
    while let Some(part) = pending.pop() {
        let media_type = part.media_type();
        if part.is_file() || media_type == "message/rfc822" {
            continue;
        }
        if matches!(media_type.as_str(), "text/html" | "text/plain") {
            if let Some(body) = &mut part.body {
                if let Some(attachment) = body
                    .attachment_id
                    .as_deref()
                    .filter(|_| body.data.as_deref().unwrap_or("").is_empty())
                {
                    let mut url = reqwest::Url::parse(base).map_err(|e| e.to_string())?;
                    url.path_segments_mut()
                        .map_err(|_| "Gmail 地址无效")?
                        .pop_if_empty()
                        .extend(["messages", id, "attachments", attachment]);
                    let result = client
                        .get(url)
                        .bearer_auth(token)
                        .timeout(std::time::Duration::from_secs(90))
                        .send()
                        .await
                        .map_err(|e| e.to_string())?
                        .error_for_status()
                        .map_err(|e| e.to_string())?
                        .json::<GmailAttachmentResp>()
                        .await
                        .map_err(|e| e.to_string())?;
                    let data = result.data.ok_or("Gmail 尚未返回完整正文")?;
                    body.data = Some(data);
                }
                if body.size.unwrap_or(0) > 0 && body.data.as_deref().unwrap_or("").is_empty() {
                    return Err("Gmail 尚未返回完整正文".into());
                }
            }
        }
        if let Some(children) = part.parts.as_mut() {
            pending.extend(children);
        }
    }
    Ok(())
}

fn decode_gmail_body(data: &str, content_type: &str) -> Result<String, String> {
    let clean = data.trim_end_matches('=');
    let bytes = URL_SAFE_NO_PAD
        .decode(clean)
        .or_else(|_| STANDARD.decode(data))
        .map_err(|_| "Gmail 正文编码无效")?;
    let charset = content_type
        .split(';')
        .skip(1)
        .filter_map(|attr| attr.split_once('='))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case("charset"))
        .map(|(_, value)| value.trim().trim_matches('"'));
    if let Some(decoder) = charset
        .and_then(|name| mail_parser::decoders::charsets::map::charset_decoder(name.as_bytes()))
    {
        return Ok(decoder(&bytes));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn extract_gmail_parts(
    payload: &GmailPayload,
    msg_id: &str,
    html_out: &mut String,
    text_out: &mut String,
    atts_out: &mut Vec<AttachmentInfo>,
) -> Result<(), String> {
    let media_type = payload.media_type();
    let mime = media_type.as_str();
    let disposition = payload
        .header("content-disposition")
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    let content_id = payload
        .header("content-id")
        .map(|value| value.trim_matches(['<', '>']).to_owned());
    let filename = payload.filename.as_deref().filter(|name| !name.is_empty());
    let attachment = payload.is_file() || mime == "message/rfc822";
    if let Some(body) = &payload.body {
        let is_document = attachment
            || (!matches!(mime, "text/html" | "text/plain")
                && (content_id.is_some() || body.attachment_id.is_some()));
        if is_document {
            let filename = filename
                .map(str::to_owned)
                .unwrap_or_else(|| format!("attachment-{}", atts_out.len() + 1));
            atts_out.push(AttachmentInfo {
                id: body
                    .attachment_id
                    .as_ref()
                    .map(|id| format!("{msg_id}:att:{id}"))
                    .unwrap_or_else(|| format!("{msg_id}:part:{}", atts_out.len())),
                message_id: msg_id.to_string(),
                filename,
                mime_type: mime.to_string(),
                size: body.size.unwrap_or(0),
                is_inline: disposition.eq_ignore_ascii_case("inline")
                    || (content_id.is_some() && !disposition.eq_ignore_ascii_case("attachment")),
                content_id,
                local_path: None,
                preview_data_url: body
                    .data
                    .as_ref()
                    .and_then(|data| URL_SAFE_NO_PAD.decode(data.trim_end_matches('=')).ok())
                    .map(|bytes| format!("data:{mime};base64,{}", STANDARD.encode(bytes))),
            });
            // An attached message is one original file. Its nested parts are not the reading body.
            return Ok(());
        }
        if let Some(data) = &body.data {
            let target = match mime {
                "text/html" if html_out.is_empty() => Some(&mut *html_out),
                "text/plain" if text_out.is_empty() => Some(&mut *text_out),
                _ => None,
            };
            if let Some(target) = target {
                let content_type = payload.header("content-type").or(payload.mime_type.as_deref()).unwrap_or("");
                *target = decode_gmail_body(data, content_type)?;
            }
        }
    } else if attachment {
        return Ok(());
    }
    if let Some(ref parts) = payload.parts {
        let alternative = mime.eq_ignore_ascii_case("multipart/alternative");
        for p in parts {
            let (mut html, mut text) = (String::new(), String::new());
            extract_gmail_parts(p, msg_id, &mut html, &mut text, atts_out)?;
            if alternative {
                if !html.is_empty() {
                    *html_out = html;
                }
                if !text.is_empty() {
                    *text_out = text;
                }
            } else {
                if html.is_empty() && !text.is_empty() {
                    html = format!(
                        "<pre>{}</pre>",
                        text.replace('&', "&amp;")
                            .replace('<', "&lt;")
                            .replace('>', "&gt;")
                    );
                }
                for (target, fragment) in [(&mut *html_out, html), (&mut *text_out, text)] {
                    if !fragment.is_empty() {
                        if !target.is_empty() {
                            target.push('\n');
                        }
                        target.push_str(&fragment);
                    }
                }
            }
        }
    }
    Ok(())
}

fn parse_single_mailbox(raw: &str) -> Participant {
    if let (Some(lt), Some(gt)) = (raw.find('<'), raw.find('>')) {
        let name = raw[..lt].trim().trim_matches('"').to_string();
        let email = raw[lt + 1..gt].trim().to_string();
        Participant {
            name: if name.is_empty() { email.clone() } else { name },
            email,
        }
    } else {
        let clean = raw.trim().to_string();
        Participant {
            name: clean.clone(),
            email: clean,
        }
    }
}

fn parse_mailbox_list(raw: &str) -> Vec<Participant> {
    // The header-field parser commits the last mailbox at the end-of-header newline.
    let field = format!("{raw}\n");
    let value = mail_parser::parsers::MessageStream::new(field.as_bytes()).parse_address();
    super::mime::collect_participants(value.as_address())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_mail_preserves_display_order_and_decodes_declared_charset() {
        assert_eq!(
            decode_gmail_body("x-u6y7bU1cu1pQ==", "text/plain; charset=\"GBK\"").unwrap(),
            "请核对账单"
        );
        assert!(decode_gmail_body("!", "text/html").is_err());
        let part = |mime: &str, value: &str| {
            serde_json::json!({
                "mimeType":mime,"body":{"data":URL_SAFE_NO_PAD.encode(value)}
            })
        };
        let payload = serde_json::from_value(serde_json::json!({
            "mimeType":"multipart/mixed","parts":[
                part("text/plain","A < B"),
                {"mimeType":"multipart/alternative","parts":[part("text/plain","short version"),part("text/html","<p>Full version</p>")]},
                part("text/plain","Final line")
            ]
        })).unwrap();
        let (mut html, mut text) = (String::new(), String::new());
        extract_gmail_parts(&payload, "m", &mut html, &mut text, &mut Vec::new()).unwrap();
        assert_eq!(
            html,
            "<pre>A &lt; B</pre>\n<p>Full version</p>\n<pre>Final line</pre>"
        );
        assert_eq!(text, "A < B\nshort version\nFinal line");
    }

    #[test]
    fn attached_html_and_nameless_inline_parts_stay_with_the_original_mail() {
        let payload: GmailPayload = serde_json::from_value(serde_json::json!({
            "mimeType": "multipart/mixed",
            "parts": [
                {"mimeType":"text/html","filename":"note.html","body":{"data":"bm90ZQ"}},
                {"mimeType":"Text/HTML; charset=UTF-8","body":{"data":"Ym9keQ"}},
                {"mimeType":"image/png","filename":"","headers":[{"name":"Content-ID","value":"<logo>"}],
                    "body":{"attachmentId":"image-part","size":12}},
                {"mimeType":"message/rfc822","body":{"data":"bWVzc2FnZQ"},"parts":[
                    {"mimeType":"text/html","body":{"data":"bm90ZQ"}}]}
            ]
        })).unwrap();
        let (mut html, mut text, mut attachments) = (String::new(), String::new(), Vec::new());
        extract_gmail_parts(&payload, "original", &mut html, &mut text, &mut attachments).unwrap();
        assert_eq!(html, "body");
        assert_eq!(attachments.len(), 3);
        assert_eq!(attachments[2].mime_type, "message/rfc822");
        assert_eq!(attachments[0].filename, "note.html");
        assert_eq!(
            attachments[0].preview_data_url.as_deref(),
            Some("data:text/html;base64,bm90ZQ==")
        );
        assert_eq!(attachments[1].id, "original:att:image-part");
        assert!(attachments[1].is_inline);
        assert_eq!(attachments[1].content_id.as_deref(), Some("logo"));
    }
}
