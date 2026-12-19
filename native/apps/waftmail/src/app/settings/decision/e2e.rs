//! `--demo triage-e2e:<imap>:<smtp>:<model>:<ack dir>`: the decision model end to end, driven
//! by tests/triage_e2e.rs against loopback servers only (a mailbox over the test's IMAP server,
//! a stand-in decision model speaking the chat interface). On a new data directory the window
//! adds the account, then, as a person would:
//!
//! 1. AI 与安全 › 决策模型: a model typed and not committed stays as typed and unsaved; 自定义
//!    chosen with a model typed before its save answers, which keeps both (#92); its address
//!    and model typed (saved as each field is left), a key the model refuses (Return: tested,
//!    refused), kept with 仍然保存, a key it accepts (tested as the field is left, saved), the
//!    model turned on;
//! 2. 补分拣 while the model refuses to sort: the pass stops, the banner says why; 重试 once
//!    it answers again: the earlier mail is sorted;
//! 3. the inbox: the badges, 待回复, the 分类 drop-down with its counts and a category chosen
//!    in it, 全部; a conversation filed under another category and marked 待回复 from its
//!    menu's 分类 submenu; the reader's tag corrected (待回复 taken off);
//! 4. a new mail sorted by itself as it arrives; the attachment check of drafts asked;
//! 5. the model turned off: the filters go.
//!
//! After each step it prints `[triage-e2e] step <name>: …` (what is saved, read back from the
//! core, and what the window shows) and waits for the test to answer by writing
//! `<ack dir>/<n>.ack`, so the test can read the database in between. The decision model's
//! events are printed as `[triage-e2e] event <name> <payload>` as they come.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use futures::StreamExt;
use gpui::{prelude::*, AsyncWindowContext, Context, Entity, WeakEntity, Window};
use waftmail_core::decision_model::{DECISION_BACKFILL, DECISION_STATUS};
use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};
use waftmail_core::MailEvent;

use super::super::field::{Field, FieldEvent};
use crate::app::menu::{Entry, Item};
use crate::app::settings::ai::AiPane;
use crate::app::triage::TriageAction;
use crate::app::{MenuAction, WaftApp};

const USER: &str = "triage@example.test";
const PASSWORD: &str = "loopback-app-password";
pub const CONTRACT: &str = "Can you review the contract?";
pub const INVOICE: &str = "Your invoice is ready";
pub const LUNCH: &str = "Lunch on Friday?";

type Run = Result<(), String>;

/// When the driver started, for the timing lines.
static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

struct Driver {
    this: WeakEntity<WaftApp>,
    acks: PathBuf,
    step: usize,
}

impl Driver {
    /// Prints the step and waits for the test's answer.
    async fn step(&mut self, name: &str, report: String, cx: &mut AsyncWindowContext) -> Run {
        self.step += 1;
        println!("[triage-e2e] step {name}: {report}");
        let ack = self.acks.join(format!("{}.ack", self.step));
        let started = Instant::now();
        while !ack.exists() {
            if started.elapsed() > Duration::from_secs(60) {
                return Err(format!("the test did not answer step {name}"));
            }
            cx.background_executor().timer(Duration::from_millis(20)).await;
        }
        Ok(())
    }

    /// Polls `check` every 20 ms for up to `seconds`, the window drawn in between.
    async fn wait<T>(&self, what: &str, seconds: u64, cx: &mut AsyncWindowContext, mut check: impl FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>) -> Option<T>) -> Result<T, String> {
        let started = Instant::now();
        loop {
            let found = self
                .this
                .update_in(cx, |app, window, cx| {
                    cx.notify();
                    check(app, window, cx)
                })
                .map_err(|_| "the window closed".to_owned())?;
            if let Some(found) = found {
                return Ok(found);
            }
            if started.elapsed() > Duration::from_secs(seconds) {
                return Err(format!("timed out waiting for: {what}"));
            }
            cx.background_executor().timer(Duration::from_millis(20)).await;
        }
    }

    fn act<T>(&self, cx: &mut AsyncWindowContext, f: impl FnOnce(&mut WaftApp, &mut Window, &mut Context<WaftApp>) -> T) -> Result<T, String> {
        self.this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(|_| "the window closed".to_owned())
    }
}

impl WaftApp {
    pub(crate) fn decision_e2e(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        std::sync::LazyLock::force(&START);
        let mut parts = demo.splitn(5, ':').skip(1);
        let mut port = || parts.next().and_then(|p| p.parse::<u16>().ok());
        let (Some(imap), Some(smtp), Some(model)) = (port(), port(), port()) else {
            println!("[triage-e2e] FAIL: usage --demo triage-e2e:<imap>:<smtp>:<model>:<ack dir>");
            std::process::exit(1);
        };
        let Some(acks) = demo.splitn(5, ':').nth(4).map(PathBuf::from) else {
            println!("[triage-e2e] FAIL: no ack directory");
            std::process::exit(1);
        };
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[triage-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        // The decision model's events, as they come.
        let mut events = core.events();
        cx.background_spawn(async move {
            while let Some(event) = events.next().await {
                match event {
                    MailEvent::Other { name, payload } if name == DECISION_STATUS || name == DECISION_BACKFILL => {
                        println!("[triage-e2e] event {name} {payload}");
                    }
                    MailEvent::DataChanged(_) => println!("[triage-e2e] event data-changed"),
                    // When the mailbox synced (a separate prefix: the test reads `event` lines
                    // as the decision model's), for the timing of new mail.
                    MailEvent::SyncStatus(s) => println!("[triage-e2e] sync {} {} {:?}", s.state, s.detail, START.elapsed()),
                    _ => {}
                }
            }
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            let mut driver = Driver { this, acks, step: 0 };
            match run(&mut driver, core, imap, smtp, model, cx).await {
                Ok(()) => {
                    println!("[triage-e2e] PASS");
                    cx.update(|_, cx| cx.quit()).ok();
                }
                Err(e) => {
                    println!("[triage-e2e] FAIL: {e}");
                    std::process::exit(1);
                }
            }
        })
        .detach();
    }

    /// What is saved and what the page shows, on one line.
    fn decision_report(&self, cx: &Context<Self>) -> String {
        let saved = match &self.mailbox.core {
            Some(core) => core.decision_config().map(|c| {
                format!("saved {} {} {} {} enabled {} key {}", c.provider, c.base_url, c.model, c.protocol, c.enabled, c.has_api_key)
            }),
            None => Ok(String::new()),
        }
        .unwrap_or_else(|e| e.message().to_owned());
        let page = self.settings.decision.page.as_ref().map(|p| {
            format!(
                "page {} enabled {} fields [{}] [{}] key {} chars testing {} test {:?} saving {}",
                p.provider,
                p.enabled,
                p.address.read(cx).text(),
                p.model.read(cx).text(),
                p.key.read(cx).text().chars().count(),
                p.testing,
                p.test_result.as_ref().map(|r| format!("ok {} {}", r.ok, r.message)),
                p.saving,
            )
        });
        let (tone, line) = self.decision_status_line();
        format!(
            "{saved} | {} | status {tone:?} {line:?} failure {:?} backfilling {} | offered {:?} | toasts {:?}",
            page.unwrap_or_default(),
            self.decision_failure(),
            self.triage.backfilling,
            self.triage_offered(),
            self.toast_titles()
        )
    }

    /// The list as shown: each conversation with its badge and category.
    fn triage_rows(&self) -> String {
        let rows: Vec<String> = self
            .mailbox
            .threads
            .iter()
            .map(|t| format!("{}{} [{}]", t.subject, if self.reply_badges() && t.needs_reply { " +待回复" } else { "" }, t.triage_category.as_deref().unwrap_or("-")))
            .collect();
        format!("filter {:?} rows {}", self.effective_triage(), rows.join(" | "))
    }

    fn thread_with(&self, subject: &str) -> Option<String> {
        self.mailbox.threads.iter().find(|t| t.subject == subject).map(|t| t.id.clone())
    }

    fn listed(&self) -> Vec<String> {
        self.mailbox.threads.iter().map(|t| t.subject.clone()).collect()
    }
}

/// Whether the person's filing of a conversation has been saved: `set_thread_triage` keeps it
/// on the latest incoming message as a `user` decision. The list shows it at once
/// (`fileThreads`) and the save lands after, behind whatever else is being written (opening
/// the conversation marks it read), so a step waits for this before the test reads the
/// database.
fn filed_in_database(core: &waftmail_core::Core, thread_id: &str, category: &str, reply: f64) -> bool {
    let Ok(Some(thread)) = core.get_thread_detail(thread_id, false) else { return false };
    let Some(latest) = thread.messages.iter().rev().find(|m| !m.is_sent && !m.is_draft) else { return false };
    matches!(
        core.message_triage(&latest.id),
        Ok(Some(t)) if t.source == "user" && t.category.as_deref() == Some(category) && t.reply_p == Some(reply)
    )
}

/// The action of the entry labelled `label` (in a submenu too).
fn action_of(entries: &[Entry], label: &str) -> Option<MenuAction> {
    entries.iter().find_map(|e| match e {
        Entry::Item(Item { label: l, action, .. }) if l == label => Some(action.clone()),
        Entry::Item(Item { submenu: Some(sub), .. }) => action_of(sub, label),
        _ => None,
    })
}

fn settled(app: &WaftApp) -> bool {
    app.settings.decision.page.as_ref().is_some_and(|p| p.saving == 0 && !p.testing)
}

/// DecisionSettings.tsx after #92: what was typed and not committed, and a service just chosen,
/// outlast the reads and saves still on their way (mail-interactions.test.mjs, "a late initial
/// read preserves the selected decision service and pending edits"). The pane reads the
/// configuration as it is shown (`enter_decision_pane`), before it takes any input, so no first
/// read can land late here; what answers later is the save a choice starts, and it must change
/// neither the service chosen nor the model typed meanwhile. Ends with 自定义 chosen, its save
/// answered, and the model field empty again.
async fn pending_edits_survive(d: &Driver, core: &waftmail_core::Core, model_field: &Entity<Field>, cx: &mut AsyncWindowContext) -> Run {
    let stored = || core.decision_config().map(|c| (c.provider, c.model)).map_err(|e| e.message().to_owned());
    let shown = |app: &WaftApp, cx: &gpui::App| app.settings.decision.page.as_ref().map(|p| (p.provider.clone(), p.model.read(cx).text().to_owned(), p.saving));
    let before = stored()?;
    let provider = d.act(cx, |app, _, cx| shown(app, cx))?.ok_or("no decision page")?.0;
    // A model name typed, the field not left: shown as typed, nothing saved.
    d.act(cx, |_, _, cx| model_field.update(cx, |f, cx| f.set_text("unsaved-model", cx)))?;
    cx.background_executor().timer(Duration::from_millis(300)).await;
    let page = d.act(cx, |app, _, cx| shown(app, cx))?;
    if page != Some((provider.clone(), "unsaved-model".into(), 0)) || stored()? != before {
        return Err(format!("the typed model did not stay as typed and unsaved: page {page:?}, saved {:?} (was {before:?})", stored()?));
    }
    // 自定义 chosen (saved at once), then a model typed before that save has answered.
    d.act(cx, |app, _, cx| {
        model_field.update(cx, |f, cx| f.set_text("", cx));
        app.choose_decision_service("custom", cx);
        model_field.update(cx, |f, cx| f.set_text("edited-model", cx));
    })?;
    d.wait("自定义 saved while a model was being typed", 10, cx, |app, _, _| settled(app).then_some(())).await?;
    let page = d.act(cx, |app, _, cx| shown(app, cx))?;
    let saved = stored()?;
    if page != Some(("custom".into(), "edited-model".into(), 0)) || saved.0 != "custom" {
        return Err(format!("the save's answer overwrote the page: page {page:?}, saved {saved:?}"));
    }
    println!("[triage-e2e] pending edits kept: page {page:?}, saved {saved:?}");
    d.act(cx, |_, _, cx| model_field.update(cx, |f, cx| f.set_text("", cx)))?;
    Ok(())
}

async fn run(d: &mut Driver, core: waftmail_core::Core, imap: u16, smtp: u16, model: u16, cx: &mut AsyncWindowContext) -> Run {
    let url = format!("http://127.0.0.1:{model}/v1");
    core.add_password_account(AddPasswordAccountRequest {
        provider: ProviderKind::CustomImap,
        email: USER.into(),
        display_name: Some("Triage".into()),
        password: PASSWORD.into(),
        color: None,
        server_config: ServerConfig {
            imap_host: "127.0.0.1".into(),
            imap_port: imap,
            imap_tls: true,
            pop3: None,
            receive_only: false,
            smtp_host: "127.0.0.1".into(),
            smtp_port: smtp,
            smtp_tls: "tls".into(),
            needs_imap_id: false,
            oauth_client_id: None,
            login_name: None,
        },
    })
    .await
    .map_err(|e| e.message().to_owned())?;
    d.wait("the four mails listed", 60, cx, |app, _, _| (app.mailbox.threads.len() >= 4).then_some(())).await?;
    let report = d.act(cx, |app, _, _| format!("{} | offered {:?}", app.triage_rows(), app.triage_offered()))?;
    d.step("listed", report, cx).await?;

    // ---- 决策模型, set up as a person would.
    d.act(cx, |app, window, cx| app.open_settings(Some("ai"), window, cx))?;
    d.wait("the AI page", 10, cx, |app, _, _| app.settings.ai.page.is_some().then_some(())).await?;
    d.act(cx, |app, _, cx| app.set_ai_pane(AiPane::Decision, cx))?;
    let report = d.wait("the decision page", 10, cx, |app, _, cx| app.settings.decision.page.is_some().then(|| app.decision_report(cx))).await?;
    d.step("opened", report, cx).await?;

    let fields = d.act(cx, |app, _, _| app.settings.decision.page.as_ref().map(|p| (p.address.clone(), p.model.clone(), p.key.clone())))?;
    let (address, model_field, key) = fields.ok_or("no decision page")?;
    pending_edits_survive(d, &core, &model_field, cx).await?;
    d.wait("自定义 saved", 10, cx, |app, _, _| settled(app).then_some(())).await?;
    d.act(cx, |_, _, cx| {
        address.update(cx, |f, cx| f.set_text(&url, cx));
        address.update(cx, |_, cx| cx.emit(FieldEvent::Blurred));
    })?;
    d.wait("the address saved", 10, cx, |app, _, _| (settled(app) && app.triage.config.as_ref().is_some_and(|c| c.base_url == url)).then_some(())).await?;
    d.act(cx, |_, _, cx| {
        model_field.update(cx, |f, cx| f.set_text("mock-decision", cx));
        model_field.update(cx, |_, cx| cx.emit(FieldEvent::Blurred));
    })?;
    let report = d
        .wait("the model saved", 10, cx, |app, _, cx| {
            (settled(app) && app.triage.config.as_ref().is_some_and(|c| c.model == "mock-decision")).then(|| app.decision_report(cx))
        })
        .await?;
    d.step("custom", report, cx).await?;

    // A key the model refuses: Return tests it.
    d.act(cx, |_, _, cx| {
        key.update(cx, |f, cx| f.set_text("sk-e2e-bad", cx));
        key.update(cx, |_, cx| cx.emit(FieldEvent::Submitted));
    })?;
    let report = d
        .wait("the refused key's test", 30, cx, |app, _, cx| {
            app.settings.decision.page.as_ref().is_some_and(|p| p.test_result.is_some() && !p.testing).then(|| app.decision_report(cx))
        })
        .await?;
    d.step("refused", report, cx).await?;

    // 仍然保存.
    d.act(cx, |app, _, cx| app.keep_untested_decision_key(cx))?;
    let report = d
        .wait("the key kept", 10, cx, |app, _, cx| {
            (settled(app) && app.triage.config.as_ref().is_some_and(|c| c.has_api_key)).then(|| app.decision_report(cx))
        })
        .await?;
    d.step("kept", report, cx).await?;

    // A key it accepts: tested as the field is left, then saved.
    d.act(cx, |_, _, cx| {
        key.update(cx, |f, cx| f.set_text("sk-e2e-good", cx));
        key.update(cx, |_, cx| cx.emit(FieldEvent::Blurred));
    })?;
    let report = d
        .wait("the accepted key saved", 30, cx, |app, _, cx| {
            let page = app.settings.decision.page.as_ref()?;
            (page.test_result.as_ref().is_some_and(|r| r.ok) && settled(app) && page.key.read(cx).text().is_empty()).then(|| app.decision_report(cx))
        })
        .await?;
    d.step("accepted", report, cx).await?;

    // Turned on: the first pass (over new mail only) finds nothing to sort.
    d.act(cx, |app, window, cx| app.change_decision(|p| p.enabled = true, window, cx))?;
    let report = d
        .wait("on, and the first pass over", 30, cx, |app, _, cx| {
            let done = app.triage.status.as_ref().is_some_and(|s| !s.working && s.checked_at.is_some());
            (settled(app) && done && app.triage.config.as_ref().is_some_and(|c| c.enabled)).then(|| app.decision_report(cx))
        })
        .await?;
    d.step("enabled", report, cx).await?;

    // 补分拣 while the model refuses to sort (the test told it to).
    d.act(cx, |app, _, cx| app.toggle_backfill(cx))?;
    let report = d
        .wait("the pass over earlier mail stopped", 60, cx, |app, _, cx| {
            let failed = app.triage.status.as_ref().is_some_and(|s| !s.working && s.error.is_some());
            (failed && !app.triage.backfilling).then(|| app.decision_report(cx))
        })
        .await?;
    d.step("failure", report, cx).await?;

    // 重试 (the model answers again).
    d.act(cx, |app, _, cx| app.retry_sorting(cx))?;
    let report = d
        .wait("the earlier mail sorted", 60, cx, |app, _, cx| {
            let done = app.triage.status.as_ref().is_some_and(|s| !s.working && s.error.is_none() && s.decided > 0);
            let page = app.settings.decision.page.as_ref()?;
            (done && !app.triage.backfilling && !page.retrying).then(|| app.decision_report(cx))
        })
        .await?;
    d.step("retried", report, cx).await?;

    // ---- The inbox.
    d.act(cx, |app, window, cx| app.close_settings(window, cx))?;
    let report = d
        .wait("the badges", 30, cx, |app, _, _| {
            let contract = app.mailbox.threads.iter().find(|t| t.subject == CONTRACT)?;
            (contract.needs_reply && app.mailbox.threads.iter().all(|t| t.triage_category.is_some())).then(|| app.triage_rows())
        })
        .await?;
    d.step("badges", report, cx).await?;

    // 待回复, as its chip does.
    d.act(cx, |app, _, cx| app.set_triage_filter(Some("reply".into()), cx))?;
    let report = d.wait("only mail that waits for a reply", 20, cx, |app, _, _| (app.listed() == [CONTRACT]).then(|| app.triage_rows())).await?;
    d.step("reply filter", report, cx).await?;

    // 分类: the drop-down with its counts, then 账单与订单 chosen in it.
    d.act(cx, |app, window, cx| app.open_category_menu(window, cx))?;
    let report = d
        .wait("the counts", 20, cx, |app, _, _| {
            let counts = app.triage.counts.as_ref()?;
            let menu = app.menu.as_ref()?;
            let labels: Vec<String> = menu.entries.iter().filter_map(|e| if let Entry::Item(i) = e { Some(i.label.clone()) } else { None }).collect();
            Some(format!("counts reply {} {:?} entries {labels:?}", counts.reply, counts.categories))
        })
        .await?;
    d.step("dropdown", report, cx).await?;
    let receipt = d.act(cx, |app, _, _| app.menu.as_ref().and_then(|m| action_of(&m.entries, &app.lang.t("账单与订单"))))?.ok_or("no 账单与订单")?;
    d.act(cx, |app, window, cx| {
        app.menu = None;
        app.run_menu_action(receipt, window, cx);
    })?;
    let report = d.wait("only bills", 20, cx, |app, _, _| (app.listed() == [INVOICE]).then(|| app.triage_rows())).await?;
    d.step("category filter", report, cx).await?;

    // 全部.
    d.act(cx, |app, _, cx| app.clear_filters(cx))?;
    let report = d.wait("everything again", 20, cx, |app, _, _| (app.listed().len() == 4 && app.effective_triage().is_none()).then(|| app.triage_rows())).await?;
    d.step("cleared", report, cx).await?;

    // The invoice filed under 推广 and marked 待回复 from its menu's 分类 submenu.
    let invoice = d.act(cx, |app, _, _| app.thread_with(INVOICE))?.ok_or("no invoice")?;
    for label in ["推广", "待回复"] {
        let ids = vec![invoice.clone()];
        let action = d.act(cx, |app, _, _| action_of(&app.thread_menu_entries(ids), &app.lang.t(label)))?.ok_or(format!("no {label} in 分类"))?;
        if !matches!(action, MenuAction::Triage(TriageAction::File { .. })) {
            return Err(format!("{label} does not file: {action:?}"));
        }
        d.act(cx, |app, window, cx| app.run_menu_action(action, window, cx))?;
    }
    let report = d
        .wait("the invoice filed", 20, cx, |app, _, _| {
            let t = app.mailbox.threads.iter().find(|t| t.subject == INVOICE)?;
            (t.needs_reply && t.triage_category.as_deref() == Some("promotion")).then(|| app.triage_rows())
        })
        .await?;
    d.wait("the invoice's filing saved as the person's", 20, cx, |_, _, _| filed_in_database(&core, &invoice, "promotion", 1.0).then_some(())).await?;
    d.step("filed", report, cx).await?;

    // The reader's tag: 待回复 taken off the contract.
    let contract = d.act(cx, |app, _, _| app.thread_with(CONTRACT))?.ok_or("no contract")?;
    let id = contract.clone();
    d.act(cx, |app, _, cx| {
        app.select_thread(&id);
        cx.notify();
    })?;
    let id = contract.clone();
    d.wait("the tag in the reader", 30, cx, |app, _, cx| (app.reader.thread.as_ref().is_some_and(|v| v.thread_id == id) && app.triage_tag(&id, cx).is_some()).then_some(())).await?;
    let id = contract.clone();
    d.act(cx, |app, window, cx| app.open_tag_menu(id, window, cx))?;
    let action = d
        .act(cx, |app, _, _| app.menu.as_ref().filter(|m| m.trigger == Some(crate::app::triage::TAG_MENU)).and_then(|m| action_of(&m.entries, &app.lang.t("待回复"))))?
        .ok_or("no 待回复 in the tag's menu")?;
    d.act(cx, |app, window, cx| {
        app.menu = None;
        app.run_menu_action(action, window, cx);
    })?;
    let id = contract.clone();
    let report = d
        .wait("待回复 taken off", 20, cx, |app, _, cx| {
            let t = app.mailbox.threads.iter().find(|t| t.id == id)?;
            (!t.needs_reply).then(|| format!("{} | tag shown {}", app.triage_rows(), app.triage_tag(&id, cx).is_some()))
        })
        .await?;
    d.wait("the contract's 待回复 saved as the person's", 20, cx, |_, _, _| filed_in_database(&core, &contract, "people", 0.0).then_some(())).await?;
    d.step("tag", report, cx).await?;

    // A new mail (the test delivered it before answering): fetched in the background as the
    // desktop does (`background_sync`: the IDLE watcher at once, else the one-minute sync;
    // nothing pressed), then sorted as it arrives.
    let delivered = Instant::now();
    println!("[triage-e2e] delivered at {:?}", START.elapsed());
    let fetched = d.wait("the new mail fetched in the background", 90, cx, |app, _, _| app.mailbox.threads.iter().any(|t| t.subject == LUNCH).then_some(())).await;
    if fetched.is_err() {
        let statuses = d.act(cx, |app, _, _| format!("{:?}", app.mail.statuses.iter().map(|s| (s.state.clone(), s.detail.clone())).collect::<Vec<_>>()))?;
        return Err(format!("the new mail was not fetched within 90 s of its delivery (sync statuses {statuses})"));
    }
    println!("[triage-e2e] fetched after {:?}", delivered.elapsed());
    let report = d
        .wait("the new mail sorted", 90, cx, |app, _, _| {
            let t = app.mailbox.threads.iter().find(|t| t.subject == LUNCH)?;
            (t.needs_reply && t.triage_category.as_deref() == Some("people")).then(|| app.triage_rows())
        })
        .await?;
    println!("[triage-e2e] sorted after {:?}", delivered.elapsed());
    d.step("arrived", report, cx).await?;

    // 发送前查附件 (`decision_check_draft`), as the compose window asks it.
    let attached = core.decision_check_draft("Report".into(), "I've attached the report for Friday.".into()).await.map_err(|e| e.message().to_owned())?;
    let plain = core.decision_check_draft("Hi".into(), "See you tomorrow.".into()).await.map_err(|e| e.message().to_owned())?;
    d.step("draft check", format!("attached {attached:?} plain {plain:?}"), cx).await?;

    // Off: the filters go.
    d.act(cx, |app, _, cx| app.set_triage_filter(Some("reply".into()), cx))?;
    d.act(cx, |app, window, cx| app.open_settings(Some("ai"), window, cx))?;
    d.wait("the AI page", 10, cx, |app, _, _| app.settings.ai.page.is_some().then_some(())).await?;
    d.act(cx, |app, _, cx| app.set_ai_pane(AiPane::Decision, cx))?;
    d.wait("the decision page", 10, cx, |app, _, _| app.settings.decision.page.as_ref().is_some_and(|p| p.enabled).then_some(())).await?;
    d.act(cx, |app, window, cx| app.change_decision(|p| p.enabled = false, window, cx))?;
    let report = d
        .wait("off", 20, cx, |app, _, cx| {
            (settled(app) && app.triage.config.as_ref().is_some_and(|c| !c.enabled) && app.listed().len() == 5).then(|| format!("{} | {}", app.decision_report(cx), app.triage_rows()))
        })
        .await?;
    d.step("off", report, cx).await?;

    // Filed under 账单与订单 (as its 分类 menu files it), two switches turned one after the
    // other (the second save queued behind the first), and the app quit in the same moment,
    // nothing awaited in between: the test reads the database once the app has gone.
    let lunch = d.act(cx, |app, _, _| app.thread_with(LUNCH))?.ok_or("no lunch")?;
    let (send_check, phishing) = d.act(cx, |app, _, _| app.triage.config.as_ref().map(|c| (c.send_check, c.phishing)))?.ok_or("no stored config")?;
    d.act(cx, |app, window, cx| {
        app.file_threads(vec![lunch], Some("receipt".into()), None, cx);
        app.change_decision(|p| p.send_check = !send_check, window, cx);
        app.change_decision(|p| p.phishing = !phishing, window, cx);
    })?;
    println!("[triage-e2e] switched: sendCheck {} phishing {}", !send_check, !phishing);
    println!("[triage-e2e] filed, quitting");
    Ok(())
}
