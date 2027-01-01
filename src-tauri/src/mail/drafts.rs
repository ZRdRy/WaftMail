//! Draft writes share the account lock with mailbox pulls. Never send MIME via SMTP.
use super::imap::DraftError;
use super::{gmail, graph, imap, smtp, sync};
use crate::db::{Database, DraftFailure, DraftJob, DraftRemote, OldDraft};
use crate::models::{Account, AuthMethod, ProviderKind};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use mail_parser::{MessageParser, MimeHeaders, PartType};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;

const MISSING_UID: &str = "服务器尚未返回新草稿的编号";
const TOO_SLOW: &str = "草稿同步超时，稍后重试";

impl DraftError {
    /// How the queue counts it, and what it says.
    fn outcome(self) -> (DraftFailure, String) {
        match self {
            Self::Conflict => (DraftFailure::Conflict, "服务器上的草稿已有其他改动".into()),
            Self::Refused(text) => (DraftFailure::Refused, text),
            Self::Unclear(text) | Self::Connection(text) => (DraftFailure::Lost, text),
        }
    }
}

/// What a draft says: who it is for, its subject, its text and its files. A server may add
/// headers, end lines in its own way or encode the text anew, and it is still the same draft.
/// Another word, recipient or file makes it a different one.
fn draft_digest(raw: &[u8]) -> Option<[u8; 32]> {
    let message = MessageParser::default().parse(raw)?;
    let mut hash = Sha256::new();
    let mut add = |part: &[u8]| {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part);
    };
    add(message.message_id()?.as_bytes());
    for from in message.from().into_iter().flat_map(|from| from.iter()) {
        add(from.address().unwrap_or_default().as_bytes());
    }
    for people in [message.to(), message.cc(), message.bcc(), message.reply_to()] {
        let people = people.into_iter().flat_map(|people| people.iter());
        let people: Vec<_> = people
            .map(|one| format!("{} <{}>", one.name().unwrap_or_default(), one.address().unwrap_or_default()))
            .collect();
        add(people.join("\n").as_bytes());
    }
    add(message.subject().unwrap_or_default().as_bytes());
    for answered in [message.in_reply_to(), message.references()] {
        add(answered.as_text_list().unwrap_or_default().join("\n").as_bytes());
    }
    for part in &message.parts {
        let name = part.attachment_name().unwrap_or_default();
        match &part.body {
            PartType::Multipart(_) => continue,
            PartType::Text(text) | PartType::Html(text) => {
                add(name.as_bytes());
                add(text.replace("\r\n", "\n").trim_end().as_bytes());
            }
            PartType::Binary(bytes) | PartType::InlineBinary(bytes) => {
                add(name.as_bytes());
                add(bytes);
            }
            PartType::Message(inner) => {
                add(name.as_bytes());
                add(inner.raw_message());
            }
        }
    }
    Some(hash.finalize().into())
}

fn matches_upload(job: &DraftJob, raw: &[u8]) -> bool {
    job.digest.as_deref().is_some_and(|expected| draft_digest(raw).is_some_and(|digest| digest == expected))
}

/// Brings the drafts of this computer to the server and removes the versions they replace.
/// Fails only when the server cannot be reached at all: a draft that cannot go up waits for
/// its next turn and never keeps new mail away.
pub(super) async fn drain(
    db: &Database,
    account: &Account,
    secret: &crate::credentials::AccountSecret,
    session: &mut Option<imap::ImapSession>,
) -> Result<(), String> {
    if account.provider == ProviderKind::Demo || account.server_config.pop3.is_some() {
        return Ok(());
    }
    let ids = db.draft_upload_ids(&account.id)?;
    if ids.is_empty() && db.draft_cleanup(&account.id)?.is_empty() {
        return Ok(());
    }
    let api = match (&account.provider, &account.auth_method) {
        (ProviderKind::Gmail, AuthMethod::Oauth) => Some(gmail::GMAIL_BASE),
        (ProviderKind::Outlook, AuthMethod::Oauth) => Some(graph::GRAPH_BASE),
        _ => None,
    };
    if api.is_none() && session.is_none() {
        *session = Some(sync::connect_for_sync(db, account, secret).await?);
    }
    let token = match api {
        Some(_) => secret.access_token.as_deref().ok_or("需要重新登录邮箱")?,
        None => "",
    };
    let work = async {
        let mut backend = if let Some(base) = api {
            Backend::Api(Api {
                base,
                client: crate::http::mail_api(crate::net_proxy::via(&account.id))?,
                token,
                gmail: account.provider == ProviderKind::Gmail,
            })
        } else {
            let session = session.as_mut().ok_or("无法连接草稿箱")?;
            let Some(drafts) = imap::drafts_folder(session, db, &account.id).await? else {
                db.keep_drafts_here(&account.id)?;
                return Ok(None);
            };
            Backend::Imap { session, drafts }
        };
        flush(db, account, ids, &mut backend).await
    };
    match tokio::time::timeout(Duration::from_secs(180), work).await.unwrap_or_else(|_| Err(TOO_SLOW.into())) {
        Ok(None) => {}
        Ok(Some(error)) => tracing::warn!("草稿同步未完成: {error}"),
        Err(error) => {
            // A timeout or interrupted literal leaves the IMAP command stream ambiguous.
            session.take();
            tracing::warn!("草稿同步中断: {error}");
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) async fn sync_api_at(
    db: &Database,
    account: &Account,
    base: &str,
    token: &str,
) -> Result<(), String> {
    let mut api = Backend::Api(Api {
        base,
        token,
        client: crate::http::mail_api(crate::net_proxy::via(&account.id))?,
        gmail: account.provider == ProviderKind::Gmail,
    });
    flush(db, account, db.draft_upload_ids(&account.id)?, &mut api).await?.map_or(Ok(()), Err)
}

/// `Err` when the connection is not to be used any more, otherwise the first thing that went
/// wrong with a single draft.
async fn flush(
    db: &Database,
    account: &Account,
    ids: Vec<String>,
    backend: &mut Backend<'_>,
) -> Result<Option<String>, String> {
    let mut first_error = None;
    for id in ids {
        // A recovered attempt may be older than the newest local revision.
        for _ in 0..2 {
            let job = match db.claim_draft(&account.id, &id) {
                Ok(Some(job)) => job,
                Ok(None) => break,
                Err(_) => {
                    db.draft_failure(&account.id, &id, None, DraftFailure::Conflict)?;
                    break;
                }
            };
            let uploaded = tokio::time::timeout(Duration::from_secs(100), backend.upload(db, account, &job))
                .await
                .unwrap_or_else(|_| Err(DraftError::Connection(TOO_SLOW.into())));
            let error = match uploaded {
                Ok(new) => match db.accept_draft(&job, new.as_ref()) {
                    Ok(()) => continue,
                    Err(error) => DraftError::Refused(error),
                },
                Err(error) => error,
            };
            let broken = matches!(error, DraftError::Connection(_));
            let (failure, error) = error.outcome();
            db.draft_failure(&account.id, &id, None, failure)?;
            if broken {
                return Err(error);
            }
            // A conflict is listed for the user instead.
            if failure != DraftFailure::Conflict {
                first_error.get_or_insert(error);
            }
            break;
        }
    }
    for old in db.draft_cleanup(&account.id)? {
        let removed = tokio::time::timeout(Duration::from_secs(60), backend.cleanup(&old))
            .await
            .unwrap_or_else(|_| Err(DraftError::Connection(TOO_SLOW.into())));
        let Err(error) = removed else {
            db.cleaned_draft(&account.id, &old.remote)?;
            continue;
        };
        let broken = matches!(error, DraftError::Connection(_));
        let (failure, error) = error.outcome();
        db.draft_failure(&account.id, "", Some(&old.remote), failure)?;
        if broken {
            return Err(error);
        }
        first_error.get_or_insert(error);
    }
    Ok(first_error)
}

enum Backend<'a> {
    Imap {
        session: &'a mut imap::ImapSession,
        drafts: imap::DraftsFolder,
    },
    Api(Api<'a>),
}

impl Backend<'_> {
    /// Returns where the server keeps this version now, or `None` when there is nothing to
    /// store: the draft is gone here, or a newer edit goes up in its place.
    async fn upload(
        &mut self,
        db: &Database,
        account: &Account,
        job: &DraftJob,
    ) -> Result<Option<DraftRemote>, DraftError> {
        let refused = DraftError::Refused;
        uuid::Uuid::parse_str(&job.token).map_err(|_| refused("草稿版本号无效".into()))?;
        let id = format!("<draft-{}@waftmail.local>", job.token);
        // The digest is written right before the server is asked to store this version.
        if job.retry && (job.digest.is_some() || job.appended) {
            if let Some(found) = self.recover(db, account, job, &id).await? {
                return Ok(Some(found));
            }
            // The server confirmed it, and somebody took it away since.
            if job.appended && job.request.is_some() {
                return Err(refused(MISSING_UID.into()));
            }
            // A server may still be busy with an upload whose answer was lost. What it does not
            // show in the next round and a minute later never arrived.
            if job.failures < 2 {
                return Err(DraftError::Unclear(MISSING_UID.into()));
            }
        }
        let Some(request) = &job.request else { return Ok(None) };
        if request.account_id != account.id {
            return Err(refused("草稿账号已变化".into()));
        }
        let mime = smtp::build_mime_with_identity(
            &account.display_name,
            &account.email,
            request,
            true,
            Some((&id, chrono::Utc::now().timestamp_millis())),
        )
        .map_err(refused)?;
        let raw = mime.formatted();
        let digest = draft_digest(&raw).ok_or_else(|| refused("无法核对草稿内容".into()))?;
        db.begin_draft_write(job, &digest).map_err(refused)?;
        match self {
            Self::Imap { session, drafts } => {
                let stored = imap::store_draft(session, drafts, &id, &raw, || db.confirm_imap_append(job)).await?;
                let uid = stored.ok_or_else(|| refused(MISSING_UID.into()))?;
                Ok(Some(DraftRemote::Imap { folder: drafts.name.clone(), epoch: drafts.epoch, uid }))
            }
            Self::Api(api) => api.create(raw).await.map(Some),
        }
    }

    /// Looks for an upload whose answer was lost. Message-ID survives edits in some web
    /// clients, so only the same content establishes that a message is this version.
    async fn recover(
        &mut self,
        db: &Database,
        account: &Account,
        job: &DraftJob,
        id: &str,
    ) -> Result<Option<DraftRemote>, DraftError> {
        let mut ours = Vec::new();
        let found = match self {
            Self::Imap { session, drafts } => {
                let found = imap::draft_uids(session, id).await?;
                for uid in &found {
                    if matches_upload(job, &imap::draft_bytes(session, *uid).await?) {
                        ours.push(DraftRemote::Imap { folder: drafts.name.clone(), epoch: drafts.epoch, uid: *uid });
                    }
                }
                found.len()
            }
            Self::Api(api) => {
                let found = api.find(id).await?;
                for remote in &found {
                    if api.verify(job, remote).await? {
                        ours.push(remote.clone());
                    }
                }
                found.len()
            }
        };
        let Some(newest) = ours.pop() else {
            return if found == 0 { Ok(None) } else { Err(DraftError::Conflict) };
        };
        for copy in &ours {
            db.discard_draft_copy(&account.id, copy).map_err(DraftError::Refused)?;
        }
        Ok(Some(newest))
    }

    async fn cleanup(&mut self, old: &OldDraft) -> Result<(), DraftError> {
        match (self, &old.remote) {
            (Self::Imap { session, drafts }, DraftRemote::Imap { folder, epoch, uid }) => {
                // A changed epoch invalidates the old UID, including when a
                // replacement folder happens to reuse the same number.
                if *folder == drafts.name && *epoch == drafts.epoch && *uid > 0 {
                    imap::remove_draft(session, drafts, *uid, old.original).await?;
                }
                Ok(())
            }
            (Self::Api(api), remote) => api.remove(remote, old.original).await,
            _ => Err(DraftError::Refused("草稿同步方式已改变".into())),
        }
    }
}

struct Api<'a> {
    client: &'a reqwest::Client,
    base: &'a str,
    token: &'a str,
    gmail: bool,
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, DraftError> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| DraftError::Unclear("服务器未返回草稿版本信息".into()))
}

/// A sign-in that ran out, a busy server and a broken connection say nothing about the draft.
impl From<reqwest::Error> for DraftError {
    fn from(error: reqwest::Error) -> Self {
        let refused = error.status().is_some_and(|status| {
            status.is_client_error() && !matches!(status.as_u16(), 401 | 403 | 408 | 429)
        });
        let text = error.without_url().to_string();
        if refused { Self::Refused(text) } else { Self::Unclear(text) }
    }
}

impl Api<'_> {
    fn authorize(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let request = request
            .bearer_auth(self.token)
            .timeout(Duration::from_secs(90));
        if self.gmail {
            request
        } else {
            request.header("Prefer", r#"IdType="ImmutableId""#)
        }
    }
    async fn json(&self, request: reqwest::RequestBuilder) -> Result<Value, DraftError> {
        Ok(self.authorize(request).send().await?.error_for_status()?.json().await?)
    }
    fn graph_version(message: &Value) -> Result<DraftRemote, DraftError> {
        if message["isDraft"] != true {
            return Err(DraftError::Unclear("服务器未确认 Outlook 草稿".into()));
        }
        Ok(DraftRemote::Graph {
            id: field(message, "id")?.into(),
            etag: field(message, "@odata.etag")?.into(),
        })
    }
    async fn create(&self, raw: Vec<u8>) -> Result<DraftRemote, DraftError> {
        if self.gmail {
            let draft = self
                .json(
                    self.client
                        .post(format!("{}/drafts", self.base))
                        .json(&json!({"message":{"raw":URL_SAFE_NO_PAD.encode(raw)}})),
                )
                .await?;
            Ok(DraftRemote::Gmail {
                id: field(&draft["message"], "id")?.into(),
            })
        } else {
            let draft = self
                .json(
                    self.client
                        .post(format!("{}/me/messages", self.base))
                        .header("Content-Type", "text/plain")
                        .body(STANDARD.encode(raw)),
                )
                .await?;
            Self::graph_version(&draft)
        }
    }
    /// The drafts with this Message-ID.
    async fn find(&self, id: &str) -> Result<Vec<DraftRemote>, DraftError> {
        let (url, key) = if self.gmail {
            (format!("{}/drafts", self.base), "drafts")
        } else {
            (
                format!("{}/me/mailFolders/drafts/messages", self.base),
                "value",
            )
        };
        let get = self.client.get(url);
        let query = if self.gmail {
            get.query(&[("q", format!("rfc822msgid:{id}"))])
        } else {
            get.query(&[
                ("$filter", format!("internetMessageId eq '{id}'")),
                ("$select", "id,isDraft,changeKey".into()),
            ])
        };
        let result = self.json(query).await?;
        if result["nextPageToken"].is_string() || result["@odata.nextLink"].is_string() {
            return Err(DraftError::Refused("服务器存在多份相同版本的草稿".into()));
        }
        let items = result[key].as_array().map(Vec::as_slice).unwrap_or_default();
        items
            .iter()
            .map(|item| match self.gmail {
                true => Ok(DraftRemote::Gmail { id: field(&item["message"], "id")?.into() }),
                false => Self::graph_version(item),
            })
            .collect()
    }

    async fn verify(&self, job: &DraftJob, remote: &DraftRemote) -> Result<bool, DraftError> {
        if job.digest.is_none() {
            return Ok(false);
        }
        match remote {
            DraftRemote::Gmail { id } => {
                let url = self.message_url(id)?;
                let data = self
                    .json(self.client.get(url).query(&[("format", "raw")]))
                    .await?;
                Ok(data["id"] == id.as_str()
                    && data["raw"]
                        .as_str()
                        .and_then(|s| URL_SAFE_NO_PAD.decode(s).ok())
                        .is_some_and(|raw| matches_upload(job, &raw)))
            }
            DraftRemote::Graph { id, etag } => {
                let mut url = self.message_url(id)?;
                url.path_segments_mut()
                    .map_err(|_| DraftError::Refused("无效的草稿路径".into()))?
                    .push("$value");
                let response = self
                    .authorize(self.client.get(url).header("If-Match", etag))
                    .send()
                    .await?;
                if matches!(response.status().as_u16(), 404 | 412) {
                    return Ok(false);
                }
                let bytes = response.error_for_status()?.bytes().await?;
                Ok(matches_upload(job, &bytes) && self.is_current(id, remote).await?)
            }
            _ => Ok(false),
        }
    }

    /// Whether nobody changed the Outlook draft since it got this ETag.
    async fn is_current(&self, id: &str, remote: &DraftRemote) -> Result<bool, DraftError> {
        let url = self.message_url(id)?;
        let current = self.json(self.client.get(url).query(&[("$select", "id,isDraft,changeKey")])).await?;
        Ok(Self::graph_version(&current)? == *remote)
    }

    fn message_url(&self, id: &str) -> Result<url::Url, DraftError> {
        let path = if self.gmail {
            "messages"
        } else {
            "me/mailFolders/drafts/messages"
        };
        let mut url = url::Url::parse(&format!("{}/{path}", self.base))
            .map_err(|e| DraftError::Refused(e.to_string()))?;
        url.path_segments_mut()
            .map_err(|_| DraftError::Refused("无效的草稿路径".into()))?
            .push(id);
        Ok(url)
    }

    async fn remove(&self, remote: &DraftRemote, original: bool) -> Result<(), DraftError> {
        let bad_path = || DraftError::Refused("无效的草稿路径".into());
        let delete = match remote {
            DraftRemote::Gmail { id } if self.gmail => {
                // A web save reuses the draft envelope but replaces its message.
                // Target only the immutable old message, even if a save races us.
                let mut url = self.message_url(id)?;
                url.path_segments_mut().map_err(|_| bad_path())?.push("trash");
                self.client.post(url).header("Content-Length", 0)
            }
            DraftRemote::Graph { etag, .. } if !self.gmail && etag.is_empty() => return Ok(()),
            DraftRemote::Graph { id, .. } if !self.gmail && original => {
                // Outlook erases what is deleted. Moving does not look at the ETag.
                match self.is_current(id, remote).await {
                    Ok(true) => {}
                    Ok(false) | Err(DraftError::Refused(_)) => return Ok(()),
                    Err(error) => return Err(error),
                }
                let mut url = self.message_url(id)?;
                url.path_segments_mut().map_err(|_| bad_path())?.push("move");
                self.client.post(url).json(&json!({"destinationId": "deleteditems"}))
            }
            DraftRemote::Graph { id, etag } if !self.gmail => {
                self.client.delete(self.message_url(id)?).header("If-Match", etag)
            }
            _ => return Err(DraftError::Refused("草稿同步方式已改变".into())),
        };
        let result = self.authorize(delete).send().await?;
        if !matches!(result.status().as_u16(), 404 | 410 | 412) {
            result.error_for_status()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::draft_digest;

    #[test]
    fn draft_sync_metadata_is_ignored_but_substantive_edits_are_distinct() {
        let raw = concat!(
            "Message-ID: <draft-example@waftmail.local>\r\nFrom: me@example.test\r\n",
            "To: to@example.test\r\nCc: cc@example.test\r\nBcc: bcc@example.test\r\n",
            "In-Reply-To: <original@example.test>\r\nSubject: report\r\n",
            "Content-Type: multipart/mixed; boundary=fixture\r\n\r\n",
            "--fixture\r\nContent-Type: text/plain\r\n\r\nbody\r\n",
            "--fixture\r\nContent-Disposition: attachment; filename=notes.txt\r\n\r\nhello\r\n--fixture--\r\n"
        );
        let digest = draft_digest(raw.as_bytes()).unwrap();
        let stamped = format!(
            "Received: by imap.example.test\r\nContent-Length: 120\r\nX-Server-ID: 2\r\n{raw}"
        );
        assert_eq!(draft_digest(stamped.as_bytes()), Some(digest));
        for field in [
            "draft-example",
            "me@",
            "to@",
            "cc@",
            "bcc@",
            "original@",
            "report",
            "body",
            "notes.txt",
            "hello",
        ] {
            let edited = stamped.replace(field, "different");
            assert_ne!(draft_digest(edited.as_bytes()), Some(digest), "{field}");
        }
    }
}
