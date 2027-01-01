use crate::db::{Database, UpsertMessageInput};
use crate::models::{AttachmentInfo, ComposeRequest, Participant, SendOutcome, SendResponse};
use crate::net_proxy::Via;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chrono::DateTime;
use futures::StreamExt;
use reqwest::Client;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphDeltaResponse {
    value: Vec<GraphMessage>,
    #[serde(rename = "@odata.nextLink")]
    next_link: Option<String>,
    #[serde(rename = "@odata.deltaLink")]
    delta_link: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphMessage {
    id: String,
    #[serde(rename = "@odata.etag")]
    etag: Option<String>,
    #[serde(rename = "@removed")]
    removed: Option<serde_json::Value>,
    has_attachments: Option<bool>,
    conversation_id: Option<String>,
    subject: Option<String>,
    body_preview: Option<String>,
    received_date_time: Option<String>,
    is_read: Option<bool>,
    is_draft: Option<bool>,
    from: Option<GraphRecipient>,
    reply_to: Option<Vec<GraphRecipient>>,
    to_recipients: Option<Vec<GraphRecipient>>,
    cc_recipients: Option<Vec<GraphRecipient>>,
    bcc_recipients: Option<Vec<GraphRecipient>>,
    body: Option<GraphBody>,
    internet_message_id: Option<String>,
    internet_message_headers: Option<Vec<InternetHeader>>,
    flag: Option<GraphFlag>,
}

#[derive(Deserialize)]
struct InternetHeader { name: String, value: String }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphRecipient {
    email_address: GraphEmailAddress,
}

#[derive(Deserialize)]
struct GraphEmailAddress {
    name: Option<String>,
    address: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphBody {
    content_type: Option<String>,
    content: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphFlag {
    flag_status: Option<String>,
}

pub async fn sync_graph_account(
    db: &Database,
    account_id: &str,
    access_token: &str,
) -> Result<usize, String> {
    sync_graph_folders_at(db, account_id, access_token, GRAPH_BASE).await
}

pub(crate) async fn sync_graph_folders_at(
    db: &Database,
    account_id: &str,
    access_token: &str,
    base: &str,
) -> Result<usize, String> {
    let client = crate::http::mail_api(crate::net_proxy::via(account_id))?;
    let roles = graph_system_folders_cached(db, account_id, client, base, access_token).await?;
    // The folders are listed first and read afterwards, so the inbox can go first: its mail
    // used to wait behind every folder Outlook happened to list before it. Each folder keeps
    // the position the listing gave it, and a listing that fails partway still reads the
    // folders found up to that point before the error is returned, as it did before.
    let mut listed: Vec<ListedFolder> = Vec::new();
    let listing = list_graph_folders(db, account_id, access_token, base, client, &roles, &mut listed).await;
    listed.sort_by_key(|folder| match folder.role {
        "inbox" => 0,
        "sent" => 1,
        "drafts" => 2,
        "archive" => 3,
        "trash" => 4,
        "spam" => 5,
        _ => 10,
    });
    let mut visible_labels = Vec::new();
    let mut total = 0;
    let mut first_sync_error = None;
    for folder in &listed {
        if folder.role == "label" {
            visible_labels.push(folder.local.clone());
        }
        match sync_graph_folder(db, account_id, access_token, &folder.id, &folder.local, folder.role, base).await {
            Ok(count) => {
                total += count;
                if folder.role == "inbox" {
                    db.finish_inbox_notifications(account_id);
                }
            }
            Err(error) if first_sync_error.is_none() => first_sync_error = Some(error),
            Err(_) => {}
        }
    }
    listing?;
    db.reconcile_provider_folders(
        account_id,
        &visible_labels,
        crate::models::ProviderKind::Outlook,
    )?;
    if let Some(error) = first_sync_error {
        return Err(error);
    }
    db.mark_account_synced(account_id)?;
    Ok(total)
}

struct ListedFolder {
    id: String,
    local: String,
    role: &'static str,
}

/// Walks the folder tree page by page, in the order the reads used to happen in, and stores
/// each label folder with its position. Folders found before an error stay in `listed`.
async fn list_graph_folders(
    db: &Database,
    account_id: &str,
    access_token: &str,
    base: &str,
    client: &Client,
    roles: &std::collections::HashMap<String, &'static str>,
    listed: &mut Vec<ListedFolder>,
) -> Result<(), String> {
    let mut pages = vec![(format!(
        "{base}/me/mailFolders?$select=id,displayName,childFolderCount&$top=100"
    ), Vec::<String>::new())];
    let mut visited = std::collections::HashSet::new();
    let mut order = 10;
    while let Some((url, parent_path)) = pages.pop() {
        if !visited.insert(url.clone()) {
            return Err("Outlook 文件夹分页发生循环".into());
        }
        let data: serde_json::Value = client
            .get(&url)
            .bearer_auth(access_token)
            .timeout(std::time::Duration::from_secs(90))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        if let Some(link) = data["@odata.nextLink"].as_str() {
            pages.push((graph_link(base, link)?, parent_path.clone()));
        }
        for folder in data["value"].as_array().ok_or("Outlook 文件夹列表缺失")? {
            let id = folder["id"].as_str().ok_or("文件夹缺少编号")?;
            let role = roles.get(id).copied().unwrap_or("label");
            let name = folder["displayName"].as_str().unwrap_or(id);
            let mut path = parent_path.clone();
            path.push(name.to_owned());
            let local = if role == "label" {
                db.upsert_catalog_folder(
                    account_id,
                    name,
                    id,
                    role,
                    None,
                    order,
                    // A failed optional lookup must not reset a user's hidden system folder.
                    roles.get(id).map(|_| true),
                    Some(&path),
                )?
            } else {
                format!("{account_id}:{role}")
            };
            order += 1;
            listed.push(ListedFolder { id: id.to_owned(), local, role });
            if folder["childFolderCount"].as_u64().unwrap_or(0) > 0 {
                pages.push((format!("{base}/me/mailFolders/{id}/childFolders?$select=id,displayName,childFolderCount&$top=100"), path));
            }
        }
    }
    Ok(())
}

pub(super) const GRAPH_BASE: &str = "https://graph.microsoft.com/v1.0";
const GRAPH_SYSTEM_FOLDERS_SCOPE: &str = "graph_system_folders";
const GRAPH_SYSTEM_FOLDERS_TTL_MS: i64 = 3600 * 1000;

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedGraphRoles {
    ts: i64,
    roles: std::collections::HashMap<String, String>,
}

fn static_graph_role(role: &str) -> Option<&'static str> {
    match role {
        "inbox" => Some("inbox"),
        "sent" => Some("sent"),
        "drafts" => Some("drafts"),
        "archive" => Some("archive"),
        "trash" => Some("trash"),
        "spam" => Some("spam"),
        "label" => Some("label"),
        _ => None,
    }
}

async fn graph_system_folders_cached(
    db: &Database,
    account_id: &str,
    client: &Client,
    base: &str,
    token: &str,
) -> Result<std::collections::HashMap<String, &'static str>, String> {
    let now = chrono::Utc::now().timestamp_millis();
    if let Some(raw) = db.get_sync_cursor(account_id, GRAPH_SYSTEM_FOLDERS_SCOPE)? {
        if let Ok(cached) = serde_json::from_str::<CachedGraphRoles>(&raw) {
            if cached.ts <= now
                && now - cached.ts < GRAPH_SYSTEM_FOLDERS_TTL_MS
                && !cached.roles.is_empty()
            {
                let mut map = std::collections::HashMap::with_capacity(cached.roles.len());
                for (id, role) in cached.roles {
                    if let Some(static_role) = static_graph_role(&role) {
                        map.insert(id, static_role);
                    }
                }
                if !map.is_empty() {
                    return Ok(map);
                }
            }
        }
    }
    let roles = graph_system_folders(client, base, token, false).await?;
    let payload = CachedGraphRoles {
        ts: now,
        roles: roles
            .iter()
            .map(|(k, v)| (k.clone(), (*v).to_string()))
            .collect(),
    };
    if let Ok(json) = serde_json::to_string(&payload) {
        let _ = db.set_sync_cursor(account_id, GRAPH_SYSTEM_FOLDERS_SCOPE, &json);
    }
    Ok(roles)
}

async fn graph_system_folders(
    client: &Client, base: &str, token: &str, for_edit: bool,
) -> Result<std::collections::HashMap<String, &'static str>, String> {
    let candidates = [
        ("inbox", "inbox"), ("sentitems", "sent"), ("drafts", "drafts"),
        ("archive", "archive"), ("deleteditems", "trash"), ("junkemail", "spam"),
        ("clutter", "label"), ("conflicts", "label"), ("conversationhistory", "label"),
        ("localfailures", "label"), ("msgfolderroot", "label"), ("outbox", "label"),
        ("recoverableitemsdeletions", "label"), ("scheduled", "label"), ("searchfolders", "label"),
        ("serverfailures", "label"), ("syncissues", "label"),
    ];
    let requests = candidates.map(|(alias, role)| {
        let request = client.get(format!("{base}/me/mailFolders/{alias}?$select=id"))
            .bearer_auth(token).timeout(std::time::Duration::from_secs(30));
        async move {
            let result = async {
                let response = request.send().await.map_err(|e| e.to_string())?;
                if response.status() == 404 {
                    return Ok(None);
                }
                let response: serde_json::Value = response.error_for_status().map_err(|e| e.to_string())?
                    .json().await.map_err(|e| e.to_string())?;
                Ok::<_, String>(Some(response["id"].as_str().ok_or("邮箱目录缺少编号")?.to_owned()))
            }.await;
            (role, result)
        }
    });
    let mut lookup = futures::stream::iter(requests).buffered(3);
    let mut roles = std::collections::HashMap::new();
    while let Some((role, result)) = lookup.next().await {
        match result {
            Ok(Some(id)) => { roles.entry(id).or_insert(role); }
            Ok(None) => {}
            Err(_) if role == "label" && !for_edit => {}
            Err(error) => return Err(error),
        }
    }
    Ok(roles)
}

pub(crate) async fn edit_folder(via: Via, token: &str, id: &str, name: Option<&str>) -> Result<Option<String>, String> {
    edit_folder_at(via, token, id, name, GRAPH_BASE).await
}

pub(crate) async fn edit_folder_at(
    via: Via, token: &str, id: &str, name: Option<&str>, base: &str,
) -> Result<Option<String>, String> {
    let client = crate::http::mail_api(via)?;
    if graph_system_folders(client, base, token, true).await?.contains_key(id) {
        return Err("系统标签只能隐藏".into());
    }
    let url = super::folders::resource_url(base, &["me", "mailFolders", id])?;
    if let Some(name) = name {
        let response: serde_json::Value = client.patch(url).bearer_auth(token)
            .json(&serde_json::json!({ "displayName": name })).send().await
            .and_then(|response| response.error_for_status()).map_err(|e| e.to_string())?
            .json().await.map_err(|e| e.to_string())?;
        Ok(Some(response["displayName"].as_str().ok_or("Outlook 文件夹缺少名称")?.to_owned()))
    } else {
        client.delete(url).bearer_auth(token).send().await
            .and_then(|response| response.error_for_status()).map_err(|e| e.to_string())?;
        Ok(None)
    }
}

/// Outlook allows four requests at a time per mailbox; three leaves room for an action the
/// user takes while a page is being read.
const GRAPH_PARALLEL_LOOKUPS: usize = 3;
const MESSAGE_FIELDS:&str="id,changeKey,conversationId,subject,bodyPreview,receivedDateTime,isRead,isDraft,from,replyTo,toRecipients,ccRecipients,bccRecipients,body,internetMessageId,internetMessageHeaders,flag,hasAttachments";

fn graph_link(base: &str, link: &str) -> Result<String, String> {
    let root = url::Url::parse(base).map_err(|e| e.to_string())?;
    let next = url::Url::parse(link).map_err(|e| e.to_string())?;
    if root.origin() != next.origin()
        || !next
            .path()
            .starts_with(&format!("{}/", root.path().trim_end_matches('/')))
    {
        return Err("Outlook 分页地址无效".into());
    }
    Ok(next.into())
}

pub(crate) async fn sync_graph_folder(
    db: &Database,
    account_id: &str,
    access_token: &str,
    graph_folder: &str,
    local_folder_id: &str,
    role: &str,
    base: &str,
) -> Result<usize, String> {
    let client = crate::http::mail_api(crate::net_proxy::via(account_id))?;
    let cursor_key = format!("graph_delta:{graph_folder}");
    let floor_key = format!("graph_range_floor:{graph_folder}");
    let cursor = db.get_sync_cursor(account_id, &cursor_key)?;
    let window = db.sync_window()?;
    let since = window.map(|w| w.since_ms);

    // Outlook lets a delta listing start at a received time; changes then follow from there.
    let range = since
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|at| format!("&$filter=receivedDateTime+ge+{}", at.format("%Y-%m-%dT%H:%M:%SZ")))
        .unwrap_or_default();
    let first = format!(
        "{base}/me/mailFolders/{graph_folder}/messages/delta?$top=35&$select={MESSAGE_FIELDS}{range}"
    );
    // A longer download range than the last listing covered starts a new listing, which
    // includes the older mail; the old delta link only follows the range it began with.
    let mut full = cursor.as_deref().unwrap_or("").is_empty()
        || super::RangeFloor::read(db, account_id, &floor_key)?.needs_relisting(window);
    let mut url = if full {
        first.clone()
    } else {
        graph_link(base, cursor.as_deref().unwrap_or(""))?
    };
    let mut stale = if full {
        db.remote_ids_since(account_id, Some(&local_folder_id), "graph", since)?
    } else {
        Default::default()
    };
    let mut count = 0;
    let mut visited = std::collections::HashSet::new();
    loop {
        if !visited.insert(url.clone()) {
            return Err("Outlook 返回了重复的分页游标".into());
        }
        let get = |url: &str| graph_get(client, access_token, url);
        let resp = get(&url)
            .timeout(std::time::Duration::from_secs(90))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !full {
            if let Err(error) = resp.error_for_status_ref() {
                let status = resp.status();
                let expired = status == 410
                    || (status.is_client_error()
                        && !matches!(status.as_u16(), 401 | 403 | 429)
                        && resp.json::<serde_json::Value>().await.ok().is_some_and(|body| {
                            body["error"]["code"].as_str().is_some_and(|code| {
                                code.eq_ignore_ascii_case("SyncStateNotFound")
                                    || code.eq_ignore_ascii_case("InvalidDeltaToken")
                            })
                        }));
                if !expired {
                    return Err(error.to_string());
                }
                full = true;
                visited.clear();
                url = first.clone();
                stale = db.remote_ids_since(account_id, Some(&local_folder_id), "graph", since)?;
                continue;
            }
        }
        let delta: GraphDeltaResponse = resp
            .error_for_status()
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        // What a message needs from the network (the full message when the page left it
        // incomplete, and its attachment list) is fetched for a few messages at a time.
        // `buffered` hands the results back in page order; `lookups` is dropped before any
        // `spawn_blocking` `.await` so the enclosing future remains `Send`.
        enum GraphPageStep {
            Message(GraphMessage, Vec<AttachmentInfo>),
            Gone(String),
        }
        let mut steps = Vec::with_capacity(delta.value.len());
        let mut page_err: Option<String> = None;
        {
            let mut lookups = futures::stream::iter(
                delta
                    .value
                    .into_iter()
                    .map(|m| complete_graph_message(client, access_token, base, account_id, m)),
            )
            .buffered(GRAPH_PARALLEL_LOOKUPS);
            while let Some(looked_up) = lookups.next().await {
                match looked_up {
                    Ok(Completed::Gone(id)) => steps.push(GraphPageStep::Gone(id)),
                    Ok(Completed::Message(m, attachments)) => {
                        steps.push(GraphPageStep::Message(*m, attachments))
                    }
                    Err(err) => {
                        page_err = Some(err);
                        break;
                    }
                }
            }
        }
        let mut pending: Vec<(GraphMessage, Vec<AttachmentInfo>)> = Vec::new();
        for step in steps {
            match step {
                GraphPageStep::Gone(id) => {
                    count += flush_graph_page_batch(
                        db,
                        account_id,
                        local_folder_id,
                        role,
                        &mut pending,
                    )
                    .await?;
                    stale.remove(&id);
                    db.remove_remote_message(account_id, &id, Some(&local_folder_id))?;
                }
                GraphPageStep::Message(m, attachments) => {
                    stale.remove(&m.id);
                    pending.push((m, attachments));
                }
            }
        }
        if let Some(err) = page_err {
            let _ = flush_graph_page_batch(
                db,
                account_id,
                local_folder_id,
                role,
                &mut pending,
            )
            .await;
            return Err(err);
        }
        count += flush_graph_page_batch(
            db,
            account_id,
            local_folder_id,
            role,
            &mut pending,
        )
        .await?;

        if let Some(next) = delta.next_link {
            url = graph_link(base, &next)?;
            continue;
        }
        let link = graph_link(base, &delta.delta_link.ok_or("Outlook 未返回同步游标")?)?;
        for id in stale {
            db.remove_remote_message(account_id, &id, Some(&local_folder_id))?;
        }
        if full {
            super::RangeFloor::covered(window).save(db, account_id, &floor_key)?;
        }
        db.set_sync_cursor(account_id, &cursor_key, &link)?;
        return Ok(count);
    }
}

fn build_graph_upsert_input(
    account_id: &str,
    local_folder_id: &str,
    role: &str,
    m: GraphMessage,
    attachments: Vec<AttachmentInfo>,
) -> UpsertMessageInput {
    let from = m
        .from
        .map(|r| Participant {
            name: r.email_address.name.unwrap_or_default(),
            email: r.email_address.address.unwrap_or_default(),
        })
        .unwrap_or(Participant {
            name: "Unknown".into(),
            email: String::new(),
        });
    let participants = |list: Option<Vec<GraphRecipient>>| {
        list.unwrap_or_default()
            .into_iter()
            .map(|r| Participant {
                name: r.email_address.name.unwrap_or_default(),
                email: r.email_address.address.unwrap_or_default(),
            })
            .collect()
    };
    let reply_to = participants(m.reply_to);
    let to = participants(m.to_recipients);
    let cc = participants(m.cc_recipients);
    let bcc = participants(m.bcc_recipients);

    let (html_body, text_body) = match m.body {
        Some(b)
            if b.content_type
                .as_deref()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("html")) =>
        {
            (
                b.content.unwrap_or_default(),
                m.body_preview.clone().unwrap_or_default(),
            )
        }
        Some(b) => {
            let txt = b.content.unwrap_or_default();
            (
                format!(
                    "<pre>{}</pre>",
                    txt.replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;")
                ),
                txt,
            )
        }
        None => (String::new(), String::new()),
    };

    let date = m
        .received_date_time
        .as_deref()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.timestamp_millis())
        .unwrap_or_else(|| chrono::Utc::now().timestamp_millis());

    let is_starred = m
        .flag
        .and_then(|f| f.flag_status)
        .map(|s| s == "flagged")
        .unwrap_or(false);

    let header = |name: &str| {
        m.internet_message_headers
            .as_deref()
            .unwrap_or_default()
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| h.value.clone())
    };
    UpsertMessageInput {
        id: format!("{account_id}:graph:{}", m.id),
        account_id: account_id.to_string(),
        folder_id: local_folder_id.to_string(),
        remote_uid: None,
        uid_validity: None,
        provider_msg_id: Some(m.id),
        provider_thread_id: m.conversation_id,
        rfc_message_id: m.internet_message_id.unwrap_or_default(),
        reply_to,
        in_reply_to: header("In-Reply-To").unwrap_or_default(),
        references_header: header("References").unwrap_or_default(),
        subject: m.subject.unwrap_or_else(|| "(无主题)".into()),
        snippet: m.body_preview.unwrap_or_default(),
        from,
        to,
        cc,
        bcc,
        date,
        is_unread: !m.is_read.unwrap_or(false),
        is_starred,
        is_answered: false,
        is_draft: m.is_draft.unwrap_or(false),
        is_sent: role == "sent",
        is_trash: role == "trash",
        is_spam: role == "spam",
        in_inbox: role == "inbox",
        html_body,
        text_body,
        list_unsubscribe: header("List-Unsubscribe"),
        list_unsubscribe_post: header("List-Unsubscribe-Post"),
        labels: vec![],
        attachments,
        local_state: None,
    }
}

async fn flush_graph_page_batch(
    db: &Database,
    account_id: &str,
    local_folder_id: &str,
    role: &str,
    pending: &mut Vec<(GraphMessage, Vec<AttachmentInfo>)>,
) -> Result<usize, String> {
    if pending.is_empty() {
        return Ok(0);
    }
    let items = std::mem::take(pending);
    let db = db.clone();
    let account_id = account_id.to_string();
    let local_folder_id = local_folder_id.to_string();
    let role = role.to_string();
    tokio::task::spawn_blocking(move || {
        let writes = items
            .into_iter()
            .map(|(mut m, attachments)| {
                let version = m.etag.take();
                (
                    build_graph_upsert_input(&account_id, &local_folder_id, &role, m, attachments),
                    None, None, version,
                )
            });
        db.upsert_versioned_batch(writes)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn graph_get(client: &Client, access_token: &str, url: &str) -> reqwest::RequestBuilder {
    client.get(url).bearer_auth(access_token).header(
        "Prefer",
        r#"IdType="ImmutableId", outlook.body-content-type="html""#,
    )
}

enum Completed {
    /// Deleted on the server (a tombstone in the page, or no longer there when asked for).
    Gone(String),
    Message(Box<GraphMessage>, Vec<AttachmentInfo>),
}

/// Everything about one message of a page that takes further requests.
async fn complete_graph_message(
    client: &Client,
    access_token: &str,
    base: &str,
    account_id: &str,
    mut m: GraphMessage,
) -> Result<Completed, String> {
    let get = |url: &str| graph_get(client, access_token, url);
    if m.removed.is_some() {
        return Ok(Completed::Gone(m.id));
    }
    let url = format!("{base}/me/messages/{}", m.id);
    if m.subject.is_none() || m.body.is_none() {
        let resp = get(&url)
            .query(&[("$select", MESSAGE_FIELDS)])
            .timeout(std::time::Duration::from_secs(90))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if resp.status() == 404 {
            return Ok(Completed::Gone(m.id));
        }
        m = resp
            .error_for_status()
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
    }
    let mut attachments = Vec::new();
    if m.has_attachments == Some(true)
        || m.body
            .as_ref()
            .and_then(|b| b.content.as_deref())
            .is_some_and(|b| b.contains("cid:"))
    {
        let mut next = Some(format!(
            "{url}/attachments?$select=id,name,contentType,size,isInline"
        ));
        let mut attachment_pages = std::collections::HashSet::new();
        while let Some(url) = next {
            if !attachment_pages.insert(url.clone()) {
                return Err("Outlook 附件分页发生循环".into());
            }
            let page: serde_json::Value = get(&url)
                .timeout(std::time::Duration::from_secs(90))
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            for a in page["value"].as_array().ok_or("Outlook 附件列表缺失")? {
                attachments.push(AttachmentInfo {
                    id: format!(
                        "{account_id}:graph:{}:att:{}",
                        m.id,
                        a["id"].as_str().ok_or("Outlook 附件缺少编号")?
                    ),
                    message_id: format!("{account_id}:graph:{}", m.id),
                    filename: a["name"].as_str().unwrap_or("attachment").into(),
                    mime_type: a["contentType"]
                        .as_str()
                        .unwrap_or("application/octet-stream")
                        .into(),
                    size: a["size"].as_i64().unwrap_or(0),
                    is_inline: a["isInline"].as_bool().unwrap_or(false),
                    content_id: a["contentId"].as_str().map(String::from),
                    local_path: None,
                    preview_data_url: None,
                });
            }
            next = page["@odata.nextLink"]
                .as_str()
                .map(|l| graph_link(base, l))
                .transpose()?;
        }
    }
    Ok(Completed::Message(Box::new(m), attachments))
}

pub(crate) async fn apply_graph_action(
    via: Via,
    access_token: &str,
    action: &str,
    msg_ids: &[String],
    target: Option<&str>,
) -> Result<(), String> {
    let client = crate::http::mail_api(via)?;
    let dest = match action {
        "archive" | "trash" | "spam" | "notSpam" | "unarchive" | "move" | "restore" => Some(
            match action {
                "move" => target.ok_or("缺少目标文件夹")?,
                "restore" | "notSpam" | "unarchive" => target.unwrap_or("inbox"),
                "archive" => "archive",
                "trash" => "deleteditems",
                "spam" => "junkemail",
                _ => "inbox",
            }
            .to_string(),
        ),
        _ => None,
    };
    let mut in_flight = tokio::task::JoinSet::new();
    let mut iter = msg_ids.iter();
    loop {
        while in_flight.len() < 4 {
            let Some(id) = iter.next() else {
                break;
            };
            let access_token = access_token.to_owned();
            let action = action.to_owned();
            let id = id.clone();
            let dest = dest.clone();
            in_flight.spawn(async move {
                apply_single_graph_action(client, &access_token, &action, &id, dest.as_deref())
                    .await
            });
        }
        let Some(joined) = in_flight.join_next().await else {
            break;
        };
        joined.map_err(|e| e.to_string())??;
    }
    Ok(())
}

async fn apply_single_graph_action(
    client: &Client,
    access_token: &str,
    action: &str,
    id: &str,
    dest: Option<&str>,
) -> Result<(), String> {
    let url = format!("https://graph.microsoft.com/v1.0/me/messages/{id}");
    match action {
        "read" | "unread" => {
            client
                .patch(&url)
                .bearer_auth(access_token)
                .json(&serde_json::json!({ "isRead": action == "read" }))
                .timeout(std::time::Duration::from_secs(90))
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?;
        }
        "star" | "unstar" => {
            let status = if action == "star" {
                "flagged"
            } else {
                "notFlagged"
            };
            client
                .patch(&url)
                .bearer_auth(access_token)
                .json(&serde_json::json!({ "flag": { "flagStatus": status } }))
                .timeout(std::time::Duration::from_secs(90))
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?;
        }
        "archive" | "trash" | "spam" | "notSpam" | "unarchive" | "move" | "restore" => {
            let move_url = format!("{url}/move");
            client
                .post(&move_url)
                .bearer_auth(access_token)
                .json(&serde_json::json!({ "destinationId": dest.unwrap_or("inbox") }))
                .timeout(std::time::Duration::from_secs(90))
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(|e| e.to_string())?;
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn graph_send_payload(req: &ComposeRequest) -> serde_json::Value {
    let recipients = |addresses: &[String]| {
        addresses
            .iter()
            .map(|addr| serde_json::json!({ "emailAddress": { "address": addr.trim() } }))
            .collect::<Vec<_>>()
    };
    let attachments: Vec<_> = req
        .attachments
        .iter()
        .map(|att| {
            serde_json::json!({
                "@odata.type": "#microsoft.graph.fileAttachment",
                "name": att.filename,
                "contentType": att.mime_type,
                "contentBytes": att.data_base64,
            })
        })
        .collect();

    serde_json::json!({
        "message": {
            "subject": req.subject,
            "body": {
                "contentType": "HTML",
                "content": req.html_body,
            },
            "toRecipients": recipients(&req.to),
            "ccRecipients": recipients(&req.cc),
            "bccRecipients": recipients(&req.bcc),
            "attachments": attachments,
        },
        "saveToSentItems": true
    })
}

pub(crate) fn validate_send_attachments(req: &ComposeRequest) -> Result<(), String> {
    for attachment in &req.attachments {
        if super::files::attachment_size(attachment)? >= 3_000_000 {
            return Err(format!("Outlook 的当前发送方式要求每个附件小于 3 MB，请调整附件「{}」。", attachment.filename));
        }
    }
    Ok(())
}

pub(crate) async fn send_graph_message(via: Via, access_token: &str, req: &ComposeRequest) -> SendResponse {
    send_graph_at(
        via,
        "https://graph.microsoft.com/v1.0/me/sendMail",
        access_token,
        req,
    )
    .await
}

pub(crate) async fn send_graph_reply(
    via: Via, token: &str, original: &str, from_name: &str, from_email: &str, req: &ComposeRequest,
) -> SendResponse {
    send_graph_reply_at(via, GRAPH_BASE, token, original, from_name, from_email, req).await
}

pub(crate) async fn send_graph_reply_at(
    via: Via, base: &str, token: &str, original: &str, from_name: &str, from_email: &str, req: &ComposeRequest,
) -> SendResponse {
    let client = match crate::http::one_mail_request(via, None) {
        Ok(client) => client,
        Err(detail) => return SendResponse { outcome: SendOutcome::Failed, message_id: None, detail },
    };
    let draft = prepare_graph_reply(&client, base, token, original, from_name, from_email, req).await;
    let mut draft = match draft {
        Ok(draft) => draft,
        Err(detail) => return SendResponse { outcome: SendOutcome::Failed, message_id: None, detail },
    };
    draft.path_segments_mut().expect("Graph message URL is hierarchical").push("send");
    classify_graph_send(client.post(draft).bearer_auth(token)
        .header("Content-Length", "0").timeout(std::time::Duration::from_secs(90)).send().await)
}

async fn prepare_graph_reply(
    client: &Client, base: &str, token: &str, original: &str, from_name: &str,
    from_email: &str, req: &ComposeRequest,
) -> Result<url::Url, String> {
    #[derive(Deserialize)]
    struct DraftId {
        id: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct DraftRecipients {
        is_draft: bool,
        to_recipients: Vec<GraphRecipient>,
        cc_recipients: Vec<GraphRecipient>,
        bcc_recipients: Vec<GraphRecipient>,
    }
    let message_url = |id: &str| -> Result<url::Url, String> {
        let mut url = url::Url::parse(base).map_err(|e| e.to_string())?;
        url.path_segments_mut().map_err(|_| "Outlook 服务地址无效")?
            .pop_if_empty().extend(["me", "messages", id]);
        Ok(url)
    };
    let mut create = message_url(original)?;
    create.path_segments_mut().map_err(|_| "Outlook 服务地址无效")?.push("createReply");
    let wire = crate::mail::smtp::build_mime(from_name, from_email, req, true)?;
    let draft = client.post(create).bearer_auth(token)
        .header("Prefer", r#"IdType="ImmutableId""#)
        .header("Content-Type", "text/plain")
        .timeout(std::time::Duration::from_secs(90))
        .body(BASE64.encode(wire.formatted()))
        .send().await.and_then(|r| r.error_for_status())
        .map_err(|e| format!("Outlook 回复草稿创建失败: {e}"))?
        .json::<DraftId>().await.map_err(|e| format!("无法读取 Outlook 回复草稿: {e}"))?;
    let draft_url = message_url(&draft.id)?;
    let addresses = client.get(draft_url.clone()).bearer_auth(token)
        .header("Prefer", r#"IdType="ImmutableId""#)
        .query(&[("$select", "isDraft,toRecipients,ccRecipients,bccRecipients")])
        .timeout(std::time::Duration::from_secs(90))
        .send().await.and_then(|r| r.error_for_status())
        .map_err(|e| format!("无法核对 Outlook 回复草稿: {e}"))?
        .json::<DraftRecipients>().await.map_err(|e| format!("无法核对 Outlook 回复收件地址: {e}"))?;
    let matches = |actual: Vec<GraphRecipient>, expected: &[String]| {
        let mut actual = actual.into_iter()
            .map(|r| r.email_address.address.map(|a| a.trim().to_lowercase()))
            .collect::<Option<Vec<_>>>();
        if let Some(addresses) = &mut actual {
            addresses.sort_unstable();
        }
        let mut expected = expected.iter()
            .filter_map(|r| r.parse::<lettre::message::Mailbox>().ok())
            .map(|r| r.email.to_string().to_lowercase()).collect::<Vec<_>>();
        expected.sort_unstable();
        actual.as_ref() == Some(&expected)
    };
    if !addresses.is_draft || !matches(addresses.to_recipients, &req.to)
        || !matches(addresses.cc_recipients, &req.cc) || !matches(addresses.bcc_recipients, &req.bcc)
    {
        return Err("Outlook 回复草稿的地址与已确认地址不同，请在 Outlook 草稿中核对。".into());
    }
    Ok(draft_url)
}

pub(crate) async fn send_graph_at(
    via: Via,
    url: &str,
    access_token: &str,
    req: &ComposeRequest,
) -> SendResponse {
    let payload = graph_send_payload(req);

    let client = match crate::http::one_mail_request(via, None) {
        Ok(client) => client,
        Err(detail) => return SendResponse { outcome: SendOutcome::Failed, message_id: None, detail },
    };
    let resp = client
        .post(url)
        .bearer_auth(access_token)
        .json(&payload)
        .timeout(std::time::Duration::from_secs(90))
        .send()
        .await;

    classify_graph_send(resp)
}

fn classify_graph_send(resp: Result<reqwest::Response, reqwest::Error>) -> SendResponse {
    match resp {
        Ok(r) if r.status().is_success() => SendResponse {
            outcome: SendOutcome::Sent,
            message_id: None,
            detail: "已通过 Microsoft Graph 发送".into(),
        },
        Ok(r) => SendResponse {
            outcome: if r.status().is_server_error() || r.status() == 408 {
                SendOutcome::Uncertain
            } else {
                SendOutcome::Failed
            },
            message_id: None,
            detail: format!("Graph 发送失败: HTTP {}", r.status()),
        },
        Err(e) => SendResponse {
            outcome: SendOutcome::Uncertain,
            message_id: None,
            detail: format!("Graph 发送连接中断，请检查已发送列表: {e}"),
        },
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphAttachmentResp {
    content_bytes: Option<String>,
}

pub(crate) async fn download_graph_attachment(
    via: Via,
    access_token: &str,
    provider_msg_id: &str,
    attachment_id: &str,
) -> Result<Vec<u8>, String> {
    download_graph_attachment_at(via, GRAPH_BASE, access_token, provider_msg_id, attachment_id).await
}

async fn download_graph_attachment_at(
    via: Via,
    base: &str,
    access_token: &str,
    provider_msg_id: &str,
    attachment_id: &str,
) -> Result<Vec<u8>, String> {
    let mut url = url::Url::parse(base).map_err(|e| e.to_string())?;
    url.path_segments_mut()
        .map_err(|_| "Outlook 附件地址无效")?
        .extend(["me", "messages", provider_msg_id, "attachments", attachment_id]);
    let resp = crate::http::mail_api(via)?
        .get(url.as_str())
        .bearer_auth(access_token)
        .timeout(std::time::Duration::from_secs(90))
        .send()
        .await
        .map_err(|e| format!("下载 Outlook 附件失败: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Graph 附件接口返回 HTTP {}", resp.status()));
    }
    let parsed: GraphAttachmentResp = resp.json().await.map_err(|e| e.to_string())?;
    let b64 = parsed
        .content_bytes
        .ok_or_else(|| "Outlook 附件内容为空".to_string())?;
    BASE64
        .decode(&b64)
        .map_err(|e| format!("解码 Outlook 附件失败: {e}"))
}

const STREAM_HEAD_SNIFF_LIMIT: usize = 64 * 1024;

/// Downloads an Outlook Graph attachment by streaming `/$value` directly to a
/// [`crate::mail::files::StreamingNewFile`] without buffering the full file + base64 JSON in RAM.
/// Falls back to JSON `contentBytes` when `/$value` returns HTTP 400 or 404.
pub(crate) async fn download_graph_attachment_streaming(
    via: Via,
    access_token: &str,
    provider_msg_id: &str,
    attachment_id: &str,
    dir: &std::path::Path,
) -> Result<(crate::mail::files::StreamingNewFile, Vec<u8>), String> {
    download_graph_attachment_streaming_at(
        via,
        GRAPH_BASE,
        access_token,
        provider_msg_id,
        attachment_id,
        dir,
    )
    .await
}

pub(crate) async fn download_graph_attachment_streaming_at(
    via: Via,
    base: &str,
    access_token: &str,
    provider_msg_id: &str,
    attachment_id: &str,
    dir: &std::path::Path,
) -> Result<(crate::mail::files::StreamingNewFile, Vec<u8>), String> {
    let mut url = url::Url::parse(base).map_err(|e| e.to_string())?;
    url.path_segments_mut()
        .map_err(|_| "Outlook 附件地址无效")?
        .extend(["me", "messages", provider_msg_id, "attachments", attachment_id, "$value"]);
    let mut resp = crate::http::mail_api(via)?
        .get(url.as_str())
        .bearer_auth(access_token)
        .timeout(std::time::Duration::from_secs(90))
        .send()
        .await
        .map_err(|e| format!("下载 Outlook 附件失败: {e}"))?;

    if matches!(resp.status().as_u16(), 400 | 404) {
        let bytes =
            download_graph_attachment_at(via, base, access_token, provider_msg_id, attachment_id).await?;
        let head = bytes[..bytes.len().min(STREAM_HEAD_SNIFF_LIMIT)].to_vec();
        let dir_buf = dir.to_path_buf();
        let writer = tokio::task::spawn_blocking(move || -> Result<_, String> {
            let mut file =
                crate::mail::files::StreamingNewFile::create(&dir_buf).map_err(|e| e.to_string())?;
            file.write_all(&bytes).map_err(|e| e.to_string())?;
            Ok(file)
        })
        .await
        .map_err(|e| e.to_string())??;
        return Ok((writer, head));
    }

    if !resp.status().is_success() {
        return Err(format!("Graph 附件接口返回 HTTP {}", resp.status()));
    }

    let mut file = crate::mail::files::StreamingNewFile::create(dir).map_err(|e| e.to_string())?;
    let mut head = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("下载 Outlook 附件失败: {e}"))?
    {
        if head.len() < STREAM_HEAD_SNIFF_LIMIT {
            let take = chunk.len().min(STREAM_HEAD_SNIFF_LIMIT - head.len());
            head.extend_from_slice(&chunk[..take]);
        }
        file.write_all(&chunk).map_err(|e| e.to_string())?;
    }
    Ok((file, head))
}

pub(crate) const INLINE_IMAGE_LIMIT: usize = 2 * 1024 * 1024;

pub(crate) fn inline_image_type(value: &str) -> Option<&'static str> {
    ["image/png", "image/jpeg", "image/gif", "image/webp", "image/avif"]
        .into_iter().find(|kind| kind.eq_ignore_ascii_case(value.trim()))
}

pub(crate) async fn inline_image_bytes(
    via: Via,
    access_token: &str,
    message_id: &str,
    attachment_id: &str,
) -> Result<(String, &'static str, Vec<u8>), String> {
    fetch_inline_image_bytes(
        crate::http::mail_api(via)?,
        GRAPH_BASE,
        access_token,
        message_id,
        attachment_id,
    )
    .await
}

#[cfg(test)]
pub(crate) async fn fetch_inline_image(
    client: &Client,
    base: &str,
    access_token: &str,
    message_id: &str,
    attachment_id: &str,
) -> Result<(String, String), String> {
    let (cid, mime, data) =
        fetch_inline_image_bytes(client, base, access_token, message_id, attachment_id).await?;
    Ok((cid, format!("data:{mime};base64,{}", BASE64.encode(data))))
}

async fn fetch_inline_image_bytes(
    client: &Client,
    base: &str,
    access_token: &str,
    message_id: &str,
    attachment_id: &str,
) -> Result<(String, &'static str, Vec<u8>), String> {
    let mut url = url::Url::parse(base).map_err(|e| e.to_string())?;
    url.path_segments_mut().map_err(|_| "Outlook 附件地址无效")?
        .extend(["me", "messages", message_id, "attachments", attachment_id]);
    let mut response = graph_get(client, access_token, url.as_str())
        .timeout(std::time::Duration::from_secs(12)).send().await
        .and_then(|response| response.error_for_status()).map_err(|e| e.to_string())?;
    // Bound the response as it streams, even when the server supplies no Content-Length.
    let max_json = INLINE_IMAGE_LIMIT.div_ceil(3) * 4 + 16 * 1024;
    if response.content_length().is_some_and(|len| len > max_json as u64) {
        return Err("内嵌图片超过预览大小".into());
    }
    let mut json = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if json.len() + chunk.len() > max_json {
            return Err("内嵌图片超过预览大小".into());
        }
        json.extend_from_slice(&chunk);
    }
    let value: serde_json::Value = serde_json::from_slice(&json).map_err(|e| e.to_string())?;
    let mime = value["contentType"].as_str().and_then(inline_image_type)
        .ok_or("内嵌附件不是可预览的图片")?;
    let cid = value["contentId"].as_str().map(str::trim)
        .filter(|id| !id.is_empty() && id.len() <= 998).ok_or("内嵌图片缺少 Content-ID")?;
    let data = BASE64.decode(value["contentBytes"].as_str().ok_or("内嵌图片没有内容")?)
        .map_err(|e| e.to_string())?;
    if data.is_empty() || data.len() > INLINE_IMAGE_LIMIT {
        return Err("内嵌图片大小无效".into());
    }
    Ok((cid.to_owned(), mime, data))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn streaming_download_writes_chunks_cleans_up_errors_and_falls_back_on_404() {
        let dir = std::env::temp_dir().join(format!("waftmail-graph-stream-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut req_buf = [0u8; 2048];
                let n = sock.read(&mut req_buf).await.unwrap();
                let req = String::from_utf8_lossy(&req_buf[..n]);
                if req.contains("/att-stream/$value") {
                    sock.write_all(
                        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
                    )
                    .await
                    .unwrap();
                    sock.write_all(b"a\r\nFrom: a@b\n\r\n").await.unwrap();
                    sock.write_all(b"f\r\nSubject: Hello\n\r\n0\r\n\r\n").await.unwrap();
                } else if req.contains("/att-drop/$value") {
                    // Advertise 100 bytes but close after 5 bytes to trigger read error mid-stream.
                    sock.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nhello",
                    )
                    .await
                    .unwrap();
                } else if req.contains("/att-json/$value") {
                    sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await
                        .unwrap();
                } else if req.contains("/att-json ") {
                    let body = format!(
                        "{{\"contentBytes\":\"{}\"}}",
                        BASE64.encode(b"fallback-bytes")
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                }
            }
        });

        let base = format!("http://{addr}/v1.0");
        // 1. Multi-chunk binary stream writes exact bytes and sniffs head.
        let (writer, head) = download_graph_attachment_streaming_at(Via::General, &base, "tok", "msg", "att-stream", &dir)
            .await
            .unwrap();
        let saved = writer.finalize("fwd.eml").unwrap();
        assert_eq!(std::fs::read(&saved).unwrap(), b"From: a@b\nSubject: Hello\n");
        assert_eq!(head, b"From: a@b\nSubject: Hello\n");

        // 2. Truncated stream removes its partial `.waft-part-*` file automatically.
        let err = download_graph_attachment_streaming_at(Via::General, &base, "tok", "msg", "att-drop", &dir)
            .await
            .err()
            .expect("truncated stream should fail");
        assert!(err.contains("下载 Outlook 附件失败"));
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".waft-part-"))
            .collect();
        assert!(leftovers.is_empty());

        // 3. Wait/accept server for both 404 on /$value and 200 on JSON fallback — note the loop
        // accepts 1 connection per request, so spawn one more accept for /att-json fallback.
        let listener2 = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let fallback_server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut sock, _) = listener2.accept().await.unwrap();
                let mut req_buf = [0u8; 2048];
                let n = sock.read(&mut req_buf).await.unwrap();
                let req = String::from_utf8_lossy(&req_buf[..n]);
                if req.contains("/$value") {
                    sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await
                        .unwrap();
                } else {
                    let body = format!("{{\"contentBytes\":\"{}\"}}", BASE64.encode(b"fallback-bytes"));
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                }
            }
        });
        let base2 = format!("http://{addr2}/v1.0");
        let (writer2, head2) =
            download_graph_attachment_streaming_at(Via::General, &base2, "tok", "msg", "att-json", &dir)
                .await
                .unwrap();
        let saved2 = writer2.finalize("fallback.bin").unwrap();
        assert_eq!(std::fs::read(&saved2).unwrap(), b"fallback-bytes");
        assert_eq!(head2, b"fallback-bytes");

        server.await.unwrap();
        fallback_server.await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
