//! Attachments, exported mail, and leaving mailing lists.

use waftmail_core::{message_eml, unsubscribe_way, MessageDetail, UnsubscribeWay};

use super::Work::{Later, Now};
use super::{later, Methods};
use crate::params::json;

pub const METHODS: Methods = &[
    (
        "open_attachment",
        Later(|core, p| later(core.open_attachment(&p.text("attachmentId")?, p.flag("confirmed")?))),
    ),
    ("save_attachment_to_downloads", Later(|core, p| later(core.save_attachment_to_downloads(&p.text("attachmentId")?)))),
    ("message_raw_source", Now(|core, p| json(core.message_raw_source(&p.text("messageId")?)?))),
    ("export_message_eml", Now(|core, p| json(core.export_message_eml(&p.text("messageId")?)?))),
    ("message_eml", Now(|_, p| json(message_eml(&p.get::<MessageDetail>("message")?)))),
    (
        "unsubscribe_way",
        Now(|_, p| {
            json(unsubscribe_way(&p.get::<MessageDetail>("message")?).map(|way| match way {
                UnsubscribeWay::OneClick => "oneClick",
                UnsubscribeWay::Page => "page",
                UnsubscribeWay::Mail => "mail",
            }))
        }),
    ),
    ("unsubscribe_message", Later(|core, p| later(core.unsubscribe_message(&p.text("messageId")?)))),
];
