import Foundation

/// The mail code's operations, one typed method each. Names in quotes are the Rust methods they
/// call (documented in native/crates/waftmail-core).
nonisolated struct CoreClient: Sendable {
    var bridge = CoreBridge.shared

    // MARK: Calling

    typealias Args = [String: any Encodable & Sendable]

    private struct AnyArg: Encodable {
        var value: any Encodable
        func encode(to encoder: Encoder) throws { try value.encode(to: encoder) }
    }

    private func encode(_ args: Args) throws -> Data {
        try JSONEncoder().encode(args.mapValues { AnyArg(value: $0) })
    }

    @concurrent private func call<R: Decodable>(_ method: String, _ args: Args = [:]) async throws -> R {
        let data = try await bridge.call(method, encode(args))
        return try JSONDecoder().decode(R.self, from: data)
    }

    @concurrent private func run(_ method: String, _ args: Args = [:]) async throws {
        _ = try await bridge.call(method, encode(args))
    }

    /// Like `call`, with the text so far of an answer that is written bit by bit.
    @concurrent private func stream<R: Decodable>(_ method: String, _ args: Args, _ partial: @escaping @Sendable (String) -> Void) async throws -> R {
        let data = try await bridge.call(method, encode(args), partial: partial)
        return try JSONDecoder().decode(R.self, from: data)
    }

    // MARK: Accounts and folders

    func accounts() async throws -> [Account] { try await call("list_accounts") }
    /// Mailboxes left out of `ids` come after them, as they stood.
    func reorderAccounts(_ ids: [String]) async throws { try await run("reorder_accounts", ["accountIds": ids]) }
    func folders(accountId: String? = nil) async throws -> [Folder] { try await call("list_folders", ["accountId": accountId]) }
    func updateFolder(_ id: String, color: String?, pinned: Bool? = nil) async throws {
        try await run("update_folder_meta", ["folderId": id, "color": color, "isPinned": pinned])
    }
    func setFolderHidden(_ id: String, _ hidden: Bool) async throws { try await run("set_folder_hidden", ["folderId": id, "hidden": hidden]) }
    /// Makes it on the server and returns its id.
    func createFolder(in accountId: String, name: String) async throws -> String {
        try await call("create_folder", ["accountId": accountId, "name": name])
    }
    func renameFolder(_ id: String, to name: String) async throws { try await run("rename_folder", ["folderId": id, "name": name]) }
    func deleteFolder(_ id: String) async throws { try await run("delete_folder", ["folderId": id]) }

    func providerPresets() async throws -> [ProviderPreset] { try await call("provider_presets") }
    func discoverServers(email: String) async throws -> AutoconfigResult { try await call("discover_autoconfig", ["email": email]) }
    func testConnection(_ config: ServerConfig, email: String, password: String, provider: ProviderKind?) async throws -> TestConnectionResult {
        try await call("test_connection", ["serverConfig": config, "email": email, "password": password, "provider": provider])
    }
    func addAccount(_ req: AddPasswordAccountRequest) async throws -> Account { try await call("add_password_account", ["req": req]) }
    /// Signs in on the web page of the provider; its address arrives as `CoreEvent.openURL`.
    func signIn(_ provider: ProviderKind, color: String? = nil, reauthorizing accountId: String? = nil) async throws -> Account {
        try await call("start_oauth_account", ["provider": provider, "color": color, "reauthorizeId": accountId])
    }
    func updatePassword(_ accountId: String, _ password: String, loginName: String? = nil) async throws -> Account {
        try await call("update_account_password", ["accountId": accountId, "password": password, "loginName": loginName])
    }
    /// `nil` makes the mailbox receive-only.
    func updateOutgoing(_ accountId: String, _ server: OutgoingServer?) async throws -> Account {
        try await call("update_account_outgoing", ["accountId": accountId, "outgoing": server])
    }
    func editProfile(_ accountId: String, from original: MailboxProfile, to updated: MailboxProfile) async throws {
        try await run("edit_mailbox_profile", ["accountId": accountId, "original": original, "updated": updated])
    }
    /// What would be lost with the mailbox: drafts, mail waiting to be sent, and changes the
    /// server has not heard of yet.
    func removalCounts(_ accountId: String) async throws -> [Int] { try await call("account_removal_counts", ["accountId": accountId]) }
    func removeAccount(_ accountId: String) async throws { try await run("remove_account", ["accountId": accountId]) }
    func storageInfo(_ accountId: String) async throws -> LocalStorageInfo { try await call("local_storage_info", ["accountId": accountId]) }
    func clearStorage(_ accountId: String, olderBodies: Bool) async throws -> StorageCleanup {
        try await call("clear_local_storage", ["accountId": accountId, "olderBodies": olderBodies])
    }
    /// The website icon of a mailbox on its own domain, as PNG.
    func domainIcon(_ domain: String) async throws -> Data? { try await call("domain_icon", ["domain": domain]) }

    // MARK: Reading

    func threads(_ query: ThreadQuery) async throws -> [ThreadSummary] { try await call("list_threads", ["query": query]) }
    func thread(_ id: String, spam: Bool = false) async throws -> ThreadDetail? { try await call("get_thread_detail", ["threadId": id, "spam": spam]) }
    /// The body, from the phone or, when it was cleared to save space, from the server again.
    func body(of messageId: String, version: Int) async throws -> MessageBody? {
        try await call("load_message_body", ["messageId": messageId, "bodyVersion": version])
    }
    func inlineImages(of messageId: String, version: Int, attachmentIds: [String]) async throws -> [AttachmentInfo] {
        try await call("load_inline_images", ["messageId": messageId, "bodyVersion": version, "attachmentIds": attachmentIds])
    }
    func prepareHTML(_ html: String, showRemoteImages: Bool, blockTrackers: Bool) async throws -> PreparedMail {
        try await call("prepare_mail_html", ["html": html, "showRemoteImages": showRemoteImages, "blockTrackers": blockTrackers])
    }
    /// Whether a picture at this address is known to only tell its sender that the mail was read.
    func isTracker(_ url: String) async throws -> Bool { try await call("is_tracker", ["url": url]) }
    /// Why to ask before opening a link of this message, or `nil` to open it.
    func linkWarning(messageId: String, url: String, display: String) async throws -> String? {
        try await call("link_warning", ["messageId": messageId, "url": url, "display": display])
    }
    func linkPreview(_ url: String) async throws -> LinkPreview { try await call("link_preview", ["url": url]) }
    func rawSource(_ messageId: String) async throws -> String { try await call("message_raw_source", ["messageId": messageId]) }
    /// Saves the message as an .eml file, and returns a sentence that says where.
    func exportEML(_ messageId: String) async throws -> String { try await call("export_message_eml", ["messageId": messageId]) }
    /// Downloads the attachment if needed and puts a copy in the files folder of the app.
    func saveAttachment(_ id: String) async throws -> SavedFile { try await call("save_attachment_to_downloads", ["attachmentId": id]) }
    /// Why to ask before opening a file of this name and type.
    func attachmentWarning(filename: String, mimeType: String) async throws -> String? {
        try await call("attachment_open_warning", ["filename": filename, "mimeType": mimeType])
    }
    func unsubscribeWay(_ message: MessageDetail) async throws -> UnsubscribeWay? { try await call("unsubscribe_way", ["message": message]) }
    func unsubscribe(_ messageId: String) async throws -> UnsubscribeOutcome { try await call("unsubscribe_message", ["messageId": messageId]) }

    // MARK: Changing

    func change(_ threadIds: [String], _ change: ThreadChange, spamScope: Bool = false) async throws {
        try await run("mutate_threads", ["threadIds": threadIds, "change": change, "spamScope": spamScope])
    }
    func markFolderRead(accountId: String?, role: String, folderId: String?, hasAttachment: Bool = false) async throws -> FolderReadResult {
        try await call("mark_folder_read", ["accountId": accountId, "folderRole": role, "folderId": folderId, "hasAttachment": hasAttachment])
    }
    func restoreUnread(_ messageIds: [String]) async throws { try await run("restore_unread", ["messageIds": messageIds]) }
    func setTriage(_ change: TriageChange) async throws -> Int { try await call("set_thread_triage", ["change": change]) }
    func triage(of messageId: String) async throws -> MessageTriage? { try await call("message_triage", ["messageId": messageId]) }
    func triageCounts(accountId: String?) async throws -> TriageCounts { try await call("triage_counts", ["accountId": accountId]) }

    // MARK: Search

    /// The best matches first, as the desktop app shows them.
    func search(_ req: SearchRequest) async throws -> [SearchResultItem] { try await call("search_messages", ["req": req]) }
    /// The newest matches first, with every filter applied before the list is cut.
    func find(_ req: FindRequest) async throws -> [SearchResultItem] { try await call("find_messages", ["req": req]) }
    /// Files whose name contains every word, the newest first.
    func findAttachments(_ query: String, accountId: String? = nil, limit: Int = 30) async throws -> [FoundAttachment] {
        try await call("find_attachments", ["query": query, "accountId": accountId, "limit": limit])
    }

    // MARK: Sync

    /// How many messages arrived.
    func sync(accountId: String? = nil) async throws -> Int { try await call("sync_account", ["accountId": accountId]) }
    func syncStatuses() async throws -> [SyncStatusPayload] { try await call("sync_statuses") }
    func pendingChanges(accountId: String? = nil) async throws -> Int { try await call("count_pending_ops", ["accountId": accountId]) }
    func reviewItems() async throws -> [SyncReviewItem] { try await call("review_sync_ops") }
    func dismissReviewItem(_ id: String) async throws { try await run("dismiss_review_op", ["opId": id]) }
    func retryReviewItem(_ id: String) async throws { try await run("retry_review_flag", ["opId": id]) }
    func setInUse(_ inUse: Bool) async throws { try await run("set_window_in_use", ["inUse": inUse]) }
    func unreadInboxCount() async throws -> Int { try await call("unread_inbox_count") }
    func trimMemory() async throws { try await run("trim_memory") }

    // MARK: Writing and sending

    /// Returns the id of the draft. `isTyping`: the message is still being written, and the mail
    /// server need not get every pause of it.
    func saveDraft(_ req: ComposeRequest, isTyping: Bool = false) async throws -> String {
        try await call("save_draft", ["req": req, "typing": isTyping])
    }
    /// A draft with its attachments ready to edit. `confirmUncertain`: the reader knows an
    /// earlier attempt to send it may have gone through.
    func editDraft(_ messageId: String, confirmUncertain: Bool = false) async throws -> ComposeRequest? {
        try await call("edit_draft_with_attachments", ["id": messageId, "confirmUncertain": confirmUncertain])
    }
    func discardDrafts(threadIds: [String], messageId: String? = nil) async throws -> DiscardedDrafts {
        try await call("discard_drafts", ["threadIds": threadIds, "messageId": messageId])
    }
    /// Brings back what `discardDrafts` took away.
    func restore(_ gone: DiscardedDrafts) async throws {
        for request in gone.requests { _ = try await saveDraft(request) }
        if !gone.trashedMessages.isEmpty { try await run("restore_messages", ["ids": gone.trashedMessages]) }
        if !gone.trashedThreads.isEmpty { try await change(gone.trashedThreads, .restore) }
    }
    func stageAttachment(_ file: URL) async throws -> StagedAttachment {
        try await call("stage_attachment", ["path": file.path(percentEncoded: false)])
    }
    func forwardAttachments(_ messageId: String) async throws -> [ComposeAttachment] {
        try await call("prepare_forward_attachments", ["messageId": messageId])
    }
    /// Puts the message in the outbox; it goes out after `delay` seconds unless it is taken back.
    func queueSend(_ req: ComposeRequest, delay: Int) async throws -> QueuedDelivery {
        try await call("queue_delivery", ["req": req, "delaySeconds": delay])
    }
    /// The message to go on writing, or `nil` when it already went out.
    func undoSend(_ deliveryId: String) async throws -> ComposeRequest? { try await call("undo_scheduled_delivery", ["deliveryId": deliveryId]) }
    /// Messages on their way out: queued or being sent right now.
    func outboxCount() async throws -> Int { try await call("outbox_count") }
    func contacts(matching query: String) async throws -> [ContactSuggestion] { try await call("suggest_contacts", ["query": query]) }
    func exportContacts() async throws -> String { try await call("export_contacts_csv") }
    func previewContactImport(_ csv: String) async throws -> ContactImport { try await call("preview_contact_import", ["content": csv]) }
    func importContacts(_ csv: String) async throws -> ContactImport { try await call("import_contacts_csv", ["content": csv]) }

    // MARK: Settings

    func settings() async throws -> AppSettings { try await call("settings") }
    func saveSettings(_ settings: AppSettings) async throws -> AppSettings { try await call("update_settings", ["settings": settings]) }
    /// Small values the app keeps with the mail (templates, recent folders, tips shown).
    func value(_ key: String) async throws -> String? { try await call("ui_value", ["key": key]) }
    func setValue(_ key: String, _ value: String) async throws { try await run("set_ui_value", ["key": key, "value": value]) }
    /// Messages kept on the phone and the bytes of their bodies.
    func cacheStats() async throws -> [Int] { try await call("cache_stats") }
    func allowedImageSenders() async throws -> [String] { try await call("allowed_image_senders") }
    func allowImageSender(_ email: String) async throws { try await run("allow_image_sender", ["email": email]) }
    func revokeImageSender(_ email: String) async throws { try await run("revoke_image_sender", ["email": email]) }

    // MARK: Security

    func analyzeSecurity(_ messageId: String, refresh: Bool = false, useAI: Bool = false, language: String? = nil) async throws -> SecurityAnalysis {
        try await call("analyze_email_security", ["messageId": messageId, "forceRefresh": refresh, "useAi": useAI, "language": language])
    }
    func verifySender(_ messageId: String) async throws -> SenderDomainAuth { try await call("verify_sender_domain", ["messageId": messageId]) }
    func setSpam(_ messageId: String, _ spam: Bool) async throws { try await run("set_message_spam", ["messageId": messageId, "spam": spam]) }
    func undoSpam(_ messageId: String) async throws -> Bool { try await call("undo_message_spam", ["messageId": messageId]) }
    func autoReviewSecurity() async throws -> Bool { try await call("ai_auto_analyze_phishing") }
    func setAutoReviewSecurity(_ on: Bool) async throws { try await run("set_ai_auto_analyze_phishing", ["on": on]) }

    // MARK: AI

    func aiConfig() async throws -> AiConfig { try await call("ai_config") }
    func saveAIConfig(_ req: SaveAiConfigRequest) async throws -> AiConfig { try await call("save_ai_config", ["req": req]) }
    func testAI(_ req: SaveAiConfigRequest) async throws -> AiTestResult { try await call("test_ai_connection", ["req": req]) }
    func writeReply(_ req: AiReplyRequest, requestId: String, partial: @escaping @Sendable (String) -> Void) async throws -> AiReplyResponse {
        try await stream("ai_generate_reply", ["req": req, "requestId": requestId], partial)
    }
    func polish(_ req: AiPolishRequest, requestId: String, partial: @escaping @Sendable (String) -> Void) async throws -> AiPolishResponse {
        try await stream("ai_polish_draft", ["req": req, "requestId": requestId], partial)
    }
    func ask(_ question: String, about text: String, messageId: String?, requestId: String, partial: @escaping @Sendable (String) -> Void) async throws -> String {
        try await stream("ai_ask_mail_selection", ["text": text, "question": question, "contextMessageId": messageId, "requestId": requestId], partial)
    }
    func cancelAI(_ requestId: String) async throws { try await run("ai_cancel", ["requestId": requestId]) }

    // MARK: Translation

    func translationConfig() async throws -> TranslationConfig { try await call("translation_config") }
    func saveTranslationConfig(_ req: SaveTranslationConfigRequest) async throws -> TranslationConfig { try await call("save_translation_config", ["req": req]) }
    func testTranslation(_ req: SaveTranslationConfigRequest) async throws -> TranslationTestResult { try await call("test_translation_config", ["req": req]) }
    func translate(_ req: TranslateSegmentsRequest) async throws -> TranslateSegmentsResponse { try await call("translate_segments", ["req": req]) }
    func clearTranslations() async throws -> Int { try await call("clear_translation_cache") }

    // MARK: Sorting model

    func decisionConfig() async throws -> DecisionConfig { try await call("decision_config") }
    func saveDecisionConfig(_ req: SaveDecisionConfigRequest) async throws -> DecisionConfig { try await call("save_decision_config", ["req": req]) }
    func testDecision(_ req: SaveDecisionConfigRequest) async throws -> AiTestResult { try await call("test_decision_connection", ["req": req]) }
    func decisionStatus() async throws -> DecisionStatus { try await call("decision_status") }
    func retryDecision() async throws { try await run("decision_retry") }
    /// Whether older mail is being sorted; `start` turns that on or off.
    func decisionBackfill(start: Bool? = nil) async throws -> Bool { try await call("decision_backfill", ["start": start]) }
    /// How likely the draft is missing an attachment it mentions.
    func checkDraft(subject: String, text: String) async throws -> Double? { try await call("decision_check_draft", ["subject": subject, "text": text]) }
    /// The address of a Model Studio workspace, from whatever the user pasted.
    func aliyunEndpoint(_ entered: String) async throws -> String? { try await call("aliyun_endpoint", ["entered": entered]) }

    // MARK: To-dos

    func todos(accountId: String? = nil, messageId: String? = nil) async throws -> [MailTodo] {
        try await call("list_mail_todos", ["accountId": accountId, "messageId": messageId])
    }
    func addTodo(_ title: String, accountId: String? = nil, dueOn: String? = nil) async throws -> String {
        try await call("add_mail_todo", ["title": title, "accountId": accountId, "dueOn": dueOn])
    }
    /// `nil` removes it.
    func setTodo(_ id: String, completed: Bool?) async throws { try await run("update_mail_todo", ["id": id, "completed": completed]) }
    func renameTodo(_ id: String, _ title: String) async throws { try await run("rename_mail_todo", ["id": id, "title": title]) }
    func extractTodos(accountId: String, messageId: String) async throws -> ExtractionSummary {
        try await call("extract_mail_todos", ["accountId": accountId, "messageId": messageId])
    }

    /// Looks for to-dos in the recent mail that was not looked at yet, read or not.
    func scanTodos(accountId: String? = nil) async throws -> ExtractionSummary { try await call("scan_recent_todos", ["accountId": accountId]) }

    // MARK: Account sync over WebDAV

    func webDavStatus() async throws -> WebDavStatus { try await call("webdav_status") }
    func previewWebDav(_ setup: WebDavSetup) async throws -> WebDavPreview { try await call("preview_webdav_sync", ["setup": setup]) }
    func confirmWebDav(token: String, choices: [String: WebDavChoice]) async throws {
        try await run("confirm_webdav_sync", ["token": token, "choices": choices])
    }
    func cancelWebDav(token: String) async throws { try await run("cancel_webdav_preview", ["token": token]) }
    func webDavCertificate(url: String) async throws -> WebDavCertificate { try await call("inspect_webdav_certificate", ["url": url]) }
    func syncWebDav() async throws -> WebDavPreview? { try await call("sync_webdav_accounts") }
    func disconnectWebDav() async throws { try await run("disconnect_webdav") }
    func webDavPasswords() async throws -> WebDavCredentialStatus { try await call("webdav_credentials_status") }
    func prepareWebDavPasswords(_ accountIds: [String], recoveryKey: String?) async throws -> WebDavCredentialBackup {
        try await call("prepare_webdav_credentials", ["accountIds": accountIds, "recoveryKey": recoveryKey])
    }
    func confirmWebDavPasswords(token: String) async throws { try await run("confirm_webdav_credentials", ["token": token]) }
    func retryWebDavPasswords(recoveryKey: String?) async throws -> Bool { try await call("retry_webdav_credentials", ["recoveryKey": recoveryKey]) }
    func previewWebDavRestore(recoveryKey: String) async throws -> WebDavCredentialRestore {
        try await call("preview_webdav_credential_restore", ["recoveryKey": recoveryKey])
    }
    func confirmWebDavRestore(token: String) async throws -> [WebDavCredentialRow] { try await call("confirm_webdav_credential_restore", ["token": token]) }
    func cancelWebDavRestore(token: String) async throws { try await run("cancel_webdav_credential_preview", ["token": token]) }
    func disableWebDavPasswords(recoveryKey: String?) async throws -> Bool { try await call("disable_webdav_credentials", ["recoveryKey": recoveryKey]) }

    // MARK: Sync through iCloud

    func iCloudStatus() async throws -> ICloudStatus { try await call("icloud_status") }
    /// Takes over what is in iCloud and adds what is here.
    func turnOnICloud() async throws -> ICloudStatus { try await call("turn_on_icloud") }
    /// Everything stays on this device. `erasing` deletes what is in iCloud, which stops all devices.
    func turnOffICloud(erasing: Bool) async throws -> ICloudStatus { try await call("turn_off_icloud", ["erase": erasing]) }
    /// Puts what is here in the place of what is in iCloud.
    func uploadToICloud() async throws -> ICloudStatus { try await call("upload_to_icloud") }
    func syncICloud() async throws -> ICloudStatus { try await call("sync_icloud") }

    #if DEBUG
    /// Delivers the next letter of the fictional mailbox, as if it had just arrived.
    func demoReceive() async throws { try await run("demo_receive") }
    /// How the fictional mailbox finds iCloud (`State` in Bridge/src/demo/icloud.rs).
    func demoICloud(_ state: String) async throws { try await run("demo_icloud", ["state": state]) }
    #endif
}
