//! Draft writes share the account lock with mailbox pulls. Never send MIME via SMTP.
use super::{gmail, graph, imap, smtp, sync};
use crate::db::{Database, DraftJob, DraftRemote};
use crate::models::{Account, AuthMethod, ProviderKind};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Duration;

const MISSING_UID: &str = "服务器尚未返回新草稿的编号";

// Only a transport failure makes the rest of this IMAP connection unsafe.
enum UploadError {
    Conflict,
    Item(String),
    Connection(String),
}

impl From<String> for UploadError {
    fn from(error: String) -> Self {
        Self::Item(error)
    }
}

// Mail stores may prepend Received/X-* fields or reorder the outer headers.
// Keep every occurrence of the author, recipient, reply and MIME fields, and
// the complete MIME body (including all attachment bytes) in the comparison.
fn draft_digest(raw: &[u8]) -> Option<[u8; 32]> {
    let message = mail_parser::MessageParser::default().parse_headers(raw)?;
    let body_start = raw.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let mut headers = Vec::new();
    for header in message.headers() {
        let name = header.name.as_str().to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "message-id"
                | "from"
                | "sender"
                | "to"
                | "cc"
                | "bcc"
                | "subject"
                | "reply-to"
                | "in-reply-to"
                | "references"
                | "mime-version"
        ) || (name.starts_with("content-") && name != "content-length")
            || name.starts_with("resent-")
        {
            let value = raw.get(header.offset_start as usize..header.offset_end as usize)?;
            headers.push((name, value.trim_ascii()));
        }
    }
    if !headers.iter().any(|(name, _)| name == "message-id") {
        return None;
    }
    headers.sort_by(|a, b| a.0.cmp(&b.0));
    let mut hash = Sha256::new();
    hash.update(b"WaftMail draft MIME v1");
    for (name, value) in headers {
        hash.update(name.as_bytes());
        hash.update(b":");
        hash.update((value.len() as u64).to_be_bytes());
        hash.update(value);
    }
    hash.update(b"\0");
    hash.update(&raw[body_start..]);
    Some(hash.finalize().into())
}

fn matches_upload(job: &DraftJob, raw: &[u8]) -> bool {
    let Some(expected) = job.digest.as_deref() else {
        return false;
    };
    // Older attempts used the digest of the complete, unmodified message.
    draft_digest(raw).is_some_and(|digest| digest == expected)
        || expected == &Sha256::digest(raw)[..]
}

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
    let mut backend = if let Some(base) = api {
        Backend::Api(Api {
            base,
            client: crate::http::mail_api(crate::net_proxy::via(&account.id))?,
            token: secret.access_token.as_deref().ok_or("需要重新登录邮箱")?,
            gmail: account.provider == ProviderKind::Gmail,
        })
    } else {
        if session.is_none() {
            *session = Some(sync::connect_for_sync(db, account, secret).await?);
        }
        let session = session.as_mut().ok_or("无法连接草稿箱")?;
        let (folder, epoch) = imap::draft_folder(session, db, &account.id).await?;
        Backend::Imap {
            session,
            folder,
            epoch,
        }
    };
    flush(db, account, ids, &mut backend).await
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
    flush(db, account, db.draft_upload_ids(&account.id)?, &mut api).await
}

async fn flush(
    db: &Database,
    account: &Account,
    ids: Vec<String>,
    backend: &mut Backend<'_>,
) -> Result<(), String> {
    let mut first_error = None;
    for id in ids {
        // A recovered attempt may be older than the newest local revision.
        for _ in 0..2 {
            let job = match db.claim_draft(&account.id, &id) {
                Ok(Some(job)) => job,
                Ok(None) => break,
                Err(_) => {
                    db.draft_failure(&account.id, &id, None, true)?;
                    break;
                }
            };
            let result = if job.request.is_none() && !job.retry {
                Ok(None)
            } else {
                tokio::time::timeout(Duration::from_secs(100), backend.upload(db, account, &job))
                    .await
                    .unwrap_or_else(|_| {
                        Err(UploadError::Connection("草稿同步超时，稍后重试".into()))
                    })
            };
            match result {
                Ok(new) => {
                    if let Err(error) = db.accept_draft(&job, new.as_ref()) {
                        db.draft_failure(&account.id, &id, None, false)?;
                        first_error.get_or_insert(error);
                        break;
                    }
                }
                Err(UploadError::Conflict) => {
                    db.draft_failure(&account.id, &id, None, true)?;
                    break;
                }
                Err(UploadError::Connection(error)) => {
                    db.draft_failure(&account.id, &id, None, false)?;
                    return Err(error);
                }
                Err(UploadError::Item(error)) => {
                    db.draft_failure(&account.id, &id, None, false)?;
                    first_error.get_or_insert(error);
                    break;
                }
            }
        }
    }
    for remote in db.draft_cleanup(&account.id)? {
        let result = tokio::time::timeout(Duration::from_secs(60), backend.cleanup(&remote))
            .await
            .unwrap_or_else(|_| Err("草稿同步超时，稍后重试".into()));
        match result {
            Ok(()) => db.cleaned_draft(&account.id, &remote)?,
            Err(error) => {
                db.draft_failure(&account.id, "", Some(&remote), false)?;
                if matches!(backend, Backend::Imap { .. }) {
                    return Err(error);
                }
                first_error.get_or_insert(error);
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

enum Backend<'a> {
    Imap {
        session: &'a mut imap::ImapSession,
        folder: String,
        epoch: i64,
    },
    Api(Api<'a>),
}

impl Backend<'_> {
    async fn upload(
        &mut self,
        db: &Database,
        account: &Account,
        job: &DraftJob,
    ) -> Result<Option<DraftRemote>, UploadError> {
        uuid::Uuid::parse_str(&job.token).map_err(|_| "草稿版本号无效".to_owned())?;
        let id = format!("<draft-{}@waftmail.local>", job.token);
        let prepare = || -> Result<(Vec<u8>, [u8; 32]), String> {
            let request = job.request.as_ref().ok_or("草稿已取消")?;
            if request.account_id != account.id {
                return Err("草稿账号已变化".into());
            }
            let mime = smtp::build_mime_with_identity(
                &account.display_name,
                &account.email,
                request,
                true,
                Some((&id, chrono::Utc::now().timestamp_millis())),
            )?;
            let raw = mime.formatted();
            let digest = draft_digest(&raw).ok_or("无法核对草稿内容")?;
            db.begin_draft_write(job, &digest)?;
            Ok((raw, digest))
        };
        match self {
            Self::Imap {
                session,
                folder,
                epoch,
            } => {
                let digest = if job.retry && (job.digest.is_some() || job.appended) {
                    None
                } else if job.retry {
                    // A pre-upgrade attempt has no stored bytes to compare.
                    return Err(UploadError::Conflict);
                } else if job.request.is_some() {
                    let (bytes, digest) = prepare()?;
                    session
                        .append(folder.as_str(), Some(r"(\Seen \Draft)"), None, bytes)
                        .await
                        .map_err(|error| match error {
                            async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_) => {
                                UploadError::Item(error.to_string())
                            }
                            _ => UploadError::Connection(error.to_string()),
                        })?;
                    db.confirm_imap_append(job)?;
                    Some(digest)
                } else {
                    return Ok(None);
                };
                for delay in [0, 200, 800] {
                    if delay > 0 {
                        if digest.is_none() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(delay)).await;
                    }
                    if let Some(uid) = imap::draft_uid(session, &id)
                        .await
                        .map_err(UploadError::Connection)?
                    {
                        let stored = imap::draft_bytes(session, uid)
                            .await
                            .map_err(UploadError::Connection)?;
                        let verified = match digest {
                            Some(expected) => draft_digest(&stored) == Some(expected),
                            None => matches_upload(job, &stored),
                        };
                        if !verified {
                            return Err(UploadError::Conflict);
                        }
                        return Ok(Some(DraftRemote::Imap {
                            folder: folder.clone(),
                            epoch: *epoch,
                            uid,
                        }));
                    }
                }
                Err(MISSING_UID.to_owned().into())
            }
            Self::Api(api) => {
                if job.retry {
                    if let Some(found) = api.find(&id).await? {
                        if !api.verify(job, &found).await? {
                            return Err(UploadError::Conflict);
                        }
                        return Ok(Some(found));
                    }
                    if job.digest.is_some() {
                        return Err(MISSING_UID.to_owned().into());
                    }
                    return Err(UploadError::Conflict);
                }
                let (raw, _) = prepare()?;
                Ok(Some(api.create(raw).await?))
            }
        }
    }
    async fn cleanup(&mut self, remote: &DraftRemote) -> Result<(), String> {
        match (self, remote) {
            (
                Self::Imap {
                    session,
                    folder,
                    epoch,
                },
                DraftRemote::Imap {
                    folder: old,
                    epoch: old_epoch,
                    uid,
                },
            ) => {
                // A changed epoch invalidates the old UID, including when a
                // replacement folder happens to reuse the same number.
                if folder == old && epoch == old_epoch && *uid > 0 {
                    imap::remove_draft_uid(session, *uid).await?;
                }
                Ok(())
            }
            (Self::Api(api), _) => api.remove(remote).await,
            _ => Err("草稿同步方式已改变".into()),
        }
    }
}

struct Api<'a> {
    client: &'a reqwest::Client,
    base: &'a str,
    token: &'a str,
    gmail: bool,
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "服务器未返回草稿版本信息".to_string())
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
    async fn json(&self, request: reqwest::RequestBuilder) -> Result<Value, String> {
        self.authorize(request)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.without_url().to_string())?
            .json()
            .await
            .map_err(|e| e.without_url().to_string())
    }
    fn graph_version(message: &Value) -> Result<DraftRemote, String> {
        if message["isDraft"] != true {
            return Err("服务器未确认 Outlook 草稿".into());
        }
        Ok(DraftRemote::Graph {
            id: field(message, "id")?.into(),
            etag: field(message, "@odata.etag")?.into(),
        })
    }
    async fn create(&self, raw: Vec<u8>) -> Result<DraftRemote, String> {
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
    async fn find(&self, id: &str) -> Result<Option<DraftRemote>, String> {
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
            return Err("服务器存在多份相同版本的草稿".into());
        }
        let items = result[key]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        match items {
            [] => Ok(None),
            [item] if self.gmail => Ok(Some(DraftRemote::Gmail {
                id: field(&item["message"], "id")?.into(),
            })),
            [item] => Self::graph_version(item).map(Some),
            _ => Err("服务器存在多份相同版本的草稿".into()),
        }
    }

    // Message-ID survives edits in some web clients. Only the MIME bytes of
    // this exact attempt may establish ownership of a recovered version.
    async fn verify(&self, job: &DraftJob, remote: &DraftRemote) -> Result<bool, String> {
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
                    .map_err(|_| "无效的草稿路径")?
                    .push("$value");
                let response = self
                    .authorize(self.client.get(url).header("If-Match", etag))
                    .send()
                    .await
                    .map_err(|e| e.without_url().to_string())?;
                if matches!(response.status().as_u16(), 404 | 412) {
                    return Ok(false);
                }
                let bytes = response
                    .error_for_status()
                    .map_err(|e| e.without_url().to_string())?
                    .bytes()
                    .await
                    .map_err(|e| e.without_url().to_string())?;
                if !matches_upload(job, &bytes) {
                    return Ok(false);
                }
                let current = self
                    .json(
                        self.client
                            .get(self.message_url(id)?)
                            .query(&[("$select", "id,isDraft,changeKey")]),
                    )
                    .await?;
                Ok(Self::graph_version(&current).as_ref() == Ok(remote))
            }
            _ => Ok(false),
        }
    }

    fn message_url(&self, id: &str) -> Result<url::Url, String> {
        let path = if self.gmail {
            "messages"
        } else {
            "me/mailFolders/drafts/messages"
        };
        let mut url =
            url::Url::parse(&format!("{}/{path}", self.base)).map_err(|e| e.to_string())?;
        url.path_segments_mut()
            .map_err(|_| "无效的草稿路径")?
            .push(id);
        Ok(url)
    }

    async fn remove(&self, remote: &DraftRemote) -> Result<(), String> {
        let delete = match remote {
            DraftRemote::Gmail { id } if self.gmail => {
                // A web save reuses the draft envelope but replaces its message.
                // Target only the immutable old message, even if a save races us.
                let mut url = self.message_url(id)?;
                url.path_segments_mut()
                    .map_err(|_| "无效的草稿路径")?
                    .push("trash");
                self.client.post(url).header("Content-Length", 0)
            }
            DraftRemote::Graph { id, etag } if !self.gmail => {
                if etag.is_empty() {
                    return Ok(());
                }
                self.client
                    .delete(self.message_url(id)?)
                    .header("If-Match", etag)
            }
            _ => return Err("草稿同步方式已改变".into()),
        };
        let result = self
            .authorize(delete)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if matches!(result.status().as_u16(), 404 | 410 | 412) {
            return Ok(());
        }
        result
            .error_for_status()
            .map(|_| ())
            .map_err(|e| e.without_url().to_string())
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
