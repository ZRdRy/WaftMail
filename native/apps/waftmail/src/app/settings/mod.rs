//! Waft 设置 (`SettingsModal.tsx`, `SettingsRows.tsx`): the settings dialog over the window,
//! with its list of pages on the left and the page on the right. Opened with the sidebar's
//! gear, ⌘, (which also closes it) and `open_settings` from elsewhere (`setSettingsOpen(true,
//! tab)`); Escape, the close button and a click beside the dialog close it.
//!
//! 通用, 账号 (`accounts.rs`, with its WebDAV 同步 card in `webdav.rs`), 联系人, 阅读, 撰写与签名,
//! 翻译 (`translation.rs`), 快捷键, Agent 访问 and 关于 are drawn and work; AI 与安全 is listed and
//! says the native client doesn't have it yet.
//!
//! Every change is saved at once to the settings the desktop app keeps (`kv_settings`
//! `app_settings`), keeping fields this build doesn't know, and applied where the native
//! client has the feature: language, theme, 深色模式下调暗邮件, 文字大小 (and ⌘+ ⌘- ⌘0),
//! 打开邮件时自动标为已读 and 移至废纸篓前显示确认. The rest is stored for the desktop app;
//! in particular nothing here changes the system (start at login, the Dock or menu bar icon).
//! Without the mail database (the sample mailbox) the settings live in memory for the run.

pub mod accounts;
pub mod agent;
pub mod ai;
// 应用锁 in 通用 (app/lock.rs).
mod app_lock;
/// AI 回复 of AI 与安全 (AiReplySettings.tsx).
pub mod ai_reply_page;
pub mod contacts;
// 决策模型 and 待办提取 of AI 与安全 (DecisionSettings.tsx, AiTodoSettings.tsx).
pub mod decision;
pub mod field;
/// The sidebar's selection sliding between pages (`settings-nav-pill`).
pub(crate) mod nav_pill;
/// `NotificationPermissionRow` (src/system/notify.rs reads the state).
pub(crate) mod notification_row;
/// 界面语言, 文字大小 and 快捷键方案 end to end (tests/settings_prefs_e2e.rs).
mod prefs_e2e;
/// 网络代理 on 通用.
pub mod proxy;
pub mod translation;
pub mod values;
mod view;
/// 服务器与网络 on 账号: a mailbox's sending turned on and off, and how it is reached.
pub mod servers;
pub(crate) use view::{select_list_top, SELECT_ITEM, SELECT_PAD};
/// WebDAV 同步 on 账号 (`WebDavSettings`, `WebDavCredentialSettings`).
pub mod icloud;
pub mod webdav;

pub(crate) use view::compact_row_line;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{actions, prelude::*, px, App, Bounds, Context, Entity, FocusHandle, KeyBinding, Pixels, ScrollHandle, Subscription, Window};
use waftmail_core::models::AppSettings;
use waftmail_core::AccountProfile;

use super::toast::ToastKind;
use super::WaftApp;
use crate::i18n::Lang;
use field::{Field, FieldEvent};
use values::{Change, Page};

actions!(waft_settings, [ToggleSettings, ZoomIn, ZoomOut, ZoomReset]);

/// ⌘, opens and closes the dialog, ⌘+ ⌘- ⌘0 set the text size (useHotkeys.ts), anywhere in the
/// window but under a confirmation.
pub fn bind_keys(cx: &mut App) {
    const WHERE: Option<&str> = Some("MailWindow && !Confirm");
    cx.bind_keys([
        KeyBinding::new("cmd-,", ToggleSettings, WHERE),
        KeyBinding::new("ctrl-,", ToggleSettings, WHERE),
        KeyBinding::new("cmd-=", ZoomIn, WHERE),
        KeyBinding::new("cmd-+", ZoomIn, WHERE),
        KeyBinding::new("ctrl-=", ZoomIn, WHERE),
        KeyBinding::new("cmd--", ZoomOut, WHERE),
        KeyBinding::new("ctrl--", ZoomOut, WHERE),
        KeyBinding::new("cmd-0", ZoomReset, WHERE),
        KeyBinding::new("ctrl-0", ZoomReset, WHERE),
    ]);
}

/// The keys that differ between the 快捷键方案 (useHotkeys.ts's `preset`), on the mail list
/// `list`: ↑ and ↓ move only in Waft 现代 (J and K in both); A answers all and ⇧I marks read or
/// unread only in Gmail 经典 (⇧R and U in both). The main window says `Gmail` in its key
/// context while that scheme is chosen ([`WaftApp::mail_key_context`]).
pub fn bind_scheme_keys(cx: &mut App, list: &str) {
    let modern = format!("{list} && !Gmail");
    let gmail = format!("{list} && Gmail");
    cx.bind_keys([
        KeyBinding::new("down", super::NextMail, Some(&modern)),
        KeyBinding::new("up", super::PreviousMail, Some(&modern)),
        // `key === "a"` after `e.key.toLowerCase()`: with or without Shift.
        KeyBinding::new("a", crate::compose::ReplyAllMail, Some(&gmail)),
        KeyBinding::new("shift-a", crate::compose::ReplyAllMail, Some(&gmail)),
        KeyBinding::new("shift-i", super::ToggleRead, Some(&gmail)),
    ]);
}

impl WaftApp {
    /// The main window's key context: `MailWindow`, with `Flow` in 逐封处理 and `Gmail` while
    /// the Gmail 经典 scheme is chosen ([`bind_scheme_keys`]).
    pub(crate) fn mail_key_context(&self) -> &'static str {
        match (self.flow.active, self.settings.values.shortcut_preset == "gmail") {
            (false, false) => "MailWindow",
            (true, false) => "MailWindow Flow",
            (false, true) => "MailWindow Gmail",
            (true, true) => "MailWindow Flow Gmail",
        }
    }
}

/// ⌘+ and ⌘-: a tenth more or less, between 80% and 140%.
pub fn zoom_step(zoom: f64, up: bool) -> f64 {
    let next = ((zoom + if up { 0.1 } else { -0.1 }) * 10.).round() / 10.;
    if up { next.min(1.4) } else { next.max(0.8) }
}

/// A list of choices open under its select (the system's pop-up menu in the app).
pub struct SelectPopup {
    pub id: &'static str,
    pub choices: Vec<(String, String)>,
    pub current: String,
    pub highlighted: usize,
    pub anchor: Bounds<Pixels>,
}

/// The 默认签名账号 editor: the account, its name and signature as read, and the fields.
pub struct SignatureEditor {
    pub account: String,
    pub email: String,
    pub original: AccountProfile,
    pub name: Entity<Field>,
    pub body: Entity<Field>,
    pub saving: bool,
    _subscriptions: Vec<Subscription>,
}

pub struct SettingsState {
    pub open: bool,
    /// When the dialog opened, for its entrance (ModalDialog's).
    pub opened: std::time::Instant,
    /// When the page on show was put up, for its entrance (the page's `motion.div key={tab}`).
    pub page_shown: std::time::Instant,
    /// The 文字大小 preview's size as it moves to a new one (`transition-[font-size]`), from
    /// its first frame on the page.
    pub preview: std::cell::Cell<Option<crate::motion::Transition>>,
    /// `settingsTab`: the page asked for last; opening again without one shows it.
    pub tab: String,
    pub page: Page,
    /// The settings as stored (in memory without the mail database).
    pub values: AppSettings,
    /// 打开邮件时自动获取 AI 复核意见 (`aiConfig.autoAnalyzePhishing`).
    pub ai_phishing: bool,
    pub allowed_senders: Vec<String>,
    /// Indexed messages and the bytes of their cached bodies.
    pub cache: (i64, i64),
    /// The account 默认签名账号 shows (`sigAccId`), kept while the dialog is closed.
    pub signature_account: Option<String>,
    pub signature: Option<SignatureEditor>,
    /// Profiles saved in this run without the mail database.
    pub sample_profiles: HashMap<String, AccountProfile>,
    pub select: Option<SelectPopup>,
    /// Explorer's menu row as on Windows, for a screenshot from a Mac.
    pub explorer_demo: Option<bool>,
    pub scroll: ScrollHandle,
    pub focus: Option<FocusHandle>,
    /// Where each select was drawn, for its list.
    pub select_bounds: Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>,
    /// The select with focus (while the dialog's own focus handle has it), and whether it
    /// shows the ring (`focus-visible`: reached by Tab, not by a click).
    pub tab_select: Option<(&'static str, bool)>,
    /// 联系人's preview (`ContactSettings`).
    pub contacts: contacts::ContactsState,
    /// Agent 访问 (`AgentAccessSettings`).
    pub agent: agent::AgentState,
    /// 翻译 (`TranslationSettings`, `translation.rs`).
    pub translation: translation::TranslationSettings,
    /// AI 与安全 (`ai.rs`), and the AI settings as last read or saved.
    pub ai: ai::AiSettings,
    /// iCloud sync on 账号 and in 添加邮箱账号 (`icloud.rs`).
    pub icloud: icloud::ICloudState,
    /// WebDAV 同步 on 账号 (`webdav.rs`).
    pub webdav: webdav::WebDavState,
    /// 决策模型 and 待办提取 (`decision.rs`).
    pub decision: decision::DecisionSettings,
    /// 网络代理 on 通用 (`proxy.rs`).
    pub proxy: proxy::ProxyCard,
    /// The sidebar's selection as it slides to another page (`nav_pill.rs`).
    pub nav_pill: nav_pill::NavPill,
}

/// The language and theme the window opens in: with a mail database, the ones saved in
/// Settings, unless `--lang` / `--theme` were given (the screenshots give both); in sample
/// mode the command line's.
pub fn startup_look(core: Option<&waftmail_core::Core>, lang: Lang, theme: super::ThemeChoice) -> (Lang, super::ThemeChoice) {
    let Some(stored) = core.and_then(|core| core.settings().ok()) else { return (lang, theme) };
    let given = |flag: &str| std::env::args().any(|arg| arg == flag);
    values::startup_look(&stored, given("--lang").then_some(lang), given("--theme").then_some(theme))
}

/// A first run (`adoptSettings`): with no interface language saved yet, the one the window
/// opens in is saved, so a later change of the system's language doesn't switch the app under
/// the user. That is the installer's choice on Windows (the desktop's `initialize_ui_language`,
/// done before the window reads the settings), else `--lang` when given (the stand-in for the
/// web view's cached language), else the system's (`systemUiLanguage`). Returns the language
/// saved, if this was a first run.
pub fn adopt_first_run_language(core: Option<&waftmail_core::Core>, lang: Lang) -> Option<&'static str> {
    let core = core?;
    if !core.settings().ok()?.language.is_empty() {
        return None;
    }
    let given = std::env::args().any(|arg| arg == "--lang");
    let adopted = installer_language()
        .unwrap_or_else(|| if given { values::lang_tag(lang) } else { values::detect_ui_language(&values::system_languages()) });
    match core.update_settings(|s| {
        if s.language.is_empty() {
            s.language = adopted.to_owned();
        }
    }) {
        Ok(saved) => Some(values::ui_language(&saved.language)),
        Err(e) => {
            // Not saved: the next launch adopts the system language again.
            eprintln!("[waftmail-native] could not save the interface language: {e}");
            None
        }
    }
}

/// The language picked in the Windows installer (`windows_installer_language`): NSIS keeps its
/// language ID under the app's key.
#[cfg(target_os = "windows")]
fn installer_language() -> Option<&'static str> {
    // The installer writes it under `Software\${BUNDLEID}`: this build's identifier.
    let key = windows_registry::CURRENT_USER.open(format!("Software\\{}", crate::identity::IDENTIFIER)).ok()?;
    match key.get_u32("InstallerLanguage").ok()? {
        2052 => Some("zh-CN"),
        1028 => Some("zh-Hant"),
        1033 => Some("en"),
        1041 => Some("ja"),
        1036 => Some("fr"),
        1034 => Some("es"),
        _ => None,
    }
}

#[cfg(not(target_os = "windows"))]
fn installer_language() -> Option<&'static str> {
    None
}

impl SettingsState {
    /// The settings as the window opens: from the database, or a fresh database's in the
    /// language and theme the window was opened with.
    pub fn new(core: Option<&waftmail_core::Core>, lang: Lang, theme: super::ThemeChoice) -> Self {
        let values = match core {
            Some(core) => core.settings().unwrap_or_else(|e| {
                eprintln!("[waftmail-native] could not read the settings: {e}");
                AppSettings::default()
            }),
            None => values::sample_settings(lang, theme),
        };
        SettingsState {
            open: false,
            opened: std::time::Instant::now(),
            page_shown: std::time::Instant::now(),
            preview: Default::default(),
            tab: "general".into(),
            page: Page::General,
            values,
            ai_phishing: false,
            allowed_senders: Vec::new(),
            cache: (0, 0),
            signature_account: None,
            signature: None,
            sample_profiles: HashMap::new(),
            select: None,
            explorer_demo: None,
            scroll: ScrollHandle::new(),
            focus: None,
            select_bounds: Default::default(),
            tab_select: None,
            contacts: Default::default(),
            agent: Default::default(),
            translation: Default::default(),
            ai: Default::default(),
            icloud: Default::default(),
            webdav: Default::default(),
            decision: Default::default(),
            proxy: Default::default(),
            nav_pill: Default::default(),
        }
    }
}

impl WaftApp {
    /// `setSettingsOpen(true, tab)`: the dialog on `tab`'s page, or on the page asked for last.
    pub(crate) fn open_settings(&mut self, tab: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = tab {
            self.settings.tab = tab.to_owned();
        }
        self.settings.page = Page::for_tab(&self.settings.tab);
        self.settings.nav_pill.settle();
        if !self.settings.open {
            self.settings.opened = std::time::Instant::now();
        }
        self.settings.open = true;
        self.settings.select = None;
        self.settings.signature = None;
        self.settings.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.load_settings_extras();
        let focus = self.settings.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        window.focus(&focus, cx);
        self.show_settings_page(window, cx);
        cx.notify();
    }

    pub(crate) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings.open {
            return;
        }
        self.settings.open = false;
        self.settings.select = None;
        self.settings.signature = None;
        self.leave_accounts_page();
        self.unmount_translation_page(cx);
        self.unmount_decision_page(cx);
        self.unmount_ai_page();
        self.unmount_proxy_card();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// What the dialog reads as it opens (`listAllowedImageSenders`, `getCacheStats`,
    /// `getAiConfig`).
    fn load_settings_extras(&mut self) {
        match self.mailbox.core.clone() {
            Some(core) => {
                self.settings.ai_phishing = core.ai_auto_analyze_phishing().unwrap_or(false);
                self.settings.allowed_senders = core.allowed_image_senders().unwrap_or_default();
                self.settings.cache = core.cache_stats().unwrap_or((0, 0));
            }
            None => {
                // The sample mailbox: its conversations, and the size of their mail files.
                let bytes = self
                    .mailbox
                    .sample
                    .iter()
                    .map(|t| match &t.body {
                        crate::model::BodySource::File(path) => std::fs::metadata(path).map_or(0, |m| m.len() as i64),
                        crate::model::BodySource::Stored => 0,
                    })
                    .sum();
                self.settings.cache = (self.mailbox.sample.len() as i64, bytes);
            }
        }
    }

    /// A page shown: the scroll back at the top, and the signature editor for its page.
    fn show_settings_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.scroll.set_offset(gpui::point(px(0.), px(0.)));
        // The page comes in afresh, its preview at the size set.
        self.settings.page_shown = std::time::Instant::now();
        self.settings.preview.set(None);
        // The pages read afresh as they mount in the app; 联系人 forgets its preview.
        self.settings.contacts = contacts::ContactsState::default();
        if self.settings.page == Page::Agent {
            self.load_agent_access(cx);
        }
        if self.settings.page == Page::General {
            self.mount_proxy_card(window, cx);
        } else {
            self.unmount_proxy_card();
        }
        if self.settings.page == Page::Accounts {
            self.load_accounts_page(window, cx);
        } else {
            self.leave_accounts_page();
        }
        if self.settings.page == Page::Translation {
            self.mount_translation_page(window, cx);
        } else {
            self.unmount_translation_page(cx);
        }
        if self.settings.page == Page::Ai {
            self.mount_ai_page(window, cx);
        } else {
            self.unmount_decision_page(cx);
            self.unmount_ai_page();
        }
        if self.settings.page == Page::Compose {
            if self.settings.signature.is_none() {
                self.load_signature(window, cx);
            }
        } else {
            // Leaving the page drops what wasn't saved, as the app's editor reloads then.
            self.settings.signature = None;
        }
    }

    pub(crate) fn select_settings_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.select = None;
        if self.settings.page != page {
            // The highlight slides from the page it was on (`settings-nav-pill`).
            let index = |p: Page| Page::ALL.iter().position(|x| *x == p).unwrap_or(0);
            self.settings.nav_pill.moved(index(self.settings.page), index(page), std::time::Instant::now());
            self.settings.page = page;
            self.show_settings_page(window, cx);
        }
        cx.notify();
    }

    /// The name and signature of an account as stored.
    fn account_profile(&self, id: &str) -> Option<(String, AccountProfile)> {
        let account = self.mailbox.accounts.iter().find(|a| a.id == id)?;
        let profile = match &self.mailbox.core {
            Some(core) => core
                .list_accounts()
                .ok()
                .and_then(|list| list.into_iter().find(|a| a.id == id))
                .map(|a| AccountProfile { display_name: a.display_name, signature: a.signature })?,
            None => self.settings.sample_profiles.get(id).cloned().unwrap_or_else(|| AccountProfile {
                display_name: account.display_name.clone(),
                signature: String::new(),
            }),
        };
        Some((account.email.clone(), profile))
    }

    /// The editor for the chosen account (or the first), as stored.
    fn load_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = self
            .settings
            .signature_account
            .clone()
            .filter(|id| self.mailbox.accounts.iter().any(|a| &a.id == id))
            .or_else(|| self.mailbox.accounts.first().map(|a| a.id.clone()));
        let Some(id) = chosen else {
            self.settings.signature = None;
            return;
        };
        let Some((email, profile)) = self.account_profile(&id) else { return };
        let t = self.theme();
        let lang = self.lang;
        let style = view::field_style(t);
        let name = cx.new(|cx| {
            let mut f = Field::new("", false, style, window, cx);
            f.tab_stop = true;
            f.set_text(&profile.display_name, cx);
            f
        });
        let body = cx.new(|cx| {
            let mut f = Field::new(lang.t("此致\nAlex Chen"), true, style, window, cx);
            f.tab_stop = true;
            f.set_text(&profile.signature, cx);
            f
        });
        let subscriptions = vec![
            cx.subscribe(&name, |_, _, _: &FieldEvent, cx| cx.notify()),
            cx.subscribe(&body, |_, _, _: &FieldEvent, cx| cx.notify()),
        ];
        self.settings.signature_account = Some(id.clone());
        self.settings.signature =
            Some(SignatureEditor { account: id, email, original: profile, name, body, saving: false, _subscriptions: subscriptions });
    }

    /// 保存签名: the name and signature saved to the account (`editAccountProfile`), unless
    /// the account changed since the page read it.
    pub(crate) fn save_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.settings.signature.as_mut() else { return };
        if editor.saving {
            return;
        }
        let typed_name = editor.name.read(cx).text().to_owned();
        let updated = AccountProfile {
            display_name: values::saved_display_name(&editor.original.display_name, &typed_name, &editor.email),
            signature: editor.body.read(cx).text().to_owned(),
        };
        let (id, original) = (editor.account.clone(), editor.original.clone());
        editor.saving = true;
        let result = match &self.mailbox.core {
            Some(core) => core.edit_account_profile(&id, &original, &updated).map_err(|e| e.message().to_owned()),
            None => {
                self.settings.sample_profiles.insert(id.clone(), updated.clone());
                Ok(())
            }
        };
        match result {
            Ok(()) => {
                if let Some(account) = self.mailbox.accounts.iter_mut().find(|a| a.id == id) {
                    account.display_name = updated.display_name.clone();
                }
                // Read again, as the app does after `refreshAll`.
                self.settings.signature = None;
                self.load_signature(window, cx);
                let done = self.lang.t("已保存签名设置");
                self.toast(ToastKind::Success, done, None, cx);
            }
            Err(message) => {
                if let Some(editor) = self.settings.signature.as_mut() {
                    editor.saving = false;
                }
                let text = self.lang.diagnostic(&message);
                self.toast(ToastKind::Error, text, None, cx);
            }
        }
        cx.notify();
    }

    /// `updateSettings`: the change saved onto what is stored, then applied. When it can't be
    /// saved nothing changes and the app's message says so.
    pub(crate) fn change_setting(&mut self, change: Change, cx: &mut Context<Self>) {
        // 开机自动启动 is registered before the change is saved, and a failure saves nothing,
        // as the desktop's `save_settings` does (src/system/autostart.rs).
        let mut next = self.settings.values.clone();
        change.apply(&mut next);
        if let Err(e) = crate::system::before_settings_saved(&self.settings.values, &next, cx) {
            eprintln!("[waftmail-native] could not save the settings: {e}");
            let text = self.lang.t("无法保存设置，请稍后重试");
            self.toast(ToastKind::Error, text, None, cx);
            cx.notify();
            return;
        }
        let saved = match &self.mailbox.core {
            Some(core) => core.update_settings(|s| change.apply(s)),
            None => {
                let mut next = self.settings.values.clone();
                change.apply(&mut next);
                Ok(next)
            }
        };
        match saved {
            Ok(next) => {
                self.settings.values = next;
                self.apply_setting(&change, cx);
            }
            Err(e) => {
                eprintln!("[waftmail-native] could not save the settings: {e}");
                let text = self.lang.t("无法保存设置，请稍后重试");
                self.toast(ToastKind::Error, text, None, cx);
            }
        }
        cx.notify();
    }

    /// 用 Waft 发送 in Explorer's menu, kept by Windows itself (src/system/explorer_menu.rs).
    fn set_explorer_menu(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Err(e) = crate::system::explorer_menu::set(on, cx) {
            eprintln!("[waftmail-native] could not change Explorer's menu: {e}");
            let text = self.lang.t("无法保存设置，请稍后重试");
            self.toast(ToastKind::Error, text, None, cx);
        }
        cx.notify();
    }

    /// What a saved change does in this client.
    fn apply_setting(&mut self, change: &Change, cx: &mut Context<Self>) {
        match change {
            Change::Language(tag) => {
                self.lang = Lang::parse(values::ui_language(tag));
                cx.text_system().set_language(Some(self.lang.tag()));
                self.rebuild_rows();
                // The signature's placeholder is in the interface language.
                if let Some(editor) = &self.settings.signature {
                    let placeholder = self.lang.t("此致\nAlex Chen");
                    editor.body.update(cx, |f, cx| f.set_placeholder(placeholder, cx));
                }
            }
            Change::Theme(value) => {
                self.theme_choice = values::theme_choice(value);
                cx.set_global(self.theme_choice);
                self.reload_body();
            }
            Change::DarkenMessages(on) => {
                self.darken_messages = *on;
                if self.theme().dark {
                    self.reload_body();
                }
            }
            // The bodies sanitized again with or without the tracker pixels.
            Change::TextZoom(_) | Change::BlockTrackers(_) => self.reload_body(),
            // The bodies whose pictures this allows or blocks now, made again (`allowByDefault`).
            Change::BlockRemoteImages(_) => self.refresh_remote_images(),
            // The list measures its rows again at the new height.
            Change::ListDensity(_) => self.rebuild_rows(),
            _ => {}
        }
        // The menu bar item, the tray's words and the Dock follow (src/system).
        crate::system::settings_changed(&self.settings.values, cx);
        cx.notify();
    }

    /// 打开邮件时自动获取 AI 复核意见: saved to the AI service's settings.
    pub(crate) fn set_ai_phishing(&mut self, on: bool, cx: &mut Context<Self>) {
        let saved = match &self.mailbox.core {
            Some(core) => core.set_ai_auto_analyze_phishing(on).map_err(|e| e.message().to_owned()),
            None => Ok(()),
        };
        match saved {
            Ok(()) => self.settings.ai_phishing = on,
            Err(message) => {
                let text = self.lang.diagnostic(&message);
                self.toast(ToastKind::Error, text, None, cx);
            }
        }
        cx.notify();
    }

    /// 移除 a sender from the legacy image permissions.
    pub(crate) fn revoke_image_sender(&mut self, email: String, cx: &mut Context<Self>) {
        if let Some(core) = &self.mailbox.core {
            if let Err(e) = core.revoke_image_sender(&email) {
                let text = self.lang.diagnostic(e.message());
                self.toast(ToastKind::Error, text, None, cx);
                return;
            }
        }
        self.settings.allowed_senders.retain(|s| *s != email);
        cx.notify();
    }

    /// ⌘+ ⌘- ⌘0 (`updateSettings((saved) => …)`).
    fn zoom_text(&mut self, step: Option<bool>, cx: &mut Context<Self>) {
        let zoom = match step {
            Some(up) => zoom_step(self.settings.values.text_zoom, up),
            None => 1.0,
        };
        self.change_setting(Change::TextZoom(zoom), cx);
    }

    /// A choice made in an open select.
    pub(crate) fn choose_setting(&mut self, id: &'static str, value: String, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.select = None;
        let change = match id {
            "language" => Some(Change::Language(value)),
            "theme" => Some(Change::Theme(value)),
            "density" => Some(Change::ListDensity(value)),
            "zoom" => value.parse().ok().map(Change::TextZoom),
            "send-delay" => value.parse().ok().map(Change::SendDelaySeconds),
            "shortcut-preset" => Some(Change::ShortcutPreset(value)),
            // 无操作后自动锁定, kept with the lock's password (app/lock.rs).
            "lock-idle" => {
                if let Ok(minutes) = value.parse::<u32>() {
                    self.change_lock_options(|options| options.idle_minutes = minutes, cx);
                }
                None
            }
            // `changeSyncRange`: saved, then every mailbox syncs with it.
            "sync-range" => {
                self.change_setting(Change::SyncWindowDays(super::mail::add_account::sync_range_days(&value)), cx);
                if let Some(core) = self.mail_running() {
                    let task = core.sync_account(None);
                    cx.background_spawn(async move {
                        let _ = task.await;
                    })
                    .detach();
                }
                None
            }
            "storage-account" => {
                self.choose_storage_account(value, cx);
                None
            }
            proxy::MODE_SELECT => {
                self.choose_proxy_mode(value, window, cx);
                None
            }
            proxy::KIND_SELECT => {
                self.choose_proxy_kind(value, cx);
                None
            }
            servers::NETWORK_SELECT => {
                self.choose_account_network(value, cx);
                None
            }
            servers::TLS_SELECT => {
                self.choose_servers_tls(value, cx);
                None
            }
            "tr-target" | "tr-auto" | "tr-provider" => {
                self.choose_translation_setting(id, value, cx);
                None
            }
            "ai-preset" => {
                self.choose_ai_preset(value, cx);
                None
            }
            // 决策模型's 接口类型 and 待办提取's 待办扫描范围 (decision.rs).
            "decision-protocol" => {
                self.choose_decision_protocol(value, window, cx);
                None
            }
            "todo-scan" => value.parse().ok().map(Change::TodoScanHours),
            "signature-account" => {
                if self.settings.signature_account.as_deref() != Some(value.as_str()) {
                    self.settings.signature_account = Some(value);
                    self.settings.signature = None;
                    self.load_signature(window, cx);
                }
                None
            }
            _ => None,
        };
        if let Some(change) = change {
            self.change_setting(change, cx);
        }
        cx.notify();
    }

    /// The window's actions for the dialog: ⌘, and the text size keys.
    pub(super) fn with_settings_actions(d: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        d.on_action(cx.listener(|app, _: &ToggleSettings, window, cx| {
            if app.settings.open {
                app.close_settings(window, cx);
            } else {
                app.open_settings(None, window, cx);
            }
        }))
        .on_action(cx.listener(|app, _: &ZoomIn, _, cx| app.zoom_text(Some(true), cx)))
        .on_action(cx.listener(|app, _: &ZoomOut, _, cx| app.zoom_text(Some(false), cx)))
        .on_action(cx.listener(|app, _: &ZoomReset, _, cx| app.zoom_text(None, cx)))
    }

    /// `--demo settings-<tab>`: the dialog open on a page, for screenshots, and
    /// `settings-e2e` (see `run_settings_e2e`).
    pub(super) fn settings_demo(&mut self, demo: &str, window: &mut Window, cx: &mut Context<Self>) {
        match demo.strip_prefix("settings-") {
            Some("e2e") => self.run_settings_e2e(window, cx),
            Some("prefs-e2e") => self.run_prefs_e2e(window, cx),
            Some(rest) if rest.starts_with("prefs-e2e-check:") => self.run_prefs_check(rest["prefs-e2e-check:".len()..].to_owned(), window, cx),
            // Agent 访问 has no tab of its own (`normalizeTab` opens 通用 for it): its item is
            // clicked. `-on` turns access on for the first mailbox with drafts allowed;
            // `-ready` draws the page as with the listener running.
            Some(agent @ ("agent" | "agent-on" | "agent-ready")) => {
                self.settings.agent.pretend_listening = agent == "agent-ready";
                self.open_settings(None, window, cx);
                self.select_settings_page(Page::Agent, window, cx);
                if agent != "agent" {
                    let account_ids = self.mailbox.accounts.iter().take(1).map(|a| a.id.clone()).collect();
                    self.save_agent_access(waftmail_core::AgentAccess { enabled: true, all_accounts: false, account_ids, allow_drafts: true }, cx);
                }
            }
            // 联系人 after choosing this file: its preview.
            Some(rest) if rest.starts_with("contacts-preview:") => {
                self.open_settings(Some("contacts"), window, cx);
                let path = std::path::PathBuf::from(&rest["contacts-preview:".len()..]);
                let result = match self.mailbox.core.clone() {
                    Some(core) => contacts::read_preview(&core, &path),
                    None => Err("原生版暂未接入这项功能".to_owned()),
                };
                self.show_contacts_preview(result, cx);
            }
            // `contacts-e2e:<csv>:<dir>`: preview, import and export (to `dir`) as the buttons do.
            Some(rest) if rest.starts_with("contacts-e2e:") => self.run_contacts_e2e(&rest["contacts-e2e:".len()..], window, cx),
            // 阻止跟踪器 turned off once the reader shows the selected mail, as the switch does
            // while a mail is open; prints the reader's tracker count before and after.
            Some("trackers-off") => {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(1200)).await;
                    let _ = this.update(cx, |app, cx| {
                        let count = |app: &Self| app.reader.thread.as_ref().map(|v| v.cards.iter().map(|c| c.trackers.0).sum::<usize>());
                        println!("settings-trackers: blocked before {:?}", count(app));
                        app.change_setting(Change::BlockTrackers(false), cx);
                        println!("settings-trackers: blocked after {:?}, stored blockTrackers {}", count(app), app.settings.values.block_trackers);
                    });
                })
                .detach();
            }
            // 账号 with a row's form open: `accounts-edit`, `-remove`, `-password`, `-storage`.
            Some(rest) if rest.starts_with("accounts-") => self.accounts_demo(rest, window, cx),
            // 通用's 网络代理 card in one of its states.
            Some(rest) if rest.starts_with("proxy-") => self.proxy_demo(&rest["proxy-".len()..], window, cx),
            // 账号's iCloud card in one of its states, or used with a folder in the place of iCloud.
            Some(rest) if rest.starts_with("icloud-") => self.icloud_demo(&rest["icloud-".len()..], window, cx),
            // 账号's WebDAV 同步 card in one of its states, or used against a loopback server.
            Some(rest) if rest.starts_with("webdav") => self.webdav_demo(rest, window, cx),
            // 通用 as on Windows, scrolled to the row of Explorer's menu.
            Some("explorer-menu") => {
                self.settings.explorer_demo = Some(true);
                self.open_settings(Some("general"), window, cx);
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(std::time::Duration::from_millis(600)).await;
                    let _ = this.update(cx, |app, cx| {
                        app.settings.scroll.scroll_to_bottom();
                        cx.notify();
                    });
                })
                .detach();
            }
            // AI 与安全, then 测试连接, or 自定义 chosen in 服务商预设.
            Some("ai-test") => {
                self.open_settings(Some("ai"), window, cx);
                self.test_ai(None, cx);
            }
            // AI 回复 used as a person would (tests/ai_reply_settings_e2e.rs).
            Some("aiReply-e2e") => self.run_ai_reply_settings_e2e(window, cx),
            // AI 回复 with the first quick reply open for editing.
            Some("aiReply-edit") => {
                self.open_settings(Some("aiReply"), window, cx);
                cx.defer_in(window, |app, window, cx| {
                    app.sync_ai_reply_page(window, cx);
                    let item = Some((ai_reply_page::PresetList::QuickReplies, "confirm".to_owned()));
                    app.edit_ai_reply_preset(item, window, cx);
                });
            }
            Some("ai-custom") => {
                self.open_settings(Some("ai"), window, cx);
                self.choose_setting("ai-preset", "custom".into(), window, cx);
            }
            // AI 模型 used through the mail core against a loopback model (tests/ai_settings_e2e.rs).
            Some(rest) if rest.starts_with("ai-e2e:") => self.run_ai_settings_e2e(rest["ai-e2e:".len()..].to_owned(), window, cx),
            // 翻译 used through the mail core against a local model (scripts/translation-e2e.sh).
            Some(rest) if rest.starts_with("translation-e2e:") => {
                self.run_translation_settings_e2e(rest["translation-e2e:".len()..].to_owned(), window, cx);
            }
            // 翻译, then 测试翻译.
            Some("translation-test") => {
                self.open_settings(Some("translation"), window, cx);
                self.test_translation(cx);
            }
            // 翻译 with another engine chosen in its select (`google`, `ai`, `deepl`,
            // `microsoft`, `custom_llm`).
            Some(rest) if rest.starts_with("translation-") => {
                self.open_settings(Some("translation"), window, cx);
                self.choose_setting("tr-provider", rest["translation-".len()..].to_owned(), window, cx);
            }
            Some(tab) if !tab.is_empty() => self.open_settings(Some(tab), window, cx),
            _ => self.open_settings(None, window, cx),
        }
    }

    /// Changes the settings the way the dialog does (its selects, switches, the AI switch and
    /// the signature), for the end-to-end check: the stored settings are then read back with
    /// sqlite3. Then, once the window has drawn, presses ⌘= ⌘- ⌘0 ⌘= (text size), J (must do nothing
    /// while the dialog is open) and ⌘, (closes it) through the key bindings. Prints what it
    /// did.
    fn run_settings_e2e(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_settings(Some("general"), window, cx);
        self.choose_setting("theme", "dark".into(), window, cx);
        self.choose_setting("density", "list".into(), window, cx);
        self.change_setting(Change::NewMailNotifications(false), cx);
        self.change_setting(Change::SignInNotch(false), cx);
        self.change_setting(Change::ArchiveAfterReply(!self.settings.values.archive_after_reply), cx);
        self.change_setting(Change::ConfirmBeforeTrash(true), cx);
        self.change_setting(Change::MenuBarMode(true), cx);
        self.change_setting(Change::LaunchAtLogin(true), cx);
        self.change_setting(Change::StartMinimized(true), cx);
        self.select_settings_page(Page::Reading, window, cx);
        self.change_setting(Change::BlockRemoteImages(!self.settings.values.block_remote_images), cx);
        self.change_setting(Change::BlockTrackers(!self.settings.values.block_trackers), cx);
        self.change_setting(Change::DarkenMessages(false), cx);
        self.choose_setting("zoom", "1.25".into(), window, cx);
        self.set_ai_phishing(true, cx);
        self.select_settings_page(Page::Compose, window, cx);
        self.choose_setting("send-delay", "10".into(), window, cx);
        if let Some(editor) = &self.settings.signature {
            editor.body.update(cx, |f, cx| f.set_text("此致\nAlex · e2e", cx));
        }
        self.save_signature(window, cx);
        self.select_settings_page(Page::Shortcuts, window, cx);
        self.choose_setting("shortcut-preset", "gmail".into(), window, cx);
        // 打开邮件时自动标为已读 off: an unread conversation opened stays unread.
        self.select_settings_page(Page::General, window, cx);
        self.change_setting(Change::MarkReadOnOpen(false), cx);
        let unread = self.mailbox.threads.iter().find(|t| t.unread && self.selected.as_deref() != Some(t.id.as_str())).map(|t| t.id.clone());
        if let Some(id) = &unread {
            self.select_thread(id);
        }
        let stayed_unread = unread.as_ref().map(|id| self.mailbox.threads.iter().any(|t| &t.id == id && t.unread));
        self.choose_setting("language", "en".into(), window, cx);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(800)).await;
            let selected_before = this.update_in(cx, |app, window, cx| {
                // The demo opened the dialog before the window took its focus.
                if let Some(focus) = app.settings.focus.clone() {
                    window.focus(&focus, cx);
                }
                app.selected.clone()
            })?;
            let press = |key: &'static str, cx: &mut gpui::AsyncWindowContext| {
                let keystroke = gpui::Keystroke::parse(key).expect("a keystroke");
                cx.update(|window, cx| window.dispatch_keystroke(keystroke, cx))
            };
            // 1.25 -> 1.4 -> 1.3 -> 1 -> 1.1.
            let mut zoom_keys = Vec::new();
            for key in ["cmd-=", "cmd--", "cmd-0", "cmd-="] {
                let handled = press(key, cx)?;
                zoom_keys.push(format!("{key}:{handled}:{}", this.update(cx, |app, _| app.settings.values.text_zoom)?));
            }
            press("j", cx)?;
            let selected_after_j = this.update(cx, |app, _| app.selected.clone())?;
            let close_key = press("cmd-,", cx)?;
            this.update(cx, |app, _| {
                let v = &app.settings.values;
                eprintln!(
                    "settings-e2e: theme={} language={} listDensity={} markReadOnOpen={} newMailNotifications={} signInNotch={} archiveAfterReply={} confirmBeforeTrash={} menuBarMode={} closeToTray={} launchAtLogin={} startMinimized={} blockRemoteImages={} blockTrackers={} darkenMessages={} textZoom={} sendDelaySeconds={} shortcutPreset={} aiPhishing={}",
                    v.theme,
                    v.language,
                    v.list_density,
                    v.mark_read_on_open,
                    v.new_mail_notifications,
                    v.sign_in_notch,
                    v.archive_after_reply,
                    v.confirm_before_trash,
                    v.menu_bar_mode,
                    v.close_to_tray,
                    v.launch_at_login,
                    v.start_minimized,
                    v.block_remote_images,
                    v.block_trackers,
                    v.darken_messages,
                    v.text_zoom,
                    v.send_delay_seconds,
                    v.shortcut_preset,
                    app.settings.ai_phishing,
                );
                eprintln!(
                    "settings-e2e live: dark={} lang={:?} darken={} confirm={} opened-unread-stays-unread={:?} zoom-keys={} j-moved-selection={} cmd-, handled={} open-after-cmd-,={}",
                    app.theme().dark,
                    app.lang,
                    app.darken_messages,
                    app.confirm_before_trash(),
                    stayed_unread,
                    zoom_keys.join(" "),
                    selected_after_j != selected_before,
                    close_key,
                    app.settings.open,
                );
            })
        })
        .detach();
    }

    fn run_contacts_e2e(&mut self, args: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((csv, dir)) = args.split_once(':') else { return eprintln!("settings-contacts-e2e: give <csv>:<dir>") };
        self.open_settings(Some("contacts"), window, cx);
        let Some(core) = self.mailbox.core.clone() else { return eprintln!("settings-contacts-e2e: needs --data-dir") };
        let result = contacts::read_preview(&core, std::path::Path::new(csv));
        eprintln!("settings-contacts-e2e: preview {:?}", result.as_ref().map(|(_, s)| s));
        self.show_contacts_preview(result, cx);
        self.import_contacts(cx);
        eprintln!("settings-contacts-e2e: after import, preview again {:?}", contacts::read_preview(&core, std::path::Path::new(csv)).map(|(_, s)| s));
        for _ in 0..2 {
            self.export_contacts(Some(std::path::PathBuf::from(dir)), cx);
        }
        let names: Vec<String> = std::fs::read_dir(dir)
            .map(|d| d.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
            .unwrap_or_default();
        eprintln!("settings-contacts-e2e: exported {names:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::zoom_step;

    #[test]
    fn text_size_keys_step_a_tenth_within_bounds() {
        assert_eq!(zoom_step(1.0, true), 1.1);
        // Off the tenths (a stored 1.25), half a step rounds up as `Math.round` does:
        // 13.5 -> 14 and 11.5 -> 12.
        assert_eq!(zoom_step(1.25, true), 1.4);
        assert_eq!(zoom_step(1.25, false), 1.2);
        assert_eq!(zoom_step(1.4, true), 1.4);
        assert_eq!(zoom_step(0.9, false), 0.8);
        assert_eq!(zoom_step(0.8, false), 0.8);
    }
}
