//! Account sync over WebDAV, and the encrypted copy of the mail passwords next to it.

use serde::Deserialize;
use serde_json::{json, Value};
use waftmail_core::webdav::{
    WebDavAction, WebDavCredentialOperation, WebDavCredentialOutcome, WebDavCredentialRow, WebDavPreview, WebDavSetup,
    WebDavVersion,
};
use waftmail_core::Core;

use super::Work::{Later, Now};
use super::{later, later_as, Methods, Pending};
use crate::params::{json, Answer, Failure, Params};

pub const METHODS: Methods = &[
    ("account_sync_started", Now(|core, _| json(core.account_sync_started()))),
    ("webdav_status", Now(webdav_status)),
    ("preview_webdav_sync", Later(preview_webdav_sync)),
    ("confirm_webdav_sync", Later(|core, p| later(core.confirm_webdav_sync(&p.text("token")?, p.get("choices")?)))),
    (
        "cancel_webdav_preview",
        Now(|core, p| {
            core.cancel_webdav_preview(&p.text("token")?);
            json(())
        }),
    ),
    (
        "inspect_webdav_certificate",
        Later(|core, p| {
            later_as(core.inspect_webdav_certificate(&p.text("url")?), |found| {
                Ok(json!({
                    "host": found.host, "fingerprint": found.fingerprint, "name": found.name, "expires": found.expires,
                }))
            })
        }),
    ),
    (
        "sync_webdav_accounts",
        Later(|core, _| later_as(core.sync_webdav_accounts(), |questions| Ok(questions.map(preview).unwrap_or_default()))),
    ),
    ("disconnect_webdav", Later(|core, _| later(core.disconnect_webdav()))),
    // The passwords
    ("webdav_credentials_status", Now(webdav_credentials_status)),
    (
        "prepare_webdav_credentials",
        Later(|core, p| {
            later_as(core.prepare_webdav_credentials(p.get("accountIds")?, p.maybe("recoveryKey")?), |backup| {
                Ok(json!({
                    "token": backup.token,
                    "recoveryKey": backup.recovery_key,
                    "replacesOtherDevice": backup.replaces_other_device,
                }))
            })
        }),
    ),
    ("confirm_webdav_credentials", Later(|core, p| later(core.confirm_webdav_credentials(&p.text("token")?)))),
    ("retry_webdav_credentials", Later(|core, p| later(core.retry_webdav_credentials(p.maybe("recoveryKey")?)))),
    (
        "preview_webdav_credential_restore",
        Later(|core, p| {
            later_as(core.preview_webdav_credential_restore(p.text("recoveryKey")?), |restore| {
                Ok(json!({ "token": restore.token, "updatedAt": restore.updated_at, "rows": rows(restore.rows) }))
            })
        }),
    ),
    (
        "confirm_webdav_credential_restore",
        Later(|core, p| later_as(core.confirm_webdav_credential_restore(&p.text("token")?), |restored| Ok(rows(restored)))),
    ),
    (
        "cancel_webdav_credential_preview",
        Now(|core, p| {
            core.cancel_webdav_credential_preview(&p.text("token")?);
            json(())
        }),
    ),
    ("disable_webdav_credentials", Later(|core, p| later(core.disable_webdav_credentials(p.maybe("recoveryKey")?)))),
];

fn webdav_status(core: &Core, _: &Params) -> Answer {
    let status = core.webdav_status()?;
    Ok(json!({
        "url": status.url,
        "accountCount": status.account_count,
        "lastSyncedAt": status.last_synced_at,
        "issue": status.issue,
    }))
}

fn preview_webdav_sync(core: &Core, p: &Params) -> Result<Pending, Failure> {
    later_as(core.preview_webdav_sync(setup(p)?), |found| Ok(preview(found)))
}

/// What connecting to a folder needs.
pub fn setup(p: &Params) -> Result<WebDavSetup, Failure> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Setup {
        url: String,
        username: String,
        password: String,
        passphrase: String,
        certificate: Option<String>,
    }
    let Setup { url, username, password, passphrase, certificate } = p.get("setup")?;
    Ok(WebDavSetup { url, username, password, passphrase, certificate })
}

fn preview(preview: WebDavPreview) -> Value {
    let items = preview.items.into_iter().map(|item| {
        let action = match item.action {
            WebDavAction::Upload => "upload",
            WebDavAction::Import => "import",
            WebDavAction::Update => "update",
            WebDavAction::StopSharing => "stopSharing",
            WebDavAction::Conflict => "conflict",
        };
        json!({
            "id": item.id,
            "email": item.email,
            "action": action,
            "keepLocalServer": item.keep_local_server,
            "local": item.local.map(version),
            "cloud": item.cloud.map(version),
        })
    });
    json!({ "token": preview.token, "items": items.collect::<Value>() })
}

fn version(version: WebDavVersion) -> Value {
    json!({
        "displayName": version.display_name,
        "alias": version.alias,
        "group": version.group,
        "color": version.color,
        "signature": version.signature,
        "incoming": version.incoming,
        "outgoing": version.outgoing,
    })
}

fn webdav_credentials_status(core: &Core, _: &Params) -> Answer {
    let status = core.webdav_credentials_status()?;
    let operation = status.operation.map(|operation| match operation {
        WebDavCredentialOperation::Backup => "backup",
        WebDavCredentialOperation::Withdraw => "withdraw",
    });
    Ok(json!({
        "enabled": status.enabled,
        "selectedIds": status.selected_ids,
        "issue": status.issue,
        "operation": operation,
    }))
}

fn rows(rows: Vec<WebDavCredentialRow>) -> Value {
    let row = |row: WebDavCredentialRow| {
        let outcome = match row.outcome {
            WebDavCredentialOutcome::Ready => "ready",
            WebDavCredentialOutcome::Restored => "restored",
            WebDavCredentialOutcome::AlreadyConnected => "alreadyConnected",
            WebDavCredentialOutcome::MissingAccount => "missingAccount",
            WebDavCredentialOutcome::ServerChanged => "serverChanged",
            WebDavCredentialOutcome::LoginFailed => "loginFailed",
            WebDavCredentialOutcome::Unavailable => "unavailable",
        };
        json!({ "id": row.id, "email": row.email, "outcome": outcome })
    };
    rows.into_iter().map(row).collect()
}
