use crate::credentials::{load_secret, AccountSecret};
use crate::db::{Database, FolderTarget};
use crate::models::{Account, AuthMethod, ProviderKind};
use crate::net_proxy::Via;
use super::{gmail, graph, imap, oauth};

pub(crate) const NAME_TAKEN: &str = "已有同名的文件夹";

pub(crate) fn check_leaf_name(name: &str, delimiter: Option<&str>) -> Result<(), String> {
    if name.is_empty() || name.chars().any(char::is_control) {
        return Err("请输入有效的标签名称".into());
    }
    if delimiter.is_some_and(|separator| name.contains(separator)) {
        return Err("新名称不能包含文件夹分隔符".into());
    }
    Ok(())
}

pub(super) fn replace_leaf(path: &str, name: &str, delimiter: Option<&str>) -> String {
    delimiter.and_then(|sep| path.rsplit_once(sep).map(|(parent, _)| (parent, sep)))
        .map_or_else(|| name.to_owned(), |(parent, sep)| format!("{parent}{sep}{name}"))
}

pub(super) fn resource_url(base: &str, parts: &[&str]) -> Result<url::Url, String> {
    let mut url = url::Url::parse(base).map_err(|e| e.to_string())?;
    url.path_segments_mut().map_err(|_| "邮箱服务地址无效")?.pop_if_empty().extend(parts);
    Ok(url)
}

pub(crate) async fn edit_label(db: &Database, account_id: &str, folder_id: &str, name: Option<&str>) -> Result<(), String> {
    let folder = editable_folder(db, account_id, folder_id)?;
    let name = name.map(str::trim);
    if let Some(name) = name {
        check_leaf_name(name, None)?;
    }
    let account = managed_account(db, &folder.account_id)?;
    let mut secret = load_secret(&account.id)?;
    let via = crate::net_proxy::via(&account.id);
    match (&account.provider, &account.auth_method) {
        (ProviderKind::Gmail | ProviderKind::Outlook, AuthMethod::Oauth) => {
            let token = oauth::ensure_fresh_access_token(db, &account.id, &account.provider, &mut secret).await?;
            let server_name = if account.provider == ProviderKind::Gmail {
                gmail::edit_label(via, &token, &folder.remote_name, name).await?
            } else {
                graph::edit_folder(via, &token, &folder.remote_name, name).await?
            };
            db.update_catalog_label(&account.id, &folder.remote_name, server_name.as_deref())
        }
        _ => {
            let mut session = open_imap(via, &account, &secret).await?;
            let result = imap::edit_folder(
                &mut session, db, &account.id, &folder.remote_name, name, imap::is_gmail_host(&account.server_config),
            ).await;
            if result.is_ok() {
                imap::close(Some(session)).await;
            }
            result
        }
    }
}

fn editable_folder(db: &Database, account_id: &str, id: &str) -> Result<FolderTarget, String> {
    let folder = db.label_target(id)?;
    if folder.account_id != account_id {
        return Err("该标签已不存在，请刷新".into());
    }
    if folder.is_system {
        return Err("系统标签只能隐藏".into());
    }
    Ok(folder)
}

pub(crate) async fn create_label(
    db: &Database, account_id: &str, name: &str, parent_id: Option<&str>,
) -> Result<String, String> {
    let name = name.trim();
    check_leaf_name(name, None)?;
    let parent = parent_id.map(|id| editable_folder(db, account_id, id)).transpose()?;
    let account = managed_account(db, account_id)?;
    let mut secret = load_secret(&account.id)?;
    let via = crate::net_proxy::via(&account.id);
    match (&account.provider, &account.auth_method) {
        (ProviderKind::Gmail | ProviderKind::Outlook, AuthMethod::Oauth) => {
            let token = oauth::ensure_fresh_access_token(db, &account.id, &account.provider, &mut secret).await?;
            let gmail = account.provider == ProviderKind::Gmail;
            let base = if gmail { gmail::GMAIL_BASE } else { graph::GRAPH_BASE };
            create_api_folder(db, account_id, &token, parent.as_ref(), name, gmail, base).await
        }
        _ => {
            let mut session = open_imap(via, &account, &secret).await?;
            let parent = parent.as_ref().map(|p| p.remote_name.as_str());
            let gmail = imap::is_gmail_host(&account.server_config);
            let result = imap::create_folder(&mut session, db, account_id, parent, name, gmail).await;
            if result.is_ok() {
                imap::close(Some(session)).await;
            }
            result
        }
    }
}

/// The account, if its server has folders that can be changed.
fn managed_account(db: &Database, id: &str) -> Result<Account, String> {
    let account = db.get_account(id)?.ok_or("账号不存在")?;
    if account.provider == ProviderKind::Demo || account.server_config.pop3.is_some() {
        return Err("此账号不支持管理服务器标签".into());
    }
    Ok(account)
}

async fn open_imap(via: Via, account: &Account, secret: &AccountSecret) -> Result<imap::ImapSession, String> {
    let (credential, use_oauth) = if let Some(password) = secret.password.as_deref() {
        (password, false)
    } else {
        (secret.access_token.as_deref().ok_or("钥匙串中未找到密码或授权令牌")?, true)
    };
    imap::connect_imap(via, &account.server_config, &account.email, credential, use_oauth).await
}

/// The folder a mail service says it made.
pub(super) async fn created_folder(
    answer: Result<reqwest::Response, reqwest::Error>,
) -> Result<serde_json::Value, String> {
    let answer = answer.map_err(|e| e.to_string())?;
    if answer.status() == 409 {
        return Err(NAME_TAKEN.into());
    }
    answer.error_for_status().map_err(|e| e.to_string())?.json().await.map_err(|e| e.to_string())
}

pub(crate) async fn create_api_folder(
    db: &Database, account: &str, token: &str, parent: Option<&FolderTarget>, name: &str, gmail: bool, base: &str,
) -> Result<String, String> {
    let client = crate::http::mail_api(crate::net_proxy::via(account))?;
    let (url, field, name) = if gmail {
        check_leaf_name(name, Some("/"))?;
        let full_name = if let Some(parent) = parent {
            let url = resource_url(base, &["labels", &parent.remote_name])?;
            let label = gmail::user_label(client, token, &url).await?;
            let prefix = label["name"].as_str().ok_or("Gmail 标签缺少名称")?;
            format!("{prefix}/{name}")
        } else {
            name.to_owned()
        };
        (resource_url(base, &["labels"])?, "name", full_name)
    } else {
        let url = match parent {
            Some(folder) => resource_url(base, &["me", "mailFolders", &folder.remote_name, "childFolders"])?,
            None => resource_url(base, &["me", "mailFolders"])?,
        };
        (url, "displayName", name.to_owned())
    };
    let response = client.post(url).bearer_auth(token).json(&serde_json::json!({(field): name})).send().await;
    let created = created_folder(response).await?;
    let id = created["id"].as_str().filter(|id| !id.is_empty()).ok_or("文件夹缺少编号")?;
    let display = created[field].as_str().unwrap_or(&name);
    if gmail {
        db.add_label(account, display, id, None)
    } else {
        let mut path = parent.map(|p| p.path.clone()).unwrap_or_default();
        path.push(display.to_owned());
        db.add_label(account, display, id, Some(&path))
    }
}

pub(crate) async fn purge_remote(db: &Database, item: &crate::db::TrashItem) -> Result<(), String> {
    let account = db.get_account(&item.account)?.ok_or("账号不存在")?;
    let mut secret = load_secret(&account.id)?;
    let changed = "邮件内容已更新，请刷新后重试";
    match (&account.provider, &account.auth_method) {
        (ProviderKind::Gmail | ProviderKind::Outlook, AuthMethod::Oauth) => {
            let id = item.provider_id.as_deref().filter(|id| !id.is_empty()).ok_or(changed)?;
            let token = oauth::ensure_fresh_access_token(db, &account.id, &account.provider, &mut secret).await?;
            let gmail = account.provider == ProviderKind::Gmail;
            let base = if gmail { gmail::GMAIL_BASE } else { graph::GRAPH_BASE };
            purge_api_message(&account.id, &token, id, gmail, base).await
        }
        _ => {
            let remote = item.folder.as_deref().ok_or(changed)?;
            let uid = item.uid.and_then(|n| u32::try_from(n).ok()).ok_or(changed)?;
            let validity = item.validity.ok_or(changed)?;
            let mut session = open_imap(crate::net_proxy::via(&account.id), &account, &secret).await?;
            imap::purge_uid(&mut session, remote, validity, uid).await?;
            imap::close(Some(session)).await;
            Ok(())
        }
    }
}

pub(crate) async fn purge_api_message(account: &str, token: &str, id: &str, gmail: bool, base: &str) -> Result<(), String> {
    let client = crate::http::mail_api(crate::net_proxy::via(account))?;
    let action = if gmail {
        let url = resource_url(base, &["messages", id])?;
        let message: serde_json::Value = client.get(url.clone()).query(&[("format", "minimal")]).bearer_auth(token)
            .send().await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?
            .json().await.map_err(|e| e.to_string())?;
        if !message["labelIds"].as_array().is_some_and(|labels| labels.iter().any(|label| label == "TRASH")) {
            return Err("邮件内容已更新，请刷新后重试".into());
        }
        client.delete(url)
    } else {
        let url = resource_url(base, &["me", "mailFolders", "deleteditems", "messages", id])?;
        client.get(url).query(&[("$select", "id")]).bearer_auth(token).send().await
            .and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
        let url = resource_url(base, &["me", "messages", id, "permanentDelete"])?;
        client.post(url)
            .header(reqwest::header::CONTENT_LENGTH, "0")
            .body("")
    };
    let response = action.bearer_auth(token).send().await.map_err(|e| e.to_string())?;
    if response.status() == reqwest::StatusCode::FORBIDDEN {
        return Err("此邮箱不支持安全地彻底舍弃，请在网页版邮箱操作。".into());
    }
    response.error_for_status().map_err(|e| e.to_string())?;
    Ok(())
}
