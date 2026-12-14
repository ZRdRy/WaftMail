//! 更新密码 (`AccountPasswordForm.tsx`): a new password or authorization code for a mailbox
//! whose server stopped accepting the old one. It is tried against the servers before it is
//! saved (`update_account_password`); the mailbox then syncs again by itself. Opened from the
//! strip under the list and from Settings › 账号.

use std::time::Duration;

use gpui::{div, prelude::*, px, AnyElement, Context, Div, Entity, Focusable, FontWeight, Subscription, Window};

use super::controls::{field_style, press_button, spinner, Reveal, Size, Variant};
use super::{AccountDetails, MailState};
use crate::app::toast::ToastKind;
use crate::app::{MenuAction, WaftApp};
use crate::compose::input::{InputEvent, TextInput};
use crate::widgets::icon;

/// How long the form takes to open or close (`duration: 0.16` in the strip, `0.15` in
/// Settings).
pub(crate) const STRIP_REVEAL: Duration = Duration::from_millis(160);
pub(crate) const SETTINGS_REVEAL: Duration = Duration::from_millis(150);

/// Where a form is open: each place has its own, as each mounts its own component.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FormPlace {
    Strip,
    Settings,
}

pub(crate) struct PasswordForm {
    pub account_id: String,
    pub input: Entity<TextInput>,
    /// The eye: the password shown as typed.
    pub visible: bool,
    pub saving: bool,
    pub error: Option<String>,
    /// Closed, and drawn only while it closes.
    pub closing: bool,
    /// The field has the focus (its border is the accent then).
    pub focused: bool,
    _events: Subscription,
}

/// The help page for a new app password (`passwordHelpUrl`).
pub(crate) fn password_help_url(provider: &str) -> Option<&'static str> {
    match provider {
        "gmail" => Some("https://myaccount.google.com/apppasswords"),
        // Zoho's page lists server settings rather than issuing passwords.
        "zoho" => None,
        other => super::add_account::provider_help_url(other),
    }
}

impl MailState {
    /// The open form in `place` (not one that is closing).
    pub(crate) fn password_form(&self, place: FormPlace) -> Option<&PasswordForm> {
        self.drawn_password_form(place).filter(|f| !f.closing)
    }

    /// The form drawn in `place`, open or closing.
    pub(crate) fn drawn_password_form(&self, place: FormPlace) -> Option<&PasswordForm> {
        match place {
            FormPlace::Strip => self.strip_password.as_ref(),
            FormPlace::Settings => self.settings_password.as_ref(),
        }
    }

    fn password_form_mut(&mut self, place: FormPlace) -> Option<&mut PasswordForm> {
        match place {
            FormPlace::Strip => self.strip_password.as_mut(),
            FormPlace::Settings => self.settings_password.as_mut(),
        }
        .filter(|f| !f.closing)
    }

    fn password_slot(&mut self, place: FormPlace) -> &mut Option<PasswordForm> {
        match place {
            FormPlace::Strip => &mut self.strip_password,
            FormPlace::Settings => &mut self.settings_password,
        }
    }

    pub(crate) fn password_reveal_ref(&self, place: FormPlace) -> &Reveal {
        match place {
            FormPlace::Strip => &self.strip_password_reveal,
            FormPlace::Settings => &self.settings_password_reveal,
        }
    }

    pub(crate) fn password_reveal(&mut self, place: FormPlace) -> &mut Reveal {
        match place {
            FormPlace::Strip => &mut self.strip_password_reveal,
            FormPlace::Settings => &mut self.settings_password_reveal,
        }
    }
}

impl WaftApp {
    /// 更新密码 / 取消: the form for `account_id` in `place`, open with the field focused
    /// (`autoFocus`), or closed.
    pub(crate) fn toggle_password_form(&mut self, place: FormPlace, account_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.mail.password_form(place).is_some_and(|f| f.account_id == account_id);
        if open {
            self.close_password_form(place, window, cx);
        } else {
            self.open_password_form(place, account_id, window, cx);
        }
    }

    pub(crate) fn open_password_form(&mut self, place: FormPlace, account_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let t = self.theme();
        let lang = self.lang;
        let gmail = self.mail.details.iter().any(|a| a.id == account_id && a.provider == "gmail");
        let label = lang.t(if gmail { "应用专用密码" } else { "密码 / 授权码 / App 专用密码" });
        let style = field_style(t, 12., 18.);
        let input = cx.new(|cx| {
            let mut input = TextInput::new(label, style, window, cx);
            input.secret = true;
            input.spellcheck = false;
            input
        });
        let events = cx.subscribe_in(&input, window, move |app, _, event: &InputEvent, window, cx| app.password_form_event(place, event, window, cx));
        window.focus(&input.read(cx).focus_handle(cx), cx);
        let form = PasswordForm {
            account_id: account_id.to_owned(),
            input,
            visible: false,
            saving: false,
            error: None,
            closing: false,
            focused: true,
            _events: events,
        };
        *self.mail.password_slot(place) = Some(form);
        // Another account's form gives way at once; a closed one opens again.
        let reveal = self.mail.password_reveal(place);
        reveal.set(false);
        reveal.set(true);
        cx.notify();
    }

    /// `onCancel` / `onDone`: the form closes (the field's text with it).
    pub(crate) fn close_password_form(&mut self, place: FormPlace, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.mail.password_slot(place).as_mut().filter(|f| !f.closing) else { return };
        let had_focus = form.input.read(cx).focus_handle(cx).is_focused(window);
        form.closing = true;
        let input = form.input.clone();
        self.mail.password_reveal(place).set(false);
        // Dropped once it has closed, unless it opened again meanwhile.
        let duration = if place == FormPlace::Strip { STRIP_REVEAL } else { SETTINGS_REVEAL };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |app, cx| {
                let slot = app.mail.password_slot(place);
                if slot.as_ref().is_some_and(|f| f.closing && f.input == input) {
                    *slot = None;
                    cx.notify();
                }
            });
        })
        .detach();
        if had_focus {
            match place {
                FormPlace::Strip => window.focus(&self.focus, cx),
                FormPlace::Settings => {
                    if let Some(focus) = &self.settings.focus {
                        window.focus(focus, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    fn password_form_event(&mut self, place: FormPlace, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            InputEvent::Changed => {
                if let Some(form) = self.mail.password_form_mut(place) {
                    form.error = None;
                }
                cx.notify();
            }
            InputEvent::Focused | InputEvent::Blurred => {
                if let Some(form) = self.mail.password_form_mut(place) {
                    form.focused = *event == InputEvent::Focused;
                }
                cx.notify();
            }
            InputEvent::Enter => self.submit_password_form(place, window, cx),
            InputEvent::Escape => self.close_password_form(place, window, cx),
            _ => cx.notify(),
        }
    }

    /// 验证并保存: the new password tried and saved, then 已更新 … 的密码，正在同步; a refusal
    /// is shown under the field, whose text is selected for another try.
    pub(crate) fn submit_password_form(&mut self, place: FormPlace, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.mail.password_form(place) else { return };
        let password = form.input.read(cx).text().to_owned();
        if form.saving || password.trim().is_empty() {
            return;
        }
        let account_id = form.account_id.clone();
        let Some(core) = self.mail_running() else {
            return self.run_menu_action(MenuAction::Pending("update-password (sample mailbox)"), window, cx);
        };
        let email = self.mail.details.iter().find(|a| a.id == account_id).map(|a| a.email.clone()).unwrap_or_default();
        if let Some(form) = self.mail.password_form_mut(place) {
            form.saving = true;
            form.error = None;
        }
        cx.notify();
        let task = core.update_account_password(&account_id, &password);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |app, window, cx| {
                let lang = app.lang;
                match result {
                    Ok(_) => {
                        app.toast(ToastKind::Success, lang.tf("已更新 {0} 的密码，正在同步", &[&email]), None, cx);
                        if app.mail.password_form(place).is_some_and(|f| f.account_id == account_id) {
                            app.close_password_form(place, window, cx);
                        }
                        app.refresh_mailbox(None, window, cx);
                    }
                    Err(e) => {
                        let message = lang.diagnostic(e.message());
                        if let Some(form) = app.mail.password_form_mut(place).filter(|f| f.account_id == account_id) {
                            form.saving = false;
                            form.error = Some(message);
                            let input = form.input.clone();
                            window.focus(&input.read(cx).focus_handle(cx), cx);
                            input.update(cx, |input, cx| input.select_all(cx));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The form, in `place`'s spacing (`pt-1.5 pb-0.5` under the strip's line; `pt-2.5` and a
    /// line above it in Settings). `measuring`: Settings' copy laid out for its height only,
    /// without the field's text and without motion.
    pub(crate) fn render_password_form(
        &self,
        place: FormPlace,
        account: &AccountDetails,
        measuring: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let form = self.mail.drawn_password_form(place).filter(|f| f.account_id == account.id)?;
        let t = self.theme();
        let lang = self.lang;
        let small = |text: String, color| {
            div().break_words().text_size(px(11.)).line_height(px(17.875)).text_color(color).child(text)
        };
        // The provider's own words on which password it wants; the custom server's hint is
        // about finding servers, which is not the question here.
        let hint = (account.provider != "customImap")
            .then(|| self.mail.presets.iter().find(|p| super::provider_id(&p.id) == account.provider).map(|p| p.auth_hint.clone()))
            .flatten();
        let help = password_help_url(&account.provider);
        let focused = form.focused;
        let ready = !form.input.read(cx).text().trim().is_empty() && !form.saving;
        let visible = form.visible;
        let id = account.id.clone();
        let field = div()
            .relative()
            .min_w_0()
            .flex_1()
            .h(px(28.))
            .rounded(px(8.))
            .border_1()
            .border_color(if focused { t.accent } else { t.border })
            .bg(t.surface)
            .pl(px(10.))
            .pr(px(32.))
            .flex()
            .items_center()
            .when(form.saving, |d| d.opacity(0.6))
            .when(!measuring, |d| d.child(div().flex_1().min_w_0().child(form.input.clone())))
            .child(
                div()
                    .id(("password-eye", place as usize))
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(if visible { "eye-off" } else { "eye" }, 14., t.ink_3))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(form) = app.mail.password_form_mut(place) {
                            form.visible = !form.visible;
                            let secret = !form.visible;
                            form.input.update(cx, |input, cx| {
                                input.secret = secret;
                                cx.notify();
                            });
                        }
                        cx.notify();
                    })),
            );
        let leading = form.saving.then(|| spinner(format!("password-spin-{}", place as usize), 14., gpui::white().into()));
        let submit = press_button(
            t,
            ("password-save", place as usize),
            lang.t(if form.saving { "验证中…" } else { "验证并保存" }),
            leading,
            Variant::Primary,
            Size::Sm,
            false,
            None,
            !ready,
        )
        .when(ready, |d| d.on_click(cx.listener(move |app, _, window, cx| app.submit_password_form(place, window, cx))));
        let servers = (account.needs_reauth && account.last_synced_at.is_none()).then(|| {
            small(
                if account.receive_only {
                    format!("{} · {}", lang.t("仅收信"), account.incoming_host)
                } else {
                    lang.tf("收件服务器 {0} · 发件服务器 {1}", &[&account.incoming_host, &account.smtp_host])
                },
                t.ink_3,
            )
        });
        let hint = hint.map(|hint| {
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .text_size(px(11.))
                .line_height(px(17.875))
                .text_color(t.ink_3)
                .child(lang.t(&hint))
                .when_some(help, |d, url| {
                    d.child(
                        div()
                            .id(("password-help", place as usize))
                            .ml(px(4.))
                            .flex()
                            .items_center()
                            .gap(px(2.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.accent_text)
                            .hover(|s| s.underline())
                            .child(waftmail_mail_view::skip_ink_text(lang.t("查看官方授权码获取入口")))
                            .child(icon("external-link", 12., t.accent_text))
                            .on_click(move |_, _, cx| cx.open_url(url)),
                    )
                })
        });
        let error = form.error.clone().map(|e| small(e, t.red));
        let _ = id;
        let duration = if place == FormPlace::Strip { STRIP_REVEAL } else { SETTINGS_REVEAL };
        let content = div()
                .key_context("PasswordForm")
                .flex()
                .flex_col()
                .gap(px(6.))
                .map(|d: Div| match place {
                    FormPlace::Strip => d.pt(px(6.)).pb(px(2.)),
                    FormPlace::Settings => d.pt(px(10.)).border_t_1().border_color(t.border_subtle),
                })
                .children(servers)
                .children(hint)
                .child(div().flex().items_center().gap(px(6.)).child(field).child(submit))
                .children(error)
                .into_any_element();
        if measuring {
            return self.mail.password_reveal_ref(place).shown.then_some(content);
        }
        self.mail.password_reveal_ref(place).render(&format!("password-form-{}", place as usize), content, duration)
    }
}
