use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProviderKind {
    Gmail,
    Outlook,
    Icloud,
    Qq,
    Netease163,
    Netease126,
    Fastmail,
    Yahoo,
    Zoho,
    ExmailQq,
    AliyunQiye,
    Feishu,
    CustomImap,
    Demo,
}

impl ProviderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Gmail => "gmail",
            Self::Outlook => "outlook",
            Self::Icloud => "icloud",
            Self::Qq => "qq",
            Self::Netease163 => "netease163",
            Self::Netease126 => "netease126",
            Self::Fastmail => "fastmail",
            Self::Yahoo => "yahoo",
            Self::Zoho => "zoho",
            Self::ExmailQq => "exmailQq",
            Self::AliyunQiye => "aliyunQiye",
            Self::Feishu => "feishu",
            Self::CustomImap => "customImap",
            Self::Demo => "demo",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "gmail" => Self::Gmail,
            "outlook" => Self::Outlook,
            "icloud" => Self::Icloud,
            "qq" => Self::Qq,
            "netease163" => Self::Netease163,
            "netease126" => Self::Netease126,
            "fastmail" => Self::Fastmail,
            "yahoo" => Self::Yahoo,
            "zoho" => Self::Zoho,
            "exmailQq" => Self::ExmailQq,
            "aliyunQiye" => Self::AliyunQiye,
            "feishu" => Self::Feishu,
            "demo" => Self::Demo,
            _ => Self::CustomImap,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AuthMethod {
    Oauth,
    Password,
    Demo,
}

impl AuthMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Oauth => "oauth",
            Self::Password => "password",
            Self::Demo => "demo",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "oauth" => Self::Oauth,
            "demo" => Self::Demo,
            _ => Self::Password,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCapabilities {
    pub labels: bool,
    pub threading: String, // "native" | "references"
    pub server_search: bool,
    pub drafts: bool,
    pub send_as: bool,
    pub change_stream: String, // "history" | "delta" | "poll" | "demo"
    pub realtime: String,      // "idle" | "none"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPreset {
    pub id: ProviderKind,
    pub name: String,
    pub category: String, // "global" | "china" | "enterprise" | "custom"
    pub auth_method: AuthMethod,
    #[serde(default)]
    pub oauth_configured: bool,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_tls: String, // "tls" | "starttls"
    pub needs_imap_id: bool,
    pub auth_hint: String,
    pub capabilities: ProviderCapabilities,
    pub accent_color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pop3: Option<Pop3Config>,
    // Omit the default to keep existing WebDAV credential fingerprints stable.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub receive_only: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_tls: String,
    pub needs_imap_id: bool,
    pub oauth_client_id: Option<String>,
    /// The name the mail servers know the mailbox's owner by, when it is not the address
    /// (an Exchange `DOMAIN\user`, a directory account). Password logins use it for IMAP,
    /// POP3 and SMTP AUTH; the address stays the sender. Omitted when unset, as
    /// `receive_only` is, so profiles saved before it read and write as they did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Pop3Config {
    pub host: String,
    pub port: u16,
    pub security: Pop3Security,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pop3Security {
    Tls,
    StartTls,
}

/// The SMTP server an account sends through, as Settings › 账号 › 收发服务器 gives it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingServer {
    pub host: String,
    pub port: u16,
    /// `tls` or `starttls`.
    pub tls: String,
}

impl ServerConfig {
    /// Sends through `server` from now on, or with `None` only receives (仅收信). The incoming
    /// server and the sign-in name stay.
    pub(crate) fn set_outgoing(&mut self, server: Option<OutgoingServer>) {
        self.receive_only = server.is_none();
        let server = server.unwrap_or(OutgoingServer { host: String::new(), port: 0, tls: String::new() });
        self.smtp_host = server.host.trim().to_owned();
        self.smtp_port = server.port;
        self.smtp_tls = server.tls;
    }

    /// What a password login gives as the user: the login name when one is set, else the
    /// address.
    pub fn login<'a>(&'a self, email: &'a str) -> &'a str {
        match self.login_name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => name,
            _ => email,
        }
    }

    /// The login name as it is stored: trimmed, and none when it is empty or the address.
    pub fn set_login_name(&mut self, name: &str, email: &str) {
        let name = name.trim();
        self.login_name = (!name.is_empty() && name != email.trim()).then(|| name.to_owned());
    }

    pub(crate) fn require_sending(&self) -> Result<(), String> {
        if self.receive_only {
            return Err("此账号仅收信，请选择其他发件账号".into());
        }
        Ok(())
    }

    pub(crate) fn valid_outgoing_server(&self) -> bool {
        if self.receive_only {
            return self.smtp_host.is_empty() && self.smtp_port == 0 && self.smtp_tls.is_empty();
        }
        !self.smtp_host.is_empty() && self.smtp_host.len() <= 255 && url::Host::parse(&self.smtp_host).is_ok()
            && self.smtp_port != 0 && matches!(self.smtp_tls.as_str(), "tls" | "starttls")
    }

    pub(crate) fn resolve_mailbox_defaults(&mut self, email: &str) {
        if email.rsplit_once('@').is_some_and(|(_, domain)| domain.eq_ignore_ascii_case("yeah.net"))
            && self.imap_host.eq_ignore_ascii_case("imap.126.com")
            && self.imap_port == 993
            && self.imap_tls
            && self.smtp_host.eq_ignore_ascii_case("smtp.126.com")
            && self.smtp_port == 465
            && self.smtp_tls == "tls"
        {
            self.imap_host = "imap.yeah.net".into();
            self.smtp_host = "smtp.yeah.net".into();
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub email: String,
    pub display_name: String,
    pub provider: ProviderKind,
    pub auth_method: AuthMethod,
    pub color: String,
    pub signature: String,
    pub server_config: ServerConfig,
    pub capabilities: ProviderCapabilities,
    pub needs_reauth: bool,
    pub last_synced_at: Option<i64>,
    pub unread_count: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: String,
    pub account_id: String,
    pub name: String,
    pub remote_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imap_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_segments: Option<Vec<String>>,
    pub role: String, // "inbox" | "starred" | "snoozed" | "sent" | "drafts" | "archive" | "spam" | "trash" | "label"
    pub color: Option<String>,
    pub unread_count: i64,
    pub total_count: i64,
    pub is_pinned: bool,
    pub sort_order: i64,
    pub is_system: bool,
    pub is_hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: String,
    pub account_id: String,
    pub account_color: String,
    pub account_email: String,
    pub subject: String,
    pub snippet: String,
    pub participants: Vec<Participant>,
    pub last_date: i64,
    pub message_count: i64,
    pub is_unread: bool,
    pub is_starred: bool,
    #[serde(default)]
    pub is_answered: bool,
    pub is_important: bool,
    pub in_inbox: bool,
    pub is_archived: bool,
    pub is_trash: bool,
    pub is_spam: bool,
    pub is_sent: bool,
    pub is_draft: bool,
    pub snooze_until: Option<i64>,
    pub has_attachments: bool,
    pub tracker_count: i64,
    pub otp_code: Option<String>,
    pub labels: Vec<String>,
    pub folder_id: String,
    pub security_risk: Option<String>,
    /// The conversation is waiting for the user's reply (decision model or the user).
    #[serde(default)]
    pub needs_reply: bool,
    /// The category it is filed under, by the decision model, a local rule or the user.
    #[serde(default)]
    pub triage_category: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadCursor {
    pub last_date: i64,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInfo {
    pub id: String,
    pub message_id: String,
    pub filename: String,
    pub mime_type: String,
    pub size: i64,
    pub is_inline: bool,
    pub content_id: Option<String>,
    pub local_path: Option<String>,
    pub preview_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDetail {
    pub id: String,
    pub thread_id: String,
    pub account_id: String,
    pub remote_uid: Option<i64>,
    pub rfc_message_id: String,
    pub subject: String,
    pub snippet: String,
    pub from: Participant,
    #[serde(default)]
    pub reply_to: Option<Vec<Participant>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security_analysis: Option<SecurityAnalysis>,
    pub to: Vec<Participant>,
    pub cc: Vec<Participant>,
    pub bcc: Vec<Participant>,
    pub date: i64,
    pub is_unread: bool,
    pub is_starred: bool,
    #[serde(default)]
    pub is_answered: bool,
    #[serde(default)]
    pub is_sent: bool,
    pub is_draft: bool,
    #[serde(default)]
    pub is_spam: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body_version: Option<i64>,
    pub html_body: String,
    pub text_body: String,
    pub tracker_count: i64,
    pub tracker_vendors: Vec<String>,
    pub otp_code: Option<String>,
    pub list_unsubscribe: Option<String>,
    pub list_unsubscribe_post: Option<String>,
    pub attachments: Vec<AttachmentInfo>,
    pub local_state: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageBody {
    pub html_body: String,
    pub text_body: String,
    pub inline_previews: std::collections::HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDetail {
    pub summary: ThreadSummary,
    pub messages: Vec<MessageDetail>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactSuggestion {
    pub email: String,
    pub name: String,
    pub score: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReviewItem {
    pub id: String,
    pub account_id: String,
    pub subject: String,
    pub action: String,
    pub reason: String,
    pub retryable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingOp {
    pub op_id: String,
    pub account_id: String,
    pub queue: String,
    pub kind: String,
    pub slot_key: String,
    pub payload_json: String,
    pub seq: i64,
    pub state: String,
    pub attempt: i64,
    pub last_error: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    pub account_id: Option<String>,
    pub only_unread: bool,
    pub has_attachment: bool,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResultItem {
    pub thread_id: String,
    pub message_id: String,
    pub account_id: String,
    pub account_color: String,
    pub subject: String,
    pub from_name: String,
    pub from_email: String,
    pub highlighted_snippet: String,
    pub is_spam: bool,
    pub date: i64,
    pub is_unread: bool,
    pub has_attachments: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeAttachment {
    pub filename: String,
    pub mime_type: String,
    /// Inline bytes. Empty when the file was staged on disk (see `staged_id`).
    #[serde(default)]
    pub data_base64: String,
    /// Token of a file written once by `stage_attachment`. The compose window sends this
    /// instead of the bytes, so autosaving a draft no longer moves every attachment again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeRequest {
    pub account_id: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub subject: String,
    pub html_body: String,
    pub text_body: String,
    pub in_reply_to: Option<String>,
    pub references: Option<String>,
    pub thread_id: Option<String>,
    pub draft_id: Option<String>,
    pub attachments: Vec<ComposeAttachment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedAttachment {
    pub staged_id: String,
    pub size: i64,
}

impl ComposeRequest {
    pub fn validate_recipients(&self) -> Result<(), String> {
        if self.to.is_empty() && self.cc.is_empty() && self.bcc.is_empty() {
            return Err("请至少填写一位收件人".into());
        }
        for addr in self.to.iter().chain(&self.cc).chain(&self.bcc) {
            if addr.chars().any(char::is_control) || addr.trim().parse::<lettre::message::Mailbox>().is_err() {
                return Err(format!("请核对收件地址「{addr}」"));
            }
        }
        Ok(())
    }

    pub fn attachment_info(&self, id: &str) -> Vec<AttachmentInfo> {
        self.attachments
            .iter()
            .enumerate()
            .map(|(i, a)| AttachmentInfo {
                id: format!("{id}:att:{i}"),
                message_id: id.into(),
                filename: a.filename.clone(),
                mime_type: a.mime_type.clone(),
                size: a
                    .size
                    .unwrap_or((a.data_base64.trim_end_matches('=').len() * 3 / 4) as i64),
                is_inline: false,
                content_id: None,
                local_path: None,
                preview_data_url: None,
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum SendOutcome {
    Sent,
    Uncertain,
    Queued,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResponse {
    pub outcome: SendOutcome,
    pub message_id: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusPayload {
    pub account_id: String,
    pub state: String, // "idle" | "syncing" | "writing" | "retrying" | "error"
    pub detail: String,
    pub pending_ops_count: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<SyncProgress>,
    /// The detail describes paused operations that only the user can resolve in settings.
    #[serde(default)]
    pub needs_review: bool,
    /// The account stopped syncing until the user signs in again or enters a new password.
    #[serde(default)]
    pub needs_reauth: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
    pub folder: String,
    pub completed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    /// Empty until the first run adopts the installer or system language. Settings saved
    /// before the field existed were shown in Simplified Chinese, so they keep it.
    #[serde(default = "default_ui_language")]
    pub language: String,
    pub theme: String,                // "system" | "light" | "dark"
    pub list_density: String,         // "card" | "list"
    pub shortcut_preset: String,      // "modern" | "gmail"
    #[serde(default)]
    pub block_remote_images: bool,
    pub block_trackers: bool,
    pub darken_messages: bool,
    pub send_delay_seconds: i64,
    #[serde(default = "default_new_mail_notifications")]
    pub new_mail_notifications: bool,
    /// The notification names the mailbox, the sender, the subject and the first words. Off
    /// unless the reader asks for it: a notification can show on the lock screen.
    #[serde(default)]
    pub show_notification_details: bool,
    /// macOS: a new sign-in code, or a sign-in link from a sender the provider vouches for,
    /// drops out of the notch at the top of the screen.
    #[serde(default = "default_sign_in_notch")]
    pub sign_in_notch: bool,
    /// macOS: the unread count on Waft's Dock icon.
    #[serde(default = "default_dock_badge")]
    pub dock_badge: bool,
    pub mark_read_on_open: bool,
    pub archive_after_reply: bool,
    pub confirm_before_trash: bool,
    pub text_zoom: f64,
    /// The user's AI reply choices. `None` until they change anything, so the built-in
    /// choices keep following the interface language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_reply: Option<AiReplySettings>,
    /// Only mail that arrived in this many most recent days is downloaded; `None` downloads
    /// everything. Mail already downloaded stays when the range is made shorter.
    #[serde(default)]
    pub sync_window_days: Option<u32>,
    /// Closing the main window keeps Waft running (in the notification area, or in the Dock
    /// on macOS) instead of quitting.
    #[serde(default = "default_close_to_tray")]
    pub close_to_tray: bool,
    /// Launch Waft automatically when the user logs into the operating system.
    #[serde(default)]
    pub launch_at_login: bool,
    /// Hide Waft to the notification area (or Dock on macOS) on startup instead of opening the main window.
    #[serde(default)]
    pub start_minimized: bool,
    /// macOS lightweight mode: Waft sits in the menu bar with its unread count, and its Dock
    /// icon is there only while a Waft window is on screen. Closing the window keeps it running.
    #[serde(default)]
    pub menu_bar_mode: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub account_organization: std::collections::BTreeMap<String, AccountOrganization>,
    #[serde(default)]
    pub auto_extract_todos: bool,
    #[serde(default = "default_todo_scan_hours")]
    pub todo_scan_hours: u32,
    /// The user's own rules for which to-dos to extract and how to word them.
    #[serde(default)]
    pub todo_rules: String,
    /// How the mail servers are reached (net_proxy.rs).
    #[serde(default)]
    pub network_proxy: NetworkProxy,
    /// The mailboxes reached another way than that, by account id: "direct" | "system". Kept on
    /// this computer only: another one may be on another network.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub account_network: std::collections::BTreeMap<String, String>,
}

impl AppSettings {
    /// 网络连接 of one mailbox: "direct" | "system", or anything else for none of its own.
    pub fn choose_account_network(&mut self, account_id: &str, network: &str) {
        if matches!(network, "direct" | "system") {
            self.account_network.insert(account_id.to_owned(), network.to_owned());
        } else {
            self.account_network.remove(account_id);
        }
    }
}

/// The proxy for mail connections. Kept on this computer only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkProxy {
    pub mode: String, // "direct" | "system" | "manual"
    pub kind: String, // "socks5" | "http", with "manual"
    pub host: String,
    pub port: u16,
}

impl Default for NetworkProxy {
    fn default() -> Self {
        Self { mode: "direct".into(), kind: "socks5".into(), host: String::new(), port: 0 }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountOrganization {
    pub alias: String,
    pub group: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountProfileFields {
    pub display_name: String,
    pub signature: String,
    #[serde(flatten)]
    pub organization: AccountOrganization,
}

/// On by default where the app stays reachable after its window closes: the Dock on
/// macOS, the notification area on Windows. Linux desktops do not all show tray icons, so
/// there closing quits unless the user turns this on.
pub fn default_close_to_tray() -> bool {
    !cfg!(target_os = "linux")
}

fn default_new_mail_notifications() -> bool {
    true
}

fn default_sign_in_notch() -> bool {
    true
}

fn default_dock_badge() -> bool {
    true
}

fn default_todo_scan_hours() -> u32 {
    48
}

/// One AI reply choice: a quick reply (what to say) or a tone (how to say it).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiReplyPreset {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub prompt: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiReplySettings {
    #[serde(default)]
    pub quick_replies: Vec<AiReplyPreset>,
    #[serde(default)]
    pub tones: Vec<AiReplyPreset>,
    #[serde(default)]
    pub default_tone: String,
    /// Applies to every AI reply, e.g. how to sign off.
    #[serde(default)]
    pub guidance: String,
}

fn default_ui_language() -> String {
    "zh-CN".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            // Nothing saved yet: the interface picks the system language and saves it.
            language: String::new(),
            theme: "system".to_string(),
            list_density: "card".to_string(),
            shortcut_preset: "modern".to_string(),
            block_remote_images: false,
            block_trackers: true,
            darken_messages: true,
            send_delay_seconds: 0,
            new_mail_notifications: default_new_mail_notifications(),
            show_notification_details: false,
            sign_in_notch: default_sign_in_notch(),
            dock_badge: default_dock_badge(),
            mark_read_on_open: true,
            archive_after_reply: false,
            confirm_before_trash: false,
            text_zoom: 1.0,
            ai_reply: None,
            sync_window_days: None,
            close_to_tray: default_close_to_tray(),
            launch_at_login: false,
            start_minimized: false,
            menu_bar_mode: false,
            account_organization: Default::default(),
            auto_extract_todos: false,
            todo_scan_hours: default_todo_scan_hours(),
            todo_rules: String::new(),
            network_proxy: NetworkProxy::default(),
            account_network: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddPasswordAccountRequest {
    pub provider: ProviderKind,
    pub email: String,
    #[serde(default)]
    pub display_name: Option<String>,
    pub password: String,
    pub color: Option<String>,
    pub server_config: ServerConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestConnectionResult {
    pub ok: bool,
    pub message: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoconfigResult {
    /// An IMAP server was verified or published for the domain.
    pub found: bool,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: bool,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_tls: String,
    /// "builtin", "autoconfig", "dns", "mx", "probe", "hint", "mx-guess", "pop3",
    /// "untrusted", "heuristic" or "invalid-domain".
    pub source: String,
    /// The server greeted as IMAP with a valid certificate during detection.
    pub imap_verified: bool,
    pub smtp_verified: bool,
    /// The domain answers POP3 but no IMAP server could be found.
    pub pop3_only: bool,
    pub pop3_host: Option<String>,
    pub pop3_port: Option<u16>,
    pub pop3_security: Option<Pop3Security>,
    /// The sign-in option whose servers these are, when there is one.
    pub provider: Option<ProviderKind>,
    /// The server expects the client to identify itself with the IMAP ID command.
    pub needs_imap_id: bool,
    /// An IMAP server answered but cannot be used safely: "certificate" when its
    /// certificate cannot be trusted, "outdated" when it only offers obsolete encryption.
    pub tls_problem: Option<String>,
    /// The mailbox is hosted by a service without IMAP access ("proton", "tuta").
    pub unsupported: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadMutationRequest {
    pub thread_ids: Vec<String>,
    pub action: String, // "archive" | "unarchive" | "moveToInbox" | "trash" | "restore" | "spam" | "notSpam" | "read" | "unread" | "star" | "unstar" | "snooze" | "unsnooze" | "move"
    pub target_folder_id: Option<String>,
    pub snooze_until: Option<i64>,
}

/// Outcome of marking a whole folder read.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderReadResult {
    /// Conversations that had unread mail.
    pub thread_count: usize,
    /// The messages that were unread, so an undo restores exactly those and no others.
    pub message_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityFinding {
    pub id: String,
    pub category: String, // "sender" | "homoglyph" | "domain" | "link" | "content" | "ai"
    pub severity: String, // "info" | "warn" | "danger"
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DomainHealth {
    pub domain: String,
    pub punycode: Option<String>,
    pub has_mx: Option<bool>,
    pub has_spf: Option<bool>,
    pub dmarc_policy: Option<String>,
    /// `Some(false)` = looked up and absent; `None` = the lookup itself failed (unknown).
    #[serde(default)]
    pub dmarc_found: Option<bool>,
    pub checked_live: bool,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SenderDomainAuth {
    ProviderDmarcPass,
    ProviderDmarcFail,
    AlignedDkimPass,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSecurityReview {
    pub cache_key: String,
    pub note: String,
    #[serde(default = "default_ui_language")]
    pub language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecurityAnalysis {
    pub message_id: String,
    pub risk_level: String, // "safe" | "caution" | "danger"
    pub score: i32,
    pub summary: String,
    pub sender_verdict: String,
    pub domain_verdict: String,
    pub recommendation: String,
    pub findings: Vec<SecurityFinding>,
    pub domain_health: DomainHealth,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_review: Option<AiSecurityReview>,
    pub analyzed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderConfig {
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub extra_body: Option<String>,
    #[serde(default)]
    pub thinking_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConfig {
    pub enabled: bool,
    pub provider_preset: String,
    pub base_url: String,
    pub model: String,
    pub auto_analyze_phishing: bool,
    pub has_api_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_body: Option<String>,
    #[serde(default)]
    pub thinking_enabled: bool,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub provider_configs: std::collections::BTreeMap<String, AiProviderConfig>,
}

impl AiConfig {
    pub fn provider_config(&self) -> AiProviderConfig {
        AiProviderConfig {
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            extra_body: self.extra_body.clone(),
            thinking_enabled: self.thinking_enabled,
        }
    }
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider_preset: "deepseek".to_string(),
            base_url: "https://api.deepseek.com/v1".to_string(),
            model: "deepseek-flash".to_string(),
            auto_analyze_phishing: false,
            has_api_key: false,
            extra_body: None,
            thinking_enabled: false,
            provider_configs: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveAiConfigRequest {
    pub enabled: bool,
    pub provider_preset: String,
    pub base_url: String,
    pub model: String,
    pub auto_analyze_phishing: bool,
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_body: Option<String>,
    #[serde(default)]
    pub thinking_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiReplyRequest {
    pub thread_id: String,
    pub intent: String,
    pub tone: String,
    pub custom_instruction: String,
    /// The wording of the chosen quick reply and tone, as the user set them in settings.
    /// Empty means the built-in wording for `intent` / `tone`.
    #[serde(default)]
    pub intent_prompt: String,
    #[serde(default)]
    pub tone_prompt: String,
    /// The user's standing preferences for every reply.
    #[serde(default)]
    pub guidance: String,
    /// Everyone the reply goes to, when it answers the whole conversation.
    #[serde(default)]
    pub audience: Vec<String>,
    /// A version of this reply to redo, and how: "different", "shorter" or "longer".
    #[serde(default)]
    pub previous_version: String,
    #[serde(default)]
    pub revision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiReplyResponse {
    pub subject: String,
    pub html_body: String,
    pub text_body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiPolishRequest {
    pub subject: String,
    /// The draft as the editor holds it, so links and formatting can be kept.
    #[serde(default)]
    pub draft_html: String,
    pub draft_text: String,
    pub action: String,
    pub custom_instruction: String,
    pub tone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiPolishResponse {
    pub revised_subject: Option<String>,
    pub revised_html: String,
    pub revised_text: String,
    pub change_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTestResult {
    pub ok: bool,
    pub message: String,
    /// What the service itself said, for anyone who wants the specifics.
    #[serde(default)]
    pub detail: String,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslationConfig {
    pub provider: String, // "google" | "bing" | "ai" | "deepl" | "microsoft" | "custom_llm"
    /// Empty (or "auto") follows the interface language until the user picks a target.
    #[serde(default)]
    pub target_language: String,
    #[serde(default = "default_auto_translate", deserialize_with = "read_auto_translate")]
    pub auto_translate: String, // "manual" | "always"
    #[serde(default)]
    pub deepl_endpoint: String,
    #[serde(default = "default_ms_region")]
    pub microsoft_region: String,
    #[serde(default)]
    pub custom_base_url: String,
    #[serde(default)]
    pub custom_model: String,
    pub has_api_key: bool,
}

fn default_ms_region() -> String {
    "global".to_string()
}

fn default_auto_translate() -> String {
    "manual".to_string()
}

/// Older installations stored "suggest" for the retired translation banner.
fn read_auto_translate<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let mode = String::deserialize(deserializer)?;
    Ok(if mode == "suggest" { default_auto_translate() } else { mode })
}

/// The language mail is translated into: the chosen target, or else the interface language.
pub fn effective_translation_target(target: &str, ui_language: &str) -> String {
    let target = target.trim();
    if !target.is_empty() && !target.eq_ignore_ascii_case("auto") {
        return target.to_string();
    }
    match ui_language {
        "zh-CN" => "zh-CN",
        "zh-Hant" => "zh-TW",
        "ja" => "ja",
        "fr" => "fr",
        "es" => "es",
        _ => "en",
    }
    .to_string()
}

impl TranslationConfig {
    pub fn effective_target_language(&self, ui_language: &str) -> String {
        effective_translation_target(&self.target_language, ui_language)
    }
}

impl Default for TranslationConfig {
    fn default() -> Self {
        Self {
            provider: "google".to_string(),
            target_language: String::new(),
            auto_translate: default_auto_translate(),
            deepl_endpoint: String::new(),
            microsoft_region: default_ms_region(),
            custom_base_url: String::new(),
            custom_model: String::new(),
            has_api_key: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveTranslationConfigRequest {
    pub provider: String,
    #[serde(default)]
    pub target_language: String,
    #[serde(default = "default_auto_translate", deserialize_with = "read_auto_translate")]
    pub auto_translate: String,
    #[serde(default)]
    pub deepl_endpoint: String,
    #[serde(default = "default_ms_region")]
    pub microsoft_region: String,
    #[serde(default)]
    pub custom_base_url: String,
    #[serde(default)]
    pub custom_model: String,
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateSegmentsRequest {
    pub message_id: String,
    pub target_lang: String,
    pub segments: Vec<String>,
    #[serde(default)]
    pub force_refresh: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslateSegmentsResponse {
    pub translations: Vec<Option<String>>,
    pub detected_language: Option<String>,
    pub provider: String,
    pub provider_label: String,
    pub from_cache: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranslationTestResult {
    pub ok: bool,
    pub translated_sample: String,
    pub detected_language: Option<String>,
    pub message: String,
    pub latency_ms: u64,
}
