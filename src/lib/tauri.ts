import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import { streamAi } from "@/lib/aiStream";
import type { RestoreReport } from "@/lib/moveTargets";
import type { UiLanguage } from "@/i18n/languages";
import type {
  Account,
  AccountOrganization,
  AiConfig,
  DecisionConfig,
  DecisionStatus,
  ThreadTriageChange,
  MessageTriage,
  SaveDecisionConfigRequest,
  TriageCounts,
  AiPolishRequest,
  AiPolishResponse,
  AiReplyRequest,
  AiReplyResponse,
  AiTestResult,
  AppSettings,
  AttachmentInfo,
  AutoconfigResult,
  ComposeDraft,
  ComposeRequest,
  DiscardedDrafts,
  ContactSuggestion,
  ContactImportSummary,
  Folder,
  MailTodo,
  MessageBody,
  ProviderKind,
  ProviderPreset,
  SaveAiConfigRequest,
  SavedFile,
  SaveTranslationConfigRequest,
  SearchResultItem,
  SecurityAnalysis,
  SenderDomainAuth,
  SendResponse,
  StagedAttachment,
  ServerConfig,
  SyncDataChange,
  SyncStatusPayload,
  TestConnectionResult,
  ThreadAction,
  ThreadCursor,
  ThreadDetail,
  ThreadSummary,
  TranslateSegmentsRequest,
  TranslateSegmentsResponse,
  TranslationConfig,
  TranslationTestResult,
  UnsubscribeOutcome,
  WebDavChoice,
  WebDavCredentialBackup,
  WebDavCredentialRestore,
  WebDavCredentialRow,
  WebDavCredentialStatus,
  WebDavPreview,
  WebDavSetup,
  WebDavCertificate,
  WebDavStatus,
} from "@/types/mail";

export interface StartupIssue {
  stage: string;
  detail: string;
  databasePath?: string | null;
}

export interface AgentAccess {
  enabled: boolean;
  allAccounts: boolean;
  accountIds: string[];
  allowDrafts: boolean;
}

export interface AgentAccessStatus extends AgentAccess {
  listening: boolean;
  command: string;
}

export interface AccountProfileFields {
  displayName: string;
  signature: string;
  alias: string;
  group: string;
}

export type NotificationPermissionState =
  | "notDetermined" | "denied" | "allowed" | "quiet" | "noBanners" | "noSound" | "unknown" | "unsupported";

export const api = {
  notificationPermission: () => invoke<NotificationPermissionState>("notification_permission"),
  requestNotificationPermission: () => invoke<NotificationPermissionState>("request_notification_permission"),
  openNotificationSettings: () => invoke<void>("open_notification_settings"),
  getStartupIssue: () => invoke<StartupIssue | null>("get_startup_issue"),
  getAgentAccess: () => invoke<AgentAccessStatus>("get_agent_access"),
  saveAgentAccess: (access: AgentAccess) =>
    invoke<AgentAccessStatus>("save_agent_access", { access }),
  listProviderPresets: () => invoke<ProviderPreset[]>("list_provider_presets"),
  discoverAutoconfig: (email: string) =>
    invoke<AutoconfigResult>("discover_email_autoconfig", { email }),
  getDomainIcon: (domain: string) => invoke<string | null>("get_domain_icon", { domain }),
  testImapConnection: (
    serverConfig: ServerConfig,
    email: string,
    password: string,
    provider?: ProviderKind
  ) =>
    invoke<TestConnectionResult>("test_imap_connection", {
      serverConfig,
      email,
      password,
      provider,
    }),
  addPasswordAccount: (req: {
    provider: ProviderKind;
    email: string;
    displayName?: string;
    password: string;
    color?: string;
    serverConfig: ServerConfig;
  }) => invoke<Account>("add_password_account", { req }),
  startOAuthAccount: (
    provider: ProviderKind,
    color?: string,
    reauthorizeId?: string
  ) =>
    invoke<Account>("start_oauth_account", { provider, color, reauthorizeId }),
  listAccounts: () => invoke<Account[]>("list_accounts"),
  editAccountProfile: (accountId: string, original: AccountProfileFields, updated: AccountProfileFields) =>
    invoke<void>("edit_account_profile", { accountId, original, updated }),
  updateAccountPassword: (accountId: string, password: string) =>
    invoke<Account>("update_account_password", { accountId, password }),
  reviewSyncOps: () =>
    invoke<
      Array<{
        id: string;
        accountId: string;
        subject: string;
        action: string;
        reason: string;
        retryable: boolean;
      }>
    >("review_sync_ops"),
  dismissReviewOp: (opId: string) =>
    invoke<void>("dismiss_review_op", { opId }),
  retryReviewFlag: (opId: string) =>
    invoke<void>("retry_review_flag", { opId }),
  accountRemovalCounts: (accountId: string) =>
    invoke<[number, number, number]>("account_removal_counts", { accountId }),
  localStorageInfo: (accountId: string) =>
    invoke<{
      canClear: boolean;
      attachmentBytes: number;
      olderBodies: number;
      olderBodyBytes: number;
      reclaimableDbBytes?: number;
    }>(
      "local_storage_info", { accountId },
    ),
  clearLocalStorage: (accountId: string, olderBodies: boolean) =>
    invoke<{ attachments: number; bodies: number; reclaimedBytes: number }>(
      "clear_local_storage", { accountId, olderBodies },
    ),
  removeAccount: (accountId: string) =>
    invoke<void>("remove_account", { accountId }),
  listFolders: (accountId?: string | null) =>
    invoke<Folder[]>("list_folders", { accountId: accountId ?? null }),
  updateFolderMeta: (
    folderId: string,
    color?: string | null,
    isPinned?: boolean | null
  ) =>
    invoke<void>("update_folder_meta", {
      folderId,
      color: color ?? null,
      isPinned: isPinned ?? null,
    }),
  renameFolder: (folderId: string, name: string) =>
    invoke<void>("rename_folder", { folderId, name }),
  deleteFolder: (folderId: string) =>
    invoke<void>("delete_folder", { folderId }),
  setFolderHidden: (folderId: string, hidden: boolean) =>
    invoke<void>("set_folder_hidden", { folderId, hidden }),
  listThreads: (params: {
    accountId?: string | null;
    folderRole: string;
    folderId?: string | null;
    onlyUnread: boolean;
    hasAttachment: boolean;
    limit?: number;
    before?: ThreadCursor;
    threadIds?: string[];
    /** "reply" or a category id: what the decision model concluded. */
    triage?: string | null;
  }) =>
    invoke<ThreadSummary[]>("list_threads", {
      accountId: params.accountId ?? null,
      folderRole: params.folderRole,
      folderId: params.folderId ?? null,
      onlyUnread: params.onlyUnread,
      hasAttachment: params.hasAttachment,
      limit: params.limit ?? 150,
      before: params.before ?? null,
      threadIds: params.threadIds ?? null,
      triage: params.triage ?? null,
    }),
  getThreadDetail: (threadId: string, spam = false) =>
    invoke<ThreadDetail | null>("get_thread_detail", { threadId, spam }),
  getMessageBody: (messageId: string, bodyVersion: number) =>
    invoke<MessageBody | null>("get_message_body", { messageId, bodyVersion }),
  loadInlineImages: (messageId: string, bodyVersion: number, attachmentIds: string[]) =>
    invoke<AttachmentInfo[]>("load_inline_images", { messageId, bodyVersion, attachmentIds }),
  setMessageSpam: (messageId: string, spam: boolean) =>
    invoke<RestoreReport>("set_message_spam", { messageId, spam }),
  undoMessageSpam: (messageId: string) =>
    invoke<RestoreReport | null>("undo_message_spam", { messageId }),
  moveWithUndo: (req: { threadIds: string[]; action: ThreadAction; targetFolderId?: string | null }, spamScope: boolean) =>
    invoke<string>("move_with_undo", { req, spamScope }),
  undoMoves: (tokens: string[]) => invoke<boolean>("undo_moves", { tokens }),
  mutateThreads: (req: {
    threadIds: string[];
    action: ThreadAction;
    targetFolderId?: string | null;
    snoozeUntil?: number | null;
  }, spamScope = false, expectedMessageId?: string) =>
    invoke<RestoreReport>("mutate_threads", { req, spamScope, expectedMessageId }),
  /** Removes drafts and leaves the mail they answer alone: one draft, or all in the conversations. */
  discardDrafts: (threadIds: string[], messageId: string | null = null) =>
    invoke<DiscardedDrafts>("discard_drafts", { threadIds, messageId }),
  /** Takes single messages back out of the Trash, each to where it was. */
  restoreMessages: (ids: string[]) => invoke<void>("restore_messages", { ids }),
  markFolderRead: (params: {
    accountId?: string | null;
    folderRole: string;
    folderId?: string | null;
    hasAttachment: boolean;
  }) =>
    invoke<{ threadCount: number; messageIds: string[] }>("mark_folder_read", {
      accountId: params.accountId ?? null,
      folderRole: params.folderRole,
      folderId: params.folderId ?? null,
      hasAttachment: params.hasAttachment,
    }),
  restoreUnread: (messageIds: string[]) =>
    invoke<void>("restore_unread", { messageIds }),
  syncAccount: (accountId?: string | null) =>
    invoke<number>("sync_account", { accountId: accountId ?? null }),
  searchMessages: (req: {
    query: string;
    accountId?: string | null;
    onlyUnread: boolean;
    hasAttachment: boolean;
    limit?: number;
  }) => invoke<SearchResultItem[]>("search_messages", { req }),
  suggestContacts: (query: string) =>
    invoke<ContactSuggestion[]>("suggest_contacts", { query }),
  previewContactImport: (content: string) =>
    invoke<ContactImportSummary>("preview_contact_import", { content }),
  importContactsCsv: (content: string) =>
    invoke<ContactImportSummary>("import_contacts_csv", { content }),
  exportContactsCsv: () => invoke<SavedFile>("export_contacts_csv"),
  sendMessage: (req: ComposeRequest) =>
    invoke<SendResponse>("send_message", { req }),
  allowImageSender: (senderEmail: string) =>
    invoke<void>("allow_image_sender", { senderEmail }),
  revokeImageSender: (senderEmail: string) =>
    invoke<void>("revoke_image_sender", { senderEmail }),
  listAllowedImageSenders: () =>
    invoke<string[]>("list_allowed_image_senders"),
  getSettings: () => invoke<AppSettings>("get_settings"),
  saveSettings: (settings: AppSettings, accountOrganizationPatch: Record<string, AccountOrganization | null> = {}) =>
    invoke<AppSettings>("save_settings", { settings, accountOrganizationPatch }),
  trimMemory: () => invoke<void>("trim_memory"),
  /** Hands the view over so that the hidden main window can go, unless it is needed again. */
  releaseMainWindow: (view: unknown, turn: number) =>
    invoke<void>("release_main_window", { view, turn }),
  /** The view handed over by the page this one replaces, once. */
  keepMainWindow: (turn: number, reasons: string[]) =>
    invoke<void>("keep_main_window", { turn, reasons }),
  takeReleasedView: () => invoke<unknown>("take_released_view"),
  /** macOS lightweight mode: whether the menu bar has room to show Waft's icon. */
  menuBarIconInView: () => invoke<boolean | null>("menu_bar_icon_in_view"),
  takeMissedEvents: () =>
    invoke<{ deliveries?: unknown; syncStatuses?: unknown; composeRequested?: unknown } | null>(
      "take_missed_events",
    ),
  /** `turn` names the request; the answer hands it back so a stale one is ignored. */
  onReleaseRequested: (cb: (turn: number) => void): Promise<UnlistenFn> =>
    listen<number>("waftmail://release-main-window", (event) => cb(event.payload)),
  webdavStatus: () => invoke<WebDavStatus>("webdav_status"),
  previewWebdavSync: (request: WebDavSetup) =>
    invoke<WebDavPreview>("preview_webdav_sync", { request }),
  confirmWebdavSync: (token: string, choices: Record<string, WebDavChoice>) =>
    invoke<void>("confirm_webdav_sync", { token, choices }),
  cancelWebdavPreview: (token: string) =>
    invoke<void>("cancel_webdav_preview", { token }),
  inspectWebdavCertificate: (url: string) =>
    invoke<WebDavCertificate>("inspect_webdav_certificate", { url }),
  openLocalNetworkSettings: () => invoke<void>("open_local_network_settings"),
  /** True while macOS asks whether Waft may reach a device on the local network. */
  onLocalNetworkWaiting: (cb: (waiting: boolean) => void): Promise<UnlistenFn> =>
    listen<boolean>("waftmail://local-network-waiting", (event) => cb(event.payload)),
  syncWebdavAccounts: () => invoke<WebDavPreview | null>("sync_webdav_accounts"),
  disconnectWebdav: () => invoke<void>("disconnect_webdav"),
  webdavCredentialsStatus: () => invoke<WebDavCredentialStatus>("webdav_credentials_status"),
  prepareWebdavCredentials: (accountIds: string[], recoveryKey: string | null) =>
    invoke<WebDavCredentialBackup>("prepare_webdav_credentials", { accountIds, recoveryKey }),
  confirmWebdavCredentials: (token: string) => invoke<void>("confirm_webdav_credentials", { token }),
  retryWebdavCredentials: (recoveryKey: string | null) =>
    invoke<boolean>("retry_webdav_credentials", { recoveryKey }),
  previewWebdavCredentialRestore: (recoveryKey: string) =>
    invoke<WebDavCredentialRestore>("preview_webdav_credential_restore", { recoveryKey }),
  confirmWebdavCredentialRestore: (token: string) =>
    invoke<WebDavCredentialRow[]>("confirm_webdav_credential_restore", { token }),
  cancelWebdavCredentialPreview: (token: string) => invoke<void>("cancel_webdav_credential_preview", { token }),
  disableWebdavCredentials: (recoveryKey: string | null) =>
    invoke<boolean>("disable_webdav_credentials", { recoveryKey }),
  getCacheStats: () => invoke<[number, number]>("get_cache_stats"),
  getCachedSecurityAnalysis: (messageId: string) =>
    invoke<SecurityAnalysis | null>("get_cached_security_analysis", {
      messageId,
    }),
  verifySenderDomain: (messageId: string) =>
    invoke<SenderDomainAuth>("verify_sender_domain", { messageId }),
  analyzeEmailSecurity: (
    messageId: string,
    forceRefresh = false,
    useAi?: boolean,
    language?: UiLanguage
  ) =>
    invoke<SecurityAnalysis>("analyze_email_security", {
      messageId,
      forceRefresh,
      useAi: useAi ?? null,
      language: language ?? null,
    }),
  getDecisionConfig: () => invoke<DecisionConfig>("get_decision_config"),
  saveDecisionConfig: (req: SaveDecisionConfigRequest) =>
    invoke<DecisionConfig>("save_decision_config", { req }),
  decisionBackfill: (start?: boolean) =>
    invoke<boolean>("decision_backfill", { start: start ?? null }),
  onDecisionBackfill: (cb: (active: boolean) => void) =>
    listen<boolean>("waftmail://decision-backfill", (event) => cb(event.payload)),
  testDecisionConnection: (req: SaveDecisionConfigRequest) =>
    invoke<AiTestResult>("test_decision_connection", { req }),
  /** How likely the draft mentions an attachment; null when the decision model has no opinion. */
  decisionCheckDraft: (subject: string, text: string) =>
    invoke<number | null>("decision_check_draft", { subject, text }),
  getDecisionStatus: () => invoke<DecisionStatus>("get_decision_status"),
  /** Sorts what is waiting now instead of at the next sync. */
  decisionRetry: () => invoke<void>("decision_retry"),
  onDecisionStatus: (cb: (status: DecisionStatus) => void): Promise<UnlistenFn> =>
    listen<DecisionStatus>("waftmail://decision-status", (event) => cb(event.payload)),
  /** Files conversations the way the user says; returns how many were changed. */
  setThreadTriage: (change: ThreadTriageChange) => invoke<number>("set_thread_triage", { change }),
  getMessageTriage: (messageId: string) =>
    invoke<MessageTriage | null>("get_message_triage", { messageId }),
  getTriageCounts: (accountId: string | null) =>
    invoke<TriageCounts>("get_triage_counts", { accountId }),
  getAiConfig: () => invoke<AiConfig>("get_ai_config"),
  listMailTodos: (accountId: string | null) =>
    invoke<MailTodo[]>("list_mail_todos", { accountId }),
  extractMailTodos: (accountId: string, messageId: string) =>
    invoke<{ scanned: number; added: number }>("extract_mail_todos", { accountId, messageId }),
  /** A to-do written by hand; without an account it shows in every mailbox. */
  addMailTodo: (title: string, accountId: string | null, dueOn?: string | null) =>
    invoke<string>("add_mail_todo", { title, accountId, dueOn: dueOn ?? null }),
  renameMailTodo: (id: string, title: string) => invoke<void>("rename_mail_todo", { id, title }),
  updateMailTodo: (id: string, completed: boolean | null) =>
    invoke<void>("update_mail_todo", { id, completed }),
  onMailTodosChanged: (cb: () => void): Promise<UnlistenFn> =>
    listen("waftmail://todos-changed", cb),
  saveAiConfig: (req: SaveAiConfigRequest) =>
    invoke<AiConfig>("save_ai_config", { req }),
  testAiConnection: (req: SaveAiConfigRequest) =>
    invoke<AiTestResult>("test_ai_connection", { req }),
  /** The reply's text arrives through `onText` as it is written; the result is the whole reply. */
  aiGenerateReply: (req: AiReplyRequest, onText: (piece: string) => void) =>
    streamAi<AiReplyResponse>("ai_generate_reply", { req }, onText),
  aiAskMailSelection: (
    text: string,
    question: string,
    contextMessageId: string | undefined,
    onText: (piece: string) => void
  ) => streamAi<string>("ai_ask_mail_selection", { text, question, contextMessageId }, onText),
  /** The revised draft's HTML arrives through `onText` as it is written. */
  aiPolishDraft: (req: AiPolishRequest, onText: (piece: string) => void) =>
    streamAi<AiPolishResponse>("ai_polish_draft", { req }, onText),
  /** AI settings saved in any window. */
  onAiConfigChanged: (cb: (cfg: AiConfig) => void): Promise<UnlistenFn> =>
    listen<AiConfig>("waftmail://ai-config-changed", (event) => cb(event.payload)),
  getTranslationConfig: () =>
    invoke<TranslationConfig>("get_translation_config"),
  saveTranslationConfig: (req: SaveTranslationConfigRequest) =>
    invoke<TranslationConfig>("save_translation_config", { req }),
  testTranslationConfig: (req: SaveTranslationConfigRequest) =>
    invoke<TranslationTestResult>("test_translation_config", { req }),
  translateSegments: (req: TranslateSegmentsRequest) =>
    invoke<TranslateSegmentsResponse>("translate_segments", { req }),
  clearTranslationCache: () => invoke<number>("clear_translation_cache"),
  stageAttachment: (dataBase64: string) =>
    invoke<StagedAttachment>("stage_attachment", { dataBase64 }),
  saveDraft: (req: ComposeRequest, notify = true, autosave = false) =>
    invoke<string>("save_draft", { req, notify, autosave }),
  queueDelivery: (req: ComposeRequest, delaySeconds: number) =>
    invoke<{ deliveryId: string; sendAt: number }>("queue_delivery", { req, delaySeconds }),
  undoScheduledDelivery: (id: string) => invoke<ComposeRequest | null>("undo_scheduled_delivery", { id }),
  openComposeWindow: (draft: ComposeDraft, title: string) =>
    invoke<void>("open_compose_window", { draft, title }),
  composeWindowDraft: () => invoke<ComposeDraft | null>("compose_window_draft"),
  editLocalDraft: (id: string, confirmUncertain = false) =>
    invoke<ComposeRequest | null>("edit_local_draft", { id, confirmUncertain }),
  onDelivery: (cb: (result: SendResponse) => void) =>
    listen<SendResponse>("waftmail://delivery", (event) => cb(event.payload)),
  openAttachment: (attachmentId: string, confirmed: boolean) =>
    invoke<string | null>("open_attachment", { attachmentId, confirmed }),
  previewMailLink: (url: string) =>
    invoke<{ host: string; site: string; via: string | null; unknownDestination: boolean }>("preview_mail_link", { url }),
  openMailLink: (messageId: string, url: string, display: string, confirmed: boolean) =>
    invoke<string | null>("open_mail_link", { messageId, url, display, confirmed }),
  prepareForwardAttachments: (messageId: string) =>
    invoke<ComposeRequest["attachments"]>("prepare_forward_attachments", { messageId }),
  saveAttachmentToDownloads: (attachmentId: string) =>
    invoke<SavedFile>("save_attachment_to_downloads", { attachmentId }),
  /** Shows saved files selected in Finder, Explorer or the desktop's file manager. */
  revealFiles: (paths: string[]) => revealItemInDir(paths),
  unsubscribeMessage: (messageId: string) =>
    invoke<UnsubscribeOutcome>("unsubscribe_message", { messageId }),
  exportMessageEml: (messageId: string) =>
    invoke<string>("export_message_eml", { messageId }),
  getMessageRawSource: (messageId: string) =>
    invoke<string>("get_message_raw_source", { messageId }),
  openExternalUrl: (url: string) => openUrl(url),
  onSyncStatus: (cb: (payload: SyncStatusPayload) => void): Promise<UnlistenFn> =>
    listen<SyncStatusPayload>("waftmail://sync-status", (e) => cb(e.payload)),
  onDataChanged: (cb: (change: SyncDataChange | null) => void): Promise<UnlistenFn> =>
    listen<SyncDataChange | null>("waftmail://data-changed", (e) => cb(e.payload)),
  onAccountSyncChanged: (cb: (accountsChanged: boolean) => void): Promise<UnlistenFn> =>
    listen<boolean>("waftmail://account-sync-changed", (e) => cb(e.payload)),
  onMailCredentialSyncChanged: (cb: () => void): Promise<UnlistenFn> =>
    listen("waftmail://mail-credential-sync-changed", cb),
};
