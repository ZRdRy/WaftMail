//! The reader's mail security, as SecurityCard.tsx has it: the card under a message's header
//! (a quiet pill, or an alert bar when the local rules found something), its details dialog
//! (risk score, the sender domain's records, the authentication of the sender, findings,
//! advice, the AI's opinion), the sender-domain check of an OAuth Gmail or Outlook message,
//! the domain records looked up once per message, AI review after consent, the decision
//! model's phishing hints (useDecisionPhishingHints), and moving one message to or out of Junk
//! with a confirmation and a 7-second undo.
//!
//! The card is reusable: whoever draws a message calls [`WaftApp::security_card`] with it (the
//! reader's cards, 逐封处理's card), and the card runs its checks as the React component's
//! effects do, after it was drawn ([`WaftApp::prepare_security`] at the start of each render,
//! `security_effects` after it). Its state lives as long as it is drawn, as a mounted
//! component's does; the sender checks and the domain lookups done are kept for the session
//! (`senderChecks`).
//!
//! AI review consent: the WebView kept the services agreed to in `localStorage`
//! (`waftmail.aiReviewConsent`); the native client keeps them in the UI-values store
//! ([`text::CONSENT_KEY`], `kv_settings` row `ui.aiReviewConsent`). The desktop app's value is
//! brought over once, on the first start, by crate::web_storage (not on Windows).

pub(crate) mod text;
pub(super) mod view;
mod demo;
// `--demo security-e2e`, for tests/security_e2e.rs.
mod e2e;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Instant;

use gpui::{AppContext, Context, FocusHandle, ScrollHandle, Window};
use waftmail_core::decision_model::{DecisionConfig, PhishingSignals};
use waftmail_core::models::{AiConfig, MessageDetail, SecurityAnalysis, SenderDomainAuth};

use super::confirm::ConfirmState;
use super::toast::ToastKind;
use super::{MenuAction, WaftApp};
use text::{Auth, Look};

/// What the card and its dialog ask of the window once confirmed (`MenuAction::Security`).
#[derive(Clone, Debug)]
pub(crate) enum SecurityAction {
    /// 移入垃圾邮件 in the confirmation: the message moved to Junk.
    Spam(String),
    /// 开始复核 in the consent question: the service remembered, then the review asked for.
    Consented(String),
    /// The 移入垃圾邮件 toast's 撤销.
    UndoSpam(String),
}

/// What a card was drawn with (SecurityCard's props), recorded as it is drawn.
#[derive(Clone, Debug)]
pub(crate) struct Mount {
    pub id: String,
    pub account_id: String,
    pub expanded: bool,
    pub is_spam: bool,
    pub is_draft: bool,
    pub subject: String,
    pub from_email: String,
    /// `authKey`: a sender check stands for this version of the message.
    pub auth_key: String,
    /// `message.securityAnalysis`, and as JSON (`useJsonStable`).
    pub initial: Option<SecurityAnalysis>,
    initial_json: String,
    /// `blockedTrackers` and `trackerVendors`.
    pub blocked: usize,
    pub vendors: Vec<String>,
    /// The key under which `useDefaultRemoteImages` keeps a risk checked only now.
    image_key: String,
}

impl Mount {
    // pub(crate): 逐封处理 asks which appearance its card's SecurityCard has (app/flow.rs).
    pub(crate) fn of(msg: &MessageDetail, expanded: bool, trackers: &(usize, Vec<String>)) -> Mount {
        Mount {
            id: msg.id.clone(),
            account_id: msg.account_id.clone(),
            expanded,
            is_spam: msg.is_spam,
            is_draft: msg.is_draft,
            subject: msg.subject.clone(),
            from_email: msg.from.email.clone(),
            auth_key: text::auth_key(msg),
            initial: msg.security_analysis.clone(),
            initial_json: serde_json::to_string(&msg.security_analysis).unwrap_or_default(),
            blocked: trackers.0,
            vendors: trackers.1.clone(),
            image_key: image_key(msg),
        }
    }
}

/// `useDefaultRemoteImages`' key: the message as its sender wrote it.
fn image_key(msg: &MessageDetail) -> String {
    serde_json::json!([msg.id, msg.body_version, msg.from.email, msg.from.name, msg.subject, msg.rfc_message_id]).to_string()
}

/// `senderChecks`: per message, for the session.
struct SenderChecks {
    account_id: String,
    /// The domain records were looked up (or are being looked up).
    dns: bool,
    /// The sender check started for a version of the message, and its answer.
    auth: Option<(String, Option<SenderDomainAuth>)>,
}

/// One drawn card's state (the component's `useState`s).
#[derive(Default)]
struct CardState {
    /// The inputs the check last started for (the effect's dependencies).
    ran: Option<String>,
    analysis: Option<SecurityAnalysis>,
    loading: bool,
    ai_loading: bool,
    ai_error: bool,
    moving: bool,
    /// `authCheck`: the sender check this card started, for a version of the message.
    auth_check: Option<(String, Auth)>,
    /// `request`: only the newest sender check's answer counts.
    ticket: u64,
    /// Bumped when the check starts over: what earlier ones answer is dropped (`cancelled`).
    generation: u64,
    /// The phishing hints' effect: (active, visible) it last ran for, and what it read
    /// (`getMessageTriage`'s phishing signals).
    hints_ran: Option<(bool, bool)>,
    hints: Option<Option<PhishingSignals>>,
    hints_generation: u64,
}

/// The details dialog, open for one message.
pub(crate) struct Modal {
    pub id: String,
    /// The card it was opened from, as last drawn.
    mount: Mount,
    opened: Instant,
    scroll: ScrollHandle,
    focus: FocusHandle,
    /// The button that has the focus (✕ when it opens, as Radix focuses the first), and
    /// whether the keyboard put it there (`:focus-visible`: its outline shows).
    pub(super) focused: text::Control,
    pub(super) keyboard: bool,
}

/// What the checks did, for the end-to-end run (each counts a request the app made).
#[derive(Clone, Debug, Default)]
pub(crate) struct Calls {
    pub local_checks: u32,
    pub lookups: Vec<String>,
    pub verifies: Vec<String>,
    pub triage_reads: Vec<String>,
    /// When each of `triage_reads` was asked for.
    pub triage_read_at: Vec<Instant>,
    pub reviews: u32,
    /// When each 已将这封邮件移入垃圾邮件 toast was shown.
    pub spam_toasts: Vec<Instant>,
}

impl SecurityState {
    /// `forgetAccounts`: the sender checks of removed mailboxes go.
    pub(crate) fn forget_accounts(&mut self, ids: &[String]) {
        self.checks.retain(|_, checks| !ids.contains(&checks.account_id));
    }
}

#[derive(Default)]
pub(crate) struct SecurityState {
    cards: HashMap<String, CardState>,
    checks: HashMap<String, SenderChecks>,
    /// Risks checked only now, for remote pictures (`useDefaultRemoteImages`' `checked`).
    checked: HashMap<String, (String, String)>,
    pub modal: Option<Modal>,
    /// The cards drawn by the render under way (cleared as it starts).
    mounts: RefCell<HashMap<String, Mount>>,
    queued: Cell<bool>,
    /// `decisionConfig`, read as a card is first drawn.
    decision: Option<DecisionConfig>,
    /// The services agreed to (`consentedAiServices`), read once.
    consent: Option<Vec<String>>,
    /// The answers of the screenshot demos without a mail core (app/security/demo.rs).
    stub: Option<demo::Stub>,
    pub calls: Calls,
}

/// The card's state as drawn: the component's state, or what its effect sets first.
pub(crate) struct CardModel {
    pub mount: Mount,
    pub analysis: Option<SecurityAnalysis>,
    pub loading: bool,
    pub ai_loading: bool,
    pub ai_error: bool,
    pub moving: bool,
    pub auth: Option<Auth>,
    pub hints: Vec<&'static str>,
    pub can_verify: bool,
    pub ai_enabled: bool,
}

impl CardModel {
    pub fn look(&self) -> Look {
        text::look(self.analysis.as_ref(), !self.hints.is_empty(), self.loading)
    }
}

/// What the effect does for these inputs: (analysis, check locally, review automatically).
fn effect_plan(mount: &Mount, ai: &AiConfig) -> (bool, bool) {
    let auto_ai = mount.expanded && !mount.is_spam && ai.enabled && ai.auto_analyze_phishing;
    let check_local = mount.expanded && mount.initial.is_none();
    (check_local, auto_ai)
}

impl WaftApp {
    /// At the start of each render: the cards drawn are recorded again, and the effects run
    /// after it (a card no longer drawn loses its state, as an unmounted component does).
    pub(super) fn prepare_security(&mut self, cx: &mut Context<Self>) {
        self.security.mounts.get_mut().clear();
        if !self.security.cards.is_empty() || self.security.modal.is_some() {
            self.queue_security_effects(cx);
        }
    }

    fn queue_security_effects(&self, cx: &mut Context<Self>) {
        if self.security.queued.replace(true) {
            return;
        }
        let me = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = me.update(cx, |app, cx| app.security_effects(cx));
        });
    }

    /// The effect's inputs (`[messageId, initialAnalysis, expanded, isSpam, aiConfig,
    /// language]`), with the AI settings as last read.
    fn effect_key(&self, mount: &Mount, ai: Option<&AiConfig>) -> String {
        let ai = serde_json::to_string(&ai).unwrap_or_default();
        format!("{}\u{1}{}\u{1}{}\u{1}{}\u{1}{:?}", mount.initial_json, mount.expanded, mount.is_spam, ai, self.lang)
    }

    /// SecurityCard for one message: `expanded` as the card is shown (a folded card of a
    /// conversation only shows what it has), `trackers` what the body's sanitizer blocked.
    /// Usable wherever a message is drawn (the reader, 逐封处理).
    pub(crate) fn security_card(
        &self,
        msg: &MessageDetail,
        expanded: bool,
        trackers: &(usize, Vec<String>),
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mount = Mount::of(msg, expanded, trackers);
        let key = self.effect_key(&mount, self.settings.ai.config.as_ref());
        if self.security.cards.get(&mount.id).and_then(|c| c.ran.as_deref()) != Some(key.as_str()) {
            self.queue_security_effects(cx);
        }
        self.security.mounts.borrow_mut().insert(mount.id.clone(), mount.clone());
        let model = self.card_model(mount);
        self.render_security_card(model, cx)
    }

    /// The card's state as drawn. A card drawn for the first time shows what its effect sets
    /// as it starts (安全核验中… while the local check runs), not a frame of the state before.
    pub(crate) fn card_model(&self, mount: Mount) -> CardModel {
        let ai = self.settings.ai.config.clone().unwrap_or_default();
        let account = self.mailbox.accounts.iter().find(|a| a.id == mount.account_id);
        let can_verify = !mount.is_draft && account.is_some_and(|a| text::account_can_verify(&a.provider, &a.auth_method));
        let card = self.security.cards.get(&mount.id);
        let backend = self.mailbox.core.is_some() || self.security.stub.is_some();
        let (analysis, loading, ai_loading, ai_error, moving, auth_check, hints) = match card {
            Some(c) => (c.analysis.clone(), c.loading, c.ai_loading, c.ai_error, c.moving, c.auth_check.clone(), c.hints.clone()),
            None => {
                let (check_local, auto_ai) = effect_plan(&mount, &ai);
                (mount.initial.clone(), check_local && backend, auto_ai && backend, false, false, None, None)
            }
        };
        let cached = self.security.checks.get(&mount.id).and_then(|c| c.auth.as_ref());
        let auth = match auth_check {
            Some((key, result)) if key == mount.auth_key => Some(result),
            _ => cached.filter(|(key, _)| *key == mount.auth_key).and_then(|(_, r)| r.map(Auth::Done)),
        };
        let modal_open = self.security.modal.as_ref().is_some_and(|m| m.id == mount.id);
        let visible = !mount.is_draft && (mount.expanded || modal_open);
        let hints = match hints {
            Some(signals) if visible && text::phishing_hints_active(self.security.decision.as_ref()) => {
                text::phishing_hints(signals.as_ref(), text::PHISHING_HINT_THRESHOLD)
            }
            _ => Vec::new(),
        };
        CardModel { mount, analysis, loading, ai_loading, ai_error, moving, auth, hints, can_verify, ai_enabled: ai.enabled }
    }

    /// The effects of the cards drawn, after the render: each card's check when its inputs
    /// changed, the sender check and domain lookup of a suspicious message, the phishing hints.
    fn security_effects(&mut self, cx: &mut Context<Self>) {
        self.security.queued.set(false);
        let mounts: HashMap<String, Mount> = self.security.mounts.borrow().clone();
        let before = (self.security.cards.len(), self.security.modal.is_some());
        self.security.cards.retain(|id, _| mounts.contains_key(id));
        self.security.checked.retain(|id, _| mounts.contains_key(id));
        if self.security.modal.as_ref().is_some_and(|m| !mounts.contains_key(&m.id)) {
            self.close_security_modal(None, cx);
        }
        let mut changed = before != (self.security.cards.len(), self.security.modal.is_some());
        if !mounts.is_empty() {
            let ai = self.ai_config();
            // The decision model's settings (the store's `decisionConfig`), read again when a
            // message is opened so a change made in Settings is seen; the sample window has none
            // (its demos set them).
            if let Some(core) = self.mailbox.core.as_ref() {
                if mounts.keys().any(|id| !self.security.cards.contains_key(id)) || self.security.decision.is_none() {
                    self.security.decision = core.decision_config().ok();
                }
            }
            for mount in mounts.values() {
                changed |= self.card_effects(mount, &ai, cx);
            }
            if let Some(modal) = self.security.modal.as_mut() {
                if let Some(mount) = mounts.get(&modal.id) {
                    modal.mount = mount.clone();
                }
            }
        }
        if changed {
            cx.notify();
        }
    }

    /// One card's effects; whether its state changed.
    fn card_effects(&mut self, mount: &Mount, ai: &AiConfig, cx: &mut Context<Self>) -> bool {
        let key = self.effect_key(mount, Some(ai));
        let backend = self.mailbox.core.is_some() || self.security.stub.is_some();
        let card = self.security.cards.entry(mount.id.clone()).or_default();
        let mut changed = false;
        if card.ran.as_deref() != Some(key.as_str()) {
            changed = true;
            card.ran = Some(key);
            card.generation += 1;
            card.analysis = mount.initial.clone();
            card.ai_error = false;
            let (check_local, auto_ai) = effect_plan(mount, ai);
            card.loading = check_local && backend;
            card.ai_loading = auto_ai && backend;
            if (check_local || auto_ai) && backend {
                self.start_check(mount, check_local, auto_ai, cx);
            }
        }
        changed |= self.hint_effects(mount, cx);
        // A suspicious message: its sender checked and its domain's records looked up, once.
        let Some(card) = self.security.cards.get(&mount.id) else { return changed };
        let suspicious = card.analysis.as_ref().is_some_and(|a| matches!(a.risk_level.as_str(), "caution" | "danger"));
        let domain_checked = card.analysis.as_ref().is_none_or(|a| a.domain_health.checked_live);
        if mount.expanded && suspicious && !mount.is_draft {
            let account = self.mailbox.accounts.iter().find(|a| a.id == mount.account_id);
            let can_verify = account.is_some_and(|a| text::account_can_verify(&a.provider, &a.auth_method));
            let checks = self.checks_for(&mount.id, &mount.account_id);
            let verify = can_verify && checks.auth.as_ref().map(|(k, _)| k) != Some(&mount.auth_key);
            let lookup = !domain_checked && !checks.dns;
            if lookup {
                checks.dns = true;
            }
            if verify {
                self.verify_sender(mount, true, cx);
                changed = true;
            }
            if lookup {
                self.lookup_domain_records(&mount.id, true, cx);
                changed = true;
            }
        }
        changed
    }

    /// `checksFor`: the session's record for a message (a new one if it moved account).
    fn checks_for(&mut self, id: &str, account_id: &str) -> &mut SenderChecks {
        let fresh = self.security.checks.get(id).is_none_or(|c| c.account_id != account_id);
        if fresh {
            self.security.checks.insert(id.to_owned(), SenderChecks { account_id: account_id.to_owned(), dns: false, auth: None });
        }
        self.security.checks.get_mut(id).expect("just inserted")
    }

    /// The local check of a message with no verdict yet, and the automatic AI review after
    /// it, for the card's current inputs.
    fn start_check(&mut self, mount: &Mount, check_local: bool, auto_ai: bool, cx: &mut Context<Self>) {
        let id = mount.id.clone();
        let Some(card) = self.security.cards.get(&id) else { return };
        let generation = card.generation;
        let image_key = mount.image_key.clone();
        let language = Some(super::settings::values::lang_tag(self.lang).to_owned());
        if check_local {
            self.security.calls.local_checks += 1;
        }
        if let Some(stub) = self.security.stub.clone() {
            // A demo without a verdict: the check never answers (安全核验中…).
            if check_local && stub.analysis.is_none() {
                return;
            }
            let local = if check_local { Some(stub.analyze(&id)) } else { None };
            self.local_checked(&id, generation, &image_key, local, cx);
            if auto_ai {
                self.auto_reviewed(&id, generation, Some(stub.analyze(&id)), cx);
            }
            return;
        }
        let Some(core) = self.mailbox.core.clone() else { return };
        cx.spawn(async move |this, cx| {
            let local = match check_local {
                true => Some(core.analyze_email_security(&id, false, false, None).await.map_err(|e| e.message().to_owned())),
                false => None,
            };
            let local_ok = local.as_ref().is_none_or(|r| r.is_ok());
            let _ = this.update(cx, |app, cx| app.local_checked(&id, generation, &image_key, local, cx));
            if auto_ai {
                // `fetchLocal.then(review)`: a local check that failed is no review either.
                let review = match local_ok {
                    true => Some(core.analyze_email_security(&id, false, true, language).await.map_err(|e| e.message().to_owned())),
                    false => None,
                };
                let _ = this.update(cx, |app, cx| app.auto_reviewed(&id, generation, review, cx));
            }
        })
        .detach();
    }

    /// The local check answered (`None`: nothing to check, the stored verdict stands).
    fn local_checked(
        &mut self,
        id: &str,
        generation: u64,
        image_key: &str,
        local: Option<Result<SecurityAnalysis, String>>,
        cx: &mut Context<Self>,
    ) {
        let Some(card) = self.security.cards.get_mut(id).filter(|c| c.generation == generation) else { return };
        card.loading = false;
        if let Some(Ok(res)) = local {
            if res.message_id == id {
                // `onLocalAnalysis`: an older message checked only now may load its pictures.
                self.security.checked.insert(id.to_owned(), (image_key.to_owned(), res.risk_level.clone()));
                card.analysis = Some(res);
                self.refresh_remote_images();
            }
        }
        cx.notify();
        self.queue_security_effects(cx);
    }

    /// The automatic AI review answered (`None`: the local check before it failed).
    fn auto_reviewed(&mut self, id: &str, generation: u64, review: Option<Result<SecurityAnalysis, String>>, cx: &mut Context<Self>) {
        let Some(card) = self.security.cards.get_mut(id).filter(|c| c.generation == generation) else { return };
        card.ai_loading = false;
        match review {
            Some(Ok(res)) if res.message_id == id => card.analysis = Some(res),
            Some(Ok(_)) => {}
            _ => card.ai_error = true,
        }
        cx.notify();
        self.queue_security_effects(cx);
    }

    /// Whether a message checked only now may load its remote pictures by default
    /// (`useDefaultRemoteImages` with its `checked` risk): with no stored verdict, not spam,
    /// 阻止远程图片 off, and found safe or merely worth caution.
    pub(super) fn checked_allows_remote_images(&self, msg: &MessageDetail, block_remote_images: bool) -> bool {
        msg.security_analysis.is_none()
            && !block_remote_images
            && !msg.is_spam
            && self
                .security
                .checked
                .get(&msg.id)
                .is_some_and(|(key, risk)| *key == image_key(msg) && matches!(risk.as_str(), "safe" | "caution"))
    }

    /// `useDecisionPhishingHints`: the decision model's findings read while the card is open
    /// (or its dialog), read once more 4 seconds later if it had none yet.
    fn hint_effects(&mut self, mount: &Mount, cx: &mut Context<Self>) -> bool {
        let active = text::phishing_hints_active(self.security.decision.as_ref());
        let modal_open = self.security.modal.as_ref().is_some_and(|m| m.id == mount.id);
        let visible = !mount.is_draft && (mount.expanded || modal_open);
        let Some(card) = self.security.cards.get_mut(&mount.id) else { return false };
        if card.hints_ran == Some((active, visible)) {
            return false;
        }
        card.hints_ran = Some((active, visible));
        card.hints_generation += 1;
        if active && visible {
            let generation = card.hints_generation;
            self.read_triage(mount.id.clone(), generation, true, cx);
        }
        true
    }

    fn read_triage(&mut self, id: String, generation: u64, again: bool, cx: &mut Context<Self>) {
        self.security.calls.triage_reads.push(id.clone());
        self.security.calls.triage_read_at.push(Instant::now());
        let stub = self.security.stub.clone();
        let core = self.mailbox.core.clone();
        cx.spawn(async move |this, cx| {
            let value = match (stub, core) {
                (Some(stub), _) => Some(stub.phishing),
                (None, Some(core)) => {
                    let task_id = id.clone();
                    let read = cx.background_executor().spawn(async move { core.message_triage(&task_id) }).await;
                    read.ok().map(|t| t.and_then(|t| t.phishing))
                }
                (None, None) => Some(None),
            };
            // A failed read changes nothing (`.catch(() => {})`).
            let Some(phishing) = value else { return };
            let retry = this
                .update(cx, |app, cx| {
                    let Some(card) = app.security.cards.get_mut(&id).filter(|c| c.hints_generation == generation) else { return false };
                    card.hints = Some(phishing);
                    cx.notify();
                    phishing.is_none() && again
                })
                .unwrap_or(false);
            // A message that has just arrived may not have been looked at yet.
            if retry {
                // `setTimeout(…, 4000)`: never before (a timer can go off early on Windows).
                crate::deadline::until(cx.background_executor(), std::time::Instant::now() + text::HINT_RETRY).await;
                let _ = this.update(cx, |app, cx| {
                    if app.security.cards.get(&id).is_some_and(|c| c.hints_generation == generation) {
                        app.read_triage(id.clone(), generation, false, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// `verifySender`: the message's original read from Gmail or Outlook and its sender
    /// domain's authentication checked on this computer. `quiet` keeps a failure to itself.
    fn verify_sender(&mut self, mount: &Mount, quiet: bool, cx: &mut Context<Self>) {
        let (id, key) = (mount.id.clone(), mount.auth_key.clone());
        let checks = self.checks_for(&mount.id, &mount.account_id);
        let kept = checks.auth.as_ref().filter(|(k, _)| *k == key).and_then(|(_, r)| *r);
        checks.auth = Some((key.clone(), kept));
        let Some(card) = self.security.cards.get_mut(&id) else { return };
        card.ticket += 1;
        let ticket = card.ticket;
        card.auth_check = Some((key.clone(), Auth::Pending));
        self.security.calls.verifies.push(id.clone());
        let answer: futures::future::BoxFuture<'static, Result<Option<SenderDomainAuth>, String>> =
            match (self.security.stub.clone(), self.mailbox.core.clone()) {
                (Some(stub), _) => Box::pin(async move { Ok(stub.auth) }),
                (None, Some(core)) => {
                    let fut = core.verify_sender_domain(&id);
                    Box::pin(async move { fut.await.map(Some).map_err(|e| e.message().to_owned()) })
                }
                (None, None) => Box::pin(async { Ok(None) }),
            };
        cx.spawn(async move |this, cx| {
            let result = answer.await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(result) => {
                        if let Some(checks) = app.security.checks.get_mut(&id) {
                            if let Some((_, r)) = checks.auth.as_mut().filter(|(k, _)| *k == key) {
                                *r = result;
                            }
                        }
                        if let Some(card) = app.security.cards.get_mut(&id).filter(|c| c.ticket == ticket) {
                            card.auth_check = result.map(|r| (key, Auth::Done(r)));
                        }
                    }
                    Err(e) => {
                        if let Some(card) = app.security.cards.get_mut(&id).filter(|c| c.ticket == ticket) {
                            card.auth_check = None;
                            if !quiet {
                                let text = app.lang.diagnostic(&e);
                                app.toast(ToastKind::Error, text, None, cx);
                            }
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// `lookupDomainRecords`: the sender domain's MX, SPF and DMARC records looked up again
    /// over the public resolvers, the verdict made again with them. `quiet` says nothing.
    fn lookup_domain_records(&mut self, id: &str, quiet: bool, cx: &mut Context<Self>) {
        let id = id.to_owned();
        if let Some(card) = self.security.cards.get_mut(&id) {
            card.loading = true;
        }
        self.security.calls.lookups.push(id.clone());
        let answer: futures::future::BoxFuture<'static, Result<SecurityAnalysis, String>> =
            match (self.security.stub.clone(), self.mailbox.core.clone()) {
                (Some(stub), _) => {
                    let id = id.clone();
                    Box::pin(async move { stub.lookup(&id) })
                }
                (None, Some(core)) => {
                    let fut = core.analyze_email_security(&id, true, false, None);
                    Box::pin(async move { fut.await.map_err(|e| e.message().to_owned()) })
                }
                (None, None) => {
                    let current = self.security.cards.get(&id).and_then(|c| c.analysis.clone());
                    Box::pin(async move { current.ok_or_else(|| "域名记录暂不可用".to_owned()) })
                }
            };
        cx.spawn(async move |this, cx| {
            let result = answer.await;
            let _ = this.update(cx, |app, cx| {
                let lang = app.lang;
                match result {
                    Ok(res) => {
                        let live = res.domain_health.checked_live;
                        if let Some(card) = app.security.cards.get_mut(&id).filter(|_| res.message_id == id) {
                            card.analysis = Some(res);
                        }
                        if !quiet {
                            match live {
                                true => app.toast(ToastKind::Success, lang.t("已查询发件域名记录"), None, cx),
                                false => app.toast(ToastKind::Info, lang.t("域名记录暂不可用"), None, cx),
                            }
                        }
                    }
                    Err(e) if !quiet => app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx),
                    Err(_) => {}
                }
                if let Some(card) = app.security.cards.get_mut(&id) {
                    card.loading = false;
                }
                cx.notify();
                app.queue_security_effects(cx);
            });
        })
        .detach();
    }

    /// The details dialog opened for a card.
    pub(super) fn open_security_modal(&mut self, mount: Mount, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.security.modal = Some(Modal {
            id: mount.id.clone(),
            mount,
            opened: Instant::now(),
            scroll: ScrollHandle::new(),
            focus,
            focused: text::Control::Close,
            keyboard: false,
        });
        // Its hints are read while it is open (`visible` includes `modalOpen`).
        self.security_effects(cx);
        cx.notify();
    }

    /// The details dialog's buttons as drawn for `m`, in Tab's order, with whether each can
    /// take the focus (a `disabled` button can't).
    pub(super) fn modal_controls(m: &CardModel) -> Vec<(text::Control, bool)> {
        use text::Control::*;
        let risky = m.analysis.as_ref().is_some_and(|a| a.risk_level == "danger" || a.risk_level == "caution");
        let mut controls = vec![(Close, true)];
        if m.analysis.is_some() && m.can_verify {
            controls.push((Verify, m.auth != Some(Auth::Pending)));
        }
        controls.push((Lookup, !m.loading));
        if !m.ai_enabled {
            controls.push((ConfigureAi, true));
        }
        controls.push((Review, !m.ai_loading));
        if risky && !m.mount.is_spam && !m.mount.is_draft {
            controls.push((Spam, !m.moving));
        }
        controls
    }

    /// The model the open dialog is drawn from.
    pub(super) fn modal_model(&self) -> Option<CardModel> {
        let modal = self.security.modal.as_ref()?;
        Some(self.card_model(self.mount_of(&modal.id).unwrap_or_else(|| modal.mount.clone())))
    }

    /// A press on one of the dialog's buttons (a click, or Enter or Space on the focused one).
    pub(super) fn press_modal_control(&mut self, control: text::Control, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.modal_model() else { return };
        if !Self::modal_controls(&m).contains(&(control, true)) {
            return;
        }
        match control {
            text::Control::Close => self.close_security_modal(Some(window), cx),
            text::Control::Verify => self.verify_sender(&m.mount, false, cx),
            text::Control::Lookup => self.lookup_domain_records(&m.mount.id, false, cx),
            text::Control::ConfigureAi => {
                self.close_security_modal(Some(window), cx);
                self.open_settings(Some("ai"), window, cx);
            }
            text::Control::Review => self.review_with_ai(&m.mount.id, window, cx),
            text::Control::Spam => self.handle_spam(&m.mount, true, window, cx),
        }
        cx.notify();
    }

    /// Keys in the dialog: Escape closes it; Tab and Shift-Tab move the focus round its
    /// buttons and never out of it (Radix's trapped `FocusScope`); Enter and Space press the
    /// focused button, as a browser does. Other keys go on to the window, as in the app.
    pub(super) fn security_modal_key_down(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = self.modal_model() else { return };
        let Some(modal) = self.security.modal.as_mut() else { return };
        match event.keystroke.key.as_str() {
            "escape" => {
                cx.stop_propagation();
                self.close_security_modal(Some(window), cx);
            }
            "tab" => {
                cx.stop_propagation();
                modal.focused = text::next_control(&Self::modal_controls(&m), modal.focused, event.keystroke.modifiers.shift);
                modal.keyboard = true;
                cx.notify();
            }
            "enter" | "space" if !event.keystroke.modifiers.modified() => {
                cx.stop_propagation();
                let focused = modal.focused;
                self.press_modal_control(focused, window, cx);
            }
            _ => {}
        }
    }

    /// The dialog closed; the focus goes back to the window when a window is at hand.
    pub(super) fn close_security_modal(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if self.security.modal.take().is_none() {
            return;
        }
        if let Some(window) = window {
            window.focus(&self.focus, cx);
        }
        self.queue_security_effects(cx);
        cx.notify();
    }

    /// The services agreed to (`consentedAiServices`).
    fn consented_services(&mut self) -> Vec<String> {
        if self.security.consent.is_none() {
            let saved = self.mailbox.core.as_ref().and_then(|core| core.ui_value(text::CONSENT_KEY).ok().flatten());
            self.security.consent = Some(text::parse_consent(saved.as_deref()));
        }
        self.security.consent.clone().unwrap_or_default()
    }

    /// `rememberAiReviewConsent`.
    fn remember_consent(&mut self, ai: &AiConfig) {
        let mut services = self.consented_services();
        let key = text::ai_service_key(&ai.base_url);
        if services.contains(&key) {
            return;
        }
        services.push(key);
        if let Some(core) = &self.mailbox.core {
            core.save_ui_value(text::CONSENT_KEY, &serde_json::to_string(&services).unwrap_or_default());
        }
        self.security.consent = Some(services);
    }

    /// AI 复核 / AI 深度复核 (`reviewWithAi`): AI set up first, the service agreed to once,
    /// then its opinion asked for.
    pub(super) fn review_with_ai(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let lang = self.lang;
        let ai = self.ai_config();
        if !ai.enabled {
            self.toast(ToastKind::Info, lang.t("请先在「设置 → AI 助手」启用并配置模型"), None, cx);
            self.close_security_modal(Some(window), cx);
            self.open_settings(Some("ai"), window, cx);
            return;
        }
        let consented = self.consented_services();
        if !text::has_ai_review_consent(&ai, &consented) {
            let state = ConfirmState {
                title: lang.t("将脱敏摘录用于 AI 复核？"),
                reason: text::consent_reason(lang),
                rows: vec![(lang.t("服务"), ai.base_url.clone()), (lang.t("模型"), ai.model.clone())],
                cancel: lang.t("返回邮件"),
                accept: lang.t("开始复核"),
                on_accept: MenuAction::Security(SecurityAction::Consented(id.to_owned())),
                focused: 0,
                keyboard: false,
                focus: cx.focus_handle(),
            };
            self.ask(state, window, cx);
            return;
        }
        self.run_review(id, cx);
    }

    fn run_review(&mut self, id: &str, cx: &mut Context<Self>) {
        let id = id.to_owned();
        if let Some(card) = self.security.cards.get_mut(&id) {
            card.ai_error = false;
            card.ai_loading = true;
        }
        self.security.calls.reviews += 1;
        let language = Some(super::settings::values::lang_tag(self.lang).to_owned());
        let answer: futures::future::BoxFuture<'static, Result<SecurityAnalysis, String>> =
            match (self.security.stub.clone(), self.mailbox.core.clone()) {
                (Some(stub), _) => {
                    let id = id.clone();
                    Box::pin(async move { stub.review(&id) })
                }
                (None, Some(core)) => {
                    let fut = core.analyze_email_security(&id, true, true, language);
                    Box::pin(async move { fut.await.map_err(|e| e.message().to_owned()) })
                }
                (None, None) => Box::pin(async { Err("请先在设置 → AI 助手中启用并配置服务".to_owned()) }),
            };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = answer.await;
            let _ = this.update(cx, |app, cx| {
                let lang = app.lang;
                match result {
                    Ok(res) => {
                        if let Some(card) = app.security.cards.get_mut(&id) {
                            card.analysis = Some(res);
                        }
                        app.toast(ToastKind::Success, lang.t("已获取 AI 复核意见"), None, cx);
                    }
                    Err(e) => {
                        if let Some(card) = app.security.cards.get_mut(&id) {
                            card.ai_error = true;
                        }
                        app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx);
                    }
                }
                if let Some(card) = app.security.cards.get_mut(&id) {
                    card.ai_loading = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// 这封移入垃圾 / 将这封邮件移入垃圾邮件 (asks first) and 这封移回收件箱 (`handleSpam`).
    pub(super) fn handle_spam(&mut self, mount: &Mount, spam: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.security.cards.get(&mount.id).is_some_and(|c| c.moving) {
            return;
        }
        if spam {
            let lang = self.lang;
            let state = ConfirmState {
                title: lang.t("将这封邮件移入垃圾邮件？"),
                reason: lang.t("此操作只影响下面这封邮件。"),
                rows: vec![(lang.t("主题"), mount.subject.clone()), (lang.t("发件人"), mount.from_email.clone())],
                cancel: lang.t("返回邮件"),
                accept: lang.t("移入垃圾邮件"),
                on_accept: MenuAction::Security(SecurityAction::Spam(mount.id.clone())),
                focused: 0,
                keyboard: false,
                focus: cx.focus_handle(),
            };
            self.ask(state, window, cx);
            return;
        }
        self.move_spam(mount.id.clone(), false, window, cx);
    }

    /// The message moved to Junk or back to the Inbox; the dialog closes, a move to Junk can be
    /// undone from its toast for 7 seconds.
    fn move_spam(&mut self, id: String, spam: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.security.cards.get_mut(&id) {
            card.moving = true;
        }
        let core = self.mailbox.core.clone();
        let task_id = id.clone();
        let task = cx.background_spawn(crate::app::saves::guarded(async move {
            match core {
                Some(core) => core.set_message_spam_with_report(&task_id, spam).map_err(|e| e.message().to_owned()),
                None => Ok(waftmail_core::RestoreReport::default()),
            }
        }));
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let lang = app.lang;
                match result {
                    Ok(report) => {
                        app.close_security_modal(Some(window), cx);
                        if spam {
                            let undo = (lang.t("撤销"), MenuAction::Security(SecurityAction::UndoSpam(id.clone())));
                            app.security.calls.spam_toasts.push(Instant::now());
                            app.toast_for(ToastKind::Success, lang.t("已将这封邮件移入垃圾邮件"), Some(undo), text::SPAM_TOAST, cx);
                        } else {
                            let title = app.restore_title(&report).unwrap_or_else(|| lang.t("已移出垃圾邮件"));
                            app.toast(ToastKind::Success, title, None, cx);
                        }
                        app.refresh_all(None, cx);
                    }
                    Err(e) => app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx),
                }
                if let Some(card) = app.security.cards.get_mut(&id) {
                    card.moving = false;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The 移入垃圾邮件 toast's 撤销: back where it was while the move is still held back.
    fn undo_spam(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(core) = self.mailbox.core.clone() else {
            let done = self.lang.t("已移出垃圾邮件");
            self.toast(ToastKind::Success, done, None, cx);
            return;
        };
        let task = cx.background_spawn(crate::app::saves::guarded(async move { core.undo_message_spam_with_report(&id).map_err(|e| e.message().to_owned()) }));
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let lang = app.lang;
                match result {
                    Ok(Some(report)) => {
                        app.refresh_all(None, cx);
                        let title = app.restore_title(&report).unwrap_or_else(|| lang.t("已移出垃圾邮件"));
                        app.toast(ToastKind::Success, title, None, cx);
                    }
                    Ok(None) => app.toast(ToastKind::Info, lang.t("撤销期已结束，可在垃圾邮件中恢复这封邮件。"), None, cx),
                    Err(e) => app.toast(ToastKind::Error, lang.diagnostic(&e), None, cx),
                }
            });
        })
        .detach();
    }

    pub(super) fn run_security_action(&mut self, action: SecurityAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            SecurityAction::Spam(id) => self.move_spam(id, true, window, cx),
            SecurityAction::Consented(id) => {
                let ai = self.ai_config();
                self.remember_consent(&ai);
                self.run_review(&id, cx);
            }
            SecurityAction::UndoSpam(id) => self.undo_spam(id, cx),
        }
    }

    /// The dialog's or the card's buttons need the card as drawn.
    fn mount_of(&self, id: &str) -> Option<Mount> {
        self.security
            .mounts
            .borrow()
            .get(id)
            .cloned()
            .or_else(|| self.security.modal.as_ref().filter(|m| m.id == id).map(|m| m.mount.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::text::Control::*;
    use super::*;
    use waftmail_core::models::DomainHealth;

    fn model(risk: Option<&str>) -> CardModel {
        let analysis = risk.map(|risk| SecurityAnalysis {
            message_id: "m".into(),
            risk_level: risk.into(),
            score: 0,
            summary: String::new(),
            sender_verdict: String::new(),
            domain_verdict: String::new(),
            recommendation: String::new(),
            findings: Vec::new(),
            domain_health: DomainHealth::default(),
            ai_review: None,
            analyzed_at: 0,
        });
        CardModel {
            mount: Mount {
                id: "m".into(),
                account_id: "a".into(),
                expanded: true,
                is_spam: false,
                is_draft: false,
                subject: String::new(),
                from_email: "billing@paypa1-security.example".into(),
                auth_key: String::new(),
                initial: analysis.clone(),
                initial_json: String::new(),
                blocked: 0,
                vendors: Vec::new(),
                image_key: String::new(),
            },
            analysis,
            loading: false,
            ai_loading: false,
            ai_error: false,
            moving: false,
            auth: None,
            hints: Vec::new(),
            can_verify: false,
            ai_enabled: true,
        }
    }

    /// The dialog's buttons in the order Tab meets them, as it draws them: 核验 only with a
    /// result and a Gmail / Outlook sign-in, 配置 AI only without AI, 移入垃圾 only for a risky
    /// mail outside Junk and Drafts; a button greyed out while its work runs.
    #[test]
    fn the_dialogs_buttons_are_the_ones_it_draws_in_order() {
        let safe = model(Some("safe"));
        assert_eq!(WaftApp::modal_controls(&safe), vec![(Close, true), (Lookup, true), (Review, true)]);

        let mut danger = model(Some("danger"));
        danger.can_verify = true;
        danger.ai_enabled = false;
        assert_eq!(
            WaftApp::modal_controls(&danger),
            vec![(Close, true), (Verify, true), (Lookup, true), (ConfigureAi, true), (Review, true), (Spam, true)]
        );

        danger.auth = Some(Auth::Pending);
        danger.loading = true;
        danger.ai_loading = true;
        danger.moving = true;
        assert_eq!(
            WaftApp::modal_controls(&danger),
            vec![(Close, true), (Verify, false), (Lookup, false), (ConfigureAi, true), (Review, false), (Spam, false)]
        );

        // No result yet: nothing to verify against; not known to be risky.
        let mut checking = model(None);
        checking.can_verify = true;
        assert_eq!(WaftApp::modal_controls(&checking), vec![(Close, true), (Lookup, true), (Review, true)]);

        let mut junk = model(Some("caution"));
        junk.mount.is_spam = true;
        assert_eq!(WaftApp::modal_controls(&junk), vec![(Close, true), (Lookup, true), (Review, true)]);
        let mut draft = model(Some("caution"));
        draft.mount.is_draft = true;
        assert_eq!(WaftApp::modal_controls(&draft), vec![(Close, true), (Lookup, true), (Review, true)]);
        assert_eq!(WaftApp::modal_controls(&model(Some("caution"))).last(), Some(&(Spam, true)));
    }
}
