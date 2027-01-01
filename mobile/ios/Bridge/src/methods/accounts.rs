//! Mailboxes, their folders, and sync.

use base64::Engine;
use serde_json::json;
use waftmail_core::{AccountProfile, Core, MailboxProfile};

use super::Work::{Later, Now};
use super::{later, later_as, Methods};
use crate::params::{json, Answer, Failure, Params};

pub const METHODS: Methods = &[
    ("list_accounts", Now(|core, _| json(core.list_accounts()?))),
    ("reorder_accounts", Now(|core, p| json(core.reorder_accounts(&p.get::<Vec<String>>("accountIds")?)?))),
    ("outlook_addresses", Now(|core, _| json(core.outlook_addresses()?))),
    ("provider_presets", Now(|_, _| json(Core::provider_presets()))),
    ("discover_autoconfig", Later(|core, p| later(core.discover_autoconfig("", &p.text("email")?)))),
    (
        "test_connection",
        Later(|core, p| {
            let (email, password) = (p.text("email")?, p.text("password")?);
            later(core.test_connection(p.get("serverConfig")?, &email, &password, p.optional("provider")?))
        }),
    ),
    ("add_password_account", Later(|core, p| later(core.add_password_account(p.get("req")?)))),
    (
        "start_oauth_account",
        Later(|core, p| later(core.start_oauth_account(p.get("provider")?, p.maybe("color")?, p.maybe("reauthorizeId")?, ""))),
    ),
    (
        "update_account_password",
        Later(|core, p| {
            let (account, password) = (p.text("accountId")?, p.text("password")?);
            later(core.update_account_password(&account, &password, p.maybe("loginName")?.as_deref()))
        }),
    ),
    (
        "update_account_outgoing",
        Later(|core, p| later(core.update_account_outgoing(&p.text("accountId")?, p.optional("outgoing")?))),
    ),
    ("edit_account_profile", Now(edit_account_profile)),
    ("edit_mailbox_profile", Now(edit_mailbox_profile)),
    ("account_removal_counts", Now(|core, p| json(core.account_removal_counts(&p.text("accountId")?)?))),
    ("remove_account", Later(|core, p| later(core.remove_account(&p.text("accountId")?)))),
    ("local_storage_info", Now(local_storage_info)),
    (
        "clear_local_storage",
        Later(|core, p| {
            later_as(core.clear_local_storage(&p.text("accountId")?, p.flag("olderBodies")?), |done| {
                Ok(json!({
                    "attachments": done.attachments,
                    "bodies": done.bodies,
                    "reclaimedBytes": done.reclaimed_bytes,
                }))
            })
        }),
    ),
    // The website icon of a mailbox on its own domain: PNG bytes, in base64.
    (
        "domain_icon",
        Later(|core, p| {
            let icon = core.domain_icon(&p.text("domain")?);
            let png = async move { Ok::<_, Failure>(icon.await) };
            later_as(png, |png| json(png.map(|png| base64::engine::general_purpose::STANDARD.encode(png))))
        }),
    ),
    // Folders
    ("list_folders", Now(|core, p| json(core.list_folders(p.maybe("accountId")?.as_deref())?))),
    (
        "update_folder_meta",
        Now(|core, p| {
            let color = p.maybe("color")?;
            json(core.update_folder_meta(&p.text("folderId")?, color.as_deref(), p.optional("isPinned")?)?)
        }),
    ),
    ("set_folder_hidden", Now(|core, p| json(core.set_folder_hidden(&p.text("folderId")?, p.flag("hidden")?)?))),
    ("create_folder", Later(|core, p| later(core.create_folder(&p.text("accountId")?, &p.text("name")?)))),
    ("rename_folder", Later(|core, p| later(core.rename_folder(&p.text("folderId")?, &p.text("name")?)))),
    ("delete_folder", Later(|core, p| later(core.delete_folder(&p.text("folderId")?)))),
    // Sync
    ("mail_started", Now(|core, _| json(core.mail_started()))),
    ("sync_account", Later(|core, p| later(core.sync_account(p.maybe("accountId")?.as_deref())))),
    ("sync_statuses", Now(|core, _| json(core.sync_statuses()))),
    ("count_pending_ops", Now(|core, p| json(core.count_pending_ops(p.maybe("accountId")?.as_deref())?))),
    ("review_sync_ops", Now(|core, _| json(core.review_sync_ops()?))),
    ("dismiss_review_op", Now(|core, p| json(core.dismiss_review_op(&p.text("opId")?)?))),
    ("retry_review_flag", Now(|core, p| json(core.retry_review_flag(&p.text("opId")?)?))),
    // Changes that need nobody to reach the servers.
    ("count_leaving_changes", Now(|core, _| json(core.count_leaving_changes()?))),
    ("release_due_snoozes", Now(|core, _| json(core.release_due_snoozes()?))),
    // Looking for mail by itself stops while the app is away, and the system calls for it instead.
    (
        "set_resting",
        Now(|core, p| {
            core.set_resting(p.flag("rests")?);
            json(())
        }),
    ),
    // Whether the app is open in front of the reader, who then sees new mail without a notice.
    (
        "set_window_in_use",
        Now(|core, p| {
            core.set_window_in_use(p.flag("inUse")?);
            json(())
        }),
    ),
];

fn edit_account_profile(core: &Core, p: &Params) -> Answer {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Profile {
        display_name: String,
        signature: String,
    }
    let read = |key| {
        let Profile { display_name, signature } = p.get(key)?;
        Ok::<_, Failure>(AccountProfile { display_name, signature })
    };
    json(core.edit_account_profile(&p.text("accountId")?, &read("original")?, &read("updated")?)?)
}

fn edit_mailbox_profile(core: &Core, p: &Params) -> Answer {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Profile {
        display_name: String,
        signature: String,
        alias: String,
        group: String,
    }
    let read = |key| {
        let Profile { display_name, signature, alias, group } = p.get(key)?;
        Ok::<_, Failure>(MailboxProfile { display_name, signature, alias, group })
    };
    json(core.edit_mailbox_profile(&p.text("accountId")?, &read("original")?, &read("updated")?)?)
}

fn local_storage_info(core: &Core, p: &Params) -> Answer {
    let info = core.local_storage_info(&p.text("accountId")?)?;
    Ok(json!({
        "canClear": info.can_clear,
        "attachmentBytes": info.attachment_bytes,
        "olderBodies": info.older_bodies,
        "olderBodyBytes": info.older_body_bytes,
        "reclaimableDbBytes": info.reclaimable_db_bytes,
    }))
}
