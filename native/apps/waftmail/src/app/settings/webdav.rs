//! WebDAV 同步 on Settings › 账号 (`WebDavSettings.tsx`, with `WebDavCredentialSettings.tsx`
//! in credentials.rs): connecting a WebDAV folder (common services, the form, a home device's
//! own certificate to trust, macOS's local network prompt), the preview of what connecting or
//! syncing does (conflicts decided version by version), 立即同步, 断开连接, and the problem
//! of the last sync.
//!
//! Everything goes through the mail core (`waftmail_core::webdav`), which runs the desktop
//! app's own account sync: the encrypted file, its format, every check and message are the
//! desktop's, so both apps share one folder. Each step runs off the window's thread; the card
//! only waits for the answer. The window listens to account sync for as long as it runs
//! ([`WaftApp::watch_account_sync`]): when accounts or their 别名/分组 change it reads them
//! again (App.tsx's `onAccountSyncChanged`), and the card follows its status.
//!
//! The sample mailbox (`--seed`) runs no mail code; the card starts account sync for it on
//! first use, with credentials in memory.

pub mod card;
pub mod credentials;
pub mod dates;
pub mod demo;
mod e2e;

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::future::Future;

use futures::StreamExt;
use gpui::{Bounds, Focusable, Pixels, prelude::*, px, Context, Entity, Subscription, Task, Window};
use waftmail_core::icloud::{ICLOUD_CHANGED, TEMPLATES_CHANGED};
use waftmail_core::webdav::{
    WebDavCertificate, WebDavChoice, WebDavPreview, WebDavSetup, WebDavStatus, ACCOUNT_SYNC_CHANGED, LOCAL_NETWORK_WAITING,
    MAIL_CREDENTIAL_SYNC_CHANGED,
};
use waftmail_core::{Core, CredentialStore, MailEvent};

use super::WaftApp;
use crate::app::mail::controls::field_style;
use crate::app::MenuAction;
use crate::compose::input::{InputEvent, InputStyle, TextInput};

/// Answers the card meets with its own controls instead of plain text.
pub const UNTRUSTED_CERTIFICATE: &str = "这台设备使用自己签发的证书，需要确认后才能连接";
pub const LOCAL_NETWORK_DENIED: &str = "macOS 未允许 Waft 访问本地网络。请在“隐私与安全性 › 本地网络”中打开 Waft";

/// 常用 WebDAV 服务: name, folder address, guide, and whether 填入地址 is offered.
pub const SERVICES: [(&str, &str, &str, bool); 4] = [
    ("坚果云", "https://dav.jianguoyun.com/dav/WaftMail/", "https://help.jianguoyun.com/?p=2064", true),
    (
        "Koofr",
        "https://app.koofr.net/dav/Koofr/WaftMail/",
        "https://koofr.eu/help/koofr_with_webdav/how-do-i-connect-a-service-to-koofr-through-webdav/",
        true,
    ),
    (
        "Nextcloud",
        "https://cloud.example.com/remote.php/dav/files/USERNAME/WaftMail/",
        "https://docs.nextcloud.com/server/stable/user_manual/en/files/access_webdav.html",
        false,
    ),
    (
        "群晖 NAS",
        "https://nas.example.com:5006/WaftMail/",
        "https://kb.synology.com/en-global/DSM/tutorial/How_to_access_files_on_Synology_NAS_with_WebDAV",
        false,
    ),
];

/// The setup form's four fields (`WebDavSetup`), kept while the page is open.
pub struct SetupForm {
    pub url: Entity<TextInput>,
    pub username: Entity<TextInput>,
    pub password: Entity<TextInput>,
    pub passphrase: Entity<TextInput>,
    /// What each field held while the card wasn't busy (`readOnly={busy}` puts it back).
    kept: [String; 4],
    _events: Vec<Subscription>,
}

impl SetupForm {
    pub fn fields(&self) -> [&Entity<TextInput>; 4] {
        [&self.url, &self.username, &self.password, &self.passphrase]
    }

    fn setup(&self, cx: &gpui::App) -> WebDavSetup {
        WebDavSetup {
            url: self.url.read(cx).text().to_owned(),
            username: self.username.read(cx).text().to_owned(),
            password: self.password.read(cx).text().to_owned(),
            passphrase: self.passphrase.read(cx).text().to_owned(),
            certificate: None,
        }
    }
}

/// The card's state (`WebDavSettings`' `useState`s), from when the page mounts.
#[derive(Default)]
pub struct WebDavState {
    /// The page shows the card; bumped on every mount and unmount so a late answer for an
    /// earlier one is dropped (and its preview cancelled), as `mounted.current` does.
    pub mounted: bool,
    pub generation: u64,
    pub status: Option<WebDavStatus>,
    /// A first-run restore shortcut may arrive before the local connection status.
    setup_on_load: bool,
    pub expanded: bool,
    pub disconnecting: bool,
    pub preview: Option<WebDavPreview>,
    pub choices: BTreeMap<String, WebDavChoice>,
    pub busy: bool,
    /// The app's own message; translated where it is shown.
    pub error: Option<String>,
    pub certificate: Option<WebDavCertificate>,
    /// The certificate trusted for a folder address: (address, fingerprint).
    pub trusted: Option<(String, String)>,
    /// macOS is asking the person for local network access (`waftmail://local-network-waiting`).
    pub asking_mac: bool,
    /// 常用 WebDAV 服务 (`<details>`) open.
    pub services_open: bool,
    pub form: Option<SetupForm>,
    /// 加密同步邮箱登录凭据 (credentials.rs).
    pub credentials: credentials::CredentialState,
    /// The window's subscription to account sync's events.
    watcher: Option<Task<()>>,
    /// Screenshots (`--demo settings-webdav-…`): the card drawn as the reference shows it,
    /// without asking the core.
    pub frozen: bool,
    /// Where the setup form's button row (`setupActions`) was last drawn, in window
    /// coordinates: what scrolls into view when the form appears.
    pub(super) setup_actions: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Whether the last drawing of the card showed the setup form.
    pub(super) setup_drawn: Cell<bool>,
}

impl WebDavState {
    fn reveal_setup_if_disconnected(&mut self) {
        if self.setup_on_load && self.status.is_some() {
            self.setup_on_load = false;
            self.expanded = !self.connected();
        }
    }

    pub fn connected(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.url.is_some())
    }

    /// The setup form shows (`expanded && !connected && !preview`).
    pub fn show_setup(&self) -> bool {
        self.expanded && !self.connected() && self.preview.is_none()
    }

    /// A conflict without a version chosen holds 开始同步 back.
    pub fn waiting_for_choice(&self) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|p| p.items.iter().any(|i| i.action == waftmail_core::webdav::WebDavAction::Conflict && !self.choices.contains_key(&i.id)))
    }
}

/// What 连接并预览 or 信任并连接 came back with.
enum Connected {
    Preview(WebDavPreview),
    Certificate(WebDavCertificate),
}

impl WaftApp {
    // ------------------------------------------------------------------ the core

    /// The mail core with account sync running: started here for the sample mailbox, whose
    /// mail code doesn't run (credentials in memory, no automatic sync).
    pub(crate) fn webdav_core(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Core> {
        let core = self.mailbox.core.clone()?;
        if !core.account_sync_started() {
            if let Err(e) = core.start_account_sync(CredentialStore::Memory, false) {
                eprintln!("[waftmail-native] WebDAV account sync did not start: {e}");
                return None;
            }
        }
        self.watch_account_sync(&core, window, cx);
        Some(core)
    }

    /// Listens to account sync, over WebDAV and iCloud, for as long as the window runs (App.tsx's
    /// listeners): accounts and their settings read again when the sync changed them, and the
    /// cards told.
    pub(crate) fn watch_account_sync(&mut self, core: &Core, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.webdav.watcher.is_some() {
            return;
        }
        let mut events = core.events();
        self.settings.webdav.watcher = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                let MailEvent::Other { name, payload } = event else { continue };
                let ours = [ACCOUNT_SYNC_CHANGED, MAIL_CREDENTIAL_SYNC_CHANGED, LOCAL_NETWORK_WAITING, ICLOUD_CHANGED, TEMPLATES_CHANGED];
                if !ours.contains(&name.as_str()) {
                    continue;
                }
                if this.update_in(cx, |app, window, cx| app.on_account_sync_event(&name, &payload, window, cx)).is_err() {
                    break;
                }
            }
        }));
    }

    fn on_account_sync_event(&mut self, name: &str, payload: &serde_json::Value, window: &mut Window, cx: &mut Context<Self>) {
        match name {
            ACCOUNT_SYNC_CHANGED => {
                if payload.as_bool() == Some(true) {
                    // `refreshSyncedAccountSettings()` and `refreshAll()`.
                    if let Some(core) = &self.mailbox.core {
                        if let Ok(values) = core.settings() {
                            self.settings.values = values;
                        }
                    }
                    self.refresh_mailbox(None, window, cx);
                    self.reload_account_details(cx);
                }
                if self.settings.webdav.mounted {
                    self.load_webdav_status(cx);
                }
            }
            MAIL_CREDENTIAL_SYNC_CHANGED => {
                if self.settings.webdav.mounted {
                    self.load_credential_status(cx);
                }
            }
            LOCAL_NETWORK_WAITING => {
                if self.settings.webdav.mounted {
                    self.settings.webdav.asking_mac = payload.as_bool() == Some(true);
                }
            }
            ICLOUD_CHANGED => self.read_icloud(window, cx),
            TEMPLATES_CHANGED => crate::compose::forget_templates(),
            _ => {}
        }
        cx.notify();
    }

    // ------------------------------------------------------------------ mounting

    /// Reuse the normal preview and conflict decisions. Opening this shortcut never
    /// starts a sync or overwrites an existing WebDAV connection.
    pub(crate) fn open_webdav_from_gallery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_add_account(window, cx);
        self.open_settings(Some("accounts"), window, cx);
        self.webdav_form(window, cx);
        self.settings.webdav.setup_on_load = true;
        self.settings.webdav.reveal_setup_if_disconnected();
        self.scroll_settings_to_bottom(window, cx);
    }

    /// The page shows the card: its status and the credential backup's, read afresh.
    pub(crate) fn mount_webdav(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.settings.webdav;
        // Shown already (the page chosen again), or drawn for a screenshot.
        if state.frozen || state.mounted {
            return;
        }
        state.mounted = true;
        state.generation += 1;
        self.load_webdav_status(cx);
        self.load_credential_status(cx);
    }

    /// The page goes: what the card held goes with it, an open preview is cancelled.
    pub(crate) fn unmount_webdav(&mut self) {
        let core = self.mailbox.core.clone();
        let state = &mut self.settings.webdav;
        if let (Some(core), Some(preview)) = (&core, &state.preview) {
            core.cancel_webdav_preview(&preview.token);
        }
        if let (Some(core), Some(token)) = (&core, state.credentials.pending.take()) {
            core.cancel_webdav_credential_preview(&token);
        }
        let watcher = state.watcher.take();
        let generation = state.generation + 1;
        *state = WebDavState { watcher, generation, ..Default::default() };
    }

    /// `webdav_status`, off the window's thread.
    pub(crate) fn load_webdav_status(&mut self, cx: &mut Context<Self>) {
        if self.settings.webdav.frozen {
            return;
        }
        let Some(core) = self.mailbox.core.clone() else {
            self.settings.webdav.status = Some(WebDavStatus::default());
            return;
        };
        let generation = self.settings.webdav.generation;
        let task = cx.background_spawn(async move { core.webdav_status() });
        cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |app, cx| {
                let state = &mut app.settings.webdav;
                if state.generation != generation {
                    return;
                }
                match status {
                    Ok(status) => {
                        state.status = Some(status);
                        state.reveal_setup_if_disconnected();
                    }
                    Err(e) => {
                        state.setup_on_load = false;
                        state.error = Some(e.message().to_owned());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ the form

    fn webdav_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.webdav.form.is_some() {
            return;
        }
        // The inputs take the label's `text-[11.5px] font-medium` weight (Tailwind's preflight
        // has them inherit the font), at `text-[12px]`.
        let style = InputStyle { weight: gpui::FontWeight::MEDIUM, ..field_style(self.theme(), 12., 18.) };
        let make = |placeholder: &str, secret: bool, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let mut input = TextInput::new(placeholder.to_owned(), style, window, cx);
                input.secret = secret;
                // MACHINE_TEXT (the address is `type="url"`) and passwords: no spellcheck.
                input.spellcheck = false;
                input
            })
        };
        let url = make("https://", false, window, cx);
        let username = make("", false, window, cx);
        let password = make("", true, window, cx);
        let passphrase = make("", true, window, cx);
        // `maxLength`, `readOnly={busy}`, a new address forgets the certificate shown, Tab
        // goes through the form and Return submits it.
        let watch = |field: &Entity<TextInput>, slot: usize, max: usize, window: &mut Window, cx: &mut Context<Self>| {
            cx.subscribe_in(field, window, move |app, field, event: &InputEvent, window, cx| match event {
                InputEvent::Changed => app.webdav_field_changed(field, slot, max, cx),
                InputEvent::Tab(back) => {
                    let Some(form) = &app.settings.webdav.form else { return };
                    let next = if *back { (slot + 3) % 4 } else { (slot + 1) % 4 };
                    let target = form.fields()[next].focus_handle(cx);
                    window.focus(&target, cx);
                }
                InputEvent::Enter => app.webdav_connect(false, window, cx),
                _ => cx.notify(),
            })
        };
        let events = vec![
            watch(&url, 0, 2048, window, cx),
            watch(&username, 1, 256, window, cx),
            watch(&password, 2, 1024, window, cx),
            watch(&passphrase, 3, 1024, window, cx),
        ];
        self.settings.webdav.form =
            Some(SetupForm { url, username, password, passphrase, kept: Default::default(), _events: events });
    }

    fn webdav_field_changed(&mut self, field: &Entity<TextInput>, slot: usize, max: usize, cx: &mut Context<Self>) {
        let state = &mut self.settings.webdav;
        let Some(form) = state.form.as_mut() else { return };
        let text = field.read(cx).text().to_owned();
        if state.busy {
            let kept = form.kept[slot].clone();
            if text != kept {
                field.update(cx, |f, cx| f.set_text(&kept, cx));
            }
            return;
        }
        let text = if text.chars().count() > max {
            let cut: String = text.chars().take(max).collect();
            field.update(cx, |f, cx| f.normalize_edit(&cut, cx));
            cut
        } else {
            text
        };
        if slot == 0 && form.kept[0] != text {
            state.certificate = None;
        }
        form.kept[slot] = text;
        cx.notify();
    }

    /// 连接 / 收起.
    pub(crate) fn webdav_toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.settings.webdav;
        if state.status.is_none() || state.busy || state.preview.is_some() {
            return;
        }
        state.expanded = !state.expanded;
        state.error = None;
        state.certificate = None;
        self.webdav_form(window, cx);
        // The form scrolls into view once drawn (card.rs, `webdav_watch_setup`).
        cx.notify();
    }

    /// `setupActions.current?.scrollIntoView({ block: "nearest" })`, the frame after the setup
    /// form first shows: the settings page (the only scrolling box around it) moves the least
    /// that brings the button row and its `scroll-mb-6` (24 px) below it into view, at once (the
    /// page sets no smooth scrolling); nothing moves when they are in view already.
    pub(crate) fn webdav_scroll_setup_into_view(&mut self, cx: &mut Context<Self>) {
        let state = &self.settings.webdav;
        let Some(row) = state.setup_actions.get().filter(|_| state.show_setup()) else { return };
        self.scroll_settings_to_show(row, cx);
    }

    /// The page moved the least that brings `row`, and 24 px below it, into view.
    pub(crate) fn scroll_settings_to_show(&mut self, row: Bounds<Pixels>, cx: &mut Context<Self>) {
        let scroll = &self.settings.scroll;
        let view = scroll.bounds();
        let (top, bottom) = (row.top(), row.bottom() + px(24.));
        let (size, room) = (bottom - top, view.size.height);
        // CSSOM View, "nearest": the edge to align, if any.
        let delta = if top < view.top() && bottom > view.bottom() {
            px(0.)
        } else if (top < view.top() && size < room) || (bottom > view.bottom() && size > room) {
            top - view.top()
        } else if (top < view.top() && size > room) || (bottom > view.bottom() && size < room) {
            bottom - view.bottom()
        } else {
            px(0.)
        };
        if delta == px(0.) {
            return;
        }
        let offset = scroll.offset();
        let lowest = -scroll.max_offset().y;
        let y = (offset.y - delta).clamp(lowest, px(0.));
        scroll.set_offset(gpui::point(offset.x, y));
        cx.notify();
    }

    /// The page scrolled to its end; drawn again once that is applied (in the next frame's
    /// layout), so the scrollbar shows where the page is.
    pub(crate) fn scroll_settings_to_bottom(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.scroll.scroll_to_bottom();
        // The frame after the one that scrolls.
        cx.on_next_frame(window, |_, window, cx| cx.on_next_frame(window, |_, _, cx| cx.notify()));
    }

    pub(crate) fn webdav_toggle_services(&mut self, cx: &mut Context<Self>) {
        self.settings.webdav.services_open = !self.settings.webdav.services_open;
        cx.notify();
    }

    /// 填入地址: the service's folder address, and the address field focused.
    pub(crate) fn webdav_fill(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.settings.webdav.form.as_mut() else { return };
        let field = form.url.clone();
        form.kept[0] = url.to_owned();
        self.settings.webdav.certificate = None;
        field.update(cx, |f, cx| f.set_text(url, cx));
        window.focus(&field.focus_handle(cx), cx);
        cx.notify();
    }

    fn webdav_setup(&self, cx: &Context<Self>) -> Option<WebDavSetup> {
        let form = self.settings.webdav.form.as_ref()?;
        let mut setup = form.setup(cx);
        setup.certificate = self.settings.webdav.trusted.as_ref().filter(|(url, _)| *url == setup.url).map(|(_, fp)| fp.clone());
        Some(setup)
    }

    /// `perform`: one step at a time, busy meanwhile, the app's message kept when it fails.
    fn webdav_perform<T: 'static>(
        &mut self,
        work: impl Future<Output = Result<T, String>> + 'static,
        done: impl FnOnce(&mut WaftApp, Result<T, &str>, &mut Window, &mut Context<WaftApp>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.settings.webdav;
        if state.busy {
            return;
        }
        state.busy = true;
        state.error = None;
        if let Some(form) = &state.form {
            let values = form.fields().map(|f| f.read(cx).text().to_owned());
            if let Some(form) = state.form.as_mut() {
                form.kept = values;
            }
        }
        let generation = state.generation;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |app, window, cx| {
                if app.settings.webdav.generation != generation {
                    return;
                }
                match result {
                    Ok(value) => done(app, Ok(value), window, cx),
                    Err(message) => {
                        done(app, Err(&message), window, cx);
                        app.settings.webdav.error = Some(message);
                    }
                }
                let state = &mut app.settings.webdav;
                state.busy = false;
                state.asking_mac = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn webdav_open_preview(&mut self, preview: WebDavPreview, cx: &mut Context<Self>) {
        let state = &mut self.settings.webdav;
        if !state.mounted {
            if let Some(core) = &self.mailbox.core {
                core.cancel_webdav_preview(&preview.token);
            }
            return;
        }
        state.choices.clear();
        state.preview = Some(preview);
        cx.notify();
    }

    /// 连接并预览, or 信任并连接 with `trust`: a home device's own certificate is shown for
    /// review instead of failing; once trusted, it goes with every later attempt.
    pub(crate) fn webdav_connect(&mut self, trust: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.webdav.busy {
            return;
        }
        let Some(mut setup) = self.webdav_setup(cx) else { return };
        if trust {
            let Some(found) = self.settings.webdav.certificate.as_ref() else { return };
            self.settings.webdav.trusted = Some((setup.url.clone(), found.fingerprint.clone()));
            setup.certificate = Some(found.fingerprint.clone());
        }
        let Some(core) = self.webdav_core(window, cx) else {
            return self.run_menu_action(MenuAction::Pending("WebDAV sync (sample mailbox)"), window, cx);
        };
        let work = async move {
            match core.preview_webdav_sync(setup.clone()).await {
                Ok(preview) => Ok(Connected::Preview(preview)),
                Err(e) if e.message() == UNTRUSTED_CERTIFICATE && setup.certificate.is_none() => {
                    core.inspect_webdav_certificate(&setup.url).await.map(Connected::Certificate).map_err(|e| e.message().to_owned())
                }
                Err(e) => Err(e.message().to_owned()),
            }
        };
        self.webdav_perform(
            work,
            |app, connected, _, cx| match connected {
                Ok(Connected::Preview(preview)) => {
                    app.settings.webdav.certificate = None;
                    app.webdav_open_preview(preview, cx);
                }
                Ok(Connected::Certificate(found)) => app.settings.webdav.certificate = Some(found),
                Err(_) => {}
            },
            window,
            cx,
        );
    }

    pub(crate) fn webdav_cancel_certificate(&mut self, cx: &mut Context<Self>) {
        self.settings.webdav.certificate = None;
        cx.notify();
    }

    pub(crate) fn webdav_choose(&mut self, id: String, choice: WebDavChoice, cx: &mut Context<Self>) {
        if self.settings.webdav.busy {
            return;
        }
        self.settings.webdav.choices.insert(id, choice);
        cx.notify();
    }

    /// 取消 on the preview.
    pub(crate) fn webdav_close_preview(&mut self, cx: &mut Context<Self>) {
        if let (Some(core), Some(preview)) = (&self.mailbox.core, self.settings.webdav.preview.take()) {
            core.cancel_webdav_preview(&preview.token);
        }
        cx.notify();
    }

    /// 开始同步 / 应用同步: the preview applied with the versions chosen; the form emptied and
    /// folded once it worked; the preview closed either way.
    pub(crate) fn webdav_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.settings.webdav;
        let Some(preview) = state.preview.clone() else { return };
        if state.busy || state.waiting_for_choice() {
            return;
        }
        let choices = state.choices.clone();
        let Some(core) = self.webdav_core(window, cx) else { return };
        let work = async move { core.confirm_webdav_sync(&preview.token, choices).await.map_err(|e| e.message().to_owned()) };
        self.webdav_perform(
            work,
            |app, result, _, cx| {
                if result.is_ok() {
                    // Connected: the credential backup's section mounts and reads its status.
                    app.load_credential_status(cx);
                    app.settings.webdav.expanded = false;
                    if let Some(form) = app.settings.webdav.form.as_mut() {
                        form.kept = Default::default();
                        for field in form.fields() {
                            field.update(cx, |f, cx| f.set_text("", cx));
                        }
                    }
                    app.load_webdav_status(cx);
                }
                // `finally { closePreview() }`.
                app.webdav_close_preview(cx);
            },
            window,
            cx,
        );
    }

    /// 立即同步: a conflict comes back as a preview to decide.
    pub(crate) fn webdav_sync_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.settings.webdav;
        if state.busy || state.preview.is_some() || state.disconnecting {
            return;
        }
        let Some(core) = self.webdav_core(window, cx) else { return };
        let work = async move { core.sync_webdav_accounts().await.map_err(|e| e.message().to_owned()) };
        self.webdav_perform(
            work,
            |app, result, _, cx| {
                if let Ok(found) = result {
                    if let Some(preview) = found {
                        app.webdav_open_preview(preview, cx);
                    }
                    app.load_webdav_status(cx);
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn webdav_ask_disconnect(&mut self, ask: bool, cx: &mut Context<Self>) {
        let state = &mut self.settings.webdav;
        if state.busy || (ask && state.preview.is_some()) {
            return;
        }
        state.disconnecting = ask;
        cx.notify();
    }

    /// 确认断开.
    pub(crate) fn webdav_disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.webdav.busy {
            return;
        }
        let Some(core) = self.webdav_core(window, cx) else { return };
        let work = async move { core.disconnect_webdav().await.map_err(|e| e.message().to_owned()) };
        self.webdav_perform(
            work,
            |app, result, _, cx| {
                if result.is_ok() {
                    app.settings.webdav.disconnecting = false;
                    // The credential backup's section goes with the connection, and what it
                    // held (an open step, a token) with it.
                    app.cancel_credential_pending();
                    let status = app.settings.webdav.credentials.status.take();
                    app.settings.webdav.credentials = credentials::CredentialState::default();
                    app.settings.webdav.credentials.status = status;
                    app.load_webdav_status(cx);
                }
            },
            window,
            cx,
        );
    }

    /// 打开隐私与安全性: Privacy & Security, where the Local Network list is (macOS).
    pub(crate) fn webdav_open_privacy(&mut self, cx: &mut Context<Self>) {
        cx.open_url(waftmail_core::webdav::LOCAL_NETWORK_SETTINGS_URL);
    }
}

#[cfg(test)]
mod tests {
    use super::{WebDavState, WebDavStatus};

    #[test]
    fn gallery_restore_waits_for_status_and_opens_only_once_when_disconnected() {
        let mut state = WebDavState { setup_on_load: true, ..Default::default() };
        state.reveal_setup_if_disconnected();
        assert!(!state.show_setup());
        state.status = Some(WebDavStatus::default());
        state.reveal_setup_if_disconnected();
        assert!(state.show_setup());
        state.expanded = false;
        state.reveal_setup_if_disconnected();
        assert!(!state.show_setup());

        state.status = Some(WebDavStatus { url: Some("https://dav.example.test/".into()), ..Default::default() });
        state.setup_on_load = true;
        state.reveal_setup_if_disconnected();
        assert!(state.connected());
        assert!(!state.expanded);
        assert!(!state.setup_on_load);
    }

    /// Every text the app's two components show is drawn by the native card too (as a literal
    /// it translates), and each is in all five catalogs besides Simplified Chinese.
    #[test]
    fn every_text_of_the_card_is_the_apps_in_six_languages() {
        let react = [
            include_str!("../../../../../../src/components/WebDavSettings.tsx"),
            include_str!("../../../../../../src/components/WebDavCredentialSettings.tsx"),
        ];
        let native = [include_str!("webdav.rs"), include_str!("webdav/card.rs"), include_str!("webdav/credentials.rs")].concat();
        let catalogs: Vec<(&str, serde_json::Map<String, serde_json::Value>)> = [
            ("zh-Hant", include_str!("../../../../../../src/i18n/messages/zh-Hant.json")),
            ("en", include_str!("../../../../../../src/i18n/messages/en.json")),
            ("ja", include_str!("../../../../../../src/i18n/messages/ja.json")),
            ("fr", include_str!("../../../../../../src/i18n/messages/fr.json")),
            ("es", include_str!("../../../../../../src/i18n/messages/es.json")),
        ]
        .into_iter()
        .map(|(tag, json)| (tag, serde_json::from_str(json).unwrap()))
        .collect();
        let texts = regex::Regex::new(r#"uiText\("([^"]+)""#).unwrap();
        let mut seen = 0;
        for source in react {
            for found in texts.captures_iter(source) {
                let text = &found[1];
                seen += 1;
                assert!(native.contains(&format!("\"{text}\"")), "the native card doesn't show {text:?}");
                for (tag, catalog) in &catalogs {
                    assert!(catalog.get(text).and_then(|v| v.as_str()).is_some_and(|v| !v.is_empty()), "{text:?} not in {tag}");
                }
            }
        }
        assert!(seen > 60, "{seen} texts");
    }
}
