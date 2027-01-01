package app.waftmail.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

// The mail code's own data types (native/crates/waftmail-core), as they cross in JSON.
// Times are milliseconds since 1970.

// Accounts and folders

@Serializable
enum class ProviderKind {
    @SerialName("gmail") Gmail,
    @SerialName("outlook") Outlook,
    @SerialName("icloud") Icloud,
    @SerialName("qq") Qq,
    @SerialName("netease163") Netease163,
    @SerialName("netease126") Netease126,
    @SerialName("fastmail") Fastmail,
    @SerialName("yahoo") Yahoo,
    @SerialName("zoho") Zoho,
    @SerialName("exmailQq") ExmailQq,
    @SerialName("aliyunQiye") AliyunQiye,
    @SerialName("feishu") Feishu,
    @SerialName("customImap") CustomImap,
    @SerialName("demo") Demo,
}

@Serializable
enum class AuthMethod {
    @SerialName("oauth") Oauth,
    @SerialName("password") Password,
    @SerialName("demo") Demo,
}

@Serializable
data class ProviderCapabilities(
    val labels: Boolean,
    // "native" | "references"
    val threading: String,
    val serverSearch: Boolean,
    val drafts: Boolean,
    val sendAs: Boolean,
    // "history" | "delta" | "poll" | "demo"
    val changeStream: String,
    // "idle" | "none"
    val realtime: String,
)

@Serializable
data class ProviderPreset(
    val id: ProviderKind,
    val name: String,
    // "global" | "china" | "enterprise" | "custom"
    val category: String,
    val authMethod: AuthMethod,
    val oauthConfigured: Boolean,
    val imapHost: String,
    val imapPort: Int,
    val imapTls: Boolean,
    val smtpHost: String,
    val smtpPort: Int,
    // "tls" | "starttls"
    val smtpTls: String,
    val needsImapId: Boolean,
    val authHint: String,
    val capabilities: ProviderCapabilities,
    val accentColor: String,
)

@Serializable
enum class Pop3Security {
    @SerialName("tls") Tls,
    @SerialName("starttls") StartTls,
}

@Serializable
data class Pop3Config(val host: String, val port: Int, val security: Pop3Security)

@Serializable
data class OutgoingServer(
    val host: String,
    val port: Int,
    // `tls` or `starttls`.
    val tls: String,
)

@Serializable
data class ServerConfig(
    val imapHost: String,
    val imapPort: Int,
    val imapTls: Boolean,
    val pop3: Pop3Config? = null,
    val receiveOnly: Boolean? = null,
    val smtpHost: String,
    val smtpPort: Int,
    val smtpTls: String,
    val needsImapId: Boolean,
    val oauthClientId: String? = null,
    val loginName: String? = null,
)

@Serializable
data class Account(
    val id: String,
    val email: String,
    val displayName: String,
    val provider: ProviderKind,
    val authMethod: AuthMethod,
    val color: String,
    val signature: String,
    val serverConfig: ServerConfig,
    val capabilities: ProviderCapabilities,
    val needsReauth: Boolean,
    val lastSyncedAt: Long? = null,
    val unreadCount: Int,
    val createdAt: Long,
)

/** In the order of [ids]. Mailboxes that are not among them come last, as they stood. */
fun List<Account>.arranged(ids: List<String>): List<Account> = sortedBy { account -> ids.indexOf(account.id).takeIf { it >= 0 } ?: ids.size }

@Serializable
data class Folder(
    val id: String,
    val accountId: String,
    val name: String,
    val remoteName: String,
    val imapPath: String? = null,
    val pathSegments: List<String>? = null,
    // "inbox" | "starred" | "snoozed" | "sent" | "drafts" | "archive" | "spam" | "trash" | "label"
    val role: String,
    val color: String? = null,
    val unreadCount: Int,
    val totalCount: Int,
    val isPinned: Boolean,
    val sortOrder: Int,
    val isSystem: Boolean,
    val isHidden: Boolean,
)

@Serializable
data class AddPasswordAccountRequest(
    val provider: ProviderKind,
    val email: String,
    val displayName: String? = null,
    val password: String,
    val color: String? = null,
    val serverConfig: ServerConfig,
)

@Serializable
data class AutoconfigResult(
    // An IMAP server was verified or published for the domain.
    val found: Boolean,
    val imapHost: String,
    val imapPort: Int,
    val imapTls: Boolean,
    val smtpHost: String,
    val smtpPort: Int,
    val smtpTls: String,
    // "builtin", "autoconfig", "dns", "mx", "probe", "hint", "mx-guess", "pop3", "untrusted", "heuristic" or "invalid-domain".
    val source: String,
    // The server greeted as IMAP with a valid certificate during detection.
    val imapVerified: Boolean,
    val smtpVerified: Boolean,
    // The domain answers POP3 but no IMAP server could be found.
    val pop3Only: Boolean,
    val pop3Host: String? = null,
    val pop3Port: Int? = null,
    val pop3Security: Pop3Security? = null,
    // The sign-in option whose servers these are, when there is one.
    val provider: ProviderKind? = null,
    // The server expects the client to identify itself with the IMAP ID command.
    val needsImapId: Boolean,
    val tlsProblem: String? = null,
    // The mailbox is hosted by a service without IMAP access ("proton", "tuta").
    val unsupported: String? = null,
)

@Serializable
data class MailboxProfile(val displayName: String, val signature: String, val alias: String, val group: String)

@Serializable
data class LocalStorageInfo(
    // The account's mail can be read from its server again (IMAP accounts).
    val canClear: Boolean,
    // Attachment files and image previews cached for the account.
    val attachmentBytes: Long,
    // Bodies of mail older than the sync range (Settings › 同步范围), and their size.
    val olderBodies: Int,
    val olderBodyBytes: Long,
    // Free pages the database file can give back.
    val reclaimableDbBytes: Long,
)

@Serializable
data class StorageCleanup(val attachments: Int, val bodies: Int, val reclaimedBytes: Long)

// Conversations and messages

@Serializable
data class Participant(val name: String, val email: String)

@Serializable
data class ThreadSummary(
    val id: String,
    val accountId: String,
    val accountColor: String,
    val accountEmail: String,
    val subject: String,
    val snippet: String,
    val participants: List<Participant>,
    val lastDate: Long,
    val messageCount: Int,
    val isUnread: Boolean,
    val isStarred: Boolean,
    val isAnswered: Boolean,
    val isImportant: Boolean,
    val inInbox: Boolean,
    val isArchived: Boolean,
    val isTrash: Boolean,
    val isSpam: Boolean,
    val isSent: Boolean,
    val isDraft: Boolean,
    val snoozeUntil: Long? = null,
    val hasAttachments: Boolean,
    val trackerCount: Int,
    val otpCode: String? = null,
    val labels: List<String>,
    val folderId: String,
    val securityRisk: String? = null,
    // The conversation is waiting for the user's reply (decision model or the user).
    val needsReply: Boolean,
    // The category it is filed under, by the decision model, a local rule or the user.
    val triageCategory: String? = null,
)

@Serializable
data class AttachmentInfo(
    val id: String,
    val messageId: String,
    val filename: String,
    val mimeType: String,
    val size: Long,
    val isInline: Boolean,
    val contentId: String? = null,
    val localPath: String? = null,
    val previewDataUrl: String? = null,
)

@Serializable
data class MessageDetail(
    val id: String,
    val threadId: String,
    val accountId: String,
    val remoteUid: Long? = null,
    val rfcMessageId: String,
    val subject: String,
    val snippet: String,
    val from: Participant,
    val replyTo: List<Participant>? = null,
    val securityAnalysis: SecurityAnalysis? = null,
    val to: List<Participant>,
    val cc: List<Participant>,
    val bcc: List<Participant>,
    val date: Long,
    val isUnread: Boolean,
    val isStarred: Boolean,
    val isAnswered: Boolean,
    val isSent: Boolean,
    val isDraft: Boolean,
    val isSpam: Boolean,
    val bodyVersion: Int? = null,
    val htmlBody: String,
    val textBody: String,
    val trackerCount: Int,
    val trackerVendors: List<String>,
    val otpCode: String? = null,
    val listUnsubscribe: String? = null,
    val listUnsubscribePost: String? = null,
    val attachments: List<AttachmentInfo>,
    val localState: String? = null,
)

@Serializable
data class MessageBody(val htmlBody: String, val textBody: String, val inlinePreviews: Map<String, String>)

@Serializable
data class ThreadDetail(val summary: ThreadSummary, val messages: List<MessageDetail>)

@Serializable
data class FolderReadResult(
    // Conversations that had unread mail.
    val threadCount: Int,
    // The messages that were unread, so an undo restores exactly those and no others.
    val messageIds: List<String>,
)

@Serializable
data class SyncReviewItem(
    val id: String,
    val accountId: String,
    val subject: String,
    val action: String,
    val reason: String,
    val retryable: Boolean,
)

@Serializable
data class SyncProgress(val folder: String, val completed: Int, val total: Int)

@Serializable
data class SyncStatusPayload(
    val accountId: String,
    // "idle" | "syncing" | "writing" | "retrying" | "error"
    val state: String,
    val detail: String,
    val pendingOpsCount: Int,
    val progress: SyncProgress? = null,
    // The detail describes paused operations that only the user can resolve in settings.
    val needsReview: Boolean,
    // The account stopped syncing until the user signs in again or enters a new password.
    val needsReauth: Boolean,
)

@Serializable
data class SearchRequest(
    val query: String,
    val accountId: String? = null,
    val onlyUnread: Boolean,
    val hasAttachment: Boolean,
    val limit: Int? = null,
)

@Serializable
data class FindRequest(
    val query: String,
    val accountId: String? = null,
    val onlyUnread: Boolean = false,
    val hasAttachment: Boolean = false,
    val onlyStarred: Boolean = false,
    // Not older than this, in milliseconds since 1970.
    val since: Long? = null,
    val limit: Int = 50,
)

@Serializable
data class FoundAttachment(
    val id: String,
    val messageId: String,
    val threadId: String,
    val accountId: String,
    val filename: String,
    val mimeType: String,
    val size: Long,
    val fromName: String,
    val fromEmail: String,
    val date: Long,
    val isSpam: Boolean,
)

@Serializable
data class SearchResultItem(
    val threadId: String,
    val messageId: String,
    val accountId: String,
    val accountColor: String,
    val subject: String,
    val fromName: String,
    val fromEmail: String,
    val highlightedSnippet: String,
    val isSpam: Boolean,
    val date: Long,
    val isUnread: Boolean,
    val hasAttachments: Boolean,
)

@Serializable
data class ContactSuggestion(val email: String, val name: String, val score: Int)

@Serializable
data class ContactImport(val added: Int, val duplicates: Int, val invalid: Int)

// Writing and sending

@Serializable
data class ComposeAttachment(
    val filename: String,
    val mimeType: String,
    // Inline bytes.
    val dataBase64: String,
    val stagedId: String? = null,
    val size: Long? = null,
)

@Serializable
data class ComposeRequest(
    val accountId: String,
    val to: List<String>,
    val cc: List<String>,
    val bcc: List<String>,
    val subject: String,
    val htmlBody: String,
    val textBody: String,
    val inReplyTo: String? = null,
    val references: String? = null,
    val threadId: String? = null,
    val draftId: String? = null,
    val attachments: List<ComposeAttachment>,
)

@Serializable
data class StagedAttachment(val stagedId: String, val size: Long)

@Serializable
enum class SendOutcome {
    @SerialName("sent") Sent,
    @SerialName("uncertain") Uncertain,
    @SerialName("queued") Queued,
    @SerialName("failed") Failed,
}

/** A message that was sent and is not out. */
@Serializable
data class Delivery(
    /** Of the message among the drafts. */
    val id: String,
    val state: State,
    /** What the server said to one that came back. */
    val detail: String? = null,
    /** When it was written, in milliseconds since the epoch. */
    val date: Long,
) {
    @Serializable
    enum class State {
        @SerialName("queued") Queued,
        @SerialName("sending") Sending,
        @SerialName("failed") Failed,

        /** Nobody knows whether it went out. */
        @SerialName("uncertain") Uncertain,
    }

    /** It waits or is going out right now: nobody can change it. */
    val isLeaving get() = state == State.Queued || state == State.Sending
}

@Serializable
data class SendResponse(val outcome: SendOutcome, val messageId: String? = null, val detail: String)

@Serializable
data class QueuedDelivery(
    val deliveryId: String,
    // When it goes out, in milliseconds since the epoch.
    val sendAt: Long,
)

// Settings

@Serializable
data class AccountOrganization(val alias: String, val group: String)

@Serializable
data class AiReplyPreset(val id: String, val label: String, val prompt: String)

@Serializable
data class AiReplySettings(
    val quickReplies: List<AiReplyPreset>,
    val tones: List<AiReplyPreset>,
    val defaultTone: String,
    // The standing wishes of the user for every AI reply.
    val guidance: String,
)

@Serializable
data class AppSettings(
    val language: String,
    // "system" | "light" | "dark"
    val theme: String,
    // "card" | "list"
    val listDensity: String,
    // "modern" | "gmail"
    val shortcutPreset: String,
    val blockRemoteImages: Boolean,
    val blockTrackers: Boolean,
    val darkenMessages: Boolean,
    val sendDelaySeconds: Int,
    val newMailNotifications: Boolean,
    // The notification names the mailbox, the sender, the subject and the first words.
    val showNotificationDetails: Boolean,
    val signInNotch: Boolean,
    val markReadOnOpen: Boolean,
    val archiveAfterReply: Boolean,
    val confirmBeforeTrash: Boolean,
    val textZoom: Double,
    // The user's AI reply choices.
    val aiReply: AiReplySettings? = null,
    // Only mail that arrived in this many most recent days is downloaded; `nil` downloads everything.
    val syncWindowDays: Int? = null,
    // Closing the main window keeps Waft running (in the notification area, or in the Dock on macOS) instead of quitting.
    val closeToTray: Boolean,
    // Launch Waft automatically when the user logs into the operating system.
    val launchAtLogin: Boolean,
    // Hide Waft to the notification area (or Dock on macOS) on startup instead of opening the main window.
    val startMinimized: Boolean,
    val menuBarMode: Boolean,
    val accountOrganization: Map<String, AccountOrganization>? = null,
    val autoExtractTodos: Boolean,
    val todoScanHours: Int,
    // The user's own rules for which to-dos to extract and how to word them.
    val todoRules: String,
)

// Security

@Serializable
data class SecurityFinding(
    val id: String,
    // "sender" | "homoglyph" | "domain" | "link" | "content" | "ai"
    val category: String,
    // "info" | "warn" | "danger"
    val severity: String,
    val title: String,
    val detail: String,
)

@Serializable
data class DomainHealth(
    val domain: String,
    val punycode: String? = null,
    val hasMx: Boolean? = null,
    val hasSpf: Boolean? = null,
    val dmarcPolicy: String? = null,
    // `false`: looked up and absent; `nil`: the lookup itself failed.
    val dmarcFound: Boolean? = null,
    val checkedLive: Boolean,
)

@Serializable
enum class SenderDomainAuth {
    @SerialName("providerDmarcPass") ProviderDmarcPass,
    @SerialName("providerDmarcFail") ProviderDmarcFail,
    @SerialName("alignedDkimPass") AlignedDkimPass,
    @SerialName("unknown") Unknown,
}

@Serializable
data class AiSecurityReview(val cacheKey: String, val note: String, val language: String)

@Serializable
data class SecurityAnalysis(
    val messageId: String,
    // "safe" | "caution" | "danger"
    val riskLevel: String,
    val score: Int,
    val summary: String,
    val senderVerdict: String,
    val domainVerdict: String,
    val recommendation: String,
    val findings: List<SecurityFinding>,
    val domainHealth: DomainHealth,
    val aiReview: AiSecurityReview? = null,
    val analyzedAt: Long,
)

@Serializable
data class LinkPreview(val host: String, val site: String, val via: String? = null, val unknownDestination: Boolean)

// AI and translation

@Serializable
data class AiProviderConfig(
    val baseUrl: String,
    val model: String,
    val extraBody: String? = null,
    val thinkingEnabled: Boolean? = null,
)

@Serializable
data class AiConfig(
    val enabled: Boolean,
    val providerPreset: String,
    val baseUrl: String,
    val model: String,
    val autoAnalyzePhishing: Boolean,
    val hasApiKey: Boolean,
    val extraBody: String? = null,
    val thinkingEnabled: Boolean? = null,
    val providerConfigs: Map<String, AiProviderConfig> = emptyMap(),
)

@Serializable
data class SaveAiConfigRequest(
    val enabled: Boolean,
    val providerPreset: String,
    val baseUrl: String,
    val model: String,
    val autoAnalyzePhishing: Boolean,
    val apiKey: String? = null,
    val extraBody: String? = null,
    val thinkingEnabled: Boolean? = null,
)

@Serializable
data class AiReplyRequest(
    val threadId: String,
    val intent: String,
    val tone: String,
    val customInstruction: String,
    // The wording of the chosen quick reply and tone, as the user set them in settings.
    val intentPrompt: String,
    val tonePrompt: String,
    // The user's standing preferences for every reply.
    val guidance: String,
    // Everyone the reply goes to, when it answers the whole conversation.
    val audience: List<String>,
    // A version of this reply to redo, and how: "different", "shorter" or "longer".
    val previousVersion: String,
    val revision: String,
)

@Serializable
data class AiReplyResponse(val subject: String, val htmlBody: String, val textBody: String)

@Serializable
data class AiPolishRequest(
    val subject: String,
    // The draft as the editor holds it, so links and formatting can be kept.
    val draftHtml: String,
    val draftText: String,
    val action: String,
    val customInstruction: String,
    val tone: String,
)

@Serializable
data class AiPolishResponse(val revisedSubject: String? = null, val revisedHtml: String, val revisedText: String, val changeSummary: String)

@Serializable
data class AiTestResult(
    val ok: Boolean,
    val message: String,
    // What the service itself said, for anyone who wants the specifics.
    val detail: String,
    val latencyMs: Int,
)

@Serializable
data class TranslationConfig(
    // "google" | "bing" | "ai" | "deepl" | "microsoft" | "custom_llm"
    val provider: String,
    // Empty (or "auto") follows the interface language until the user picks a target.
    val targetLanguage: String,
    // "manual" | "always"
    val autoTranslate: String,
    val deeplEndpoint: String,
    val microsoftRegion: String,
    val customBaseUrl: String,
    val customModel: String,
    val hasApiKey: Boolean,
)

@Serializable
data class SaveTranslationConfigRequest(
    val provider: String,
    val targetLanguage: String,
    val autoTranslate: String,
    val deeplEndpoint: String,
    val microsoftRegion: String,
    val customBaseUrl: String,
    val customModel: String,
    val apiKey: String? = null,
)

@Serializable
data class TranslateSegmentsRequest(val messageId: String, val targetLang: String, val segments: List<String>, val forceRefresh: Boolean)

@Serializable
data class TranslateSegmentsResponse(
    val translations: List<String?>,
    val detectedLanguage: String? = null,
    val provider: String,
    val providerLabel: String,
    val fromCache: Boolean,
)

@Serializable
data class TranslationTestResult(
    val ok: Boolean,
    val translatedSample: String,
    val detectedLanguage: String? = null,
    val message: String,
    val latencyMs: Int,
)

// Sorting model

@Serializable
data class DecisionConfig(
    val enabled: Boolean,
    val provider: String,
    val baseUrl: String,
    val model: String,
    // `"systemone"` or `"chat"`. Fixed by the provider except for `"custom"`.
    val `protocol`: String,
    // Sort out which inbox mail needs a reply.
    val reply: Boolean,
    // File inbox mail under categories.
    val categories: Boolean,
    // Check a draft for a forgotten attachment before sending.
    val sendCheck: Boolean,
    // Point out traits of phishing.
    val phishing: Boolean,
    val hasApiKey: Boolean,
)

@Serializable
data class SaveDecisionConfigRequest(
    val enabled: Boolean,
    val provider: String,
    val baseUrl: String,
    val model: String,
    val `protocol`: String,
    val reply: Boolean,
    val categories: Boolean,
    val sendCheck: Boolean,
    val phishing: Boolean,
    // `nil` keeps the stored key, an empty string removes it.
    val apiKey: String? = null,
)

@Serializable
data class DecisionStatus(
    val working: Boolean,
    // What stopped the last pass, in words the user can act on.
    val error: String? = null,
    // The service's own words, for a tooltip.
    val detail: String? = null,
    val failedAt: Long? = null,
    // When a pass last went through.
    val checkedAt: Long? = null,
    // How many messages that pass sorted.
    val decided: Int,
)

@Serializable
data class TriageCounts(val reply: Int, val categories: Map<String, Int>)

@Serializable
data class TriageChange(
    val threadIds: List<String>,
    val category: String? = null,
    // `nil` leaves 待回复 as it is.
    val needsReply: Boolean? = null,
)

@Serializable
data class PhishingSignals(
    // Presses the reader to act at once.
    val urgent: Double,
    // Asks for a password, a code or a payment.
    val credentials: Double,
    // Speaks for an organisation its sender address does not belong to.
    val impersonation: Double,
)

@Serializable
data class MessageTriage(
    val source: String,
    val category: String? = null,
    val categoryP: Double? = null,
    val replyP: Double? = null,
    val phishing: PhishingSignals? = null,
)

// To-dos

@Serializable
data class MailTodo(
    val id: String,
    // The message it came from; `nil` for a to-do the user wrote.
    val messageId: String? = null,
    val threadId: String? = null,
    // The subject of that message (empty without one).
    val sourceSubject: String,
    val title: String,
    // `YYYY-MM-DD`, only when the mail named a date.
    val dueOn: String? = null,
    val completed: Boolean,
)

@Serializable
data class ExtractionSummary(val scanned: Int, val added: Int)

// Account sync over WebDAV

@Serializable
data class WebDavSetup(
    // The HTTPS folder (`WebDAV 文件夹地址`).
    val url: String,
    val username: String,
    // The WebDAV (app) password.
    val password: String,
    // 同步密码: at least 12 characters, not the WebDAV password.
    val passphrase: String,
    // The SHA-256 of a self-made certificate the person trusted for a device at home.
    val certificate: String? = null,
)

@Serializable
data class WebDavStatus(
    // The folder, once connected.
    val url: String? = null,
    // The mailboxes in the synced configuration.
    val accountCount: Int,
    // Milliseconds since the epoch.
    val lastSyncedAt: Long? = null,
    // The last automatic or manual sync's problem, in the desktop's words.
    val issue: String? = null,
)

@Serializable
data class WebDavCertificate(
    val host: String,
    // SHA-256, lowercase hexadecimal.
    val fingerprint: String,
    val name: String? = null,
    // Milliseconds since the epoch.
    val expires: Long? = null,
)

@Serializable
enum class WebDavChoice {
    @SerialName("local") Local,
    @SerialName("cloud") Cloud,
}

@Serializable
enum class WebDavAction {
    @SerialName("upload") Upload,
    @SerialName("import") Import,
    @SerialName("update") Update,
    @SerialName("stopSharing") StopSharing,
    @SerialName("conflict") Conflict,
}

@Serializable
data class WebDavVersion(
    val displayName: String,
    val alias: String,
    val group: String,
    val color: String,
    val signature: String,
    // `host:port` of the incoming server, for password mailboxes.
    val incoming: String? = null,
    val outgoing: String? = null,
)

@Serializable
data class WebDavPreviewItem(
    // The mailbox's identity across devices (`provider/method/address`).
    val id: String,
    val email: String,
    val action: WebDavAction,
    // 保留本机收发服务器.
    val keepLocalServer: Boolean,
    // The two versions, for a conflict.
    val local: WebDavVersion? = null,
    val cloud: WebDavVersion? = null,
)

@Serializable
data class WebDavPreview(val token: String, val items: List<WebDavPreviewItem>)

@Serializable
enum class WebDavCredentialOperation {
    @SerialName("backup") Backup,
    @SerialName("withdraw") Withdraw,
}

@Serializable
data class WebDavCredentialStatus(
    val enabled: Boolean,
    val selectedIds: List<String>,
    val issue: String? = null,
    val operation: WebDavCredentialOperation? = null,
)

@Serializable
data class WebDavCredentialBackup(
    val token: String? = null,
    // The new backup's recovery key (`wv1-…`), shown once.
    val recoveryKey: String? = null,
    val replacesOtherDevice: Boolean,
)

@Serializable
enum class WebDavCredentialOutcome {
    @SerialName("ready") Ready,
    @SerialName("restored") Restored,
    @SerialName("alreadyConnected") AlreadyConnected,
    @SerialName("missingAccount") MissingAccount,
    @SerialName("serverChanged") ServerChanged,
    @SerialName("loginFailed") LoginFailed,
    @SerialName("unavailable") Unavailable,
}

@Serializable
data class WebDavCredentialRow(val id: String, val email: String, val outcome: WebDavCredentialOutcome)

@Serializable
data class WebDavCredentialRestore(val token: String? = null, val updatedAt: Long, val rows: List<WebDavCredentialRow>)

// Events

@Serializable
data class DataChange(
    val accountId: String,
    // The account itself (name, unread count, needs-reauth, …).
    val accountChanged: Boolean,
    // Its folder list or folder counts.
    val foldersChanged: Boolean,
    // The conversations that changed; `nil` means too many to list: all of the account's.
    val threadIds: List<String>? = null,
)

@Serializable
data class NewMailDetails(
    val title: String,
    // One or two lines.
    val body: String,
)

@Serializable
data class NewMail(
    // New unread inbox messages since the last notification.
    val count: Int,
    val text: String,
    // The conversation of the letter that came last, for a click.
    val thread: String? = null,
    // What to say in place of `text` with 显示新邮件详情 on.
    val details: NewMailDetails? = null,
)

@Serializable
data class SignInNotch(
    // The letter it came in.
    val threadId: String? = null,
    val messageId: String? = null,
    val sender: String,
    // "Sign-in code" / "Sign-in link".
    val caption: String,
    // The code in groups, or the site the link opens.
    val value: String,
    // The code exactly as it is pasted, or the link.
    val payload: String,
    // "Copy" / "Open Link".
    val action: String,
    // "Copied" / "Open Link".
    val done: String,
    val opensLink: Boolean,
)
