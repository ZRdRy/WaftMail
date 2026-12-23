use crate::credentials::{save_secret, AccountSecret};
use crate::db::Database;
use crate::models::{Account, AuthMethod, ProviderKind, ServerConfig};
use crate::net_proxy::Via;
use crate::providers::presets::capabilities_for;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::Utc;
use reqwest::StatusCode;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

#[derive(Deserialize)]
struct OAuthTokenResp {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<i64>,
}

#[derive(Deserialize)]
struct OAuthErrorResp {
    error: String,
}

#[derive(Deserialize)]
struct GoogleUserInfo {
    email: String,
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphMe {
    mail: Option<String>,
    user_principal_name: Option<String>,
    display_name: Option<String>,
    proxy_addresses: Option<Vec<String>>,
}

impl GraphMe {
    fn mailbox(&self, saved: Option<&str>) -> Result<(String, String, Option<String>), String> {
        // Graph marks the mailbox's primary SMTP address with uppercase SMTP:.
        // Lowercase smtp: entries are aliases, and a sign-in name may be external.
        let usable = |s: &&str| s.len() <= 320 && s.parse::<lettre::Address>().is_ok();
        let mut primary = self.proxy_addresses.iter().flatten()
            .filter_map(|s| s.strip_prefix("SMTP:"))
            .map(str::trim)
            .filter(usable);
        let smtp = primary.next();
        if let Some(first) = smtp {
            if primary.any(|other| !other.eq_ignore_ascii_case(first)) {
                return Err("Microsoft 账号未返回可用的邮箱地址".into());
            }
        }
        let legacy = [self.mail.as_deref(), self.user_principal_name.as_deref()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(usable);
        // Pre-existing accounts use the old address as part of their WebDAV
        // identity. Only preserve the exact previous /me result, never an
        // arbitrary alias. The caller also checks the saved address before saving.
        let email = legacy
            .filter(|old| saved.is_some_and(|s| s.eq_ignore_ascii_case(old)))
            .or(smtp)
            .or(legacy)
            .ok_or("Microsoft 账号未返回可用的邮箱地址")?;
        let name = self.display_name.as_deref().map(str::trim)
            .filter(|s| !s.is_empty() && s.parse::<lettre::Address>().is_err())
            .unwrap_or(email);
        Ok((email.to_owned(), name.to_owned(), smtp.map(str::to_owned)))
    }
}

pub(crate) fn configured_client_id(provider: &ProviderKind) -> Option<&'static str> {
    let configured = match provider {
        ProviderKind::Gmail => option_env!("WAFT_GMAIL_CLIENT_ID"),
        ProviderKind::Outlook => option_env!("WAFT_OUTLOOK_CLIENT_ID"),
        _ => None,
    };
    configured.map(str::trim).filter(|id| !id.is_empty())
}

fn login_client_id<'a>(saved: Option<&'a str>, configured: Option<&'a str>) -> Option<&'a str> {
    [saved, configured]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|id| !id.is_empty())
}

pub(crate) async fn start_pkce_oauth_login(
    app: &AppHandle,
    db: &Database,
    provider: ProviderKind,
    color: Option<String>,
    reauthorize_id: Option<String>,
    network: &str,
) -> Result<Account, String> {
    if provider == ProviderKind::Gmail && reauthorize_id.is_none() && !crate::providers::new_gmail_oauth_enabled() {
        return Err("当前版本未启用 Google 登录。".into());
    }
    let existing = if let Some(id) = reauthorize_id {
        let account = db.get_account(&id)?.ok_or("找不到要重新授权的邮箱")?;
        if account.provider != provider || account.auth_method != AuthMethod::Oauth {
            return Err("这个邮箱不使用该授权方式".into());
        }
        Some(account)
    } else {
        None
    };
    let saved_client_id = existing
        .as_ref()
        .and_then(|account| account.server_config.oauth_client_id.as_deref());
    let configured_client = configured_client_id(&provider);
    let client_id = login_client_id(saved_client_id, configured_client)
        .ok_or(match provider {
            ProviderKind::Gmail => "当前版本未启用 Google 登录。",
            ProviderKind::Outlook => "当前版本未启用 Microsoft 登录。",
            _ => "当前仅 Gmail 与 Outlook 支持 OAuth2 PKCE 授权",
        })?
        .to_owned();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("无法启动本地 OAuth 回调端口: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    // Entra desktop registrations can match a dynamic port on localhost.
    // Keep the original loopback URI for existing bring-your-own registrations.
    let redirect_host = if provider == ProviderKind::Outlook
        && configured_client == Some(client_id.as_str())
    {
        "localhost"
    } else {
        "127.0.0.1"
    };
    let redirect_uri = format!("http://{redirect_host}:{port}/oauth/callback");

    let verifier = format!("{}{}", Uuid::new_v4(), Uuid::new_v4()).replace('-', "");
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(hasher.finalize());
    let state = Uuid::new_v4().to_string();

    let (mut auth_url, token_url) = match provider {
        ProviderKind::Gmail => {
            let scope = url::form_urlencoded::byte_serialize(
                b"openid email profile https://www.googleapis.com/auth/gmail.modify https://www.googleapis.com/auth/gmail.send",
            )
            .collect::<String>();
            let url = format!(
                "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&access_type=offline&prompt=select_account%20consent&state={}",
                urlencoding(&client_id),
                urlencoding(&redirect_uri),
                scope,
                challenge,
                state
            );
            (url, "https://oauth2.googleapis.com/token")
        }
        ProviderKind::Outlook => {
            let scope = url::form_urlencoded::byte_serialize(
                b"openid profile offline_access User.Read Mail.ReadWrite Mail.Send",
            )
            .collect::<String>();
            let url = format!(
                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&prompt=select_account&state={}",
                urlencoding(&client_id),
                urlencoding(&redirect_uri),
                scope,
                challenge,
                state
            );
            (url, "https://login.microsoftonline.com/common/oauth2/v2.0/token")
        }
        _ => return Err("当前仅 Gmail 与 Outlook 支持 OAuth2 PKCE 授权".into()),
    };
    if let Some(account) = &existing {
        auth_url.push_str("&login_hint=");
        auth_url.push_str(&urlencoding(&account.email));
    }

    app.opener()
        .open_url(&auth_url, None::<&str>)
        .map_err(|e| format!("无法拉起系统浏览器进行授权: {e}"))?;

    // Wait up to 120s for browser callback
    let (mut socket, _) = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        listener.accept(),
    )
    .await
    .map_err(|_| "OAuth 授权超时（120 秒）".to_string())?
    .map_err(|e| e.to_string())?;

    let mut buf = [0u8; 4096];
    let n = tokio::time::timeout(std::time::Duration::from_secs(10), socket.read(&mut buf))
        .await
        .map_err(|_| "读取 OAuth 回调超时")?
        .map_err(|_| "无法读取 OAuth 回调")?;
    let req_text = String::from_utf8_lossy(&buf[..n]);
    let first_line = req_text.lines().next().unwrap_or("");
    let mut request = first_line.split_whitespace();
    if request.next() != Some("GET") {
        return Err("无效的 OAuth 回调请求".into());
    }
    let path_part = request.next().unwrap_or("");

    let parsed_url = url::Url::parse(&format!("http://127.0.0.1{path_part}"))
        .map_err(|_| "无效的 OAuth 回调请求".to_string())?;
    if parsed_url.path() != "/oauth/callback" {
        return Err("无效的 OAuth 回调路径".into());
    }

    let mut code: Option<String> = None;
    let mut returned_state: Option<String> = None;
    let mut error_msg: Option<String> = None;

    for (k, v) in parsed_url.query_pairs() {
        match k.as_ref() {
            "code" => code = Some(v.into_owned()),
            "state" => returned_state = Some(v.into_owned()),
            "error" => error_msg = Some(v.into_owned()),
            _ => {}
        }
    }

    let html_resp = if code.is_some() && returned_state.as_deref() == Some(&state) {
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><body style='font-family:-apple-system,sans-serif;text-align:center;padding:60px'><h2>已收到授权回调</h2><p>请返回 Waft 查看邮箱连接结果。</p></body></html>"
    } else {
        "HTTP/1.1 400 Bad Request\r\nConnection: close\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><body style='font-family:-apple-system,sans-serif;text-align:center;padding:60px'><h2>授权未完成</h2><p>请返回 Waft 重试。</p></body></html>"
    };
    let _ = socket.write_all(html_resp.as_bytes()).await;
    drop(socket);

    if returned_state.as_deref() != Some(&state) {
        return Err("OAuth state 校验失败".into());
    }
    if error_msg.is_some() {
        return Err("授权未完成。请检查同意授权或组织的访问权限。".into());
    }
    let auth_code = code.ok_or_else(|| "未收到授权码".to_string())?;

    let via = existing.as_ref().map_or(Via::named(network), |account| crate::net_proxy::via(&account.id));
    let client = crate::http::one_mail_request(via, Some(std::time::Duration::from_secs(30)))?;
    let token_resp = client
        .post(token_url)
        .form(&[
            ("client_id", client_id.as_str()),
            ("code", auth_code.as_str()),
            ("code_verifier", verifier.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await
        .map_err(|e| format!("换取 OAuth Token 失败: {e}"))?;

    if !token_resp.status().is_success() {
        return Err(format!("Token 端点返回错误: {}", token_resp.status()));
    }
    let tok: OAuthTokenResp = token_resp.json().await.map_err(|e| e.to_string())?;
    let refresh_token = tok.refresh_token.filter(|token| !token.is_empty())
        .ok_or("邮箱服务未授予离线访问权限。请重新授权并允许 Waft 持续同步邮件。")?;
    let now = Utc::now().timestamp_millis();
    let expires_at = tok.expires_in.map(|sec| now + sec * 1000);

    let (email, display_name, outlook_primary) = match provider {
        ProviderKind::Gmail => {
            client.get("https://gmail.googleapis.com/gmail/v1/users/me/profile")
                .bearer_auth(&tok.access_token)
                .send().await
                .and_then(|response| response.error_for_status())
                .map_err(|e| format!("无法访问这个 Gmail 邮箱: {e}"))?;
            let info: GoogleUserInfo = client
                .get("https://www.googleapis.com/oauth2/v2/userinfo")
                .bearer_auth(&tok.access_token)
                .send()
                .await
                .and_then(|response| response.error_for_status())
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            let name = info.name.unwrap_or_else(|| info.email.clone());
            (info.email, name, None)
        }
        ProviderKind::Outlook => {
            let profile = || client.get("https://graph.microsoft.com/v1.0/me")
                .bearer_auth(&tok.access_token);
            let mut response = profile()
                .query(&[("$select", "mail,userPrincipalName,displayName,proxyAddresses")])
                .send()
                .await
                .map_err(|e| e.to_string())?;
            // Some Microsoft accounts do not support the extra projection.
            if response.status() == StatusCode::BAD_REQUEST {
                response = profile().send().await.map_err(|e| e.to_string())?;
            }
            let me: GraphMe = response.error_for_status()
                .map_err(|e| e.to_string())?
                .json()
                .await
                .map_err(|e| e.to_string())?;
            let mailbox = me.mailbox(existing.as_ref().map(|a| a.email.as_str()))?;
            client.get("https://graph.microsoft.com/v1.0/me/mailFolders/inbox")
                .query(&[("$select", "id")])
                .bearer_auth(&tok.access_token)
                .send().await
                .and_then(|response| response.error_for_status())
                .map_err(|e| format!("无法访问这个 Outlook 邮箱的收件箱: {e}"))?;
            mailbox
        }
        _ => unreachable!(),
    };

    let secret = AccountSecret {
        password: None,
        access_token: Some(tok.access_token),
        refresh_token: Some(refresh_token),
        expires_at,
        client_id: Some(client_id.clone()),
    };
    if let Some(account) = existing {
        if !account.email.eq_ignore_ascii_case(&email) {
            return Err(format!("请在浏览器中选择原邮箱 {} 重新授权", account.email));
        }
        let _auth = crate::mail::sync::auth_lock(&account.id).await;
        let mut current = db.get_account(&account.id)?.ok_or("原邮箱已被移除")?;
        save_secret(&current.id, &secret)?;
        db.set_account_reauth(&current.id, false)?;
        if provider == ProviderKind::Outlook {
            // A previous client may have saved the login address. Keep the account
            // identity intact and store only a local presentation hint after sign-in.
            if db.remember_outlook_address(&current, outlook_primary.as_deref()).is_err() {
                tracing::warn!("Could not update the Outlook mailbox label");
            }
        }
        current.needs_reauth = false;
        return Ok(current);
    }
    let account_id = format!("acc-{}", Uuid::new_v4());
    save_secret(&account_id, &secret)?;
    db.choose_new_account_network(&account_id, network)?;

    let account = Account {
        id: account_id.clone(),
        email,
        display_name,
        provider: provider.clone(),
        auth_method: AuthMethod::Oauth,
        color: color.unwrap_or_else(|| "#0090FF".into()),
        signature: String::new(),
        server_config: ServerConfig {
            oauth_client_id: Some(client_id),
            ..Default::default()
        },
        capabilities: capabilities_for(&provider),
        needs_reauth: false,
        last_synced_at: None,
        unread_count: 0,
        created_at: now,
    };

    db.insert_account(&account)?;
    db.ensure_default_folders(&account_id)?;
    Ok(account)
}

// Refresh tokens belong to the client that obtained them. A previous installation
// may have the client ID only in the account record. Never substitute the client
// configured in the new binary, or one belonging to a different provider.
fn refresh_client_id(
    db: &Database,
    account_id: &str,
    provider: &ProviderKind,
    secret: &AccountSecret,
) -> Result<String, String> {
    let account = db.get_account(account_id)?.ok_or("找不到要刷新授权的邮箱")?;
    if &account.provider != provider || account.auth_method != AuthMethod::Oauth {
        return Err("邮箱的授权方式已更改".into());
    }
    login_client_id(secret.client_id.as_deref(), account.server_config.oauth_client_id.as_deref())
        .map(str::to_owned)
        .ok_or_else(|| {
            let _ = db.set_account_reauth(account_id, true);
            "缺少 OAuth Client ID，无法刷新令牌".to_string()
        })
}

fn refreshed_secret(
    current: &AccountSecret,
    client_id: String,
    response: OAuthTokenResp,
    now: i64,
) -> Result<AccountSecret, String> {
    if response.access_token.trim().is_empty() {
        return Err("刷新结果缺少有效的访问令牌".into());
    }
    let expires_at = response.expires_in.map(|seconds| {
        seconds.checked_mul(1000)
            .and_then(|ms| now.checked_add(ms))
            .filter(|expiry| *expiry > now)
            .ok_or("刷新结果中的令牌有效期无效")
    }).transpose()?;
    // Some providers omit the replacement token. An empty value must not
    // erase the only usable refresh token on the user's next cold start.
    let replacement = response.refresh_token.filter(|s| !s.trim().is_empty());
    Ok(AccountSecret {
        password: current.password.clone(),
        client_id: Some(client_id),
        access_token: Some(response.access_token),
        refresh_token: replacement.or_else(|| current.refresh_token.clone()),
        expires_at,
    })
}

pub async fn ensure_fresh_access_token(
    db: &Database,
    account_id: &str,
    provider: &ProviderKind,
    secret: &mut AccountSecret,
) -> Result<String, String> {
    let usable = |secret: &AccountSecret| {
        let now = Utc::now().timestamp_millis();
        secret
            .access_token
            .as_ref()
            .filter(|tok| {
                !tok.trim().is_empty() && secret.expires_at.map(|exp| exp > now + 180_000).unwrap_or(true)
            })
            .cloned()
    };
    if let Some(tok) = usable(secret) {
        return Ok(tok);
    }

    // Sync and sending no longer exclude each other, so both can arrive here together.
    // Refresh once: whoever comes second picks up the token the first one just stored.
    let _refreshing = crate::mail::sync::auth_lock(account_id).await;
    // If the store is temporarily locked, retry later. A concurrently rotated
    // token makes the pre-lock copy unsafe to submit again.
    *secret = crate::credentials::load_secret(account_id)?;
    if let Some(tok) = usable(secret) {
        return Ok(tok);
    }

    let refresh_token = secret
        .refresh_token
        .clone()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            let _ = db.set_account_reauth(account_id, true);
            "OAuth 授权已过期且缺少 Refresh Token，请重新登录账号".to_string()
        })?;
    let client_id = refresh_client_id(db, account_id, provider, secret)?;

    let token_url = match provider {
        ProviderKind::Gmail => "https://oauth2.googleapis.com/token",
        ProviderKind::Outlook => "https://login.microsoftonline.com/common/oauth2/v2.0/token",
        _ => return Err("当前账号不支持 OAuth 令牌刷新".into()),
    };

    let client = crate::http::one_mail_request(crate::net_proxy::via(account_id), Some(std::time::Duration::from_secs(30)))?;
    let resp = client
        .post(token_url)
        .form(&[
            ("client_id", client_id.as_str()),
            ("refresh_token", refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|e| format!("刷新 OAuth 令牌请求失败: {e}"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let oauth_error = if status.is_client_error() && status != StatusCode::TOO_MANY_REQUESTS {
            resp.json::<OAuthErrorResp>().await.ok()
        } else {
            None
        };
        if refresh_requires_reauthorization(status, oauth_error.as_ref().map(|e| e.error.as_str())) {
            crate::credentials::invalidate_account_secret(account_id);
            db.set_account_reauth(account_id, true)?;
            return Err(format!("OAuth 授权已失效 (HTTP {status})，请在设置中重新授权"));
        }
        return Err(format!("OAuth 令牌暂时无法刷新 (HTTP {status})，后台会重试"));
    }

    let tok: OAuthTokenResp = resp.json().await.map_err(|e| e.to_string())?;
    let access_token = tok.access_token.clone();
    let next = refreshed_secret(secret, client_id, tok, Utc::now().timestamp_millis())?;
    save_secret(account_id, &next)?;
    *secret = next;
    let _ = db.set_account_reauth(account_id, false);
    Ok(access_token)
}

fn urlencoding(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn refresh_requires_reauthorization(status: StatusCode, error: Option<&str>) -> bool {
    status.is_client_error()
        && status != StatusCode::TOO_MANY_REQUESTS
        && status != StatusCode::REQUEST_TIMEOUT
        && matches!(error, Some("invalid_grant" | "invalid_client" | "interaction_required" | "login_required"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::StatusCode;

    #[test]
    fn outlook_primary_smtp_wins_over_external_login_and_aliases() {
        let me: GraphMe = serde_json::from_value(serde_json::json!({
            "mail": "linked@example.test",
            "userPrincipalName": "signin@example.test",
            "displayName": "linked@example.test",
            "proxyAddresses": ["smtp:other@example.test", "SMTP: inbox@example.test", "SIP:linked@example.test"]
        })).unwrap();
        let mailbox = ("inbox@example.test".to_owned(), "inbox@example.test".to_owned(), Some("inbox@example.test".to_owned()));
        assert_eq!(me.mailbox(None).unwrap(), mailbox);
        assert_eq!(me.mailbox(Some("INBOX@example.test")).unwrap(), mailbox);
        let (login, _, primary) = me.mailbox(Some("LINKED@example.test")).unwrap();
        assert_eq!(login, "linked@example.test");
        assert_eq!(primary.as_deref(), Some("inbox@example.test"));
        // A saved address matching only a secondary alias or sign-in name
        // must still fail the caller's reauthorization address check.
        for saved in ["other@example.test", "signin@example.test", "stranger@example.test"] {
            assert!(!me.mailbox(Some(saved)).unwrap().0.eq_ignore_ascii_case(saved));
        }
    }

    #[test]
    fn outlook_without_a_primary_smtp_marker_keeps_mail_then_upn() {
        let mut me: GraphMe = serde_json::from_value(serde_json::json!({
            "mail": "work@example.test", "userPrincipalName": "login@example.test",
            "displayName": "Mailbox Owner"
        })).unwrap();
        assert_eq!(me.mailbox(None).unwrap(), ("work@example.test".into(), "Mailbox Owner".into(), None));
        me.mail = Some("  ".into());
        me.proxy_addresses = Some(vec!["smtp:unrelated@example.test".into()]);
        assert_eq!(me.mailbox(None).unwrap().0, "login@example.test");
        me.user_principal_name = None;
        assert!(me.mailbox(None).is_err());
        me.proxy_addresses = Some(vec!["SMTP:one@example.test".into(), "SMTP:two@example.test".into()]);
        assert!(me.mailbox(None).is_err());
    }

    #[test]
    fn oauth_reauthorization_preserves_the_saved_client() {
        assert_eq!(login_client_id(Some(" legacy "), Some("waft")), Some("legacy"));
        assert_eq!(login_client_id(Some(" "), Some("waft")), Some("waft"));
        assert_eq!(login_client_id(None, Some("waft")), Some("waft"));
        assert_eq!(login_client_id(None, None), None);
    }

    fn expired_secret() -> AccountSecret {
        AccountSecret {
            password: None,
            access_token: Some("expired".into()),
            refresh_token: Some("original".into()),
            expires_at: Some(1),
            client_id: None,
        }
    }

    #[test]
    fn upgraded_mailbox_can_recover_its_own_oauth_client_without_signing_in() {
        let db = Database::open_in_memory().unwrap();
        let mut account = Account {
            id: "old".into(),
            email: "old@example.test".into(),
            display_name: "Old".into(),
            provider: ProviderKind::Outlook,
            auth_method: AuthMethod::Oauth,
            color: "#0090FF".into(),
            signature: String::new(),
            server_config: ServerConfig { oauth_client_id: Some(" saved-client ".into()), ..Default::default() },
            capabilities: capabilities_for(&ProviderKind::Outlook),
            needs_reauth: false,
            last_synced_at: None,
            unread_count: 0,
            created_at: 0,
        };
        db.insert_account(&account).unwrap();
        let mut old = expired_secret();
        let lookup = |s: &AccountSecret| refresh_client_id(&db, "old", &ProviderKind::Outlook, s);
        assert_eq!(lookup(&old).unwrap(), "saved-client");
        assert!(refresh_client_id(&db, "old", &ProviderKind::Gmail, &old).is_err());
        assert!(refresh_client_id(&db, "missing", &ProviderKind::Outlook, &old).is_err());
        assert!(!db.get_account("old").unwrap().unwrap().needs_reauth);
        old.client_id = Some("credential-client".into());
        assert_eq!(lookup(&old).unwrap(), "credential-client");
        assert!(refresh_client_id(&db, "old", &ProviderKind::Gmail, &old).is_err());
        account.server_config.oauth_client_id = None;
        db.insert_account(&account).unwrap();
        assert!(lookup(&expired_secret()).is_err());
        assert!(db.get_account("old").unwrap().unwrap().needs_reauth);
    }

    #[test]
    fn refresh_preserves_or_rotates_the_secret_across_serialization() {
        for replacement in [None, Some(""), Some("  "), Some("rotated")] {
            let token = OAuthTokenResp {
                access_token: "new-access".into(),
                refresh_token: replacement.map(str::to_owned),
                expires_in: Some(3600),
            };
            let next = refreshed_secret(&expired_secret(), "saved-client".into(), token, 1_000).unwrap();
            let bytes = serde_json::to_vec(&next).unwrap();
            let restored: AccountSecret = serde_json::from_slice(&bytes).unwrap();
            let expected = if replacement == Some("rotated") { "rotated" } else { "original" };
            assert_eq!(restored.refresh_token.as_deref(), Some(expected));
            assert_eq!(restored.client_id.as_deref(), Some("saved-client"));
            assert_eq!(restored.access_token.as_deref(), Some("new-access"));
            assert_eq!(restored.expires_at, Some(3_601_000));
        }
    }

    #[test]
    fn malformed_refresh_does_not_replace_existing_credentials() {
        for (access, ttl) in [(" ", 3600), ("new", 0), ("new", -1), ("new", i64::MAX)] {
            let token = OAuthTokenResp {
                access_token: access.into(),
                refresh_token: Some("rotated".into()),
                expires_in: Some(ttl),
            };
            assert!(refreshed_secret(&expired_secret(), "client".into(), token, 1_000).is_err());
        }
    }

    #[test]
    fn refresh_errors_only_request_reauthorization_for_terminal_credentials() {
        assert!(refresh_requires_reauthorization(StatusCode::BAD_REQUEST, Some("invalid_grant")));
        assert!(refresh_requires_reauthorization(StatusCode::UNAUTHORIZED, Some("invalid_client")));
        assert!(!refresh_requires_reauthorization(StatusCode::TOO_MANY_REQUESTS, Some("invalid_grant")));
        assert!(!refresh_requires_reauthorization(StatusCode::SERVICE_UNAVAILABLE, None));
        assert!(!refresh_requires_reauthorization(StatusCode::BAD_REQUEST, Some("temporarily_unavailable")));
        assert!(!refresh_requires_reauthorization(StatusCode::BAD_GATEWAY, Some("interaction_required")));
    }
}
