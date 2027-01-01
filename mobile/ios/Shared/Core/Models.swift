import Foundation

// The mail code's own data types (native/crates/waftmail-core), as they cross in JSON.
// Times are milliseconds since 1970; `Date(ms:)` turns them into dates.

// MARK: - Accounts and folders

nonisolated enum ProviderKind: String, Codable, Hashable, Sendable, CaseIterable {
    case gmail
    case outlook
    case icloud
    case qq
    case netease163
    case netease126
    case fastmail
    case yahoo
    case zoho
    case exmailQq
    case aliyunQiye
    case feishu
    case customImap
    case demo
}

nonisolated enum AuthMethod: String, Codable, Hashable, Sendable, CaseIterable {
    case oauth
    case password
    case demo
}

nonisolated struct ProviderCapabilities: Codable, Hashable, Sendable {
    var labels: Bool
    /// "native" | "references"
    var threading: String
    var serverSearch: Bool
    var drafts: Bool
    var sendAs: Bool
    /// "history" | "delta" | "poll" | "demo"
    var changeStream: String
    /// "idle" | "none"
    var realtime: String
}

nonisolated struct ProviderPreset: Codable, Hashable, Sendable, Identifiable {
    var id: ProviderKind
    var name: String
    /// "global" | "china" | "enterprise" | "custom"
    var category: String
    var authMethod: AuthMethod
    var oauthConfigured: Bool
    var imapHost: String
    var imapPort: Int
    var imapTls: Bool
    var smtpHost: String
    var smtpPort: Int
    /// "tls" | "starttls"
    var smtpTls: String
    var needsImapId: Bool
    var authHint: String
    var capabilities: ProviderCapabilities
    var accentColor: String
}

nonisolated enum Pop3Security: String, Codable, Hashable, Sendable, CaseIterable {
    case tls
    case startTls = "starttls"
}

nonisolated struct Pop3Config: Codable, Hashable, Sendable {
    var host: String
    var port: Int
    var security: Pop3Security
}

nonisolated struct OutgoingServer: Codable, Hashable, Sendable {
    var host: String
    var port: Int
    /// `tls` or `starttls`.
    var tls: String
}

nonisolated struct ServerConfig: Codable, Hashable, Sendable {
    var imapHost: String
    var imapPort: Int
    var imapTls: Bool
    var pop3: Pop3Config? = nil
    var receiveOnly: Bool? = nil
    var smtpHost: String
    var smtpPort: Int
    var smtpTls: String
    var needsImapId: Bool
    var oauthClientId: String? = nil
    var loginName: String? = nil
}

nonisolated struct Account: Codable, Hashable, Sendable, Identifiable {
    var id: String
    var email: String
    var displayName: String
    var provider: ProviderKind
    var authMethod: AuthMethod
    var color: String
    var signature: String
    var serverConfig: ServerConfig
    var capabilities: ProviderCapabilities
    var needsReauth: Bool
    var lastSyncedAt: Int? = nil
    var unreadCount: Int
    var createdAt: Int
}

nonisolated extension [Account] {
    /// In the order of `ids`. Mailboxes that are not among them come last, as they stood.
    func arranged(by ids: [String]) -> [Account] {
        let places = Dictionary(ids.enumerated().map { ($1, $0) }) { first, _ in first }
        return sorted { (places[$0.id] ?? ids.count) < (places[$1.id] ?? ids.count) }
    }
}

nonisolated struct Folder: Codable, Hashable, Sendable, Identifiable {
    var id: String
    var accountId: String
    var name: String
    var remoteName: String
    var imapPath: String? = nil
    var pathSegments: [String]? = nil
    /// "inbox" | "starred" | "snoozed" | "sent" | "drafts" | "archive" | "spam" | "trash" | "label"
    var role: String
    var color: String? = nil
    var unreadCount: Int
    var totalCount: Int
    var isPinned: Bool
    var sortOrder: Int
    var isSystem: Bool
    var isHidden: Bool
}

nonisolated struct AddPasswordAccountRequest: Codable, Hashable, Sendable {
    var provider: ProviderKind
    var email: String
    var displayName: String? = nil
    var password: String
    var color: String? = nil
    var serverConfig: ServerConfig
}

nonisolated struct TestConnectionResult: Codable, Hashable, Sendable {
    var ok: Bool
    var message: String
    var capabilities: [String]
}

nonisolated struct AutoconfigResult: Codable, Hashable, Sendable {
    /// An IMAP server was verified or published for the domain.
    var found: Bool
    var imapHost: String
    var imapPort: Int
    var imapTls: Bool
    var smtpHost: String
    var smtpPort: Int
    var smtpTls: String
    /// "builtin", "autoconfig", "dns", "mx", "probe", "hint", "mx-guess", "pop3", "untrusted", "heuristic" or "invalid-domain".
    var source: String
    /// The server greeted as IMAP with a valid certificate during detection.
    var imapVerified: Bool
    var smtpVerified: Bool
    /// The domain answers POP3 but no IMAP server could be found.
    var pop3Only: Bool
    var pop3Host: String? = nil
    var pop3Port: Int? = nil
    var pop3Security: Pop3Security? = nil
    /// The sign-in option whose servers these are, when there is one.
    var provider: ProviderKind? = nil
    /// The server expects the client to identify itself with the IMAP ID command.
    var needsImapId: Bool
    var tlsProblem: String? = nil
    /// The mailbox is hosted by a service without IMAP access ("proton", "tuta").
    var unsupported: String? = nil
}

nonisolated struct MailboxProfile: Codable, Hashable, Sendable {
    var displayName: String
    var signature: String
    var alias: String
    var group: String
}

nonisolated struct LocalStorageInfo: Codable, Hashable, Sendable {
    /// The account's mail can be read from its server again (IMAP accounts).
    var canClear: Bool
    /// Attachment files and image previews cached for the account.
    var attachmentBytes: Int
    /// Bodies of mail older than the sync range (Settings › 同步范围), and their size.
    var olderBodies: Int
    var olderBodyBytes: Int
    /// Free pages the database file can give back.
    var reclaimableDbBytes: Int
}

nonisolated struct StorageCleanup: Codable, Hashable, Sendable {
    var attachments: Int
    var bodies: Int
    var reclaimedBytes: Int
}

// MARK: - Conversations and messages

nonisolated struct Participant: Codable, Hashable, Sendable {
    var name: String
    var email: String
}

nonisolated struct ThreadSummary: Codable, Hashable, Sendable, Identifiable {
    var id: String
    var accountId: String
    var accountColor: String
    var accountEmail: String
    var subject: String
    var snippet: String
    var participants: [Participant]
    var lastDate: Int
    var messageCount: Int
    var isUnread: Bool
    var isStarred: Bool
    var isAnswered: Bool
    var isImportant: Bool
    var inInbox: Bool
    var isArchived: Bool
    var isTrash: Bool
    var isSpam: Bool
    var isSent: Bool
    var isDraft: Bool
    var snoozeUntil: Int? = nil
    var hasAttachments: Bool
    var trackerCount: Int
    var otpCode: String? = nil
    var labels: [String]
    var folderId: String
    var securityRisk: String? = nil
    /// The conversation is waiting for the user's reply (decision model or the user).
    var needsReply: Bool
    /// The category it is filed under, by the decision model, a local rule or the user.
    var triageCategory: String? = nil
}

nonisolated struct AttachmentInfo: Codable, Hashable, Sendable, Identifiable {
    var id: String
    var messageId: String
    var filename: String
    var mimeType: String
    var size: Int
    var isInline: Bool
    var contentId: String? = nil
    var localPath: String? = nil
    var previewDataUrl: String? = nil
}

nonisolated struct MessageDetail: Codable, Hashable, Sendable, Identifiable {
    var id: String
    var threadId: String
    var accountId: String
    var remoteUid: Int? = nil
    var rfcMessageId: String
    var subject: String
    var snippet: String
    var from: Participant
    var replyTo: [Participant]? = nil
    var securityAnalysis: SecurityAnalysis? = nil
    var to: [Participant]
    var cc: [Participant]
    var bcc: [Participant]
    var date: Int
    var isUnread: Bool
    var isStarred: Bool
    var isAnswered: Bool
    var isSent: Bool
    var isDraft: Bool
    var isSpam: Bool
    var bodyVersion: Int? = nil
    var htmlBody: String
    var textBody: String
    var trackerCount: Int
    var trackerVendors: [String]
    var otpCode: String? = nil
    var listUnsubscribe: String? = nil
    var listUnsubscribePost: String? = nil
    var attachments: [AttachmentInfo]
    var localState: String? = nil
}

nonisolated struct MessageBody: Codable, Hashable, Sendable {
    var htmlBody: String
    var textBody: String
    var inlinePreviews: [String: String]
}

nonisolated struct ThreadDetail: Codable, Hashable, Sendable {
    var summary: ThreadSummary
    var messages: [MessageDetail]
}

nonisolated struct FolderReadResult: Codable, Hashable, Sendable {
    /// Conversations that had unread mail.
    var threadCount: Int
    /// The messages that were unread, so an undo restores exactly those and no others.
    var messageIds: [String]
}

nonisolated struct PendingOp: Codable, Hashable, Sendable {
    var opId: String
    var accountId: String
    var queue: String
    var kind: String
    var slotKey: String
    var payloadJson: String
    var seq: Int
    var state: String
    var attempt: Int
    var lastError: String? = nil
    var createdAt: Int
}

nonisolated struct SyncReviewItem: Codable, Hashable, Sendable, Identifiable {
    var id: String
    var accountId: String
    var subject: String
    var action: String
    var reason: String
    var retryable: Bool
}

nonisolated struct SyncProgress: Codable, Hashable, Sendable {
    var folder: String
    var completed: Int
    var total: Int
}

nonisolated struct SyncStatusPayload: Codable, Hashable, Sendable {
    var accountId: String
    /// "idle" | "syncing" | "writing" | "retrying" | "error"
    var state: String
    var detail: String
    var pendingOpsCount: Int
    var progress: SyncProgress? = nil
    /// The detail describes paused operations that only the user can resolve in settings.
    var needsReview: Bool
    /// The account stopped syncing until the user signs in again or enters a new password.
    var needsReauth: Bool
}

nonisolated struct SearchRequest: Codable, Hashable, Sendable {
    var query: String
    var accountId: String? = nil
    var onlyUnread: Bool
    var hasAttachment: Bool
    var limit: Int? = nil
}

nonisolated struct FindRequest: Codable, Hashable, Sendable {
    var query: String
    var accountId: String? = nil
    var onlyUnread = false
    var hasAttachment = false
    var onlyStarred = false
    /// Not older than this, in milliseconds since 1970.
    var since: Int? = nil
    var limit = 50
}

nonisolated struct FoundAttachment: Codable, Hashable, Sendable, Identifiable {
    var id: String
    var messageId: String
    var threadId: String
    var accountId: String
    var filename: String
    var mimeType: String
    var size: Int
    var fromName: String
    var fromEmail: String
    var date: Int
    var isSpam: Bool
}

nonisolated struct SearchResultItem: Codable, Hashable, Sendable {
    var threadId: String
    var messageId: String
    var accountId: String
    var accountColor: String
    var subject: String
    var fromName: String
    var fromEmail: String
    var highlightedSnippet: String
    var isSpam: Bool
    var date: Int
    var isUnread: Bool
    var hasAttachments: Bool
}

nonisolated struct ContactSuggestion: Codable, Hashable, Sendable {
    var email: String
    var name: String
    var score: Int
}

nonisolated struct ContactImport: Codable, Hashable, Sendable {
    var added: Int
    var duplicates: Int
    var invalid: Int
}

// MARK: - Writing and sending

nonisolated struct ComposeAttachment: Codable, Hashable, Sendable {
    var filename: String
    var mimeType: String
    /// Inline bytes.
    var dataBase64: String
    var stagedId: String? = nil
    var size: Int? = nil
}

nonisolated struct ComposeRequest: Codable, Hashable, Sendable {
    var accountId: String
    var to: [String]
    var cc: [String]
    var bcc: [String]
    var subject: String
    var htmlBody: String
    var textBody: String
    var inReplyTo: String? = nil
    var references: String? = nil
    var threadId: String? = nil
    var draftId: String? = nil
    var attachments: [ComposeAttachment]
}

nonisolated struct StagedAttachment: Codable, Hashable, Sendable {
    var stagedId: String
    var size: Int
}

nonisolated enum SendOutcome: String, Codable, Hashable, Sendable, CaseIterable {
    case sent
    case uncertain
    case queued
    case failed
}

nonisolated struct SendResponse: Codable, Hashable, Sendable {
    var outcome: SendOutcome
    var messageId: String? = nil
    var detail: String
}

nonisolated struct QueuedDelivery: Codable, Hashable, Sendable {
    var deliveryId: String
    /// When it goes out, in milliseconds since the epoch.
    var sendAt: Int
}

// MARK: - Settings

nonisolated struct AccountOrganization: Codable, Hashable, Sendable {
    var alias: String
    var group: String
}

nonisolated struct AiReplyPreset: Codable, Hashable, Sendable, Identifiable {
    var id: String
    var label: String
    var prompt: String
}

nonisolated struct AiReplySettings: Codable, Hashable, Sendable {
    var quickReplies: [AiReplyPreset]
    var tones: [AiReplyPreset]
    var defaultTone: String
    /// The standing wishes of the user for every AI reply.
    var guidance: String
}

nonisolated struct AppSettings: Codable, Hashable, Sendable {
    var language: String
    /// "system" | "light" | "dark"
    var theme: String
    /// "card" | "list"
    var listDensity: String
    /// "modern" | "gmail"
    var shortcutPreset: String
    var blockRemoteImages: Bool
    var blockTrackers: Bool
    var darkenMessages: Bool
    var sendDelaySeconds: Int
    var newMailNotifications: Bool
    /// The notification names the mailbox, the sender, the subject and the first words.
    var showNotificationDetails: Bool
    var signInNotch: Bool
    var markReadOnOpen: Bool
    var archiveAfterReply: Bool
    var confirmBeforeTrash: Bool
    var textZoom: Double
    /// The user's AI reply choices.
    var aiReply: AiReplySettings? = nil
    /// Only mail that arrived in this many most recent days is downloaded; `nil` downloads everything.
    var syncWindowDays: Int? = nil
    /// Closing the main window keeps Waft running (in the notification area, or in the Dock on macOS) instead of quitting.
    var closeToTray: Bool
    /// Launch Waft automatically when the user logs into the operating system.
    var launchAtLogin: Bool
    /// Hide Waft to the notification area (or Dock on macOS) on startup instead of opening the main window.
    var startMinimized: Bool
    var menuBarMode: Bool
    var accountOrganization: [String: AccountOrganization]? = nil
    var autoExtractTodos: Bool
    var todoScanHours: Int
    /// The user's own rules for which to-dos to extract and how to word them.
    var todoRules: String
}

// MARK: - Security

nonisolated struct SecurityFinding: Codable, Hashable, Sendable, Identifiable {
    var id: String
    /// "sender" | "homoglyph" | "domain" | "link" | "content" | "ai"
    var category: String
    /// "info" | "warn" | "danger"
    var severity: String
    var title: String
    var detail: String
}

nonisolated struct DomainHealth: Codable, Hashable, Sendable {
    var domain: String
    var punycode: String? = nil
    var hasMx: Bool? = nil
    var hasSpf: Bool? = nil
    var dmarcPolicy: String? = nil
    /// `false`: looked up and absent; `nil`: the lookup itself failed.
    var dmarcFound: Bool? = nil
    var checkedLive: Bool
}

nonisolated enum SenderDomainAuth: String, Codable, Hashable, Sendable, CaseIterable {
    case providerDmarcPass
    case providerDmarcFail
    case alignedDkimPass
    case unknown
}

nonisolated struct AiSecurityReview: Codable, Hashable, Sendable {
    var cacheKey: String
    var note: String
    var language: String
}

nonisolated struct SecurityAnalysis: Codable, Hashable, Sendable {
    var messageId: String
    /// "safe" | "caution" | "danger"
    var riskLevel: String
    var score: Int
    var summary: String
    var senderVerdict: String
    var domainVerdict: String
    var recommendation: String
    var findings: [SecurityFinding]
    var domainHealth: DomainHealth
    var aiReview: AiSecurityReview? = nil
    var analyzedAt: Int
}

nonisolated struct LinkPreview: Codable, Hashable, Sendable {
    var host: String
    var site: String
    var via: String? = nil
    var unknownDestination: Bool
}

// MARK: - AI and translation

nonisolated struct AiProviderConfig: Codable, Hashable, Sendable {
    var baseUrl: String
    var model: String
    var extraBody: String?
    var thinkingEnabled: Bool?
}

nonisolated struct AiConfig: Codable, Hashable, Sendable {
    var enabled: Bool
    var providerPreset: String
    var baseUrl: String
    var model: String
    var autoAnalyzePhishing: Bool
    var hasApiKey: Bool
    var extraBody: String? = nil
    var thinkingEnabled: Bool? = nil
    var providerConfigs: [String: AiProviderConfig]? = nil
}

nonisolated struct SaveAiConfigRequest: Codable, Hashable, Sendable {
    var enabled: Bool
    var providerPreset: String
    var baseUrl: String
    var model: String
    var autoAnalyzePhishing: Bool
    var apiKey: String? = nil
    var extraBody: String? = nil
    var thinkingEnabled: Bool? = nil
}

nonisolated struct AiReplyRequest: Codable, Hashable, Sendable {
    var threadId: String
    var intent: String
    var tone: String
    var customInstruction: String
    /// The wording of the chosen quick reply and tone, as the user set them in settings.
    var intentPrompt: String
    var tonePrompt: String
    /// The user's standing preferences for every reply.
    var guidance: String
    /// Everyone the reply goes to, when it answers the whole conversation.
    var audience: [String]
    /// A version of this reply to redo, and how: "different", "shorter" or "longer".
    var previousVersion: String
    var revision: String
}

nonisolated struct AiReplyResponse: Codable, Hashable, Sendable {
    var subject: String
    var htmlBody: String
    var textBody: String
}

nonisolated struct AiPolishRequest: Codable, Hashable, Sendable {
    var subject: String
    /// The draft as the editor holds it, so links and formatting can be kept.
    var draftHtml: String
    var draftText: String
    var action: String
    var customInstruction: String
    var tone: String
}

nonisolated struct AiPolishResponse: Codable, Hashable, Sendable {
    var revisedSubject: String? = nil
    var revisedHtml: String
    var revisedText: String
    var changeSummary: String
}

nonisolated struct AiTestResult: Codable, Hashable, Sendable {
    var ok: Bool
    var message: String
    /// What the service itself said, for anyone who wants the specifics.
    var detail: String
    var latencyMs: Int
}

nonisolated struct TranslationConfig: Codable, Hashable, Sendable {
    /// "google" | "bing" | "ai" | "deepl" | "microsoft" | "custom_llm"
    var provider: String
    /// Empty (or "auto") follows the interface language until the user picks a target.
    var targetLanguage: String
    /// "manual" | "always"
    var autoTranslate: String
    var deeplEndpoint: String
    var microsoftRegion: String
    var customBaseUrl: String
    var customModel: String
    var hasApiKey: Bool
}

nonisolated struct SaveTranslationConfigRequest: Codable, Hashable, Sendable {
    var provider: String
    var targetLanguage: String
    var autoTranslate: String
    var deeplEndpoint: String
    var microsoftRegion: String
    var customBaseUrl: String
    var customModel: String
    var apiKey: String? = nil
}

nonisolated struct TranslateSegmentsRequest: Codable, Hashable, Sendable {
    var messageId: String
    var targetLang: String
    var segments: [String]
    var forceRefresh: Bool
}

nonisolated struct TranslateSegmentsResponse: Codable, Hashable, Sendable {
    var translations: [String?]
    var detectedLanguage: String? = nil
    var provider: String
    var providerLabel: String
    var fromCache: Bool
}

nonisolated struct TranslationTestResult: Codable, Hashable, Sendable {
    var ok: Bool
    var translatedSample: String
    var detectedLanguage: String? = nil
    var message: String
    var latencyMs: Int
}

// MARK: - Sorting model

nonisolated struct DecisionConfig: Codable, Hashable, Sendable {
    var enabled: Bool
    var provider: String
    var baseUrl: String
    var model: String
    /// `"systemone"` or `"chat"`. Fixed by the provider except for `"custom"`.
    var `protocol`: String
    /// Sort out which inbox mail needs a reply.
    var reply: Bool
    /// File inbox mail under categories.
    var categories: Bool
    /// Check a draft for a forgotten attachment before sending.
    var sendCheck: Bool
    /// Point out traits of phishing.
    var phishing: Bool
    var hasApiKey: Bool
}

nonisolated struct SaveDecisionConfigRequest: Codable, Hashable, Sendable {
    var enabled: Bool
    var provider: String
    var baseUrl: String
    var model: String
    var `protocol`: String
    var reply: Bool
    var categories: Bool
    var sendCheck: Bool
    var phishing: Bool
    /// `nil` keeps the stored key, an empty string removes it.
    var apiKey: String? = nil
}

nonisolated struct DecisionStatus: Codable, Hashable, Sendable {
    var working: Bool
    /// What stopped the last pass, in words the user can act on.
    var error: String? = nil
    /// The service's own words, for a tooltip.
    var detail: String? = nil
    var failedAt: Int? = nil
    /// When a pass last went through.
    var checkedAt: Int? = nil
    /// How many messages that pass sorted.
    var decided: Int
}

nonisolated struct TriageCounts: Codable, Hashable, Sendable {
    var reply: Int
    var categories: [String: Int]
}

nonisolated struct TriageChange: Codable, Hashable, Sendable {
    var threadIds: [String]
    var category: String? = nil
    /// `nil` leaves 待回复 as it is.
    var needsReply: Bool? = nil
}

nonisolated struct PhishingSignals: Codable, Hashable, Sendable {
    /// Presses the reader to act at once.
    var urgent: Double
    /// Asks for a password, a code or a payment.
    var credentials: Double
    /// Speaks for an organisation its sender address does not belong to.
    var impersonation: Double
}

nonisolated struct MessageTriage: Codable, Hashable, Sendable {
    var source: String
    var category: String? = nil
    var categoryP: Double? = nil
    var replyP: Double? = nil
    var phishing: PhishingSignals? = nil
}

// MARK: - To-dos

nonisolated struct MailTodo: Codable, Hashable, Sendable, Identifiable {
    var id: String
    /// The message it came from; `nil` for a to-do the user wrote.
    var messageId: String? = nil
    var threadId: String? = nil
    /// The subject of that message (empty without one).
    var sourceSubject: String
    var title: String
    /// `YYYY-MM-DD`, only when the mail named a date.
    var dueOn: String? = nil
    var completed: Bool
}

nonisolated struct ExtractionSummary: Codable, Hashable, Sendable {
    var scanned: Int
    var added: Int
}

// MARK: - Account sync over WebDAV

nonisolated struct WebDavSetup: Codable, Hashable, Sendable {
    /// The HTTPS folder (`WebDAV 文件夹地址`).
    var url: String
    var username: String
    /// The WebDAV (app) password.
    var password: String
    /// 同步密码: at least 12 characters, not the WebDAV password.
    var passphrase: String
    /// The SHA-256 of a self-made certificate the person trusted for a device at home.
    var certificate: String? = nil
}

nonisolated struct WebDavStatus: Codable, Hashable, Sendable {
    /// The folder, once connected.
    var url: String? = nil
    /// The mailboxes in the synced configuration.
    var accountCount: Int
    /// Milliseconds since the epoch.
    var lastSyncedAt: Int? = nil
    /// The last automatic or manual sync's problem, in the desktop's words.
    var issue: String? = nil
}

nonisolated struct WebDavCertificate: Codable, Hashable, Sendable {
    var host: String
    /// SHA-256, lowercase hexadecimal.
    var fingerprint: String
    var name: String? = nil
    /// Milliseconds since the epoch.
    var expires: Int? = nil
}

nonisolated enum WebDavChoice: String, Codable, Hashable, Sendable, CaseIterable {
    case local
    case cloud
}

nonisolated enum WebDavAction: String, Codable, Hashable, Sendable, CaseIterable {
    case upload
    case `import`
    case update
    case stopSharing
    case conflict
}

nonisolated struct WebDavVersion: Codable, Hashable, Sendable {
    var displayName: String
    var alias: String
    var group: String
    var color: String
    var signature: String
    /// `host:port` of the incoming server, for password mailboxes.
    var incoming: String? = nil
    var outgoing: String? = nil
}

nonisolated struct WebDavPreviewItem: Codable, Hashable, Sendable, Identifiable {
    /// The mailbox's identity across devices (`provider/method/address`).
    var id: String
    var email: String
    var action: WebDavAction
    /// 保留本机收发服务器.
    var keepLocalServer: Bool
    /// The two versions, for a conflict.
    var local: WebDavVersion? = nil
    var cloud: WebDavVersion? = nil
}

nonisolated struct WebDavPreview: Codable, Hashable, Sendable {
    var token: String
    var items: [WebDavPreviewItem]
}

nonisolated enum WebDavCredentialOperation: String, Codable, Hashable, Sendable, CaseIterable {
    case backup
    case withdraw
}

nonisolated struct WebDavCredentialStatus: Codable, Hashable, Sendable {
    var enabled: Bool
    var selectedIds: [String]
    var issue: String? = nil
    var operation: WebDavCredentialOperation? = nil
}

nonisolated struct WebDavCredentialBackup: Codable, Hashable, Sendable {
    var token: String? = nil
    /// The new backup's recovery key (`wv1-…`), shown once.
    var recoveryKey: String? = nil
    var replacesOtherDevice: Bool
}

nonisolated enum WebDavCredentialOutcome: String, Codable, Hashable, Sendable, CaseIterable {
    case ready
    case restored
    case alreadyConnected
    case missingAccount
    case serverChanged
    case loginFailed
    case unavailable
}

nonisolated struct WebDavCredentialRow: Codable, Hashable, Sendable, Identifiable {
    var id: String
    var email: String
    var outcome: WebDavCredentialOutcome
}

nonisolated struct WebDavCredentialRestore: Codable, Hashable, Sendable {
    var token: String? = nil
    var updatedAt: Int
    var rows: [WebDavCredentialRow]
}

// MARK: - Sync between the user's devices through iCloud

nonisolated struct ICloudStatus: Codable, Hashable, Sendable {
    enum Access: String, Codable, Sendable {
        /// This copy of the app was not signed for iCloud.
        case unsupported
        case signedOut
        case ready
    }

    /// Why sync waits for the user.
    enum Hold: String, Codable, Sendable {
        /// iCloud Keychain has not brought the key yet. Also known while sync is off.
        case key
        /// What was in iCloud is gone.
        case emptied
    }

    struct Device: Codable, Hashable, Sendable {
        var name: String
        /// `mac`, `iphone` or `ipad`.
        var kind: String
        /// The day it last synced, in milliseconds since the epoch.
        var lastSeen: Int
        var thisDevice: Bool
    }

    var access: Access
    var on: Bool
    /// Milliseconds since the epoch.
    var lastSyncedAt: Int? = nil
    var hold: Hold? = nil
    /// The last round's problem, in the mail code's words.
    var issue: String? = nil
    /// The addresses of the mailboxes in iCloud, and the devices: also known while sync is off.
    var mailboxes: [String] = []
    var devices: [Device] = []
    /// Too long for iCloud: templates by name, signatures by the address of their mailbox.
    var longTemplates: [String] = []
    var longSignatures: [String] = []
}

// MARK: - Events

nonisolated struct DataChange: Codable, Hashable, Sendable {
    var accountId: String
    /// The account itself (name, unread count, needs-reauth, …).
    var accountChanged: Bool
    /// Its folder list or folder counts.
    var foldersChanged: Bool
    /// The conversations that changed; `nil` means too many to list: all of the account's.
    var threadIds: [String]? = nil
}

nonisolated struct NewMailDetails: Codable, Hashable, Sendable {
    var title: String
    /// One or two lines.
    var body: String
}

nonisolated struct NewMail: Codable, Hashable, Sendable {
    /// New unread inbox messages since the last notification.
    var count: Int
    var text: String
    /// The conversation of the letter that came last, for a click.
    var thread: String? = nil
    /// What to say in place of `text` with 显示新邮件详情 on.
    var details: NewMailDetails? = nil
}

nonisolated struct SignInNotch: Codable, Hashable, Sendable {
    /// The letter it came in.
    var threadId: String?
    var messageId: String?
    var sender: String
    /// "Sign-in code" / "Sign-in link".
    var caption: String
    /// The code in groups, or the site the link opens.
    var value: String
    /// The code exactly as it is pasted, or the link.
    var payload: String
    /// "Copy" / "Open Link".
    var action: String
    /// "Copied" / "Open Link".
    var done: String
    var opensLink: Bool
}
