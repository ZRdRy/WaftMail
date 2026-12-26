//! 加密同步邮箱登录凭据 (`WebDavCredentialSettings.tsx`), under a connected WebDAV card: the
//! passwords of chosen mailboxes sealed with a recovery key the person keeps, restored on
//! another computer with that key, an unfinished backup retried or withdrawn, and the backup
//! withdrawn when it is turned off. The steps are the app's: 选择邮箱 → 保存恢复密钥 →
//! 同步所选凭据; 恢复邮箱登录 → 恢复密钥 → the mailboxes → 恢复并登录.

use gpui::{Focusable, div, prelude::*, px, AnyElement, ClipboardItem, Context, Div, Entity, FontWeight, Subscription, Window};
use waftmail_core::webdav::{
    WebDavCredentialBackup, WebDavCredentialOperation, WebDavCredentialOutcome, WebDavCredentialRestore, WebDavCredentialRow,
    WebDavCredentialStatus,
};

use super::super::WaftApp;
use super::card::{check_box, input_box, label_text, note_text, BUTTONS_GAP};
use crate::app::mail::controls::{field_style, icon_button, press_button, spinner, Size, Variant};
use crate::compose::input::{InputEvent, InputStyle, TextInput};
use crate::app::mail::AccountDetails;
use crate::widgets::icon;

/// `text-white`.
const WHITE: gpui::Rgba = gpui::Rgba { r: 1., g: 1., b: 1., a: 1. };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Select,
    Backup,
    Unlock,
    Preview,
    Result,
    Disable,
}

#[derive(Default)]
pub struct CredentialState {
    pub status: Option<WebDavCredentialStatus>,
    pub step: Option<Step>,
    pub selected: Vec<String>,
    /// 恢复密钥 (`RecoveryInput`), made when a step first needs it.
    pub key: Option<Entity<TextInput>>,
    pub key_required: bool,
    pub backup: Option<WebDavCredentialBackup>,
    pub restore: Option<WebDavCredentialRestore>,
    pub result: Vec<WebDavCredentialRow>,
    pub revealed: bool,
    pub copied: bool,
    pub saved_key: bool,
    pub busy: bool,
    /// The app's own message, translated where it is shown.
    pub error: Option<String>,
    /// The token of the backup or restore being looked at, cancelled when it is left.
    pub pending: Option<String>,
    /// The key as typed while nothing ran (`readOnly={busy}` puts it back).
    kept_key: String,
    _key_events: Option<Subscription>,
}

impl CredentialState {
    fn key_text(&self, cx: &gpui::App) -> String {
        self.key.as_ref().map(|k| k.read(cx).text().to_owned()).unwrap_or_default()
    }
}

/// Mailboxes whose login can be backed up: signed in with a password or an app code.
pub fn eligible(details: &[AccountDetails]) -> Vec<&AccountDetails> {
    details.iter().filter(|a| a.auth_method == "password" && a.provider != "demo" && !a.needs_reauth).collect()
}

fn outcome_label(outcome: WebDavCredentialOutcome) -> &'static str {
    match outcome {
        WebDavCredentialOutcome::Ready => "可恢复",
        WebDavCredentialOutcome::Restored => "已登录",
        WebDavCredentialOutcome::AlreadyConnected => "保留本机凭据",
        WebDavCredentialOutcome::MissingAccount => "请先同步账号配置",
        WebDavCredentialOutcome::ServerChanged => "服务器不同 · 请手动登录",
        WebDavCredentialOutcome::LoginFailed => "验证失败 · 待登录",
        WebDavCredentialOutcome::Unavailable => "暂未恢复，请重试",
    }
}

impl WaftApp {
    /// `webdav_credentials_status`, off the window's thread.
    pub(crate) fn load_credential_status(&mut self, cx: &mut Context<Self>) {
        if self.settings.webdav.frozen {
            return;
        }
        let Some(core) = self.mailbox.core.clone() else {
            self.settings.webdav.credentials.status = Some(WebDavCredentialStatus::default());
            return;
        };
        let generation = self.settings.webdav.generation;
        let task = cx.background_spawn(async move {
            // Before account sync runs the backup can't be on: as a fresh start reports it.
            if core.account_sync_started() { core.webdav_credentials_status() } else { Ok(WebDavCredentialStatus::default()) }
        });
        cx.spawn(async move |this, cx| {
            let status = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.settings.webdav.generation != generation {
                    return;
                }
                let state = &mut app.settings.webdav.credentials;
                match status {
                    Ok(status) => state.status = Some(status),
                    Err(e) => state.error = Some(e.message().to_owned()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn credential_key_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.webdav.credentials.key.is_some() {
            return;
        }
        // `RecoveryInput`: in a `font-medium` label, which the input's text takes.
        let style = InputStyle { weight: FontWeight::MEDIUM, ..field_style(self.theme(), 12., 18.) };
        let key = cx.new(|cx| {
            let mut input = TextInput::new("", style, window, cx);
            input.secret = true;
            input.spellcheck = false;
            input
        });
        // `maxLength={64}`, `readOnly={busy}`; Return submits the step's form.
        let events = cx.subscribe_in(&key, window, |app, field, event: &InputEvent, window, cx| match event {
            InputEvent::Changed => {
                let state = &mut app.settings.webdav.credentials;
                let text = field.read(cx).text().to_owned();
                let allowed = if state.busy { state.kept_key.clone() } else { text.chars().take(64).collect() };
                if allowed != text {
                    field.update(cx, |f, cx| f.normalize_edit(&allowed, cx));
                }
                state.kept_key = allowed;
                cx.notify();
            }
            InputEvent::Enter => match app.settings.webdav.credentials.step {
                Some(Step::Select) => app.credential_prepare(window, cx),
                Some(Step::Unlock) => app.credential_unlock(window, cx),
                _ => {}
            },
            _ => cx.notify(),
        });
        let state = &mut self.settings.webdav.credentials;
        state.key = Some(key);
        state._key_events = Some(events);
    }

    pub(super) fn cancel_credential_pending(&mut self) {
        if let (Some(core), Some(token)) = (&self.mailbox.core, self.settings.webdav.credentials.pending.take()) {
            core.cancel_webdav_credential_preview(&token);
        }
    }

    /// `start(next)`: a step from scratch (or none).
    pub(crate) fn credential_start(&mut self, next: Option<Step>, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_credential_pending();
        self.credential_key_field(window, cx);
        let state = &mut self.settings.webdav.credentials;
        if let Some(key) = &state.key {
            key.update(cx, |f, cx| f.set_text("", cx));
        }
        state.kept_key.clear();
        state.error = None;
        state.key_required = false;
        state.backup = None;
        state.restore = None;
        state.revealed = false;
        state.copied = false;
        state.saved_key = false;
        if next == Some(Step::Select) {
            state.selected = state.status.as_ref().map(|s| s.selected_ids.clone()).unwrap_or_default();
        }
        state.step = next;
        if matches!(next, Some(Step::Unlock)) {
            if let Some(key) = &self.settings.webdav.credentials.key {
                window.focus(&key.focus_handle(cx), cx);
            }
        }
        cx.notify();
    }

    fn credential_perform<T: 'static>(
        &mut self,
        work: impl std::future::Future<Output = Result<T, String>> + 'static,
        done: impl FnOnce(&mut WaftApp, Result<T, &str>, &mut Window, &mut Context<WaftApp>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.settings.webdav.credentials;
        if state.busy {
            return;
        }
        state.busy = true;
        state.error = None;
        let generation = self.settings.webdav.generation;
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
                        app.settings.webdav.credentials.error = Some(message);
                    }
                }
                app.settings.webdav.credentials.busy = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// `claim(token)`: a token for the step on screen, cancelled if the card went meanwhile.
    fn credential_claim(&mut self, token: Option<String>) -> bool {
        if !self.settings.webdav.mounted {
            if let (Some(core), Some(token)) = (&self.mailbox.core, token) {
                core.cancel_webdav_credential_preview(&token);
            }
            return false;
        }
        self.settings.webdav.credentials.pending = token;
        true
    }

    /// The switch: on asks which mailboxes, off asks to withdraw.
    pub(crate) fn credential_switch(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.settings.webdav.credentials;
        if state.status.is_none() || state.busy || state.status.as_ref().is_some_and(|s| s.operation.is_some()) {
            return;
        }
        self.credential_start(Some(if on { Step::Select } else { Step::Disable }), window, cx);
    }

    pub(crate) fn credential_toggle_account(&mut self, id: String, cx: &mut Context<Self>) {
        let state = &mut self.settings.webdav.credentials;
        if state.busy {
            return;
        }
        if let Some(at) = state.selected.iter().position(|s| *s == id) {
            state.selected.remove(at);
        } else {
            state.selected.push(id);
        }
        cx.notify();
    }

    fn credential_key_given(&self, cx: &gpui::App) -> Option<String> {
        let state = &self.settings.webdav.credentials;
        state.key_required.then(|| state.key_text(cx))
    }

    /// 下一步: the backup prepared (a new one with its recovery key), or the recovery key of
    /// the backup already on WebDAV asked for.
    pub(crate) fn credential_prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let eligible: Vec<String> = eligible(&self.mail.details).into_iter().map(|a| a.id.clone()).collect();
        let available: Vec<String> = self.settings.webdav.credentials.selected.iter().filter(|id| eligible.contains(id)).cloned().collect();
        let key = self.credential_key_given(cx);
        if available.is_empty() || key.as_deref().is_some_and(|k| k.trim().is_empty()) {
            return;
        }
        let Some(core) = self.webdav_core(window, cx) else { return };
        let work = async move { core.prepare_webdav_credentials(available, key).await.map_err(|e| e.message().to_owned()) };
        self.credential_perform(
            work,
            |app, result, _, cx| {
                let Ok(preview) = result else { return };
                if !app.credential_claim(preview.token.clone()) {
                    return;
                }
                let state = &mut app.settings.webdav.credentials;
                if let Some(key) = &state.key {
                    key.update(cx, |f, cx| f.set_text("", cx));
                }
                state.kept_key.clear();
                if preview.token.is_some() {
                    state.backup = Some(preview);
                    state.step = Some(Step::Backup);
                } else {
                    state.key_required = true;
                }
            },
            window,
            cx,
        );
    }

    /// 同步所选凭据.
    pub(crate) fn credential_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.settings.webdav.credentials;
        let Some(token) = state.backup.as_ref().and_then(|b| b.token.clone()) else { return };
        if state.busy || (state.backup.as_ref().is_some_and(|b| b.recovery_key.is_some()) && !state.saved_key) {
            return;
        }
        let Some(core) = self.webdav_core(window, cx) else { return };
        let work = async move { core.confirm_webdav_credentials(&token).await.map_err(|e| e.message().to_owned()) };
        self.credential_perform(
            work,
            |app, _, window, cx| {
                // `finally { start(null); load() }`.
                app.settings.webdav.credentials.pending = None;
                app.credential_start(None, window, cx);
                app.load_credential_status(cx);
            },
            window,
            cx,
        );
    }

    /// 重试备份.
    pub(crate) fn credential_retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.credential_key_given(cx);
        if key.as_deref().is_some_and(|k| k.trim().is_empty()) {
            return;
        }
        let Some(core) = self.webdav_core(window, cx) else { return };
        let work = async move { core.retry_webdav_credentials(key).await.map_err(|e| e.message().to_owned()) };
        self.credential_perform(
            work,
            |app, result, window, cx| {
                match result {
                    Ok(true) => app.credential_start(None, window, cx),
                    Ok(false) => app.settings.webdav.credentials.key_required = true,
                    Err(_) => {}
                }
                app.load_credential_status(cx);
            },
            window,
            cx,
        );
    }

    /// 关闭凭据同步 / 撤回备份 / 继续撤回 (`withdraw`).
    pub(crate) fn credential_withdraw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.credential_key_given(cx);
        if key.as_deref().is_some_and(|k| k.trim().is_empty()) {
            return;
        }
        let required = self.settings.webdav.credentials.key_required;
        let Some(core) = self.webdav_core(window, cx) else { return };
        let work = async move { core.disable_webdav_credentials(key).await.map_err(|e| e.message().to_owned()) };
        self.credential_perform(
            work,
            move |app, result, window, cx| {
                match result {
                    Ok(true) => app.credential_start(None, window, cx),
                    Ok(false) => app.settings.webdav.credentials.key_required = true,
                    Err(_) if !required => app.credential_start(None, window, cx),
                    Err(_) => {}
                }
                app.load_credential_status(cx);
            },
            window,
            cx,
        );
    }

    /// 预览要恢复的邮箱.
    pub(crate) fn credential_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.settings.webdav.credentials.key_text(cx);
        if key.trim().is_empty() {
            return;
        }
        let Some(core) = self.webdav_core(window, cx) else { return };
        let work = async move { core.preview_webdav_credential_restore(key).await.map_err(|e| e.message().to_owned()) };
        self.credential_perform(
            work,
            |app, result, _, cx| {
                let Ok(preview) = result else { return };
                if !app.credential_claim(preview.token.clone()) {
                    return;
                }
                let state = &mut app.settings.webdav.credentials;
                if let Some(key) = &state.key {
                    key.update(cx, |f, cx| f.set_text("", cx));
                }
                state.kept_key.clear();
                state.restore = Some(preview);
                state.step = Some(Step::Preview);
            },
            window,
            cx,
        );
    }

    /// 恢复并登录 {0} 个邮箱.
    pub(crate) fn credential_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(token) = self.settings.webdav.credentials.restore.as_ref().and_then(|r| r.token.clone()) else { return };
        let Some(core) = self.webdav_core(window, cx) else { return };
        let work = async move { core.confirm_webdav_credential_restore(&token).await.map_err(|e| e.message().to_owned()) };
        self.credential_perform(
            work,
            |app, result, window, cx| {
                app.settings.webdav.credentials.pending = None;
                match result {
                    Ok(rows) => {
                        app.settings.webdav.credentials.result = rows;
                        app.credential_start(Some(Step::Result), window, cx);
                        // Restored mailboxes sign in and sync.
                        app.reload_account_details(cx);
                    }
                    Err(_) => app.credential_start(Some(Step::Unlock), window, cx),
                }
            },
            window,
            cx,
        );
    }

    pub(crate) fn credential_copy_key(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.settings.webdav.credentials.backup.as_ref().and_then(|b| b.recovery_key.clone()) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(key));
        self.settings.webdav.credentials.copied = true;
        cx.notify();
    }

    // ------------------------------------------------------------------ drawing

    /// The section, as `WebDavCredentialSettings` draws it.
    pub(crate) fn credential_section(&self, measuring: bool, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let p = self.settings_palette();
        let lang = self.lang;
        let state = &self.settings.webdav.credentials;
        let operation = state.status.as_ref().and_then(|s| s.operation);
        let enabled = state.status.as_ref().is_some_and(|s| s.enabled);
        let busy = state.busy;
        let key_text = state.key_text(cx);
        let needs_key = state.key_required && key_text.trim().is_empty();
        let working = |id: &str| busy.then(|| spinner(format!("cred-spin-{id}"), 14., WHITE));
        let ghost_working = |id: &str| busy.then(|| spinner(format!("cred-spin-{id}"), 14., t.ink));
        let description = match operation {
            Some(WebDavCredentialOperation::Backup) => lang.t("备份结果待确认"),
            Some(WebDavCredentialOperation::Withdraw) => lang.t("撤回备份待完成"),
            None if enabled => {
                let count = state.status.as_ref().map_or(0, |s| s.selected_ids.len()).to_string();
                lang.tf("已选择 {0} 个邮箱", &[&count])
            }
            None => lang.t("换机时一次恢复所选邮箱的登录。"),
        };
        let toggle = super::card::switch_row(
            t,
            p,
            "webdav-credentials",
            lang.t("加密同步邮箱登录凭据"),
            description,
            enabled,
            cx.listener(move |app, _, window, cx| app.credential_switch(!enabled, window, cx)),
        );
        let recovery_input = |cx: &mut Context<Self>| -> Option<Div> {
            let key = state.key.as_ref()?;
            Some(
                // `space-y-1` puts no space between the inline label text and the input.
                div()
                    .flex()
                    .flex_col()
                    .child(label_text(t, lang.t("恢复密钥")))
                    .child(input_box(t, p, key, measuring, window, cx)),
            )
        };
        let cancel = |cx: &mut Context<Self>| {
            press_button(t, "cred-cancel", lang.t("取消"), None, Variant::Ghost, Size::Sm, false, None, busy)
                .when(!busy, |d| d.on_click(cx.listener(|app, _, window, cx| app.credential_start(None, window, cx))))
        };
        let buttons = || div().flex().flex_wrap().justify_end().gap(px(BUTTONS_GAP));
        let mut section = div().flex().flex_col().child(toggle);

        if state.step.is_none() && operation.is_some() && state.key_required {
            if let Some(input) = recovery_input(cx) {
                section = section.child(div().px(px(16.)).pb(px(8.)).child(input));
            }
        }
        if state.step.is_none() {
            let mut row = div().flex().flex_wrap().gap(px(4.)).px(px(12.)).pb(px(8.));
            match operation {
                Some(WebDavCredentialOperation::Backup) => {
                    let off = busy || needs_key;
                    row = row
                        .child(
                            press_button(t, "cred-retry", lang.t("重试备份"), ghost_working("retry"), Variant::Subtle, Size::Sm, false, None, off)
                                .when(!off, |d| d.on_click(cx.listener(|app, _, window, cx| app.credential_retry(window, cx)))),
                        )
                        .child(
                            press_button(t, "cred-withdraw", lang.t("撤回备份"), None, Variant::Ghost, Size::Sm, false, None, busy).when(!busy, |d| {
                                d.on_click(cx.listener(|app, _, window, cx| app.credential_start(Some(Step::Disable), window, cx)))
                            }),
                        );
                }
                Some(WebDavCredentialOperation::Withdraw) => {
                    let off = busy || needs_key;
                    row = row.child(
                        press_button(t, "cred-continue", lang.t("继续撤回"), ghost_working("continue"), Variant::Subtle, Size::Sm, false, None, off)
                            .when(!off, |d| d.on_click(cx.listener(|app, _, window, cx| app.credential_withdraw(window, cx)))),
                    );
                }
                None => {
                    let off = state.status.is_none() || busy;
                    row = row.child(
                        press_button(t, "cred-restore", lang.t("恢复邮箱登录"), None, Variant::Ghost, Size::Sm, false, None, off).when(!off, |d| {
                            d.on_click(cx.listener(|app, _, window, cx| app.credential_start(Some(Step::Unlock), window, cx)))
                        }),
                    );
                    if enabled {
                        row = row.child(
                            press_button(t, "cred-choose", lang.t("选择邮箱"), None, Variant::Ghost, Size::Sm, false, None, busy).when(!busy, |d| {
                                d.on_click(cx.listener(|app, _, window, cx| app.credential_start(Some(Step::Select), window, cx)))
                            }),
                        );
                    }
                }
            }
            section = section.child(row);
        }
        let issue = state.error.clone().or_else(|| state.step.is_none().then(|| state.status.as_ref().and_then(|s| s.issue.clone())).flatten());
        if let Some(issue) = issue {
            section = section.child(
                div().break_words().px(px(16.)).pb(px(8.)).text_size(px(12.)).line_height(px(18.)).text_color(t.amber).child(lang.diagnostic(&issue)),
            );
        }

        match state.step {
            Some(Step::Select) => {
                let organization = &self.settings.values.account_organization;
                let accounts = eligible(&self.mail.details);
                let available = state.selected.iter().filter(|id| accounts.iter().any(|a| &&a.id == id)).count();
                let mut list = div().flex().flex_col().rounded(px(8.)).border_1().border_color(t.border_subtle).px(px(12.));
                if accounts.is_empty() {
                    list = list.child(div().py(px(8.)).child(note_text(t, lang.t("暂无可同步登录凭据的邮箱"))));
                }
                for (ix, account) in accounts.iter().enumerate() {
                    let name = organization
                        .get(&account.id)
                        .map(|o| o.alias.clone())
                        .filter(|a| !a.is_empty())
                        .or_else(|| (!account.display_name.is_empty()).then(|| account.display_name.clone()))
                        .unwrap_or_else(|| account.email.clone());
                    let checked = state.selected.contains(&account.id);
                    let id = account.id.clone();
                    list = list.child(
                        div()
                            .id(gpui::SharedString::from(format!("cred-account-{}", account.id)))
                            .when(ix > 0, |d| d.border_t_1().border_color(t.border_subtle))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .py(px(8.))
                            .text_size(px(13.))
                            .line_height(px(19.5))
                            .text_color(t.ink)
                            .child(check_box(t, checked).when(busy, |d| d.opacity(0.5)))
                            .child(
                                div()
                                    .min_w_0()
                                    .break_all()
                                    .flex()
                                    .flex_wrap()
                                    .when(name != account.email, |d| {
                                        d.child(div().mr(px(8.)).font_weight(FontWeight::MEDIUM).child(name.clone()))
                                    })
                                    .child(account.email.clone()),
                            )
                            .when(!busy, |d| d.on_click(cx.listener(move |app, _, _, cx| app.credential_toggle_account(id.clone(), cx)))),
                    );
                }
                let next_off = busy || available == 0 || (state.key_required && key_text.trim().is_empty());
                let mut form = div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .px(px(16.))
                    .pb(px(12.))
                    .child(note_text(t, lang.t("仅可选择已用密码或授权码登录的邮箱。")))
                    .child(list);
                if state.key_required {
                    form = form.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(note_text(t, lang.t("网盘已有凭据备份，请输入原来的恢复密钥。")))
                            .children(recovery_input(cx)),
                    );
                }
                form = form.child(
                    buttons().child(cancel(cx)).child(
                        press_button(t, "cred-next", lang.t("下一步"), working("next"), Variant::Primary, Size::Sm, false, None, next_off)
                            .when(!next_off, |d| d.on_click(cx.listener(|app, _, window, cx| app.credential_prepare(window, cx)))),
                    ),
                );
                section = section.child(form);
            }
            Some(Step::Backup) => {
                if let Some(backup) = state.backup.as_ref().filter(|b| b.token.is_some()) {
                    let mut body = div().flex().flex_col().gap(px(10.)).px(px(16.)).pb(px(12.));
                    match &backup.recovery_key {
                        Some(key) => {
                            // `type="password"`: WebKit's mask glyph, as the text fields draw it.
                            let shown = if state.revealed { key.clone() } else { "\u{2981}".repeat(key.chars().count()) };
                            let (eye, eye_tip) = if state.revealed { ("eye-off", "隐藏密钥") } else { ("eye", "显示密钥") };
                            let (copy, copy_tip) = if state.copied { ("check", "已复制") } else { ("copy", "复制") };
                            body = body
                                .child(div().text_size(px(13.)).line_height(px(19.5)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(lang.t("保存恢复密钥")))
                                .child(note_text(t, lang.t("请将密钥保存在密码管理器或离线备份中，新电脑恢复邮箱时需要它。")))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .h(px(32.))
                                                .rounded(px(8.))
                                                .border_1()
                                                .border_color(t.border)
                                                .bg(p.bg)
                                                .px(px(10.))
                                                .flex()
                                                .items_center()
                                                .overflow_hidden()
                                                .text_size(px(13.))
                                                .line_height(px(19.5))
                                                .text_color(t.ink)
                                                .whitespace_nowrap()
                                                .child(shown),
                                        )
                                        .child(
                                            icon_button(t, "cred-reveal", eye, 14., lang.t(eye_tip), false, None, false)
                                                .on_click(cx.listener(|app, _, _, cx| {
                                                    app.settings.webdav.credentials.revealed ^= true;
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            icon_button(t, "cred-copy", copy, 14., lang.t(copy_tip), false, None, false)
                                                .on_click(cx.listener(|app, _, _, cx| app.credential_copy_key(cx))),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("cred-saved")
                                        .flex()
                                        .items_center()
                                        .gap(px(8.))
                                        .text_size(px(12.))
                                        .line_height(px(18.))
                                        .text_color(t.ink)
                                        .child(check_box(t, state.saved_key).when(busy, |d| d.opacity(0.5)))
                                        .child(lang.t("我已保存恢复密钥"))
                                        .when(!busy, |d| {
                                            d.on_click(cx.listener(|app, _, _, cx| {
                                                app.settings.webdav.credentials.saved_key ^= true;
                                                cx.notify();
                                            }))
                                        }),
                                );
                        }
                        None => {
                            let text = if backup.replaces_other_device {
                                "确认后，由这台电脑更新所选邮箱的加密备份。"
                            } else {
                                "确认后，网盘备份将按本次所选邮箱更新。"
                            };
                            body = body.child(note_text(t, lang.t(text)));
                        }
                    }
                    let off = busy || (backup.recovery_key.is_some() && !state.saved_key);
                    body = body.child(
                        buttons().child(cancel(cx)).child(
                            press_button(t, "cred-sync", lang.t("同步所选凭据"), working("sync"), Variant::Primary, Size::Sm, false, None, off)
                                .when(!off, |d| d.on_click(cx.listener(|app, _, window, cx| app.credential_confirm(window, cx)))),
                        ),
                    );
                    section = section.child(body);
                }
            }
            Some(Step::Unlock) => {
                let off = busy || key_text.trim().is_empty();
                section = section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .px(px(16.))
                        .pb(px(12.))
                        .children(recovery_input(cx))
                        .child(
                            buttons().child(cancel(cx)).child(
                                press_button(t, "cred-unlock", lang.t("预览要恢复的邮箱"), working("unlock"), Variant::Primary, Size::Sm, false, None, off)
                                    .when(!off, |d| d.on_click(cx.listener(|app, _, window, cx| app.credential_unlock(window, cx)))),
                            ),
                        ),
                );
            }
            Some(Step::Preview) => {
                if let Some(restore) = &state.restore {
                    let ready = restore.rows.iter().filter(|r| r.outcome == WebDavCredentialOutcome::Ready).count();
                    let off = busy || restore.token.is_none() || ready == 0;
                    let label = if busy { lang.t("正在验证邮箱登录…") } else { lang.tf("恢复并登录 {0} 个邮箱", &[&ready.to_string()]) };
                    section = section.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .px(px(16.))
                            .pb(px(12.))
                            .child(note_text(t, lang.tf("备份于 {0}", &[&super::dates::full(restore.updated_at, lang)])))
                            .child(self.credential_outcomes(&restore.rows))
                            .child(
                                buttons().child(cancel(cx)).child(
                                    press_button(t, "cred-restore-go", label, working("restore"), Variant::Primary, Size::Sm, false, None, off)
                                        .when(!off, |d| d.on_click(cx.listener(|app, _, window, cx| app.credential_restore(window, cx)))),
                                ),
                            ),
                    );
                }
            }
            Some(Step::Result) => {
                section = section.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .px(px(16.))
                        .pb(px(12.))
                        .child(div().text_size(px(13.)).line_height(px(19.5)).font_weight(FontWeight::MEDIUM).text_color(t.ink).child(lang.t("邮箱恢复结果")))
                        .child(self.credential_outcomes(&state.result))
                        .child(buttons().child(
                            press_button(t, "cred-done", lang.t("完成"), None, Variant::Ghost, Size::Sm, false, None, false)
                                .on_click(cx.listener(|app, _, window, cx| app.credential_start(None, window, cx))),
                        )),
                );
            }
            Some(Step::Disable) => {
                let off = busy || needs_key;
                let label = if operation.is_some() { lang.t("撤回备份") } else { lang.t("关闭凭据同步") };
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .px(px(16.))
                    .pb(px(12.))
                    .child(note_text(t, lang.t("关闭后清除本机发布的云端凭据，已登录的邮箱可以继续使用。")));
                if state.key_required {
                    body = body.children(recovery_input(cx));
                }
                body = body.child(
                    buttons().child(cancel(cx)).child(
                        press_button(t, "cred-disable", label, busy.then(|| spinner("cred-spin-disable", 14., t.red)), Variant::Danger, Size::Sm, false, None, off)
                            .when(!off, |d| d.on_click(cx.listener(|app, _, window, cx| app.credential_withdraw(window, cx)))),
                    ),
                );
                section = section.child(body);
            }
            None => {}
        }
        let _ = window;
        section.into_any_element()
    }

    /// `AccountOutcomes`.
    fn credential_outcomes(&self, rows: &[WebDavCredentialRow]) -> Div {
        let t = self.theme();
        let lang = self.lang;
        if rows.is_empty() {
            return div().child(note_text(t, lang.t("此备份没有可恢复的邮箱凭据")));
        }
        let mut list = div().flex().flex_col().rounded(px(8.)).border_1().border_color(t.border_subtle).px(px(12.));
        for (ix, row) in rows.iter().enumerate() {
            list = list.child(
                div()
                    .when(ix > 0, |d| d.border_t_1().border_color(t.border_subtle))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_x(px(12.))
                    .gap_y(px(2.))
                    .py(px(8.))
                    .text_size(px(12.))
                    .line_height(px(18.))
                    .child(div().min_w_0().break_all().text_color(t.ink).child(row.email.clone()))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_color(t.ink_2)
                            .when(row.outcome == WebDavCredentialOutcome::Restored, |d| d.child(icon("check", 14., t.accent)))
                            .child(lang.t(outcome_label(row.outcome))),
                    ),
            );
        }
        list
    }
}
