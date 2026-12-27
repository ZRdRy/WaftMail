//! What the reader warns about: the sender, links, files, and Junk.

use waftmail_core::{attachment_open_warning, link_preview, link_warning_for_sender, Participant};

use super::Work::{Later, Now};
use super::{later, Methods};
use crate::params::json;

pub const METHODS: Methods = &[
    (
        "analyze_email_security",
        Later(|core, p| {
            let (refresh, use_ai) = (p.flag("forceRefresh")?, p.flag("useAi")?);
            later(core.analyze_email_security(&p.text("messageId")?, refresh, use_ai, p.maybe("language")?))
        }),
    ),
    ("verify_sender_domain", Later(|core, p| later(core.verify_sender_domain(&p.text("messageId")?)))),
    ("ai_auto_analyze_phishing", Now(|core, _| json(core.ai_auto_analyze_phishing()?))),
    ("set_ai_auto_analyze_phishing", Now(|core, p| json(core.set_ai_auto_analyze_phishing(p.flag("on")?)?))),
    ("set_message_spam", Now(|core, p| json(core.set_message_spam(&p.text("messageId")?, p.flag("spam")?)?))),
    ("undo_message_spam", Now(|core, p| json(core.undo_message_spam(&p.text("messageId")?)?))),
    (
        "link_warning",
        Now(|core, p| json(core.link_warning(&p.text("messageId")?, &p.text("url")?, &p.text("display")?)?)),
    ),
    (
        "link_warning_for_sender",
        Now(|_, p| json(link_warning_for_sender(&p.text("url")?, &p.text("display")?, &p.get::<Participant>("sender")?)?)),
    ),
    ("link_preview", Now(|_, p| json(link_preview(&p.text("url")?)?))),
    ("attachment_open_warning", Now(|_, p| json(attachment_open_warning(&p.text("filename")?, &p.text("mimeType")?)))),
];
