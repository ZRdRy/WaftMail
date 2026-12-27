//! macOS: a new sign-in code drops out of the notch at the top of the screen, with a Copy
//! button. A sign-in link gets Open Link when the reader's provider, or the sender's own
//! signature, vouches for the sender. Waft stays in the background throughout.

use crate::db::Database;
use crate::sign_in::SignInMail;
use tauri::AppHandle;

/// Runs after each batch of synced mail, before the ordinary new-mail notification.
pub(crate) fn present(app: &AppHandle, db: &Database) {
    let mails = db.take_new_sign_in_mail();
    if mails.is_empty() {
        return;
    }
    // The phone apps show the code themselves, also while they are open.
    let settings = db.get_settings().ok().filter(|settings| {
        settings.sign_in_notch
            && (cfg!(any(target_os = "ios", target_os = "android"))
                || cfg!(target_os = "macos") && !crate::mail_notifications::in_use(app))
    });
    let (chosen, rest) = match settings {
        Some(_) => crate::sign_in::newest_fresh(mails, chrono::Utc::now().timestamp_millis()),
        None => (None, mails),
    };
    // A code the notch does not show is announced like any other new mail.
    for mail in rest.iter().filter(|mail| mail.code.is_some()) {
        db.announce_as_new_mail(mail);
    }
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
    if let (Some(mail), Some(settings)) = (chosen, settings) {
        show(app, db, mail, &settings.language, None);
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
    let _ = (chosen, settings);
}

/// The words on the notch, in the interface language.
struct Words {
    code: &'static str,
    link: &'static str,
    copy: &'static str,
    copied: &'static str,
    open: &'static str,
}

fn words(language: &str) -> Words {
    let (code, link, copy, copied, open) = match language {
        "en" => ("Sign-in code", "Sign-in link", "Copy", "Copied", "Open Link"),
        "zh-Hant" => ("驗證碼", "登入連結", "複製", "已複製", "打開連結"),
        "ja" => ("確認コード", "ログインリンク", "コピー", "コピー済み", "リンクを開く"),
        "fr" => ("Code de connexion", "Lien de connexion", "Copier", "Copié", "Ouvrir le lien"),
        "es" => ("Código de acceso", "Enlace de acceso", "Copiar", "Copiado", "Abrir enlace"),
        _ => ("验证码", "登录链接", "复制", "已复制", "打开链接"),
    };
    Words { code, link, copy, copied, open }
}

/// What one notch shows: who sent it, what it is, and the button.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Notch {
    /// The letter it came in.
    pub message_id: String,
    pub sender: String,
    pub caption: &'static str,
    /// The code in groups, or the site the link opens.
    pub value: String,
    /// The code exactly as it is pasted, or the link.
    pub payload: String,
    pub action: &'static str,
    pub done: &'static str,
    pub opens_link: bool,
}

pub(crate) fn notch(mail: &SignInMail, language: &str) -> Option<Notch> {
    let words = words(language);
    if let Some(code) = &mail.code {
        return Some(Notch {
            message_id: mail.message_id.clone(),
            sender: mail.sender.clone(),
            caption: words.code,
            value: crate::sign_in::readable_code(code),
            payload: code.clone(),
            action: words.copy,
            done: words.copied,
            opens_link: false,
        });
    }
    let link = mail.link.as_deref()?;
    let host = reqwest::Url::parse(link).ok()?.host_str()?.trim_start_matches("www.").to_owned();
    Some(Notch {
        message_id: mail.message_id.clone(),
        sender: mail.sender.clone(),
        caption: words.link,
        value: host,
        payload: link.to_owned(),
        action: words.open,
        done: words.open,
        opens_link: true,
    })
}

/// `vouched` replaces the signature check, for letters Waft's own tests drop in.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
fn show(app: &AppHandle, db: &Database, mail: SignInMail, language: &str, vouched: Option<bool>) {
    let Some(notch) = notch(&mail, language) else { return };
    if !notch.opens_link {
        macos::show(app, notch);
        return;
    }
    let (app, db) = (app.clone(), db.clone());
    tauri::async_runtime::spawn(async move {
        let trusted = match vouched {
            Some(vouched) => vouched,
            None => match sender_auth(&db, &mail).await {
                Ok(auth) => {
                    tracing::debug!(?auth, "checked the sender of a sign-in link");
                    crate::sign_in::opens_link(&auth)
                }
                Err(error) => {
                    tracing::debug!(%error, "could not check the sender of a sign-in link");
                    false
                }
            },
        };
        if trusted {
            macos::show(&app, notch);
        }
    });
}

/// What the reader's provider, or the sender's own signature, says about the sender.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
async fn sender_auth(db: &Database, mail: &SignInMail) -> Result<crate::models::SenderDomainAuth, String> {
    use crate::models::{AuthMethod, ProviderKind, SenderDomainAuth};
    let account = db.get_account(&mail.account_id)?.ok_or("找不到所属账号")?;
    if account.provider == ProviderKind::Demo || account.server_config.pop3.is_some() {
        return Ok(SenderDomainAuth::Unknown);
    }
    let mut secret = crate::credentials::load_secret(&account.id)?;
    let oauth = account.auth_method == AuthMethod::Oauth;
    let via = crate::net_proxy::via(&account.id);
    if oauth && matches!(account.provider, ProviderKind::Gmail | ProviderKind::Outlook) {
        let id = db.provider_message_id(&mail.message_id)?.ok_or("这封邮件没有可核验的服务商原件")?;
        let token =
            crate::mail::oauth::ensure_fresh_access_token(db, &account.id, &account.provider, &mut secret).await?;
        return crate::mail::authentication::verify_remote(via, &account.provider, &id, &token, &mail.sender_email).await;
    }
    let (folder, epoch, uid) = db.imap_location(&mail.message_id)?;
    let credential = if oauth {
        crate::mail::oauth::ensure_fresh_access_token(db, &account.id, &account.provider, &mut secret).await?
    } else {
        secret.password.ok_or("缺少账号凭据")?
    };
    let raw = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        crate::mail::imap::download_message(via, &account.server_config, &account.email, &credential, oauth, &folder, epoch, uid),
    )
    .await
    .map_err(|_| "读取原始邮件超时")??;
    crate::mail::authentication::verify_original(&account.provider, &raw, &mail.sender_email).await
}

#[cfg(target_os = "macos")]
mod macos {
    use super::Notch;
    use std::ffi::{c_char, CString};
    use tauri::AppHandle;

    extern "C" {
        fn waft_notch_show(
            sender: *const c_char,
            caption: *const c_char,
            value: *const c_char,
            payload: *const c_char,
            action: *const c_char,
            done: *const c_char,
            opens_link: bool,
        );
    }

    fn text(value: &str) -> CString {
        CString::new(value.replace('\0', "")).unwrap_or_default()
    }

    pub(super) fn show(app: &AppHandle, notch: Notch) {
        if let Err(error) = app.run_on_main_thread(move || {
            let parts = [&notch.sender as &str, notch.caption, &notch.value, &notch.payload, notch.action, notch.done]
                .map(text);
            unsafe {
                waft_notch_show(
                    parts[0].as_ptr(),
                    parts[1].as_ptr(),
                    parts[2].as_ptr(),
                    parts[3].as_ptr(),
                    parts[4].as_ptr(),
                    parts[5].as_ptr(),
                    notch.opens_link,
                )
            };
            tracing::debug!(opens_link = notch.opens_link, "showed sign-in mail in the notch");
        }) {
            tracing::warn!(%error, "could not show sign-in mail in the notch");
        }
    }
}

/// Debug builds only: letters dropped as `.eml` files into `WAFT_QA_SIGN_IN_DIR` arrive in
/// the first inbox and go through the same recognition and notch as synced mail. A file
/// named `*.trusted.eml` stands in for a sender whose signature checked out.
#[cfg(all(debug_assertions, target_os = "macos"))]
pub(crate) fn deliver_test_letters(app: AppHandle, db: Database) {
    let Some(dir) = std::env::var_os("WAFT_QA_SIGN_IN_DIR").map(std::path::PathBuf::from) else {
        return;
    };
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.extension().is_none_or(|ext| ext != "eml") {
                continue;
            }
            let delivered = path.with_extension("delivered");
            if std::fs::rename(&path, &delivered).is_err() {
                continue;
            }
            let vouched = path.to_string_lossy().ends_with(".trusted.eml");
            match deliver_test_letter(&app, &db, &delivered, vouched) {
                Ok(()) => tracing::info!(path = %delivered.display(), "delivered a test sign-in letter"),
                Err(error) => tracing::warn!(%error, path = %delivered.display(), "could not deliver a test letter"),
            }
        }
    });
}

#[cfg(all(debug_assertions, target_os = "macos"))]
fn deliver_test_letter(app: &AppHandle, db: &Database, path: &std::path::Path, vouched: bool) -> Result<(), String> {
    use tauri::Manager;
    let raw = std::fs::read(path).map_err(|e| e.to_string())?;
    let parsed = mail_parser::MessageParser::default().parse(&raw).ok_or("unreadable letter")?;
    let account = db.list_accounts()?.into_iter().next().ok_or("no account")?;
    let inbox = db
        .list_folders(Some(&account.id))?
        .into_iter()
        .find(|folder| folder.role == "inbox")
        .ok_or("no inbox")?;
    let now = chrono::Utc::now().timestamp_millis();
    let attachments = app.path().app_data_dir().map_err(|e| e.to_string())?.join("attachments");
    let mut input = crate::mail::mime::incoming_message(
        &parsed, format!("{}:qa:{now}", inbox.id), &account.id, &inbox.id, &attachments, 1024 * 1024, Some(now),
    )?;
    input.date = now;
    input.in_inbox = true;
    input.is_unread = true;
    let code = crate::privacy::extract_otp_code(&input.subject, &input.text_body);
    let mail = crate::sign_in::sign_in_mail(
        &input.id, &input.account_id, &input.from.name, &input.from.email, &input.subject,
        &input.text_body, &input.html_body, &input.text_body, code.as_deref(),
    );
    db.upsert_received_message(input, Some(now))?;
    let mut mail = mail.ok_or("not a sign-in letter")?;
    mail.received_at = now;
    let language = db.get_settings()?.language;
    show(app, db, mail, &language, vouched.then_some(true));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(code: Option<&str>, link: Option<&str>) -> SignInMail {
        SignInMail {
            message_id: "m".into(),
            account_id: "a".into(),
            sender: "Northwind".into(),
            sender_email: "hello@northwind.example".into(),
            code: code.map(str::to_owned),
            link: link.map(str::to_owned),
            received_at: 0,
        }
    }

    #[test]
    fn a_code_is_shown_in_groups_and_copied_as_typed() {
        let shown = notch(&mail(Some("482913"), None), "zh-CN").unwrap();
        assert_eq!(
            (shown.caption, shown.value.as_str(), shown.payload.as_str(), shown.action, shown.opens_link),
            ("验证码", "482 913", "482913", "复制", false)
        );
        assert_eq!(shown.message_id, "m");
        assert_eq!(notch(&mail(Some("482913"), None), "en").unwrap().done, "Copied");
    }

    #[test]
    fn a_link_shows_the_site_it_opens() {
        let shown = notch(&mail(None, Some("https://www.northwind.example/auth?token=abc")), "en").unwrap();
        assert_eq!((shown.caption, shown.value.as_str(), shown.action), ("Sign-in link", "northwind.example", "Open Link"));
        assert!(shown.opens_link);
        assert!(notch(&mail(None, None), "en").is_none());
    }
}
