//! The app's settings and the small values it keeps with the mail.

use waftmail_core::models::AppSettings;
use waftmail_core::Core;

use super::Methods;
use super::Work::Now;
use crate::params::{json, Answer, Params};

pub const METHODS: Methods = &[
    ("settings", Now(|core, _| json(core.settings()?))),
    ("save_settings", Now(|core, p| json(core.save_settings(&p.get::<AppSettings>("settings")?)?))),
    ("update_settings", Now(update_settings)),
    ("ui_value", Now(|core, p| json(core.ui_value(&p.text("key")?)?))),
    ("set_ui_value", Now(|core, p| json(core.set_ui_value(&p.text("key")?, &p.text("value")?)?))),
    ("cache_stats", Now(|core, _| json(core.cache_stats()?))),
    (
        "trim_memory",
        Now(|core, _| {
            core.trim_memory();
            json(())
        }),
    ),
    ("allowed_image_senders", Now(|core, _| json(core.allowed_image_senders()?))),
    ("allow_image_sender", Now(|core, p| json(core.allow_image_sender(&p.text("email")?)?))),
    ("revoke_image_sender", Now(|core, p| json(core.revoke_image_sender(&p.text("email")?)?))),
];

/// Saves the whole settings and returns them as stored, except for the mailboxes' names and
/// groups, which only `edit_mailbox_profile` changes. Unlike `save_settings` it wakes the to-do
/// scan when its settings changed.
fn update_settings(core: &Core, p: &Params) -> Answer {
    let changed: AppSettings = p.get("settings")?;
    json(core.update_settings(|settings| {
        let organization = std::mem::take(&mut settings.account_organization);
        *settings = changed;
        settings.account_organization = organization;
    })?)
}
