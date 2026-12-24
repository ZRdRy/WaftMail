//! What the Settings pages show and save, without drawing anything: the pages
//! (`SettingsTab`/`NavId` in SettingsModal.tsx), the choices of each list, how a choice
//! changes the stored settings (`updateSettings` patches), and the shortcut table.

use waftmail_core::models::AppSettings;

use crate::app::ThemeChoice;
use crate::i18n::Lang;

/// A page of the dialog (`NavId`), in the order of its navigation list. `Agent` is listed on
/// the Mac only in the desktop app (`USES_DOCK && isTauri()`), which this client always is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    General,
    Accounts,
    Contacts,
    Reading,
    Compose,
    Ai,
    Translation,
    Shortcuts,
    Agent,
    About,
}

impl Page {
    pub const ALL: [Page; 10] = [
        Page::General,
        Page::Accounts,
        Page::Contacts,
        Page::Reading,
        Page::Compose,
        Page::Ai,
        Page::Translation,
        Page::Shortcuts,
        Page::Agent,
        Page::About,
    ];

    /// The navigation label (`navItems`), the page title too.
    pub fn label(self) -> &'static str {
        match self {
            Page::General => "通用",
            Page::Accounts => "账号",
            Page::Contacts => "联系人",
            Page::Reading => "阅读",
            Page::Compose => "撰写与签名",
            Page::Ai => "AI 与安全",
            Page::Translation => "翻译",
            Page::Shortcuts => "快捷键",
            Page::Agent => "Agent 访问",
            Page::About => "关于",
        }
    }

    /// The lucide icon of `navItems`.
    pub fn icon(self) -> &'static str {
        match self {
            Page::General => "sliders",
            Page::Accounts => "user",
            Page::Contacts => "users",
            Page::Reading => "eye",
            Page::Compose => "pen-line",
            Page::Ai => "sparkles",
            Page::Translation => "languages",
            Page::Shortcuts => "keyboard",
            Page::Agent => "terminal",
            Page::About => "info",
        }
    }

    /// Whether this client draws the page; the others say they aren't ported yet.
    pub fn ported(self) -> bool {
        matches!(
            self,
            Page::General
                | Page::Accounts
                | Page::Contacts
                | Page::Reading
                | Page::Compose
                | Page::Ai
                | Page::Translation
                | Page::Shortcuts
                | Page::Agent
                | Page::About
        )
    }

    /// `normalizeTab`: the page a `SettingsTab` opens (`privacy` is part of reading, the AI
    /// feature pages part of AI); anything else opens the general page.
    pub fn for_tab(tab: &str) -> Page {
        match tab {
            "privacy" | "reading" => Page::Reading,
            "ai" | "aiReply" | "aiTodos" => Page::Ai,
            "accounts" => Page::Accounts,
            "contacts" => Page::Contacts,
            "compose" => Page::Compose,
            "translation" => Page::Translation,
            "shortcuts" => Page::Shortcuts,
            "about" => Page::About,
            _ => Page::General,
        }
    }
}

/// One change the pages make (`updateSettings({ … })`), applied to what is stored.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Language(String),
    Theme(String),
    ListDensity(String),
    MarkReadOnOpen(bool),
    NewMailNotifications(bool),
    /// 显示新邮件详情.
    NotificationDetails(bool),
    SignInNotch(bool),
    /// 在程序坞图标上显示未读数.
    DockBadge(bool),
    ArchiveAfterReply(bool),
    ConfirmBeforeTrash(bool),
    /// Off also leaves lightweight mode, which lives on with the window closed.
    CloseToTray(bool),
    /// On also keeps Waft running with its window closed.
    MenuBarMode(bool),
    LaunchAtLogin(bool),
    StartMinimized(bool),
    BlockRemoteImages(bool),
    BlockTrackers(bool),
    DarkenMessages(bool),
    TextZoom(f64),
    SendDelaySeconds(i64),
    ShortcutPreset(String),
    /// 同步邮件范围: days, or all mail (`None`).
    SyncWindowDays(Option<u32>),
    /// 待办提取 (AiTodoSettings.tsx): 自动提取待办事项, 待办扫描范围 (hours), 提取规则.
    AutoExtractTodos(bool),
    TodoScanHours(u32),
    TodoRules(String),
    /// AI 智能回复's quick replies and tones (`aiReply`); none for the defaults (恢复默认).
    AiReply(Option<waftmail_core::models::AiReplySettings>),
    /// 网络代理 (`settings/proxy.rs`).
    NetworkProxy(waftmail_core::models::NetworkProxy),
    /// 网络连接 of the mailbox with this id (`settings/servers.rs`); empty: as 网络代理 says.
    AccountNetwork(String, String),
}

impl Change {
    pub fn apply(&self, s: &mut AppSettings) {
        match self {
            // `normalizeUiLanguage`: an unknown tag is Simplified Chinese.
            Change::Language(v) => s.language = ui_language(v).to_owned(),
            Change::Theme(v) => s.theme = v.clone(),
            Change::ListDensity(v) => s.list_density = v.clone(),
            Change::MarkReadOnOpen(v) => s.mark_read_on_open = *v,
            Change::NewMailNotifications(v) => s.new_mail_notifications = *v,
            Change::NotificationDetails(v) => s.show_notification_details = *v,
            Change::SignInNotch(v) => s.sign_in_notch = *v,
            Change::DockBadge(v) => s.dock_badge = *v,
            Change::ArchiveAfterReply(v) => s.archive_after_reply = *v,
            Change::ConfirmBeforeTrash(v) => s.confirm_before_trash = *v,
            Change::CloseToTray(v) => {
                s.close_to_tray = *v;
                if !v {
                    s.menu_bar_mode = false;
                }
            }
            Change::MenuBarMode(v) => {
                s.menu_bar_mode = *v;
                if *v {
                    s.close_to_tray = true;
                }
            }
            Change::LaunchAtLogin(v) => s.launch_at_login = *v,
            Change::StartMinimized(v) => s.start_minimized = *v,
            Change::BlockRemoteImages(v) => s.block_remote_images = *v,
            Change::BlockTrackers(v) => s.block_trackers = *v,
            Change::DarkenMessages(v) => s.darken_messages = *v,
            Change::TextZoom(v) => s.text_zoom = *v,
            Change::SendDelaySeconds(v) => s.send_delay_seconds = *v,
            Change::ShortcutPreset(v) => s.shortcut_preset = v.clone(),
            Change::SyncWindowDays(v) => s.sync_window_days = *v,
            Change::AiReply(v) => s.ai_reply = v.clone(),
            Change::NetworkProxy(v) => s.network_proxy = v.clone(),
            Change::AccountNetwork(id, v) => s.choose_account_network(id, v),
            Change::AutoExtractTodos(v) => s.auto_extract_todos = *v,
            Change::TodoScanHours(v) => s.todo_scan_hours = *v,
            Change::TodoRules(v) => s.todo_rules = v.clone(),
        }
    }
}

/// `UI_LANGUAGES`: the interface languages and their names, each in its own language.
pub const UI_LANGUAGES: [(&str, &str); 6] =
    [("zh-CN", "简体中文"), ("zh-Hant", "繁體中文"), ("en", "English"), ("ja", "日本語"), ("fr", "Français"), ("es", "Español")];

/// `normalizeUiLanguage`.
pub fn ui_language(tag: &str) -> &'static str {
    UI_LANGUAGES.iter().find(|(v, _)| *v == tag).map_or("zh-CN", |(v, _)| v)
}

/// `uiLanguageForTag`: the interface language of one BCP 47 tag (zh-Hant-TW, en-GB, ja…),
/// if supported. An explicit script wins over the region.
pub fn ui_language_for_tag(tag: &str) -> Option<&'static str> {
    let lower = tag.trim().replace('_', "-").to_lowercase();
    let parts: Vec<&str> = lower.split('-').collect();
    match parts[0] {
        "zh" if parts.contains(&"hant") => Some("zh-Hant"),
        "zh" if parts.contains(&"hans") => Some("zh-CN"),
        "zh" if parts.iter().any(|p| matches!(*p, "tw" | "hk" | "mo")) => Some("zh-Hant"),
        "zh" => Some("zh-CN"),
        "en" => Some("en"),
        "es" => Some("es"),
        "fr" => Some("fr"),
        "ja" => Some("ja"),
        _ => None,
    }
}

/// `detectUiLanguage`: the first supported language in the system's preference order;
/// English (`FALLBACK_UI_LANGUAGE`) otherwise.
pub fn detect_ui_language<S: AsRef<str>>(preferred: &[S]) -> &'static str {
    preferred.iter().find_map(|tag| ui_language_for_tag(tag.as_ref())).unwrap_or("en")
}

/// `navigator.languages` as the desktop app's web view reports it: WebKit (macOS, Linux) gives
/// only the first of the system's preferred languages, WebView2 (Windows) all of them.
pub fn system_languages() -> Vec<String> {
    let mut list: Vec<String> = sys_locale::get_locales().collect();
    if !cfg!(target_os = "windows") {
        list.truncate(1);
    }
    list
}

/// `PRIMARY_MODIFIER` (KeyCap.tsx): `⌘` on a Mac keyboard, `Ctrl+` elsewhere.
pub const PRIMARY_MODIFIER: &str = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
/// `DELETE_KEY`: the key that moves mail to the trash, as printed on this keyboard.
const DELETE_KEY: &str = if cfg!(target_os = "macos") { "⌫" } else { "Del" };
/// `PRIMARY_MODIFIER + "A"` and `PRIMARY_MODIFIER + "K"`.
const SELECT_ALL_KEY: &str = if cfg!(target_os = "macos") { "⌘A" } else { "Ctrl+A" };
const PALETTE_KEY: &str = if cfg!(target_os = "macos") { "⌘K" } else { "Ctrl+K" };

pub fn lang_tag(lang: Lang) -> &'static str {
    match lang {
        Lang::ZhCn => "zh-CN",
        Lang::ZhHant => "zh-Hant",
        Lang::En => "en",
        Lang::Ja => "ja",
        Lang::Fr => "fr",
        Lang::Es => "es",
    }
}

pub fn theme_value(choice: ThemeChoice) -> &'static str {
    match choice {
        ThemeChoice::System => "system",
        ThemeChoice::Light => "light",
        ThemeChoice::Dark => "dark",
    }
}

pub fn theme_choice(value: &str) -> ThemeChoice {
    match value {
        "light" => ThemeChoice::Light,
        "dark" => ThemeChoice::Dark,
        _ => ThemeChoice::System,
    }
}

/// A list's choices: the stored value and the label's source text (translated when shown).
pub type Choices = Vec<(String, String)>;

fn choices(pairs: &[(&str, &str)]) -> Choices {
    pairs.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect()
}

pub fn theme_choices() -> Choices {
    choices(&[("system", "跟随系统"), ("light", "浅色外观"), ("dark", "深色外观")])
}

pub fn density_choices() -> Choices {
    choices(&[("card", "卡片视图"), ("list", "紧凑单行")])
}

pub fn send_delay_choices() -> Choices {
    choices(&[("0", "立即发送"), ("5", "5 秒"), ("10", "10 秒")])
}

pub fn shortcut_choices() -> Choices {
    choices(&[("modern", "Waft 现代"), ("gmail", "Gmail 经典")])
}

/// `String(number)` as JavaScript writes it: 1 for 1.0, 0.9, 1.25.
pub fn js_number(v: f64) -> String {
    format!("{v}")
}

/// The 文字大小 choices (`zoomOptions`), with the stored zoom added as a percentage when it is
/// none of them (⌘+ and ⌘- step by 0.1).
pub fn zoom_choices(zoom: f64) -> Choices {
    let mut list = choices(&[("0.9", "较小 (90%)"), ("1", "默认"), ("1.1", "舒适 (110%)"), ("1.25", "大号 (125%)")]);
    let value = js_number(zoom);
    if !list.iter().any(|(v, _)| *v == value) {
        list.push((value, format!("{}%", (zoom * 100.).round() as i64)));
    }
    list
}

/// The reading preview's size: `Math.round(13.5 * zoom * 10) / 10` px.
pub fn preview_size(zoom: f64) -> f32 {
    ((13.5 * zoom * 10.).round() / 10.) as f32
}

/// `formatBytes`.
pub fn format_bytes(bytes: i64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024. * 1024.))
    }
}

/// The shortcut table of the chosen scheme (`shortcutPairs`): the action's source text and
/// its keys, with this platform's `PRIMARY_MODIFIER` and `DELETE_KEY`.
pub fn shortcut_pairs(preset: &str) -> Vec<(&'static str, &'static str)> {
    let gmail = preset == "gmail";
    let mut pairs = vec![
        ("上一封 / 下一封", if gmail { "K / J" } else { "↑ / ↓" }),
        ("归档完成", "E"),
        ("稍后处理（↵ 沿用上次时间，数字键直选）", "L"),
        if gmail { ("标为未读", "⇧I") } else { ("切换已读 / 未读", "U") },
        ("星标", "S"),
        ("连续多选", "⇧+点击 / ⇧↑↓"),
        ("选择或取消当前会话", "X"),
        ("全选已加载的会话", SELECT_ALL_KEY),
        ("移到文件夹", "V"),
        ("翻译邮件 / 显示原文", "T"),
        ("回复 / 回复全部 / 转发", if gmail { "R / A / F" } else { "R / ⇧R / F" }),
        ("AI 回复", "I"),
        ("移至废纸篓", DELETE_KEY),
        ("写新邮件", "C"),
        ("命令与秒搜面板", PALETTE_KEY),
    ];
    pairs.shrink_to_fit();
    pairs
}

/// The 关闭窗口后继续在后台收信 and 启动时最小化到后台 descriptions on the Mac: the menu bar
/// icon in lightweight mode, the Dock icon otherwise.
pub fn background_descriptions(in_menu_bar: bool) -> (&'static str, &'static str) {
    if in_menu_bar {
        ("点击关闭按钮只隐藏窗口，点菜单栏中的 Waft 图标即可重新打开", "启动时不弹出主窗口，需要时点击菜单栏图标打开")
    } else {
        ("点击关闭按钮只隐藏窗口，点程序坞中的 Waft 图标即可重新打开", "启动时不弹出主窗口，需要时点击程序坞图标打开")
    }
}

/// The language and theme the window opens in: the ones given on the command line, else the
/// ones saved in Settings.
pub fn startup_look(stored: &AppSettings, lang: Option<Lang>, theme: Option<ThemeChoice>) -> (Lang, ThemeChoice) {
    (lang.unwrap_or_else(|| Lang::parse(ui_language(&stored.language))), theme.unwrap_or_else(|| theme_choice(&stored.theme)))
}

/// The settings sample mode starts with: a fresh database's (`AppSettings::default()`), in
/// the language and theme the window opened with.
pub fn sample_settings(lang: Lang, theme: ThemeChoice) -> AppSettings {
    AppSettings { language: lang_tag(lang).into(), theme: theme_value(theme).into(), ..AppSettings::default() }
}

/// The sender name a saved profile gets (`displayName` on 保存签名): unchanged as it was,
/// else trimmed, or the address when left empty.
pub fn saved_display_name(original: &str, typed: &str, email: &str) -> String {
    if typed == original {
        original.to_owned()
    } else if typed.trim().is_empty() {
        email.to_owned()
    } else {
        typed.trim().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_open_their_page() {
        assert_eq!(Page::for_tab("privacy"), Page::Reading);
        assert_eq!(Page::for_tab("aiReply"), Page::Ai);
        assert_eq!(Page::for_tab("aiTodos"), Page::Ai);
        assert_eq!(Page::for_tab("about"), Page::About);
        assert_eq!(Page::for_tab("nonsense"), Page::General);
        // Every page of the desktop app's list, in its order.
        let labels: Vec<&str> = Page::ALL.iter().map(|p| p.label()).collect();
        assert_eq!(labels, ["通用", "账号", "联系人", "阅读", "撰写与签名", "AI 与安全", "翻译", "快捷键", "Agent 访问", "关于"]);
    }

    #[test]
    fn changes_patch_the_settings_as_the_app_does() {
        let mut s = AppSettings::default();
        Change::MenuBarMode(true).apply(&mut s);
        assert!(s.menu_bar_mode && s.close_to_tray);
        s.close_to_tray = true;
        Change::CloseToTray(false).apply(&mut s);
        assert!(!s.close_to_tray && !s.menu_bar_mode, "closing quits, so lightweight mode goes too");
        Change::MenuBarMode(false).apply(&mut s);
        assert!(!s.close_to_tray, "leaving lightweight mode keeps the close choice");
        // 在程序坞图标上显示未读数 is on until turned off, for settings saved before it existed too.
        assert!(s.dock_badge);
        let mut saved = serde_json::to_value(&s).unwrap();
        assert_eq!(saved.as_object_mut().unwrap().remove("dockBadge"), Some(true.into()));
        assert!(serde_json::from_value::<AppSettings>(saved).unwrap().dock_badge);
        Change::DockBadge(false).apply(&mut s);
        assert!(!s.dock_badge);
        Change::Language("de".into()).apply(&mut s);
        assert_eq!(s.language, "zh-CN");
        Change::Language("zh-Hant".into()).apply(&mut s);
        assert_eq!(s.language, "zh-Hant");
        Change::TextZoom(1.25).apply(&mut s);
        Change::SendDelaySeconds(10).apply(&mut s);
        assert_eq!((s.text_zoom, s.send_delay_seconds), (1.25, 10));
        // Nothing else moves.
        let before = AppSettings::default();
        let mut after = before.clone();
        Change::BlockTrackers(false).apply(&mut after);
        assert!(!after.block_trackers);
        after.block_trackers = before.block_trackers;
        assert_eq!(serde_json::to_value(&after).unwrap(), serde_json::to_value(&before).unwrap());
    }

    #[test]
    fn zoom_values_read_as_the_app_writes_them() {
        assert_eq!(js_number(1.0), "1");
        assert_eq!(js_number(0.9), "0.9");
        assert_eq!(js_number(1.25), "1.25");
        let values: Vec<String> = zoom_choices(1.0).into_iter().map(|(v, _)| v).collect();
        assert_eq!(values, ["0.9", "1", "1.1", "1.25"]);
        // A zoom set with ⌘+ is offered as itself.
        let extra = zoom_choices(1.2);
        assert_eq!(extra.last().unwrap(), &("1.2".to_owned(), "120%".to_owned()));
        assert_eq!(preview_size(1.0), 13.5);
        assert_eq!(preview_size(1.1), 14.9);
        assert_eq!(preview_size(1.25), 16.9);
    }

    #[test]
    fn bytes_read_as_format_bytes() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(171_930), "167.9 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024 + 300_000), "5.3 MB");
    }

    #[test]
    fn the_shortcut_table_follows_the_scheme() {
        let modern = shortcut_pairs("modern");
        let gmail = shortcut_pairs("gmail");
        assert_eq!(modern.len(), 15);
        assert_eq!(modern[0], ("上一封 / 下一封", "↑ / ↓"));
        assert_eq!(gmail[0], ("上一封 / 下一封", "K / J"));
        assert_eq!(gmail[3], ("标为未读", "⇧I"));
        assert_eq!(gmail[10].1, "R / A / F");
        assert_eq!(modern[10].1, "R / ⇧R / F");
        // KeyCap.tsx's keys for this keyboard.
        let mac = cfg!(target_os = "macos");
        assert_eq!(modern[7].1, if mac { "⌘A" } else { "Ctrl+A" });
        assert_eq!(gmail[12].1, if mac { "⌫" } else { "Del" });
        assert_eq!(modern[14].1, if mac { "⌘K" } else { "Ctrl+K" });
    }

    #[test]
    fn the_first_run_language_is_found_as_the_app_finds_it() {
        // `uiLanguageForTag`: a script wins over the region.
        assert_eq!(ui_language_for_tag("zh-Hant-CN"), Some("zh-Hant"));
        assert_eq!(ui_language_for_tag("zh-Hans-HK"), Some("zh-CN"));
        assert_eq!(ui_language_for_tag("zh_TW"), Some("zh-Hant"));
        assert_eq!(ui_language_for_tag("zh-HK"), Some("zh-Hant"));
        assert_eq!(ui_language_for_tag("zh"), Some("zh-CN"));
        assert_eq!(ui_language_for_tag("en-GB"), Some("en"));
        assert_eq!(ui_language_for_tag("ja-JP"), Some("ja"));
        assert_eq!(ui_language_for_tag("fr-CA"), Some("fr"));
        assert_eq!(ui_language_for_tag("es-419"), Some("es"));
        assert_eq!(ui_language_for_tag("de-DE"), None);
        // `detectUiLanguage`: the first supported one, else English.
        assert_eq!(detect_ui_language(&["de-DE", "ja-JP", "en-US"]), "ja");
        assert_eq!(detect_ui_language(&["de-DE"]), "en");
        assert_eq!(detect_ui_language::<&str>(&[]), "en");
        // Whatever this machine prefers, it is one of the six.
        assert!(UI_LANGUAGES.iter().any(|(v, _)| *v == detect_ui_language(&system_languages())));
    }

    #[test]
    fn sender_names_save_as_the_app_saves_them() {
        assert_eq!(saved_display_name("Alex Chen", "Alex Chen", "a@x.test"), "Alex Chen");
        assert_eq!(saved_display_name("Alex Chen", "  Alex  ", "a@x.test"), "Alex");
        assert_eq!(saved_display_name("Alex Chen", "   ", "a@x.test"), "a@x.test");
    }

    #[test]
    fn sample_settings_are_a_fresh_databases() {
        let s = sample_settings(Lang::En, ThemeChoice::Dark);
        assert_eq!((s.language.as_str(), s.theme.as_str()), ("en", "dark"));
        assert!(!s.block_remote_images && s.block_trackers && s.darken_messages && s.mark_read_on_open);
        assert_eq!(theme_choice(theme_value(ThemeChoice::Light)) == ThemeChoice::Light, true);
    }

    #[test]
    fn the_window_opens_in_the_saved_look_unless_told_otherwise() {
        let saved = AppSettings { language: "en".into(), theme: "dark".into(), ..AppSettings::default() };
        assert!(startup_look(&saved, None, None) == (Lang::En, ThemeChoice::Dark));
        assert!(startup_look(&saved, Some(Lang::ZhCn), Some(ThemeChoice::Light)) == (Lang::ZhCn, ThemeChoice::Light));
        // What this client doesn't know reads as the app reads it: 简体中文 and the system's look.
        let odd = AppSettings { language: "de".into(), theme: "sepia".into(), ..AppSettings::default() };
        assert!(startup_look(&odd, None, None) == (Lang::ZhCn, ThemeChoice::System));
    }
}
