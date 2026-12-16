//! The local Agent bridge in the window (`src-tauri/src/agent`, run by waftmail-core): what the
//! desktop's `run()` does for it, and the window's part of `draft open`.
//!
//! - At launch the socket starts if access was left on (`Bridge::restore`), and at quit it
//!   closes and its file goes (`Bridge::stop` on `RunEvent::Exit`).
//! - `draft open` opens the agent's draft in a compose window, as the desktop's
//!   `open_compose_window` does with the same payload (the stored draft, `mode` "reply"); a
//!   window already editing it comes forward. Compose windows tell the bridge which drafts
//!   they edit (compose::open_window), so an agent never rewrites one under the user.
//! - A draft an agent saved is announced as `waftmail://data-changed`, and the window reads
//!   the mailbox again (app/mail.rs). With the seeded sample mailbox the mail code doesn't
//!   run, so that event is listened to here.
//!
//! The command is `waftmail-native --data-dir DIR agent …` (main.rs); the Agent 访问 page
//! shows it with this window's data directory.

use gpui::{AppContext, Context, Window};

use super::WaftApp;

impl WaftApp {
    /// `agent::Bridge::restore` (the desktop's setup) and `stop` at quit, for the mail database.
    #[cfg(target_os = "macos")]
    pub(super) fn start_agent_bridge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use futures::StreamExt;
        let Some(core) = self.mailbox.core.clone() else { return };
        // `draft open`: the request comes from the bridge's thread; the window opens it.
        let (requests, mut opened) = futures::channel::mpsc::unbounded::<waftmail_core::AgentDraftOpen>();
        core.set_agent_compose_opener(Some(std::sync::Arc::new(move |request| {
            // A window that is gone drops the request, and the agent hears that it couldn't open.
            let _ = requests.unbounded_send(request);
        })));
        cx.spawn_in(window, async move |this, cx| {
            while let Some(request) = opened.next().await {
                if this.update_in(cx, |app, window, cx| app.open_agent_draft(request, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // The seeded sample mailbox runs no mail code, so nothing else listens for the event a
        // saved draft sends. Only while the socket is open: with access off the sample mailbox
        // behaves as it did before (its own commands' events stay unheard).
        if !core.mail_started() {
            let mut events = core.events();
            let listening = core.clone();
            cx.spawn_in(window, async move |this, cx| {
                while let Some(event) = events.next().await {
                    if let waftmail_core::MailEvent::DataChanged(_) = &event {
                        if !listening.agent_listening() {
                            continue;
                        }
                        if this.update_in(cx, |app, window, cx| app.on_mail_event(event, window, cx)).is_err() {
                            break;
                        }
                    }
                }
            })
            .detach();
        }
        // Once per run, as the desktop's setup restores it: a main window built again after
        // it was let go in the background (src/system/release.rs) keeps the socket as it is.
        static RESTORED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !RESTORED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let restoring = core.clone();
            cx.background_spawn(async move {
                if let Err(e) = restoring.restore_agent_bridge() {
                    eprintln!("[waftmail-native] could not restore Agent access: {e}");
                }
            })
            .detach();
        }
        cx.on_app_quit(move |_, _| {
            core.set_agent_compose_opener(None);
            core.stop_agent_bridge();
            async {}
        })
        .detach();
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn start_agent_bridge(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// `open_compose_window` with the agent's draft: `openCompose` of the stored request, as a
    /// reply (`mode` from the payload), without adding the signature again.
    #[cfg(target_os = "macos")]
    pub(super) fn open_agent_draft(&mut self, request: waftmail_core::AgentDraftOpen, window: &mut Window, cx: &mut Context<Self>) {
        use crate::compose::{ComposeMode, ComposePartial};
        let draft = match request.request() {
            Ok(draft) => draft,
            Err(e) => return request.opened(Err(e.message().to_owned())),
        };
        let mode = match request.mode() {
            Some("new") => ComposeMode::New,
            Some("replyAll") => ComposeMode::ReplyAll,
            Some("forward") => ComposeMode::Forward,
            _ => ComposeMode::Reply,
        };
        self.open_compose(ComposePartial { mode: Some(mode), ..ComposePartial::from_request(draft) }, None, window, cx);
        request.opened(Ok(()));
    }

    /// `--demo agent-e2e` (scripts/agent-e2e.sh): Agent 访问 opened, then driven by lines on
    /// standard input, through the page's own switches. Prints the page's state, the Drafts
    /// counts and the compose windows as they change, as `agent-e2e: …` lines.
    pub(super) fn agent_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        use futures::StreamExt;
        if demo != "agent-e2e" {
            return;
        }
        self.open_settings(None, window, cx);
        self.select_settings_page(super::settings::values::Page::Agent, window, cx);
        let (lines, mut commands) = futures::channel::mpsc::unbounded::<String>();
        std::thread::spawn(move || {
            for line in std::io::stdin().lines() {
                let Ok(line) = line else { break };
                if lines.unbounded_send(line).is_err() {
                    break;
                }
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(line) = commands.next().await {
                if this.update_in(cx, |app, window, cx| app.agent_demo_command(line.trim(), window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        // What the window shows, printed when it changes.
        cx.spawn_in(window, async move |this, cx| {
            let mut last = String::new();
            loop {
                cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
                let Ok(state) = this.update(cx, |app, cx| app.agent_demo_state(cx)) else { break };
                if state != last {
                    println!("agent-e2e: {state}");
                    last = state;
                }
            }
        })
        .detach();
    }

    fn agent_demo_state(&self, cx: &mut Context<Self>) -> String {
        let page = match &self.settings.agent.status {
            Some(s) => format!(
                "enabled={} account={} drafts={} listening={} saving={}",
                s.access.enabled,
                s.access.account_id.as_deref().unwrap_or("-"),
                s.access.allow_drafts,
                s.listening,
                self.settings.agent.saving
            ),
            None => "loading".to_owned(),
        };
        let drafts: u32 = self.mailbox.folders.iter().filter(|f| f.role == "drafts").map(|f| f.total).sum();
        let compose = cx.windows().iter().filter(|w| w.downcast::<crate::compose::ComposeWindow>().is_some()).count();
        let list: Vec<String> = self
            .mailbox
            .threads
            .iter()
            .take(3)
            .map(|t| format!("{}{}", t.subject, if t.is_draft { " [draft]" } else { "" }))
            .collect();
        format!("page {page} | drafts {drafts} | compose windows {compose} | {} {list:?}", self.folder)
    }

    fn agent_demo_command(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        use waftmail_core::AgentAccess;
        // What the page's switches send (settings/agent.rs): the chosen mailbox, or the first.
        let current = self.settings.agent.status.as_ref().map(|s| s.access.clone()).unwrap_or_default();
        let account = current.account_id.clone().or_else(|| self.mailbox.accounts.first().map(|a| a.id.clone()));
        let drafts = current.allow_drafts;
        match command {
            // The switches: 允许本机 Agent 访问 and 允许保存回复草稿.
            "on" => self.save_agent_access(AgentAccess { enabled: true, account_id: account, allow_drafts: drafts }, cx),
            "off" => self.save_agent_access(AgentAccess { enabled: false, account_id: account, allow_drafts: drafts }, cx),
            "drafts-on" => self.save_agent_access(AgentAccess { enabled: true, account_id: account, allow_drafts: true }, cx),
            "drafts-off" => self.save_agent_access(AgentAccess { enabled: true, account_id: account, allow_drafts: false }, cx),
            // 授权邮箱, by id.
            command if command.starts_with("account ") => self.choose_agent_account(command["account ".len()..].to_owned(), cx),
            // The page as it opens again.
            "reload" => self.load_agent_access(cx),
            "close-settings" => self.close_settings(window, cx),
            "drafts-folder" => self.select_folder("drafts", None, cx),
            // The compose windows closed, as their close button does once nothing is unsaved.
            "close-compose" => {
                for handle in cx.windows() {
                    if let Some(compose) = handle.downcast::<crate::compose::ComposeWindow>() {
                        let _ = compose.update(cx, |_, window, _| window.remove_window());
                    }
                }
            }
            "quit" => cx.quit(),
            other => println!("agent-e2e: unknown command {other:?}"),
        }
        cx.notify();
    }
}
