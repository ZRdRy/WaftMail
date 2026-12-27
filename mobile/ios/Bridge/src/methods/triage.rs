//! Sorting: 待回复, the categories, and the decision model that fills them.

use serde::Deserialize;
use serde_json::json;
use waftmail_core::decision_model::{
    aliyun_endpoint, decision_config_preview, decision_provider, explain_decision_failure, TriageChange,
};
use waftmail_core::Core;

use super::Work::{Later, Now};
use super::{later, Methods};
use crate::params::{json, Answer, Params};

pub const METHODS: Methods = &[
    ("triage_counts", Now(triage_counts)),
    ("set_thread_triage", Now(set_thread_triage)),
    ("message_triage", Now(|core, p| json(core.message_triage(&p.text("messageId")?)?))),
    ("decision_config", Now(|core, _| json(core.decision_config()?))),
    ("save_decision_config", Now(|core, p| json(core.save_decision_config(p.get("req")?)?))),
    ("test_decision_connection", Later(|core, p| later(core.test_decision_connection(p.get("req")?)))),
    // What a save would store for these settings, without saving.
    ("decision_config_preview", Now(|_, p| json(decision_config_preview(&p.get("req")?)?))),
    // A known service's address, model and interface.
    ("decision_provider", Now(|_, p| json(decision_provider(&p.text("id")?)))),
    ("aliyun_endpoint", Now(|_, p| json(aliyun_endpoint(&p.text("entered")?)))),
    ("explain_decision_failure", Now(|_, p| json(explain_decision_failure(&p.text("error")?)))),
    ("decision_status", Now(|core, _| json(core.decision_status()))),
    ("decision_retry", Now(|core, _| json(core.decision_retry()?))),
    ("decision_backfill", Now(|core, p| json(core.decision_backfill(p.optional("start")?)?))),
    ("decision_check_draft", Later(|core, p| later(core.decision_check_draft(p.text("subject")?, p.text("text")?)))),
];

fn triage_counts(core: &Core, p: &Params) -> Answer {
    let counts = core.triage_counts(p.maybe("accountId")?.as_deref())?;
    Ok(json!({ "reply": counts.reply, "categories": counts.categories }))
}

/// How many conversations changed.
fn set_thread_triage(core: &Core, p: &Params) -> Answer {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Change {
        thread_ids: Vec<String>,
        category: Option<String>,
        needs_reply: Option<bool>,
    }
    let Change { thread_ids, category, needs_reply } = p.get("change")?;
    json(core.set_thread_triage(TriageChange { thread_ids, category, needs_reply })?)
}
