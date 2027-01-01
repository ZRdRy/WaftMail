//! What an AI service, a translation service and DNS would have answered. The texts are in
//! `Fixtures/answers.json`; they take about as long, and are written bit by bit, as real ones.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::sleep;
use waftmail_core::assistant::{AiFailure, AiFailureKind};
use waftmail_core::decision_model::{decision_config_preview, SaveDecisionConfigRequest};
use waftmail_core::models::{
    AiConfig, AiPolishResponse, AiReplyResponse, DomainHealth, SaveAiConfigRequest, SaveTranslationConfigRequest,
    TranslateSegmentsRequest,
};
use waftmail_core::todo_list::ExtractionSummary;
use waftmail_core::{provider_display_name, Core};

use super::fixtures;
use super::webdav::Backup;
use crate::mail_html;
use crate::methods::Work::{Later, Now, Written};
use crate::methods::{assistant, todos, Methods, OnText, Pending};
use crate::params::{json, Answer, Failure, Params};

pub const METHODS: Methods = &[
    ("ai_generate_reply", Written(reply)),
    ("ai_polish_draft", Written(polish)),
    ("ai_ask_mail_selection", Written(ask)),
    ("ai_cancel", Now(|_, p| json(writing().remove(&p.text("requestId")?)))),
    ("test_ai_connection", Later(test_ai)),
    ("test_decision_connection", Later(test_sorting)),
    ("test_translation_config", Later(test_translation)),
    ("translate_segments", Later(translate)),
    ("analyze_email_security", Later(check_security)),
    ("verify_sender_domain", Later(verify_sender)),
    ("extract_mail_todos", Later(extract_todos)),
    ("scan_recent_todos", Later(scan_todos)),
];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answers {
    /// By conversation (`any` for the rest) and intent: as asked, different, shorter, longer.
    replies: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    polish: Vec<Polish>,
    questions: Vec<Question>,
    /// By risk level (`other` for the rest).
    security_notes: BTreeMap<String, String>,
    /// Text in English and in Chinese.
    translations: Vec<(String, String)>,
    /// By conversation: title and days from today.
    todos: BTreeMap<String, Vec<(String, Option<i64>)>>,
    /// What a computer keeps in a WebDAV folder.
    pub backup: Backup,
}

#[derive(Deserialize)]
struct Polish {
    /// What was asked for; empty for everything else.
    action: String,
    #[serde(default)]
    subject: Option<String>,
    text: String,
    summary: String,
}

#[derive(Deserialize)]
struct Question {
    /// The conversation it is about, when the answer fits only that one.
    #[serde(default)]
    about: Option<String>,
    /// How the question starts.
    starts: String,
    answer: String,
}

pub static ANSWERS: LazyLock<Answers> =
    LazyLock::new(|| serde_json::from_str(fixtures::ANSWERS).expect("Fixtures/answers.json is well-formed"));

/// The fixture's name of the conversation that a conversation's or a message's id stands for.
pub fn conversation(id: &str) -> &str {
    let name = id.rsplit(':').next().unwrap_or(id);
    match name.rsplit_once('-') {
        Some((name, number)) if number.parse::<u32>().is_ok() => name,
        _ => name,
    }
}

// ---- Writing ----

/// How long a model thinks before its first word, then writes in `PIECES` steps.
const THINKING: Duration = Duration::from_millis(300);
const PIECES: usize = 30;
const PIECE: Duration = Duration::from_millis(40);

/// The answers being written, by request id. Stopping one takes it out.
fn writing() -> MutexGuard<'static, BTreeSet<String>> {
    static WRITING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes `text` as a model does, then answers with `whole`.
fn write(p: &Params, text: String, whole: Value, on_text: OnText) -> Result<Pending, Failure> {
    let id = p.text("requestId")?;
    writing().insert(id.clone());
    Ok(Box::pin(async move {
        sleep(THINKING).await;
        let letters: Vec<char> = text.chars().collect();
        for piece in letters.chunks(letters.len().div_ceil(PIECES).max(1)) {
            if !writing().contains(&id) {
                return Err(AiFailure::cancelled().into());
            }
            on_text(&piece.iter().collect::<String>());
            sleep(PIECE).await;
        }
        if writing().remove(&id) { Ok(whole) } else { Err(AiFailure::cancelled().into()) }
    }))
}

fn is_ready(config: &AiConfig) -> bool {
    config.enabled && config.has_api_key
}

fn need_ai(core: &Core) -> Result<(), Failure> {
    if is_ready(&core.ai_config()?) { Ok(()) } else { Err(AiFailure::not_set_up().into()) }
}

fn reply(core: &Core, p: &Params, on_text: OnText) -> Result<Pending, Failure> {
    let req = assistant::reply_request(p)?;
    need_ai(core)?;
    let thread = match core.get_thread_detail(&req.thread_id, false)? {
        Some(thread) => thread,
        None => core.get_thread_detail(&req.thread_id, true)?.ok_or("未找到该邮件会话")?,
    };
    let own = ANSWERS.replies.get(conversation(&req.thread_id));
    let any = &ANSWERS.replies["any"];
    let texts = own.and_then(|own| own.get(&req.intent)).or_else(|| any.get(&req.intent)).unwrap_or(&any["confirm"]);
    let text = match req.revision.as_str() {
        "different" if texts[1].trim() != req.previous_version.trim() => &texts[1],
        "shorter" => &texts[2],
        "longer" => &texts[3],
        _ => &texts[0],
    };
    let subject = thread.summary.subject;
    let answer = AiReplyResponse {
        subject: if subject.starts_with("Re:") { subject } else { format!("Re: {subject}") },
        html_body: paragraphs(text),
        text_body: text.clone(),
    };
    write(p, text.clone(), serde_json::to_value(answer)?, on_text)
}

fn polish(core: &Core, p: &Params, on_text: OnText) -> Result<Pending, Failure> {
    let req = assistant::polish_request(p)?;
    need_ai(core)?;
    let action = if req.draft_text.trim().is_empty() { "write" } else { &req.action };
    let of = |action: &str| ANSWERS.polish.iter().find(|entry| entry.action == action);
    let entry = of(action).or_else(|| of("")).ok_or("no answer")?;
    let html = paragraphs(&entry.text);
    let answer = AiPolishResponse {
        revised_subject: entry.subject.clone(),
        revised_html: html.clone(),
        revised_text: entry.text.clone(),
        change_summary: entry.summary.clone(),
    };
    write(p, html, serde_json::to_value(answer)?, on_text)
}

fn ask(core: &Core, p: &Params, on_text: OnText) -> Result<Pending, Failure> {
    let (text, question) = (p.text("text")?, p.text("question")?);
    if text.trim().is_empty() || question.trim().is_empty() {
        return Err(AiFailure::new(AiFailureKind::TooLong, "请选择邮件文字并输入问题").into());
    }
    need_ai(core)?;
    let message = p.maybe("contextMessageId")?.unwrap_or_default();
    let fits = |entry: &&Question| {
        entry.about.as_deref().is_none_or(|about| about == conversation(&message)) && question.trim().starts_with(&entry.starts)
    };
    let answer = &ANSWERS.questions.iter().find(fits).ok_or("no answer")?.answer;
    write(p, answer.clone(), Value::String(answer.clone()), on_text)
}

/// Plain text as the HTML of a letter, as the mail code makes it.
fn paragraphs(text: &str) -> String {
    let paragraph = |part: &str| format!("<p>{}</p>", escape(part.trim()).replace('\n', "<br/>"));
    text.trim().split("\n\n").map(paragraph).collect()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// ---- Settings ----

/// The services of someone who has set them all up. The keys stay in this process.
pub fn set_up(core: &Core) -> Result<(), Failure> {
    let AiConfig { provider_preset, base_url, model, .. } = AiConfig::default();
    core.save_ai_config(SaveAiConfigRequest {
        enabled: true,
        provider_preset,
        base_url,
        model,
        auto_analyze_phishing: true,
        api_key: Some("sample-key".into()),
        extra_body: None,
        thinking_enabled: Some(false),
    })?;
    core.save_sample_decision_config(serde_json::from_value(json!({
        "enabled": true, "provider": "jev", "baseUrl": "", "model": "", "protocol": "",
        "reply": true, "categories": true, "sendCheck": true, "phishing": true, "apiKey": "sample-key",
    }))?)?;
    core.save_translation_config(serde_json::from_value(json!({ "provider": "bing" }))?)?;
    Ok(())
}

/// How long a service takes to answer a test.
const TEST: Duration = Duration::from_millis(800);

fn refuses(key: Option<&str>) -> bool {
    key.is_some_and(|key| key.trim() == "wrong")
}

fn tested(model: &str, key: Option<&str>) -> Answer {
    let (ok, message) = match refuses(key) {
        false => (true, format!("连接成功（模型：{}）", model.trim())),
        true => (false, "AI 服务不认这个密钥，可能填错了或已失效".to_owned()),
    };
    Ok(json!({ "ok": ok, "message": message, "detail": "", "latencyMs": TEST.as_millis() as u64 }))
}

fn test_ai(_: &Core, p: &Params) -> Result<Pending, Failure> {
    let req: SaveAiConfigRequest = p.get("req")?;
    Ok(Box::pin(async move {
        sleep(TEST).await;
        tested(&req.model, req.api_key.as_deref())
    }))
}

fn test_sorting(_: &Core, p: &Params) -> Result<Pending, Failure> {
    let req: SaveDecisionConfigRequest = p.get("req")?;
    Ok(Box::pin(async move {
        sleep(TEST).await;
        match decision_config_preview(&req) {
            Ok(config) => tested(&config.model, req.api_key.as_deref()),
            Err(problem) => Ok(json!({ "ok": false, "message": problem, "detail": "", "latencyMs": 0 })),
        }
    }))
}

fn test_translation(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let req: SaveTranslationConfigRequest = p.get("req")?;
    let target = target_language(core, &req.target_language)?;
    Ok(Box::pin(async move {
        sleep(TEST).await;
        let ok = !refuses(req.api_key.as_deref());
        let sample = translated("Hello, your monthly invoice is ready to review.", &target);
        let name = provider_display_name(&req.provider);
        Ok(json!({
            "ok": ok,
            "translatedSample": if ok { sample } else { String::new() },
            "detectedLanguage": ok.then_some("en"),
            "message": if ok { format!("{name} 连接成功") } else { format!("{name} 不认这个密钥") },
            "latencyMs": TEST.as_millis() as u64,
        }))
    }))
}

// ---- Translation ----

/// The language to translate into; left open, it follows the app's own.
fn target_language(core: &Core, target: &str) -> Result<String, Failure> {
    match target.trim() {
        "" | "auto" => Ok(core.settings()?.language),
        target => Ok(target.to_owned()),
    }
}

fn translate(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let req: TranslateSegmentsRequest = p.with_defaults("req", json!({ "forceRefresh": false }))?;
    let provider = core.translation_config()?.provider;
    let target = target_language(core, &req.target_lang)?;
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(700)).await;
        let chinese = req.segments.iter().any(|segment| is_chinese(segment));
        Ok(json!({
            "translations": req.segments.iter().map(|segment| translated(segment, &target)).collect::<Vec<_>>(),
            "detectedLanguage": if chinese { "zh-CN" } else { "en" },
            "providerLabel": provider_display_name(&provider),
            "provider": provider,
            "fromCache": false,
        }))
    }))
}

/// Translates the text between the tags of `segment`. What the fixture does not know stays as it
/// is written.
fn translated(segment: &str, target: &str) -> String {
    let mut written = String::new();
    let mut rest = segment;
    while !rest.is_empty() {
        let tag = rest.starts_with('<').then(|| rest.find('>')).flatten();
        let end = match tag {
            Some(end) => end + 1,
            None => rest.char_indices().skip(1).find(|(_, c)| *c == '<').map_or(rest.len(), |(at, _)| at),
        };
        let (part, after) = rest.split_at(end);
        match tag {
            Some(_) => written += part,
            None => written += &translated_text(part, target),
        }
        rest = after;
    }
    written
}

fn translated_text(html: &str, target: &str) -> String {
    let text = mail_html::text(html).split_whitespace().collect::<Vec<_>>().join(" ");
    let known = || {
        ANSWERS.translations.iter().filter_map(|(english, chinese)| match target.get(..2)? {
            "zh" => Some((english, chinese)),
            "en" => Some((chinese, english)),
            _ => None,
        })
    };
    // A passage of a longer text gets the whole of it.
    let around = || known().filter(|(original, _)| text.chars().count() > 7 && original.contains(&text)).min_by_key(|(o, _)| o.len());
    match known().find(|(original, _)| **original == text).or_else(around) {
        Some((_, translation)) => {
            let start = html.len() - html.trim_start().len();
            let end = html.trim_end().len().max(start);
            format!("{}{}{}", &html[..start], escape(translation), &html[end..])
        }
        None => html.to_owned(),
    }
}

fn is_chinese(text: &str) -> bool {
    text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

// ---- Security ----

fn check_security(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let core = core.clone();
    let (id, language) = (p.text("messageId")?, p.maybe("language")?);
    let (refresh, use_ai) = (p.flag("forceRefresh")?, p.flag("useAi")?);
    Ok(Box::pin(async move {
        let verdict = core.analyze_email_security(&id, false, false, None).await?;
        if !use_ai && !refresh {
            return json(verdict);
        }
        if !use_ai {
            sleep(Duration::from_millis(600)).await;
            let health = domain_health(conversation(&id), verdict.domain_health.domain);
            return json(core.save_sample_domain_health(&id, health)?);
        }
        if !is_ready(&core.ai_config()?) {
            return Err("请先在设置 → AI 助手中启用并配置服务".into());
        }
        let language = language.map_or_else(|| core.settings().map(|settings| settings.language), Ok)?;
        if !refresh && verdict.ai_review.as_ref().is_some_and(|review| review.language == language) {
            return json(verdict);
        }
        sleep(Duration::from_millis(1200)).await;
        let notes = &ANSWERS.security_notes;
        let note = notes.get(&verdict.risk_level).unwrap_or(&notes["other"]);
        json(core.save_sample_security_note(&id, note, &language)?)
    }))
}

/// What DNS says about the sender's domain: everything, but for the two who are up to no good.
fn domain_health(conversation: &str, domain: String) -> DomainHealth {
    let (mail, policy) = (conversation != "phish", !matches!(conversation, "phish" | "j1"));
    DomainHealth {
        domain,
        punycode: None,
        has_mx: Some(mail),
        has_spf: Some(policy),
        dmarc_policy: policy.then(|| "reject".into()),
        dmarc_found: Some(policy),
        checked_live: true,
    }
}

/// Whether the mailbox's own server vouched for the sender's domain.
fn verify_sender(_: &Core, p: &Params) -> Result<Pending, Failure> {
    let id = p.text("messageId")?;
    Ok(Box::pin(async move {
        sleep(Duration::from_millis(800)).await;
        let forged = matches!(conversation(&id), "phish" | "j1");
        json(if forged { "providerDmarcFail" } else { "providerDmarcPass" })
    }))
}

// ---- To-dos ----

fn extract_todos(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, id) = (core.clone(), p.text("messageId")?);
    Ok(Box::pin(async move { todos::summary(find_todos(&core, vec![id]).await?) }))
}

/// Goes through the recent letters nobody has looked at for to-dos yet.
fn scan_todos(core: &Core, p: &Params) -> Result<Pending, Failure> {
    let (core, account) = (core.clone(), p.maybe("accountId")?);
    Ok(Box::pin(async move {
        let mut total = ExtractionSummary::default();
        loop {
            let letters = core.sample_todo_sources(account.as_deref())?;
            let done = find_todos(&core, letters).await?;
            if done.scanned == 0 {
                return todos::summary(total);
            }
            total.scanned += done.scanned;
            total.added += done.added;
        }
    }))
}

/// Stores the to-dos the fixture has for these letters.
async fn find_todos(core: &Core, letters: Vec<String>) -> Result<ExtractionSummary, Failure> {
    if !is_ready(&core.ai_config()?) {
        return Err("请先在设置 → AI 助手中启用并配置 API Key".into());
    }
    if letters.is_empty() {
        return Ok(ExtractionSummary::default());
    }
    sleep(Duration::from_millis(900)).await;
    let today = chrono::Local::now().date_naive();
    let due_on = |days: &i64| (today + chrono::TimeDelta::days(*days)).to_string();
    let mut done = ExtractionSummary { scanned: letters.len(), added: 0 };
    for id in &letters {
        let todos = ANSWERS.todos.get(conversation(id)).into_iter().flatten();
        let todos = todos.map(|(title, due)| (title.clone(), due.as_ref().map(due_on))).collect();
        done.added += core.insert_sample_todos(id, todos)?;
    }
    if done.added > 0 {
        core.announce_todos_changed();
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_name_their_conversation() {
        assert_eq!(conversation("me:th:otp"), "otp");
        assert_eq!(conversation("work:gmail:plan-4"), "plan");
        assert_eq!(conversation("me:local-sent:0b1c-77aa"), "0b1c-77aa");
        assert_eq!(conversation(""), "");
    }

    #[test]
    fn text_is_translated_between_its_tags() {
        assert_eq!(translated("Hi Yu'an,", "zh-CN"), "予安，你好：");
        assert_eq!(translated("<a i=\"0\">Review recent activity</a><br i=\"1\"> Norway", "zh-Hant"), "<a i=\"0\">查看最近的活动</a><br i=\"1\"> 挪威");
        assert_eq!(translated("附件是更新后的方案，第三页的时间线改过了，麻烦周四前看一眼。", "en"), "The attachment is the updated plan. The timeline on page three has changed, so please take a look before Thursday.");
        // Half a letter gets the letter, a word nothing; neither does an unknown language or text.
        assert_eq!(translated("we should lock the cover", "zh-CN"), "还有一件事：印厂 1 月 2 日开始放假，所以封面最好在节前定下来。");
        for (text, target) in [("the", "zh-CN"), ("Norway", "ja"), ("a &lt; b", "zh-CN"), ("1 < 2", "en"), ("", "en"), ("挪威", "zh-CN")] {
            assert_eq!(translated(text, target), text);
        }
    }

    #[test]
    fn every_reply_comes_in_four_versions() {
        for (conversation, intents) in &ANSWERS.replies {
            assert!(intents.values().all(|texts| texts.len() == 4), "{conversation}");
        }
        assert!(["confirm", "followup", "thanks", "decline"].iter().all(|intent| ANSWERS.replies["any"].contains_key(*intent)));
        assert!(ANSWERS.security_notes.contains_key("other"));
    }

    #[test]
    fn a_letter_is_written_in_paragraphs() {
        assert_eq!(paragraphs("陈禾：\n\n1. A & B\n2. <C>\n"), "<p>陈禾：</p><p>1. A &amp; B<br/>2. &lt;C&gt;</p>");
    }
}
