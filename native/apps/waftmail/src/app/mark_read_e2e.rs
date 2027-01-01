//! `--demo mark-read-e2e:<imap A>:<smtp A>:<imap B>:<smtp B>`: 全部已读 end to end, driven by
//! tests/mark_read_e2e.rs. On a new data directory the window adds two accounts on the test's
//! loopback servers and presses 全部已读 (app/list_view.rs) in one scope after another. After
//! each step it waits until the change has left `pending_ops` (sent to the servers), prints
//! `[mark-read-e2e] check <step>` and waits for the test, which looks at the flags on both
//! servers, to answer `ok` on stdin:
//!
//! 1. `account-inbox`: A's Inbox, A chosen in the account switcher: 已将 3 个会话标为已读;
//! 2. `undo`: its 撤销: those three unread again, the one read before still read;
//! 3. `label`: A's label "Projects": its two;
//! 4. `unified`: the Inbox of all mailboxes: both Inboxes, six;
//! 5. `nothing`: again: 没有未读邮件, and nothing sent;
//! 6. `opened`: B's label "Projects": its two opened one by one, the number beside it with them.

use std::time::{Duration, Instant};

use gpui::{AppContext, AsyncWindowContext, Context, WeakEntity, Window};

use super::WaftApp;

const PASSWORD: &str = "loopback-app-password";
/// The two mailboxes, as tests/mark_read_e2e.rs makes them.
const USERS: [&str; 2] = ["alpha@example.test", "beta@example.test"];

type Step<T> = Result<T, String>;

fn gone<E>(_: E) -> String {
    "the window closed".to_owned()
}

impl WaftApp {
    pub(super) fn mark_read_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ports: Vec<u16> = demo.split(':').skip(1).filter_map(|p| p.parse().ok()).collect();
        if ports.len() != 4 {
            println!("[mark-read-e2e] FAIL: usage --demo mark-read-e2e:<imap A>:<smtp A>:<imap B>:<smtp B>");
            std::process::exit(1);
        }
        let Some(core) = self.mailbox.core.clone().filter(|core| core.mail_started()) else {
            println!("[mark-read-e2e] FAIL: the mail code is not running (needs a new --data-dir)");
            std::process::exit(1);
        };
        if !self.mailbox.accounts.is_empty() {
            println!("[mark-read-e2e] FAIL: needs a new, empty --data-dir");
            std::process::exit(1);
        }
        cx.spawn_in(window, async move |this, cx| match run(&this, core, &ports, cx).await {
            Ok(()) => {
                println!("[mark-read-e2e] PASS");
                cx.update(|_, cx| cx.quit()).ok();
            }
            Err(e) => {
                println!("[mark-read-e2e] FAIL: {e}");
                std::process::exit(1);
            }
        })
        .detach();
    }
}

async fn wait_until(
    this: &WeakEntity<WaftApp>,
    cx: &mut AsyncWindowContext,
    what: &str,
    mut check: impl FnMut(&WaftApp) -> bool,
) -> Step<()> {
    let started = Instant::now();
    loop {
        if this.update(cx, |app, cx| {
            cx.notify();
            check(app)
        })
        .map_err(gone)?
        {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(60) {
            let state = this.update(cx, |app, _| window_state(app)).map_err(gone)?;
            return Err(format!("timed out waiting for {what} ({state})"));
        }
        cx.background_executor().timer(Duration::from_millis(50)).await;
    }
}

/// What the window showed when a wait gave up: the list, the Inbox counts and each account's
/// sync, so a failure on a CI runner says which part was still wrong.
fn window_state(app: &WaftApp) -> String {
    let unread: Vec<&str> = app.mailbox.threads.iter().filter(|t| t.unread).map(|t| t.subject.as_str()).collect();
    let counts: Vec<String> = app
        .mailbox
        .folders
        .iter()
        .filter(|f| f.unread > 0)
        .map(|f| format!("{}/{} {}", f.account_id, f.role, f.unread))
        .collect();
    let syncs: Vec<String> =
        app.mail.statuses.iter().map(|s| format!("{} {} pending {}", s.account_id, s.state, s.pending_ops_count)).collect();
    format!(
        "settled {}, {} rows, unread {unread:?}, 全部已读 offered {}, unread counts {counts:?}, syncs {syncs:?}",
        app.list_settled(),
        app.mailbox.threads.len(),
        app.can_mark_all_read()
    )
}

/// The change has reached the servers: nothing waits in `pending_ops`.
async fn wait_pushed(core: &waftmail_core::Core, cx: &mut AsyncWindowContext, what: &str) -> Step<()> {
    let started = Instant::now();
    loop {
        let core2 = core.clone();
        let left = cx.background_spawn(async move { core2.count_pending_ops(None) }).await.map_err(|e| e.message().to_owned())?;
        if left == 0 {
            return Ok(());
        }
        if started.elapsed() > Duration::from_secs(60) {
            return Err(format!("{what}: {left} changes still wait for the servers"));
        }
        cx.background_executor().timer(Duration::from_millis(100)).await;
    }
}

/// Says the step is done and waits for the test's answer about the servers.
async fn checkpoint(cx: &mut AsyncWindowContext, step: &str) -> Step<()> {
    println!("[mark-read-e2e] check {step}");
    let answer = cx
        .background_spawn(async move {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).map(|_| line)
        })
        .await
        .map_err(|e| e.to_string())?;
    match answer.trim() {
        "ok" => Ok(()),
        other => Err(format!("after {step} the servers are wrong: {other}")),
    }
}

/// Presses 全部已读 and waits for its toast (each step's says something different).
async fn mark_all(this: &WeakEntity<WaftApp>, cx: &mut AsyncWindowContext, toast: &str) -> Step<()> {
    let (offered, dots) = this
        .update(cx, |app, cx| {
            let offered = app.can_mark_all_read();
            app.mark_all_read(cx);
            // The dots clear at once.
            (offered, app.mailbox.threads.iter().filter(|t| t.unread).count())
        })
        .map_err(gone)?;
    if !offered && toast != "没有未读邮件" {
        return Err(format!("全部已读 was not offered before {toast}"));
    }
    if dots != 0 {
        return Err(format!("{dots} unread dots left right after 全部已读"));
    }
    let toast = toast.to_owned();
    wait_until(this, cx, &format!("the toast {toast}"), |app| app.toast_titles().contains(&toast)).await?;
    println!("[mark-read-e2e] toast: {toast}");
    Ok(())
}

async fn run(this: &WeakEntity<WaftApp>, core: waftmail_core::Core, ports: &[u16], cx: &mut AsyncWindowContext) -> Step<()> {
    use waftmail_core::models::{AddPasswordAccountRequest, ProviderKind, ServerConfig};
    let update = |cx: &mut AsyncWindowContext, f: &mut dyn FnMut(&mut WaftApp, &mut Window, &mut Context<WaftApp>)| {
        this.update_in(cx, |app, window, cx| f(app, window, cx)).map_err(gone)
    };
    let mut ids = Vec::new();
    for (user, ports) in USERS.iter().zip(ports.chunks(2)) {
        let account = core
            .add_password_account(AddPasswordAccountRequest {
                provider: ProviderKind::CustomImap,
                email: (*user).into(),
                display_name: Some(user.split('@').next().unwrap_or(user).into()),
                password: PASSWORD.into(),
                color: None,
                server_config: ServerConfig {
                    imap_host: "127.0.0.1".into(),
                    imap_port: ports[0],
                    imap_tls: true,
                    pop3: None,
                    receive_only: false,
                    smtp_host: "127.0.0.1".into(),
                    smtp_port: ports[1],
                    smtp_tls: "tls".into(),
                    needs_imap_id: false,
                    oauth_client_id: None,
                    login_name: None,
                },
            })
            .await
            .map_err(|e| e.message().to_owned())?;
        ids.push(account.id);
    }
    let (a, b) = (ids[0].clone(), ids[1].clone());
    // Both Inboxes listed (four each), and A's label.
    wait_until(this, cx, "both Inboxes listed", |app| app.list_settled() && app.mailbox.threads.len() == 8).await?;
    let label = {
        let a = a.clone();
        let mut found = None;
        wait_until(this, cx, "A's label Projects", |app| {
            found = app.mailbox.folders.iter().find(|f| f.account_id == a && f.role == "label" && f.name == "Projects").map(|f| f.id.clone());
            found.is_some()
        })
        .await?;
        found.unwrap_or_default()
    };
    wait_pushed(&core, cx, "the start").await?;
    checkpoint(cx, "start").await?;

    // 1. A's Inbox.
    update(cx, &mut |app, window, cx| app.select_account(Some(a.clone()), window, cx))?;
    wait_until(this, cx, "A's Inbox", |app| app.list_settled() && app.mailbox.threads.len() == 4).await?;
    mark_all(this, cx, "已将 3 个会话标为已读").await?;
    wait_pushed(&core, cx, "A's Inbox").await?;
    wait_until(this, cx, "A's Inbox read again", |app| app.list_settled() && app.mailbox.threads.iter().all(|t| !t.unread)).await?;
    checkpoint(cx, "account-inbox").await?;

    // 2. 撤销.
    let pressed = this.update_in(cx, |app, window, cx| app.press_newest_toast_action(window, cx)).map_err(gone)?;
    if pressed.as_deref() != Some("撤销") {
        return Err(format!("the toast's button was {pressed:?}, not 撤销"));
    }
    wait_until(this, cx, "the undo written", |app| app.list_settled() && app.mailbox.threads.iter().filter(|t| t.unread).count() == 3)
        .await?;
    wait_pushed(&core, cx, "the undo").await?;
    checkpoint(cx, "undo").await?;

    // 3. A's label.
    update(cx, &mut |app, _, cx| app.select_folder("label", Some(label.clone()), cx))?;
    wait_until(this, cx, "A's label", |app| app.list_settled() && app.mailbox.threads.len() == 2).await?;
    mark_all(this, cx, "已将 2 个会话标为已读").await?;
    wait_pushed(&core, cx, "A's label").await?;
    checkpoint(cx, "label").await?;

    // 4. The Inbox of all mailboxes.
    update(cx, &mut |app, window, cx| app.select_account(None, window, cx))?;
    wait_until(this, cx, "the unified Inbox", |app| app.list_settled() && app.mailbox.threads.len() == 8).await?;
    mark_all(this, cx, "已将 6 个会话标为已读").await?;
    wait_pushed(&core, cx, "the unified Inbox").await?;
    wait_until(this, cx, "the unified Inbox read again", |app| {
        app.list_settled() && app.mailbox.threads.iter().all(|t| !t.unread) && !app.can_mark_all_read()
    })
    .await?;
    checkpoint(cx, "unified").await?;

    // 5. Nothing left: 全部已读 isn't offered; pressed anyway, it says so and sends nothing.
    mark_all(this, cx, "没有未读邮件").await?;
    wait_pushed(&core, cx, "nothing").await?;
    checkpoint(cx, "nothing").await?;

    // 6. B's label, its mail opened one after the other: the number beside it follows at once.
    let projects = |app: &WaftApp| {
        let mut labels = app.mailbox.folders.iter().filter(|f| f.account_id == b && f.role == "label" && f.name == "Projects");
        labels.next().map(|f| (f.id.clone(), f.unread))
    };
    let label = this.update(cx, |app, _| projects(app)).map_err(gone)?.map(|(id, _)| id).ok_or("B has no label Projects")?;
    update(cx, &mut |app, window, cx| app.select_account(Some(b.clone()), window, cx))?;
    update(cx, &mut |app, _, cx| app.select_folder("label", Some(label.clone()), cx))?;
    wait_until(this, cx, "B's label", |app| {
        app.list_settled() && app.mailbox.threads.len() == 2 && projects(app).is_some_and(|(_, unread)| unread == 2)
    })
    .await?;
    for left in [1, 0] {
        update(cx, &mut |app, _, cx| {
            let unread = app.mailbox.threads.iter().find(|t| t.unread).map(|t| t.id.clone());
            app.select_thread(&unread.unwrap_or_default());
            cx.notify();
        })?;
        wait_until(this, cx, &format!("{left} unread beside B's label"), |app| projects(app).is_some_and(|(_, unread)| unread == left))
            .await?;
    }
    wait_pushed(&core, cx, "the mail opened").await?;
    checkpoint(cx, "opened").await?;
    Ok(())
}
