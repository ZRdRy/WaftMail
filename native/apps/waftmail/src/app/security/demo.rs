//! The security card's screenshot demos in the sample mailbox (`--demo security-…`), the same
//! states ui-reference/security-demos.ts opens in the React window: the verdicts of
//! `native/fixtures/ui/security.json` (made by the desktop's local rules from synthetic
//! messages, see the test below) put on the open message, and the card's answers stubbed
//! (no mail core, no network).
//!
//! `security-<tone>` with tone `safe`, `caution` or `danger`, then optionally `-modal` (the
//! details open), `-spam` (这封移入垃圾's confirmation), `-consent` (AI 复核's consent question,
//! AI set up). `security-checking` (the local check under way), `security-hints` (the decision
//! model's hints on a safe mail, `-modal` too), `security-pass` (a caution verdict whose sender
//! domain verified), `security-fail` (a safe verdict whose sender domain failed), and
//! `security-list` (the list's shields).

use std::time::Duration;

use gpui::{Context, Window};
use waftmail_core::decision_model::{DecisionConfig, PhishingSignals};
use waftmail_core::models::{AiConfig, SecurityAnalysis, SenderDomainAuth};

use super::{Mount, WaftApp};

/// The verdicts the demos show (`native/fixtures/ui/security.json`).
const FIXTURE: &str = include_str!("../../../../../fixtures/ui/security.json");

#[derive(serde::Deserialize, serde::Serialize, Debug)]
pub(crate) struct Fixture {
    pub safe: SecurityAnalysis,
    pub caution: SecurityAnalysis,
    pub danger: SecurityAnalysis,
}

pub(crate) fn fixture() -> Fixture {
    serde_json::from_str(FIXTURE).expect("fixtures/ui/security.json")
}

/// What the card's requests answer in a demo.
#[derive(Clone, Default)]
pub(crate) struct Stub {
    /// The local check's verdict; `None`: it never answers (安全核验中…).
    pub analysis: Option<SecurityAnalysis>,
    pub auth: Option<SenderDomainAuth>,
    pub phishing: Option<PhishingSignals>,
}

impl Stub {
    pub fn analyze(&self, id: &str) -> Result<SecurityAnalysis, String> {
        let mut a = self.analysis.clone().ok_or_else(|| "本封邮件的风险检查暂不可用".to_owned())?;
        a.message_id = id.to_owned();
        Ok(a)
    }

    pub fn lookup(&self, id: &str) -> Result<SecurityAnalysis, String> {
        self.analyze(id)
    }

    pub fn review(&self, id: &str) -> Result<SecurityAnalysis, String> {
        self.analyze(id)
    }
}

/// The decision model as the hints demo has it: on, on this computer, only pointing out
/// phishing (no 待回复 or 分类 filters).
pub(crate) fn demo_decision() -> DecisionConfig {
    DecisionConfig {
        enabled: true,
        provider: "custom".into(),
        base_url: "http://127.0.0.1:8080/v1".into(),
        model: "decision-model".into(),
        protocol: "chat".into(),
        reply: false,
        categories: false,
        send_check: false,
        phishing: true,
        has_api_key: false,
    }
}

/// The hints demo's signals: two traits above the threshold, one below.
pub(crate) const DEMO_SIGNALS: PhishingSignals = PhishingSignals { urgent: 0.82, credentials: 0.91, impersonation: 0.4 };

/// AI as the consent demo has it: set up, automatic review off.
pub(crate) fn demo_ai() -> AiConfig {
    AiConfig {
        enabled: true,
        provider_preset: "deepseek".into(),
        base_url: "https://api.deepseek.com/v1".into(),
        model: "deepseek-flash".into(),
        auto_analyze_phishing: false,
        has_api_key: true,
        ..Default::default()
    }
}

/// The conversations the list demo flags (`securityRisk`).
pub(crate) const LIST_RISKS: [(&str, &str); 3] = [("t09", "danger"), ("t05", "caution"), ("t13", "caution")];

impl WaftApp {
    pub(in crate::app) fn security_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo.starts_with("security-e2e:") {
            return self.security_e2e(demo, window, cx);
        }
        let demo = demo.to_owned();
        let fx = fixture();
        let (tone, rest) = demo.trim_start_matches("security-").split_once('-').unwrap_or((demo.trim_start_matches("security-"), ""));
        let (analysis, stub) = match tone {
            "safe" => (Some(fx.safe.clone()), Stub { analysis: Some(fx.safe.clone()), ..Default::default() }),
            "caution" => (Some(fx.caution.clone()), Stub { analysis: Some(fx.caution.clone()), auth: Some(SenderDomainAuth::Unknown), ..Default::default() }),
            "danger" => (Some(fx.danger.clone()), Stub { analysis: Some(fx.danger.clone()), auth: Some(SenderDomainAuth::Unknown), ..Default::default() }),
            "pass" => (Some(fx.caution.clone()), Stub { analysis: Some(fx.caution.clone()), auth: Some(SenderDomainAuth::ProviderDmarcPass), ..Default::default() }),
            "fail" => (Some(fx.safe.clone()), Stub { analysis: Some(fx.safe.clone()), auth: Some(SenderDomainAuth::ProviderDmarcFail), ..Default::default() }),
            "hints" => (Some(fx.safe.clone()), Stub { analysis: Some(fx.safe.clone()), phishing: Some(DEMO_SIGNALS), ..Default::default() }),
            // The local check never answers.
            "checking" => (None, Stub::default()),
            "list" => (None, Stub::default()),
            _ => return,
        };
        self.security.stub = Some(stub);
        if tone == "hints" {
            self.security.decision = Some(demo_decision());
        }
        if rest == "consent" {
            self.settings.ai.config = Some(demo_ai());
        }
        if tone == "list" {
            for th in self.mailbox.threads.iter_mut().chain(self.mailbox.sample.iter_mut()) {
                th.security_risk = LIST_RISKS.iter().find(|(id, _)| *id == th.id).map(|(_, r)| (*r).to_owned());
            }
            self.security.stub = None;
            cx.notify();
            return;
        }
        // The opened conversation waits in `reader.pending` until its bodies are made, so the
        // verdict goes on once it is on screen; then the button is pressed, as a person would.
        let rest = rest.to_owned();
        let tone = tone.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let started = std::time::Instant::now();
            while started.elapsed() < Duration::from_secs(10) {
                let shown = this.update(cx, |app, _| app.demo_thread_shown()).unwrap_or(true);
                if shown {
                    break;
                }
                cx.background_executor().timer(Duration::from_millis(20)).await;
            }
            let _ = this.update(cx, |app, cx| app.store_demo_verdict(&tone, analysis, cx));
            if rest.is_empty() {
                return;
            }
            // Once the card has been drawn and its checks have run.
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let _ = this.update_in(cx, |app, window, cx| {
                let Some(mount) = app.demo_mount() else { return };
                match rest.as_str() {
                    "modal" => app.open_security_modal(mount, window, cx),
                    "spam" => app.handle_spam(&mount, true, window, cx),
                    "consent" => app.review_with_ai(&mount.id, window, cx),
                    _ => {}
                }
            });
        })
        .detach();
    }

    /// Whether the selected conversation is the one the reader shows.
    fn demo_thread_shown(&self) -> bool {
        let Some(selected) = self.selected_thread() else { return true };
        self.reader.thread.as_ref().is_some_and(|v| v.thread_id == selected.id && !v.cards.is_empty())
    }

    /// The verdict stored with the open conversation's messages, as the database would give
    /// it, and for `security-fail` the sender check of this version of the message that failed
    /// earlier.
    fn store_demo_verdict(&mut self, tone: &str, analysis: Option<SecurityAnalysis>, cx: &mut Context<Self>) {
        if let Some(view) = self.reader.thread.as_mut() {
            for card in view.cards.iter_mut() {
                card.msg.security_analysis = analysis.clone().map(|mut a| {
                    a.message_id = card.msg.id.clone();
                    a
                });
            }
        }
        if tone == "fail" {
            if let Some(card) = self.reader.thread.as_ref().and_then(|v| v.cards.last()) {
                let key = super::text::auth_key(&card.msg);
                self.security.checks.insert(
                    card.msg.id.clone(),
                    super::SenderChecks {
                        account_id: card.msg.account_id.clone(),
                        dns: false,
                        auth: Some((key, Some(SenderDomainAuth::ProviderDmarcFail))),
                    },
                );
            }
        }
        self.refresh_remote_images();
        cx.notify();
    }

    /// The open message's card as last drawn.
    fn demo_mount(&self) -> Option<Mount> {
        let id = self.reader.thread.as_ref()?.cards.last()?.msg.id.clone();
        self.mount_of(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use waftmail_core::models::{DomainHealth, MessageDetail};

    /// The demo message's sender (t09, `security@meridian.example`) with a synthetic body.
    fn message(html: &str, text: &str) -> MessageDetail {
        serde_json::from_value(serde_json::json!({
            "id": "t09-m1", "threadId": "t09", "accountId": "acct-personal", "rfcMessageId": "t09@example.test",
            "subject": "Meridian account unusual sign-in activity", "snippet": text,
            "from": { "name": "Meridian Security", "email": "security@meridian.example" },
            "to": [{ "name": "Alex Chen", "email": "alex.chen@example.test" }], "cc": [], "bcc": [],
            "date": 0, "isUnread": true, "isStarred": false, "isDraft": false, "bodyVersion": 1,
            "htmlBody": html, "textBody": text, "trackerCount": 0, "trackerVendors": [], "otpCode": null,
            "listUnsubscribe": null, "listUnsubscribePost": null, "attachments": [], "localState": null
        }))
        .unwrap()
    }

    fn health(mx: Option<bool>, spf: Option<bool>, dmarc: Option<&str>, found: Option<bool>) -> DomainHealth {
        DomainHealth {
            domain: "meridian.example".into(),
            punycode: None,
            has_mx: mx,
            has_spf: spf,
            dmarc_policy: dmarc.map(str::to_owned),
            dmarc_found: found,
            checked_live: true,
        }
    }

    /// What the desktop's local rules conclude about the demos' synthetic messages.
    fn verdicts() -> Fixture {
        let verdict = |msg: MessageDetail, health: DomainHealth| {
            let mut a = waftmail_core::mail_security::local_rules_verdict(&msg, health);
            a.analyzed_at = 0;
            a
        };
        let safe = verdict(
            message("<p>Hi Alex, your monthly security summary is ready. No action is needed.</p>", "Hi Alex, your monthly security summary is ready. No action is needed."),
            health(Some(true), Some(true), Some("reject"), Some(true)),
        );
        let caution_text = "We detected an unusual sign-in. Verify your account within 24 hours or it will be suspended. Confirm your password at http://45.83.12.7/verify";
        let caution = verdict(
            message(
                "<p>We detected an unusual sign-in. Verify your account within 24 hours or it will be suspended.</p><p>Confirm your password at <a href=\"http://45.83.12.7/verify\">http://45.83.12.7/verify</a></p>",
                caution_text,
            ),
            health(Some(true), Some(false), None, Some(false)),
        );
        let danger_text = "Urgent: your account will be suspended within 24 hours. Please provide the following details to keep access.\nUsername:\nPassword:\nVerification code:\nReview sign-in activity";
        let danger = verdict(
            message(
                "<p>Urgent: your account will be suspended within 24 hours. Please provide the following details to keep access.</p><p>Username:<br>Password:<br>Verification code:</p><p><a href=\"http://45.83.12.7/login\">Review sign-in activity</a></p>",
                danger_text,
            ),
            health(Some(false), None, None, None),
        );
        Fixture { safe, caution, danger }
    }

    /// The fixture is what the rules say (`WAFT_WRITE_FIXTURES=1` writes it again), one verdict
    /// of each risk level.
    #[test]
    fn the_fixture_is_the_rules_verdicts() {
        let made = verdicts();
        let found = |a: &SecurityAnalysis| (a.score, a.findings.iter().map(|f| f.id.clone()).collect::<Vec<_>>());
        assert_eq!(
            (made.safe.risk_level.as_str(), made.caution.risk_level.as_str(), made.danger.risk_level.as_str()),
            ("safe", "caution", "danger"),
            "scores and findings: {:?} {:?} {:?}",
            found(&made.safe),
            found(&made.caution),
            found(&made.danger),
        );
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/ui/security.json");
        let json = serde_json::to_string_pretty(&made).unwrap() + "\n";
        if std::env::var_os("WAFT_WRITE_FIXTURES").is_some() {
            std::fs::write(path, &json).unwrap();
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), json, "fixtures/ui/security.json is not what the rules say");
        assert_eq!(serde_json::to_value(fixture()).unwrap(), serde_json::to_value(&made).unwrap());
    }
}
