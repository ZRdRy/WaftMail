import type { UiLanguage } from "@/i18n/languages";

export type ProviderKind =
  | "gmail"
  | "outlook"
  | "icloud"
  | "qq"
  | "netease163"
  | "netease126"
  | "fastmail"
  | "yahoo"
  | "zoho"
  | "exmailQq"
  | "aliyunQiye"
  | "feishu"
  | "customImap"
  | "demo";

export type AuthMethod = "oauth" | "password" | "demo";

export interface ProviderCapabilities {
  labels: boolean;
  threading: string;
  serverSearch: boolean;
  drafts: boolean;
  sendAs: boolean;
  changeStream: string;
  realtime: string;
}

export interface ProviderPreset {
  id: ProviderKind;
  name: string;
  category: "global" | "china" | "enterprise" | "custom";
  authMethod: AuthMethod;
  oauthConfigured?: boolean;
  imapHost: string;
  imapPort: number;
  imapTls: boolean;
  smtpHost: string;
  smtpPort: number;
  smtpTls: "tls" | "starttls";
  needsImapId: boolean;
  authHint: string;
  capabilities: ProviderCapabilities;
  accentColor: string;
}

export interface ServerConfig {
  imapHost: string;
  imapPort: number;
  imapTls: boolean;
  pop3?: Pop3Config;
  receiveOnly?: boolean;
  smtpHost: string;
  smtpPort: number;
  smtpTls: string;
  needsImapId: boolean;
  oauthClientId?: string | null;
  /** What signs in when the servers do not take the address. Absent for the address. */
  loginName?: string | null;
}

export interface Pop3Config {
  host: string;
  port: number;
  security: "tls" | "starttls";
}

export interface Account {
  id: string;
  email: string;
  displayName: string;
  provider: ProviderKind;
  authMethod: AuthMethod;
  color: string;
  signature: string;
  serverConfig: ServerConfig;
  capabilities: ProviderCapabilities;
  needsReauth: boolean;
  lastSyncedAt?: number | null;
  unreadCount: number;
  createdAt: number;
}

export interface Folder {
  id: string;
  accountId: string;
  name: string;
  remoteName: string;
  imapPath?: string;
  pathSegments?: string[];
  role: string;
  color?: string | null;
  unreadCount: number;
  totalCount: number;
  isPinned: boolean;
  sortOrder: number;
  isSystem: boolean;
  isHidden: boolean;
}

export interface Participant {
  name: string;
  email: string;
}

export interface ThreadSummary {
  id: string;
  accountId: string;
  accountColor: string;
  accountEmail: string;
  subject: string;
  snippet: string;
  participants: Participant[];
  lastDate: number;
  messageCount: number;
  isUnread: boolean;
  isStarred: boolean;
  isAnswered?: boolean;
  isImportant: boolean;
  inInbox: boolean;
  isArchived: boolean;
  isTrash: boolean;
  isSpam: boolean;
  isSent: boolean;
  isDraft: boolean;
  snoozeUntil?: number | null;
  hasAttachments: boolean;
  trackerCount: number;
  otpCode?: string | null;
  labels: string[];
  folderId: string;
  securityRisk?: "safe" | "caution" | "danger" | null;
  /** Waiting for the user's reply, as the decision model or the user decided. */
  needsReply?: boolean;
  /** The category it is filed under, by the decision model, a local rule or the user. */
  triageCategory?: string | null;
}

/** How background sorting by the decision model went last time. */
export interface DecisionStatus {
  working: boolean;
  /** What stopped the last pass, in plain words; null when it went through. */
  error?: string | null;
  /** The service's own words. */
  detail?: string | null;
  failedAt?: number | null;
  checkedAt?: number | null;
  decided: number;
}

/** A correction to how conversations are filed. Absent parts stay as they are. */
export interface ThreadTriageChange {
  threadIds: string[];
  category?: string;
  needsReply?: boolean;
}

export type ThreadCursor = Pick<ThreadSummary, "id" | "lastDate">;

export interface AttachmentInfo {
  id: string;
  messageId: string;
  filename: string;
  mimeType: string;
  size: number;
  isInline: boolean;
  contentId?: string | null;
  localPath?: string | null;
  previewDataUrl?: string | null;
}

export interface MessageDetail {
  id: string;
  threadId: string;
  accountId: string;
  remoteUid?: number | null;
  rfcMessageId: string;
  subject: string;
  snippet: string;
  from: Participant;
  replyTo: Participant[] | null;
  securityAnalysis?: SecurityAnalysis;
  to: Participant[];
  cc: Participant[];
  bcc: Participant[];
  date: number;
  isUnread: boolean;
  isStarred: boolean;
  isAnswered?: boolean;
  isSent?: boolean;
  isDraft: boolean;
  isSpam?: boolean;
  bodyVersion?: number;
  htmlBody: string;
  textBody: string;
  trackerCount: number;
  trackerVendors: string[];
  otpCode?: string | null;
  listUnsubscribe?: string | null;
  listUnsubscribePost?: string | null;
  attachments: AttachmentInfo[];
  localState?: string | null;
}

/** A copy saved in Downloads; `name` differs from the attachment when the name was taken. */
export interface SavedFile {
  path: string;
  name: string;
}

export type UnsubscribeOutcome =
  | { kind: "unsubscribed" }
  | { kind: "openPage"; url: string; oneClickFailed: boolean }
  | { kind: "composeMail"; to: string[]; subject: string; body: string };

export interface MessageBody {
  htmlBody: string;
  textBody: string;
  inlinePreviews: Record<string, string>;
}

export interface ThreadDetail {
  summary: ThreadSummary;
  messages: MessageDetail[];
}

export interface ContactSuggestion {
  email: string;
  name: string;
  score: number;
}

export interface ContactImportSummary {
  added: number;
  duplicates: number;
  invalid: number;
}

export interface SearchResultItem {
  threadId: string;
  messageId: string;
  accountId: string;
  accountColor: string;
  subject: string;
  fromName: string;
  fromEmail: string;
  highlightedSnippet: string;
  isSpam: boolean;
  date: number;
  isUnread: boolean;
  hasAttachments: boolean;
}

export interface ComposeAttachment {
  filename: string;
  mimeType: string;
  /** Inline bytes. Empty once the file is staged on disk (see `stagedId`). */
  dataBase64: string;
  /** Token of the file kept by the backend; sent instead of the bytes on every save. */
  stagedId?: string | null;
  size?: number | null;
}

export interface StagedAttachment {
  stagedId: string;
  size: number;
}

export interface ComposeRequest {
  accountId: string;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  htmlBody: string;
  textBody: string;
  inReplyTo?: string | null;
  references?: string | null;
  threadId?: string | null;
  draftId?: string | null;
  attachments: ComposeAttachment[];
}

/** What discarding drafts did, with what is needed to take it back. */
export interface DiscardedDrafts {
  /** Drafts written in Waft, now deleted. Saving one again brings it back. */
  requests: ComposeRequest[];
  /** Drafts kept on the mail server, moved to its Trash on their own. */
  trashedMessages: string[];
  /** Conversations that held nothing but drafts, moved to the Trash whole. */
  trashedThreads: string[];
}

export interface QuotedReply {
  attribution: string;
  html: string;
  text: string;
}

/** A message being written: what a compose window opens with. */
export interface ComposeDraft {
  attachments: ComposeAttachment[];
  mode: "new" | "reply" | "replyAll" | "forward";
  replyNotice?: string;
  accountId: string;
  to: string[];
  cc: string[];
  bcc: string[];
  subject: string;
  htmlBody: string;
  quotedReply?: QuotedReply | null;
  inReplyTo?: string | null;
  references?: string | null;
  threadId?: string | null;
  draftId?: string | null;
  /** Continue editing a saved draft with the caret at the end of its body. */
  startAtEnd?: boolean;
  /** How AI wrote this reply, so the compose window can write it again. */
  aiReply?: AiReplyRequest | null;
}

export interface SendResponse {
  outcome: "sent" | "uncertain" | "queued" | "failed";
  messageId?: string | null;
  detail: string;
}

export interface SyncStatusPayload {
  accountId: string;
  state: "idle" | "syncing" | "writing" | "retrying" | "error";
  detail: string;
  pendingOpsCount: number;
  progress?: { folder: string; completed: number; total: number };
  /** The detail describes paused actions that the user resolves in Settings > Accounts. */
  needsReview?: boolean;
  /** The account stopped syncing until the user signs in again or enters a new password. */
  needsReauth?: boolean;
}

export interface SyncDataChange {
  accountId: string;
  accountChanged: boolean;
  foldersChanged: boolean;
  threadIds: string[] | null;
}

export interface AppSettings {
  /** Empty when nothing is saved yet; the first run then adopts the system language. */
  language: UiLanguage | "";
  theme: "system" | "light" | "dark";
  listDensity: "card" | "list";
  shortcutPreset: "modern" | "gmail";
  blockRemoteImages: boolean;
  blockTrackers: boolean;
  darkenMessages: boolean;
  sendDelaySeconds: number;
  newMailNotifications: boolean;
  /** macOS: new sign-in codes, and trusted sign-in links, drop out of the notch. */
  signInNotch: boolean;
  markReadOnOpen: boolean;
  archiveAfterReply: boolean;
  confirmBeforeTrash: boolean;
  textZoom: number;
  /** Only mail from this many most recent days is downloaded; `null` downloads all mail. */
  syncWindowDays: number | null;
  /** Closing the main window keeps Waft running in the tray (the Dock on macOS) instead of quitting. */
  closeToTray: boolean;
  /** Launch Waft automatically when signing into the operating system. */
  launchAtLogin: boolean;
  /** Start Waft minimized/hidden to the tray or Dock instead of opening the main window. */
  startMinimized: boolean;
  /** macOS: Waft in the menu bar with the unread count, and out of the Dock once its windows close. */
  menuBarMode?: boolean;
  /** Absent until the user changes an AI reply choice; the built-in choices apply until then. */
  aiReply?: AiReplySettings | null;
  accountOrganization?: Record<string, AccountOrganization>;
  autoExtractTodos: boolean;
  todoScanHours: number;
  /** The user's own rules for which to-dos to extract and how to word them. */
  todoRules?: string;
}

export interface AccountOrganization {
  alias: string;
  group: string;
}

export interface WebDavSetup {
  url: string;
  username: string;
  password: string;
  passphrase: string;
  /** SHA-256 of the self-made certificate the person trusted for a device on their network. */
  certificate?: string;
}

/** The certificate a device on the person's network presents, shown before they trust it. */
export interface WebDavCertificate {
  host: string;
  /** SHA-256, lowercase hexadecimal. */
  fingerprint: string;
  name: string | null;
  /** Milliseconds since the Unix epoch. */
  expires: number | null;
}

export interface WebDavStatus {
  url: string | null;
  accountCount: number;
  lastSyncedAt: number | null;
  issue: string | null;
}

export interface WebDavCredentialStatus {
  enabled: boolean;
  selectedIds: string[];
  issue: string | null;
  operation: "backup" | "withdraw" | null;
}

export interface WebDavCredentialBackup {
  token: string | null;
  recoveryKey: string | null;
  replacesOtherDevice: boolean;
}

export interface WebDavCredentialRow {
  id: string;
  email: string;
  outcome: "ready" | "restored" | "alreadyConnected" | "missingAccount" | "serverChanged" | "loginFailed" | "unavailable";
}

export interface WebDavCredentialRestore {
  token: string | null;
  updatedAt: number;
  rows: WebDavCredentialRow[];
}

export type WebDavChoice = "local" | "cloud";

export interface WebDavVersion {
  displayName: string;
  alias: string;
  group: string;
  color: string;
  signature: string;
  incoming: string | null;
  outgoing: string | null;
}

export interface WebDavPreview {
  token: string;
  items: {
    id: string;
    email: string;
    action: "upload" | "import" | "update" | "stopSharing" | "conflict";
    keepLocalServer: boolean;
    local: WebDavVersion | null;
    cloud: WebDavVersion | null;
  }[];
}

export interface MailTodo {
  id: string;
  /** The message it came from; null for a to-do written by hand. */
  messageId: string | null;
  threadId: string | null;
  sourceSubject: string;
  title: string;
  dueOn: string | null;
  completed: boolean;
}

/** A quick reply (what to say) or a tone (how to say it) offered when drafting with AI. */
export interface AiReplyPreset {
  id: string;
  label: string;
  prompt: string;
}

export interface AiReplySettings {
  quickReplies: AiReplyPreset[];
  tones: AiReplyPreset[];
  defaultTone: string;
  /** Followed in every AI reply, e.g. how to sign off. */
  guidance: string;
}

export interface TestConnectionResult {
  ok: boolean;
  message: string;
  capabilities: string[];
}

export interface AutoconfigResult {
  found: boolean;
  imapHost: string;
  imapPort: number;
  imapTls: boolean;
  smtpHost: string;
  smtpPort: number;
  smtpTls: string;
  /** "builtin" | "autoconfig" | "dns" | "mx" | "probe" | "pop3" | "heuristic" | "invalid-domain" */
  source: string;
  /** The IMAP server answered with a valid certificate during detection. */
  imapVerified: boolean;
  smtpVerified: boolean;
  /** The domain answers POP3 but offers no IMAP server. */
  pop3Only: boolean;
  pop3Host?: string | null;
  pop3Port?: number | null;
  pop3Security?: Pop3Config["security"] | null;
  /** The sign-in option whose servers these are, when there is one. */
  provider?: ProviderKind | null;
  /** The server expects the IMAP ID command (NetEase, Tencent). */
  needsImapId: boolean;
  /**
   * An IMAP server answered but cannot be used safely: "certificate" when its certificate
   * cannot be trusted, "outdated" when it only offers obsolete encryption.
   */
  tlsProblem?: "certificate" | "outdated" | null;
  /** Hosted by a service without IMAP access: "proton" | "tuta". */
  unsupported?: string | null;
}

export type FocusArea =
  | "list"
  | "detail"
  | "flow"
  | "command"
  | "settings"
  | "addAccount";

export type ThreadAction =
  | "archive"
  | "unarchive"
  | "moveToInbox"
  | "trash"
  | "restore"
  | "spam"
  | "notSpam"
  | "read"
  | "unread"
  | "star"
  | "unstar"
  | "snooze"
  | "unsnooze"
  | "move";

export interface SecurityFinding {
  id: string;
  category: "sender" | "homoglyph" | "domain" | "link" | "content" | "ai";
  severity: "info" | "warn" | "danger";
  title: string;
  detail: string;
}

export interface DomainHealth {
  domain: string;
  punycode?: string | null;
  hasMx?: boolean | null;
  hasSpf?: boolean | null;
  dmarcPolicy?: string | null;
  /** false = looked up and absent; null = lookup failed (unknown). */
  dmarcFound?: boolean | null;
  checkedLive: boolean;
}

export type SenderDomainAuth = "providerDmarcPass" | "providerDmarcFail" | "alignedDkimPass" | "unknown";

export interface SecurityAnalysis {
  messageId: string;
  riskLevel: "safe" | "caution" | "danger";
  score: number;
  summary: string;
  senderVerdict: string;
  domainVerdict: string;
  recommendation: string;
  findings: SecurityFinding[];
  domainHealth: DomainHealth;
  aiReview?: { cacheKey: string; note: string; language?: string };
  analyzedAt: number;
}

export interface AiProviderConfig {
  baseUrl: string;
  model: string;
  extraBody?: string | null;
  thinkingEnabled?: boolean;
}

export interface AiConfig {
  enabled: boolean;
  providerPreset: string;
  baseUrl: string;
  model: string;
  autoAnalyzePhishing: boolean;
  hasApiKey: boolean;
  extraBody?: string | null;
  thinkingEnabled?: boolean;
  providerConfigs?: Record<string, AiProviderConfig>;
}

/** The optional decision model: a separate service from the AI model, with its own switch. */
export interface DecisionConfig {
  enabled: boolean;
  /** "jev" | "aliyun" | "tencent" | "custom" */
  provider: string;
  baseUrl: string;
  model: string;
  /** "systemone" (a decision model's own interface) or "chat" (a chat model standing in). */
  protocol: string;
  reply: boolean;
  categories: boolean;
  sendCheck: boolean;
  phishing: boolean;
  hasApiKey: boolean;
}

export interface SaveDecisionConfigRequest extends Omit<DecisionConfig, "hasApiKey"> {
  /** Omitted or null keeps the stored key; an empty string removes it. */
  apiKey?: string | null;
}

export interface PhishingSignals {
  urgent: number;
  credentials: number;
  impersonation: number;
}

export interface MessageTriage {
  source: string;
  category?: string | null;
  categoryP?: number | null;
  replyP?: number | null;
  phishing?: PhishingSignals | null;
}

export interface TriageCounts {
  reply: number;
  categories: Record<string, number>;
}

export interface SaveAiConfigRequest {
  enabled: boolean;
  providerPreset: string;
  baseUrl: string;
  model: string;
  autoAnalyzePhishing: boolean;
  apiKey?: string | null;
  extraBody?: string | null;
  thinkingEnabled?: boolean | null;
}

export interface AiReplyRequest {
  threadId: string;
  intent: string;
  tone: string;
  customInstruction: string;
  intentPrompt?: string;
  tonePrompt?: string;
  guidance?: string;
  /** Everyone the reply goes to, when it answers the whole conversation. */
  audience?: string[];
  /** A version of this reply to redo, and how. */
  previousVersion?: string;
  revision?: "different" | "shorter" | "longer";
}

export interface AiReplyResponse {
  subject: string;
  htmlBody: string;
  textBody: string;
}

export interface AiPolishRequest {
  subject: string;
  /** The draft as the editor holds it, so links and formatting are kept. */
  draftHtml: string;
  draftText: string;
  action: string;
  customInstruction: string;
  tone: string;
}

export interface AiPolishResponse {
  revisedSubject?: string | null;
  revisedHtml: string;
  revisedText: string;
  changeSummary: string;
}

export interface AiTestResult {
  ok: boolean;
  message: string;
  /** What the service itself said, when it refused. */
  detail?: string;
  latencyMs: number;
}

export type TranslationProvider =
  | "google"
  | "ai"
  | "deepl"
  | "microsoft"
  | "custom_llm";

export type AutoTranslateMode = "manual" | "always";

export interface TranslationConfig {
  provider: TranslationProvider | string;
  /** Empty (or "auto") follows the interface language until the user picks one. */
  targetLanguage: string;
  autoTranslate: AutoTranslateMode | string;
  deeplEndpoint: string;
  microsoftRegion: string;
  customBaseUrl: string;
  customModel: string;
  hasApiKey: boolean;
}

export interface SaveTranslationConfigRequest {
  provider: string;
  targetLanguage: string;
  autoTranslate: string;
  deeplEndpoint: string;
  microsoftRegion: string;
  customBaseUrl: string;
  customModel: string;
  apiKey?: string | null;
}

export interface TranslateSegmentsRequest {
  messageId: string;
  targetLang: string;
  segments: string[];
  forceRefresh?: boolean;
}

export interface TranslateSegmentsResponse {
  translations: Array<string | null>;
  detectedLanguage?: string | null;
  provider: string;
  providerLabel: string;
  fromCache: boolean;
}

export interface TranslationTestResult {
  ok: boolean;
  translatedSample: string;
  detectedLanguage?: string | null;
  message: string;
  latencyMs: number;
}
