//! `--demo settings-webdav…`: Settings › 账号 scrolled to the WebDAV 同步 card in one of its
//! states, for screenshots next to the app's (native/ui-reference/webdav-demos.ts answers the
//! app's commands with the same values and clicks its way there). The card is drawn from the
//! state set here and asks the core nothing (`frozen`); what its buttons do is covered by
//! `settings-webdav-e2e` (e2e.rs) against a loopback server.
//!
//! - `webdav`: not connected; `-form`, `-services`: 连接 pressed, 常用 WebDAV 服务 opened;
//!   `-busy`, `-error`, `-certificate`, `-waiting`, `-denied`: 连接并预览 pressed with the form
//!   filled, still running, refused, a home NAS's own certificate, macOS asking for local
//!   network access, macOS refusing it.
//! - `-preview`, `-preview-chosen`, `-preview-empty`: what connecting would do, a conflict
//!   decided, nothing to do.
//! - `-connected`, `-syncing`, `-issue`, `-conflict`, `-disconnect`: connected; 立即同步 running,
//!   the last sync's problem, 立即同步 finding a conflict, 断开连接 pressed.
//! - `-cred-…`: 加密同步邮箱登录凭据 on a connected card: `select`, `key` (a backup already on
//!   the folder), `backup` (the new recovery key), `update`, `on`, `unlock`, `preview`,
//!   `result`, `disable`, `pending` (a backup to retry).

use gpui::{Context, Window};
use waftmail_core::webdav::{
    WebDavAction, WebDavCertificate, WebDavChoice, WebDavCredentialBackup, WebDavCredentialOperation, WebDavCredentialOutcome,
    WebDavCredentialRestore, WebDavCredentialRow, WebDavCredentialStatus, WebDavPreview, WebDavPreviewItem, WebDavStatus,
    WebDavVersion,
};

use super::credentials::Step;
use super::super::WaftApp;
use super::LOCAL_NETWORK_DENIED;

pub const JIANGUOYUN: &str = "https://dav.jianguoyun.com/dav/WaftMail/";
pub const NAS: &str = "https://nas.local:5006/WaftMail/";
pub const USERNAME: &str = "alex@lumen.example";
pub const PASSWORD: &str = "app-password-1234";
pub const PASSPHRASE: &str = "correct horse battery";
/// 2026-05-14 01:42 UTC.
pub const SYNCED_AT: i64 = 1_778_722_920_000;
/// 2026-05-12 13:05:09 UTC.
pub const BACKED_UP_AT: i64 = 1_778_591_109_000;
/// 2027-03-09 UTC.
pub const CERTIFICATE_EXPIRES: i64 = 1_804_550_400_000;
pub const FINGERPRINT: &str = "444ddcd4f998da843425a3e043248484487600782867777c14acc2b2fe4a05a5";
pub const RECOVERY_KEY: &str = "wv1-r0ZYGZQaEg43xPuMPkYON_rSTBSaYCfVhx-chR6TU74";
const LOGIN_REFUSED: &str = "WebDAV 登录失败或没有文件夹权限";

fn lumen_local() -> WebDavVersion {
    WebDavVersion {
        display_name: "Lumen".into(),
        alias: "工作".into(),
        group: "Lumen".into(),
        color: "#e8590c".into(),
        signature: "Alex · Lumen".into(),
        incoming: Some("imap.lumen.example:993".into()),
        outgoing: Some("smtp.lumen.example:465".into()),
    }
}

fn lumen_cloud() -> WebDavVersion {
    WebDavVersion {
        display_name: "Lumen Studio".into(),
        alias: String::new(),
        group: "Lumen".into(),
        color: "#7048e8".into(),
        signature: String::new(),
        incoming: Some("imap.lumen.example:993".into()),
        outgoing: Some("smtp.lumen.example:587".into()),
    }
}

fn item(id: &str, email: &str, action: WebDavAction, keep_local_server: bool) -> WebDavPreviewItem {
    WebDavPreviewItem { id: id.into(), email: email.into(), action, keep_local_server, local: None, cloud: None }
}

/// What connecting this computer to a folder another one fills would do.
pub fn first_preview() -> WebDavPreview {
    WebDavPreview {
        token: "demo-preview".into(),
        items: vec![
            item("gmail/oauth/alex.chen@example.test", "alex.chen@example.test", WebDavAction::Upload, false),
            WebDavPreviewItem {
                local: Some(lumen_local()),
                cloud: Some(lumen_cloud()),
                ..item("customImap/password/alex@lumen.example", "alex@lumen.example", WebDavAction::Conflict, false)
            },
            item("customImap/password/mara@example.test", "mara@example.test", WebDavAction::Import, false),
            item("customImap/password/old@lumen.example", "old@lumen.example", WebDavAction::Update, true),
        ],
    }
}

/// What 立即同步 found: one mailbox changed here and removed elsewhere, one removed elsewhere.
pub fn sync_preview() -> WebDavPreview {
    WebDavPreview {
        token: "demo-sync".into(),
        items: vec![
            WebDavPreviewItem {
                local: Some(lumen_local()),
                cloud: None,
                ..item("customImap/password/alex@lumen.example", "alex@lumen.example", WebDavAction::Conflict, false)
            },
            item("customImap/password/old@lumen.example", "old@lumen.example", WebDavAction::StopSharing, false),
        ],
    }
}

fn row(id: &str, email: &str, outcome: WebDavCredentialOutcome) -> WebDavCredentialRow {
    WebDavCredentialRow { id: id.into(), email: email.into(), outcome }
}

impl WaftApp {
    pub(in crate::app::settings) fn webdav_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        if demo == "webdav-e2e" {
            return self.run_webdav_e2e(window, cx);
        }
        self.open_settings(Some("accounts"), window, cx);
        let connected = demo.starts_with("webdav-cred")
            || matches!(demo, "webdav-connected" | "webdav-syncing" | "webdav-issue" | "webdav-conflict" | "webdav-disconnect");
        let state = &mut self.settings.webdav;
        // Answers already asked for are dropped; nothing more is asked.
        state.generation += 1;
        state.frozen = true;
        state.mounted = true;
        state.status = Some(if connected {
            WebDavStatus {
                url: Some(JIANGUOYUN.into()),
                account_count: 2,
                last_synced_at: Some(SYNCED_AT),
                issue: (demo == "webdav-issue").then(|| LOGIN_REFUSED.into()),
            }
        } else {
            WebDavStatus::default()
        });
        let credentials = &mut state.credentials;
        credentials.status = Some(match demo {
            "webdav-cred-on" | "webdav-cred-disable" => {
                WebDavCredentialStatus { enabled: true, selected_ids: vec!["acct-work".into()], ..Default::default() }
            }
            "webdav-cred-pending" => WebDavCredentialStatus {
                enabled: true,
                selected_ids: vec!["acct-work".into()],
                operation: Some(WebDavCredentialOperation::Backup),
                ..Default::default()
            },
            _ => WebDavCredentialStatus::default(),
        });

        let typed = matches!(demo, "webdav-busy" | "webdav-error" | "webdav-certificate" | "webdav-waiting" | "webdav-denied");
        // The preview demos come from the form too (连接, then 连接并预览): 收起 stays.
        if demo.starts_with("webdav-preview") {
            self.settings.webdav.expanded = true;
        }
        if typed || matches!(demo, "webdav-form" | "webdav-services") {
            self.settings.webdav.expanded = true;
            self.webdav_form(window, cx);
        }
        if typed {
            let url = if matches!(demo, "webdav-busy" | "webdav-error") { JIANGUOYUN } else { NAS };
            if let Some(form) = self.settings.webdav.form.as_mut() {
                form.kept = [url, USERNAME, PASSWORD, PASSPHRASE].map(str::to_owned);
                for (field, text) in form.fields().into_iter().zip([url, USERNAME, PASSWORD, PASSPHRASE]) {
                    field.update(cx, |f, cx| f.set_text(text, cx));
                }
            }
        }
        let state = &mut self.settings.webdav;
        match demo {
            "webdav-services" => state.services_open = true,
            "webdav-busy" => state.busy = true,
            "webdav-error" => state.error = Some(LOGIN_REFUSED.into()),
            "webdav-certificate" => {
                state.certificate = Some(WebDavCertificate {
                    host: "nas.local".into(),
                    fingerprint: FINGERPRINT.into(),
                    name: Some("Waft Test NAS".into()),
                    expires: Some(CERTIFICATE_EXPIRES),
                })
            }
            "webdav-waiting" => {
                state.busy = true;
                state.asking_mac = true;
            }
            "webdav-denied" => state.error = Some(LOCAL_NETWORK_DENIED.into()),
            "webdav-preview" => state.preview = Some(first_preview()),
            "webdav-preview-chosen" => {
                state.preview = Some(first_preview());
                state.choices.insert("customImap/password/alex@lumen.example".into(), WebDavChoice::Cloud);
            }
            "webdav-preview-empty" => state.preview = Some(WebDavPreview { token: "demo-empty".into(), items: Vec::new() }),
            "webdav-syncing" => state.busy = true,
            "webdav-conflict" => state.preview = Some(sync_preview()),
            "webdav-disconnect" => state.disconnecting = true,
            _ => {}
        }
        let step = match demo {
            "webdav-cred-select" | "webdav-cred-key" => Some(Step::Select),
            "webdav-cred-backup" | "webdav-cred-update" => Some(Step::Backup),
            "webdav-cred-unlock" => Some(Step::Unlock),
            "webdav-cred-preview" => Some(Step::Preview),
            "webdav-cred-result" => Some(Step::Result),
            "webdav-cred-disable" => Some(Step::Disable),
            _ => None,
        };
        if step.is_some() {
            self.credential_start(step, window, cx);
        }
        let credentials = &mut self.settings.webdav.credentials;
        match demo {
            // The mailbox ticked, then 下一步: the folder already holds a backup.
            "webdav-cred-key" => {
                credentials.selected = vec!["acct-work".into()];
                credentials.key_required = true;
            }
            "webdav-cred-backup" => {
                credentials.backup = Some(WebDavCredentialBackup {
                    token: Some("demo-backup".into()),
                    recovery_key: Some(RECOVERY_KEY.into()),
                    replaces_other_device: false,
                })
            }
            "webdav-cred-update" => {
                credentials.backup =
                    Some(WebDavCredentialBackup { token: Some("demo-backup".into()), recovery_key: None, replaces_other_device: true })
            }
            "webdav-cred-preview" => {
                credentials.restore = Some(WebDavCredentialRestore {
                    token: Some("demo-restore".into()),
                    updated_at: BACKED_UP_AT,
                    rows: vec![
                        row("customImap/password/alex@lumen.example", "alex@lumen.example", WebDavCredentialOutcome::Ready),
                        row("customImap/password/mara@example.test", "mara@example.test", WebDavCredentialOutcome::MissingAccount),
                    ],
                })
            }
            "webdav-cred-result" => {
                credentials.result = vec![
                    row("customImap/password/alex@lumen.example", "alex@lumen.example", WebDavCredentialOutcome::Restored),
                    row("customImap/password/mara@example.test", "mara@example.test", WebDavCredentialOutcome::LoginFailed),
                ];
            }
            _ => {}
        }
        if demo == "webdav-opened" {
            // 连接 pressed once the page is drawn, as the reference does: the form scrolls
            // itself into view.
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(std::time::Duration::from_millis(300)).await;
                let _ = this.update_in(cx, |app, window, cx| app.webdav_toggle(window, cx));
            })
            .detach();
            cx.notify();
            return;
        }
        // The page scrolled down to the card, as the reference does.
        self.scroll_settings_to_bottom(window, cx);
        cx.notify();
    }
}
