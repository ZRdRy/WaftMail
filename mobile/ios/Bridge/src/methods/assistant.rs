//! The AI assistant and mail translation.

use serde_json::json;
use waftmail_core::models::{AiPolishRequest, AiReplyRequest};
use waftmail_core::{provider_display_name, Core};

use super::Work::{Later, Now, Written};
use super::{later, Methods};
use crate::params::{json, Failure, Params};

pub const METHODS: Methods = &[
    ("ai_config", Now(|core, _| json(core.ai_config()?))),
    ("save_ai_config", Now(|core, p| json(core.save_ai_config(p.get("req")?)?))),
    ("test_ai_connection", Later(|core, p| later(core.test_ai_connection(p.get("req")?)))),
    (
        "ai_generate_reply",
        Written(|core, p, on_text| {
            later(core.ai_generate_reply(reply_request(p)?, p.text("requestId")?, move |piece| on_text(piece)))
        }),
    ),
    (
        "ai_polish_draft",
        Written(|core, p, on_text| {
            later(core.ai_polish_draft(polish_request(p)?, p.text("requestId")?, move |piece| on_text(piece)))
        }),
    ),
    (
        "ai_ask_mail_selection",
        Written(|core, p, on_text| {
            let (text, question) = (p.text("text")?, p.text("question")?);
            let context = p.maybe("contextMessageId")?;
            later(core.ai_ask_mail_selection(text, question, context, p.text("requestId")?, move |piece| on_text(piece)))
        }),
    ),
    // Whether there was an answer to stop.
    ("ai_cancel", Now(|_, p| json(Core::ai_cancel(&p.text("requestId")?)))),
    // Translation
    ("translation_config", Now(|core, _| json(core.translation_config()?))),
    ("save_translation_config", Now(|core, p| json(core.save_translation_config(p.get("req")?)?))),
    ("test_translation_config", Later(|core, p| later(core.test_translation_config(p.get("req")?)))),
    (
        "translate_segments",
        Later(|core, p| later(core.translate_segments(p.with_defaults("req", json!({ "forceRefresh": false }))?))),
    ),
    ("clear_translation_cache", Now(|core, _| json(core.clear_translation_cache()?))),
    ("provider_display_name", Now(|_, p| json(provider_display_name(&p.text("provider")?)))),
];

/// Only `threadId` is needed.
pub fn reply_request(p: &Params) -> Result<AiReplyRequest, Failure> {
    let empty = json!({
        "intent": "", "tone": "", "customInstruction": "", "intentPrompt": "", "tonePrompt": "",
        "guidance": "", "audience": [], "previousVersion": "", "revision": "",
    });
    p.with_defaults("req", empty)
}

pub fn polish_request(p: &Params) -> Result<AiPolishRequest, Failure> {
    let empty = json!({
        "subject": "", "draftHtml": "", "draftText": "", "action": "", "customInstruction": "", "tone": "",
    });
    p.with_defaults("req", empty)
}
