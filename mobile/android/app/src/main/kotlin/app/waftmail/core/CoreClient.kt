package app.waftmail.core

import android.util.Base64
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.serializer

/**
 * The mail code's operations, one typed function each. Names in quotes are the Rust methods they
 * call (documented in native/crates/waftmail-core).
 */
class CoreClient {
    private suspend inline fun <reified R> call(method: String, vararg args: Pair<String, JsonElement>, noinline partial: ((String) -> Unit)? = null): R =
        CoreBridge.call(method, JsonObject(mapOf(*args)).toString(), serializer<R>(), partial)

    private suspend fun run(method: String, vararg args: Pair<String, JsonElement>) {
        call<JsonElement>(method, *args)
    }

    private inline fun <reified T> arg(value: T): JsonElement = CoreJson.encodeToJsonElement(value)

    // Accounts and folders

    suspend fun accounts(): List<Account> = call("list_accounts")
    /** Mailboxes left out of [ids] come after them, as they stood. */
    suspend fun reorderAccounts(ids: List<String>) = run("reorder_accounts", "accountIds" to arg(ids))
    suspend fun folders(accountId: String? = null): List<Folder> = call("list_folders", "accountId" to arg(accountId))
    suspend fun updateFolder(id: String, color: String?, pinned: Boolean? = null) =
        run("update_folder_meta", "folderId" to arg(id), "color" to arg(color), "isPinned" to arg(pinned))
    suspend fun setFolderHidden(id: String, hidden: Boolean) = run("set_folder_hidden", "folderId" to arg(id), "hidden" to arg(hidden))
    /** Makes it on the server and returns its id. */
    suspend fun createFolder(accountId: String, name: String): String = call("create_folder", "accountId" to arg(accountId), "name" to arg(name))
    suspend fun renameFolder(id: String, name: String) = run("rename_folder", "folderId" to arg(id), "name" to arg(name))
    suspend fun deleteFolder(id: String) = run("delete_folder", "folderId" to arg(id))
    suspend fun providerPresets(): List<ProviderPreset> = call("provider_presets")
    suspend fun discoverServers(email: String): AutoconfigResult = call("discover_autoconfig", "email" to arg(email))
    suspend fun addAccount(req: AddPasswordAccountRequest): Account = call("add_password_account", "req" to arg(req))
    /** Signs in on the web page of the provider; its address arrives as `CoreEvent.OpenUrl`. */
    suspend fun signIn(provider: ProviderKind, color: String? = null, accountId: String? = null): Account =
        call("start_oauth_account", "provider" to arg(provider), "color" to arg(color), "reauthorizeId" to arg(accountId))
    suspend fun updatePassword(accountId: String, password: String, loginName: String? = null): Account =
        call("update_account_password", "accountId" to arg(accountId), "password" to arg(password), "loginName" to arg(loginName))
    /** `null` makes the mailbox receive-only. */
    suspend fun updateOutgoing(accountId: String, server: OutgoingServer?): Account =
        call("update_account_outgoing", "accountId" to arg(accountId), "outgoing" to arg(server))
    suspend fun editProfile(accountId: String, original: MailboxProfile, updated: MailboxProfile) =
        run("edit_mailbox_profile", "accountId" to arg(accountId), "original" to arg(original), "updated" to arg(updated))
    /** What would be lost with the mailbox: drafts, mail waiting to be sent, and changes the server has not heard of yet. */
    suspend fun removalCounts(accountId: String): List<Int> = call("account_removal_counts", "accountId" to arg(accountId))
    suspend fun removeAccount(accountId: String) = run("remove_account", "accountId" to arg(accountId))
    suspend fun storageInfo(accountId: String): LocalStorageInfo = call("local_storage_info", "accountId" to arg(accountId))
    suspend fun clearStorage(accountId: String, olderBodies: Boolean): StorageCleanup =
        call("clear_local_storage", "accountId" to arg(accountId), "olderBodies" to arg(olderBodies))
    /** The website icon of a mailbox on its own domain, as PNG. */
    suspend fun domainIcon(domain: String): ByteArray? =
        call<String?>("domain_icon", "domain" to arg(domain))?.let { Base64.decode(it, Base64.DEFAULT) }

    // Reading

    suspend fun threads(query: ThreadQuery): List<ThreadSummary> = call("list_threads", "query" to arg(query))
    suspend fun thread(id: String, spam: Boolean = false): ThreadDetail? = call("get_thread_detail", "threadId" to arg(id), "spam" to arg(spam))
    /** The body, from the phone or, when it was cleared to save space, from the server again. */
    suspend fun body(messageId: String, version: Int): MessageBody? =
        call("load_message_body", "messageId" to arg(messageId), "bodyVersion" to arg(version))
    suspend fun inlineImages(messageId: String, version: Int, attachmentIds: List<String>): List<AttachmentInfo> =
        call("load_inline_images", "messageId" to arg(messageId), "bodyVersion" to arg(version), "attachmentIds" to arg(attachmentIds))
    suspend fun prepareHtml(html: String, showRemoteImages: Boolean, blockTrackers: Boolean): PreparedMail =
        call("prepare_mail_html", "html" to arg(html), "showRemoteImages" to arg(showRemoteImages), "blockTrackers" to arg(blockTrackers))
    /** Whether a picture at this address is known to only tell its sender that the mail was read. */
    suspend fun isTracker(url: String): Boolean = call("is_tracker", "url" to arg(url))
    /** Why to ask before opening a link of this message, or `null` to open it. */
    suspend fun linkWarning(messageId: String, url: String, display: String): String? =
        call("link_warning", "messageId" to arg(messageId), "url" to arg(url), "display" to arg(display))
    suspend fun linkPreview(url: String): LinkPreview = call("link_preview", "url" to arg(url))
    suspend fun rawSource(messageId: String): String = call("message_raw_source", "messageId" to arg(messageId))
    /**
     * Fetches an attachment if it is not on the phone. Returns why to ask before opening it; without a
     * reason, [CoreEvent.OpenFile] brings the file.
     */
    suspend fun openAttachment(id: String, isConfirmed: Boolean): String? = call("open_attachment", "attachmentId" to arg(id), "confirmed" to arg(isConfirmed))
    suspend fun unsubscribeWay(message: MessageDetail): UnsubscribeWay? = call("unsubscribe_way", "message" to arg(message))
    suspend fun unsubscribe(messageId: String): UnsubscribeOutcome = call("unsubscribe_message", "messageId" to arg(messageId))

    // Changing

    suspend fun change(threadIds: List<String>, change: ThreadChange, spamScope: Boolean = false) =
        run("mutate_threads", "threadIds" to arg(threadIds), "change" to arg(change), "spamScope" to arg(spamScope))
    suspend fun markFolderRead(accountId: String?, role: FolderRole, folderId: String?, hasAttachment: Boolean = false): FolderReadResult =
        call("mark_folder_read", "accountId" to arg(accountId), "folderRole" to arg(role), "folderId" to arg(folderId), "hasAttachment" to arg(hasAttachment))
    suspend fun restoreUnread(messageIds: List<String>) = run("restore_unread", "messageIds" to arg(messageIds))
    suspend fun setTriage(change: TriageChange): Int = call("set_thread_triage", "change" to arg(change))
    suspend fun triage(messageId: String): MessageTriage? = call("message_triage", "messageId" to arg(messageId))
    suspend fun triageCounts(accountId: String?): TriageCounts = call("triage_counts", "accountId" to arg(accountId))

    // Search

    /** The best matches first, as the desktop app shows them. */
    suspend fun search(req: SearchRequest): List<SearchResultItem> = call("search_messages", "req" to arg(req))
    /** The newest matches first, with every filter applied before the list is cut. */
    suspend fun find(req: FindRequest): List<SearchResultItem> = call("find_messages", "req" to arg(req))
    /** Files whose name contains every word, the newest first. */
    suspend fun findAttachments(query: String, accountId: String? = null, limit: Int = 30): List<FoundAttachment> =
        call("find_attachments", "query" to arg(query), "accountId" to arg(accountId), "limit" to arg(limit))

    // Sync

    /** How many messages arrived. */
    suspend fun sync(accountId: String? = null): Int = call("sync_account", "accountId" to arg(accountId))
    suspend fun syncStatuses(): List<SyncStatusPayload> = call("sync_statuses")
    /** Changes that reach the servers by themselves; those that wait for the user do not count. */
    suspend fun leavingChanges(): Int = call("count_leaving_changes")
    /** Looking for mail by itself stops, or begins again. Whoever ends the rest looks for mail first. */
    suspend fun setResting(rests: Boolean) = run("set_resting", "rests" to arg(rests))
    /** Brings back the conversations that were put off until now. The mail code does so itself unless it rests. */
    suspend fun releaseSnoozes(): Int = call("release_due_snoozes")
    suspend fun reviewItems(): List<SyncReviewItem> = call("review_sync_ops")
    suspend fun dismissReviewItem(id: String) = run("dismiss_review_op", "opId" to arg(id))
    suspend fun retryReviewItem(id: String) = run("retry_review_flag", "opId" to arg(id))
    suspend fun setInUse(inUse: Boolean) = run("set_window_in_use", "inUse" to arg(inUse))
    suspend fun unreadInboxCount(): Int = call("unread_inbox_count")
    suspend fun trimMemory() = run("trim_memory")

    // Writing and sending

    /**
     * Returns the id of the draft. `isTyping`: the message is still being written, and the mail server need not get
     * every pause of it.
     */
    suspend fun saveDraft(req: ComposeRequest, isTyping: Boolean = false): String =
        call("save_draft", "req" to arg(req), "typing" to arg(isTyping))
    /**
     * A draft with its attachments ready to edit. `confirmUncertain`: the reader knows an earlier attempt to send it
     * may have gone through.
     */
    suspend fun editDraft(messageId: String, confirmUncertain: Boolean = false): ComposeRequest? =
        call("edit_draft_with_attachments", "id" to arg(messageId), "confirmUncertain" to arg(confirmUncertain))
    suspend fun discardDrafts(threadIds: List<String>, messageId: String? = null): DiscardedDrafts =
        call("discard_drafts", "threadIds" to arg(threadIds), "messageId" to arg(messageId))
    /** Brings back what `discardDrafts` took away. */
    suspend fun restore(gone: DiscardedDrafts) {
        gone.requests.forEach { saveDraft(it) }
        if (gone.trashedMessages.isNotEmpty()) run("restore_messages", "ids" to arg(gone.trashedMessages))
        if (gone.trashedThreads.isNotEmpty()) change(gone.trashedThreads, ThreadChange.Restore)
    }
    suspend fun stageAttachment(path: String): StagedAttachment = call("stage_attachment", "path" to arg(path))
    suspend fun forwardAttachments(messageId: String): List<ComposeAttachment> = call("prepare_forward_attachments", "messageId" to arg(messageId))
    /** Puts the message in the outbox; it goes out after `delay` seconds unless it is taken back. */
    suspend fun queueSend(req: ComposeRequest, delay: Int): QueuedDelivery = call("queue_delivery", "req" to arg(req), "delaySeconds" to arg(delay))
    /** The message to go on writing, or `null` when it already went out. */
    suspend fun undoSend(deliveryId: String): ComposeRequest? = call("undo_scheduled_delivery", "deliveryId" to arg(deliveryId))
    /** Messages on their way out: queued or being sent right now. */
    suspend fun outboxCount(): Int = call("outbox_count")
    /** The same messages and those that came back, the latest first. */
    suspend fun deliveries(): List<Delivery> = call("deliveries")
    suspend fun contacts(query: String): List<ContactSuggestion> = call("suggest_contacts", "query" to arg(query))
    suspend fun exportContacts(): String = call("export_contacts_csv")
    suspend fun previewContactImport(csv: String): ContactImport = call("preview_contact_import", "content" to arg(csv))
    suspend fun importContacts(csv: String): ContactImport = call("import_contacts_csv", "content" to arg(csv))

    // Settings

    suspend fun settings(): AppSettings = call("settings")
    suspend fun saveSettings(settings: AppSettings): AppSettings = call("update_settings", "settings" to arg(settings))
    /** Small values the app keeps with the mail (templates, recent folders, tips shown). */
    suspend fun value(key: String): String? = call("ui_value", "key" to arg(key))
    suspend fun setValue(key: String, value: String) = run("set_ui_value", "key" to arg(key), "value" to arg(value))
    /** Messages kept on the phone and the bytes of their bodies. */
    suspend fun cacheStats(): List<Long> = call("cache_stats")
    suspend fun allowedImageSenders(): List<String> = call("allowed_image_senders")
    suspend fun allowImageSender(email: String) = run("allow_image_sender", "email" to arg(email))
    suspend fun revokeImageSender(email: String) = run("revoke_image_sender", "email" to arg(email))

    // Security

    suspend fun analyzeSecurity(messageId: String, refresh: Boolean = false, useAi: Boolean = false, language: String? = null): SecurityAnalysis =
        call("analyze_email_security", "messageId" to arg(messageId), "forceRefresh" to arg(refresh), "useAi" to arg(useAi), "language" to arg(language))
    suspend fun verifySender(messageId: String): SenderDomainAuth = call("verify_sender_domain", "messageId" to arg(messageId))
    suspend fun setSpam(messageId: String, spam: Boolean) = run("set_message_spam", "messageId" to arg(messageId), "spam" to arg(spam))
    suspend fun undoSpam(messageId: String): Boolean = call("undo_message_spam", "messageId" to arg(messageId))
    suspend fun autoReviewSecurity(): Boolean = call("ai_auto_analyze_phishing")
    suspend fun setAutoReviewSecurity(on: Boolean) = run("set_ai_auto_analyze_phishing", "on" to arg(on))

    // AI

    suspend fun aiConfig(): AiConfig = call("ai_config")
    suspend fun saveAiConfig(req: SaveAiConfigRequest): AiConfig = call("save_ai_config", "req" to arg(req))
    suspend fun testAi(req: SaveAiConfigRequest): AiTestResult = call("test_ai_connection", "req" to arg(req))
    suspend fun writeReply(req: AiReplyRequest, requestId: String, partial: (String) -> Unit): AiReplyResponse =
        call("ai_generate_reply", "req" to arg(req), "requestId" to arg(requestId), partial = partial)
    suspend fun polish(req: AiPolishRequest, requestId: String, partial: (String) -> Unit): AiPolishResponse =
        call("ai_polish_draft", "req" to arg(req), "requestId" to arg(requestId), partial = partial)
    suspend fun ask(question: String, text: String, messageId: String?, requestId: String, partial: (String) -> Unit): String =
        call("ai_ask_mail_selection", "text" to arg(text), "question" to arg(question), "contextMessageId" to arg(messageId), "requestId" to arg(requestId), partial = partial)
    suspend fun cancelAi(requestId: String) = run("ai_cancel", "requestId" to arg(requestId))

    // Translation

    suspend fun translationConfig(): TranslationConfig = call("translation_config")
    suspend fun saveTranslationConfig(req: SaveTranslationConfigRequest): TranslationConfig = call("save_translation_config", "req" to arg(req))
    suspend fun testTranslation(req: SaveTranslationConfigRequest): TranslationTestResult = call("test_translation_config", "req" to arg(req))
    suspend fun translate(req: TranslateSegmentsRequest): TranslateSegmentsResponse = call("translate_segments", "req" to arg(req))
    suspend fun clearTranslations(): Int = call("clear_translation_cache")

    // Sorting model

    suspend fun decisionConfig(): DecisionConfig = call("decision_config")
    suspend fun saveDecisionConfig(req: SaveDecisionConfigRequest): DecisionConfig = call("save_decision_config", "req" to arg(req))
    suspend fun testDecision(req: SaveDecisionConfigRequest): AiTestResult = call("test_decision_connection", "req" to arg(req))
    suspend fun decisionStatus(): DecisionStatus = call("decision_status")
    suspend fun retryDecision() = run("decision_retry")
    /** Whether older mail is being sorted; `start` turns that on or off. */
    suspend fun decisionBackfill(start: Boolean? = null): Boolean = call("decision_backfill", "start" to arg(start))
    /** How likely the draft is missing an attachment it mentions. */
    suspend fun checkDraft(subject: String, text: String): Double? = call("decision_check_draft", "subject" to arg(subject), "text" to arg(text))

    // To-dos

    suspend fun todos(accountId: String? = null, messageId: String? = null): List<MailTodo> =
        call("list_mail_todos", "accountId" to arg(accountId), "messageId" to arg(messageId))
    suspend fun addTodo(title: String, accountId: String? = null, dueOn: String? = null): String =
        call("add_mail_todo", "title" to arg(title), "accountId" to arg(accountId), "dueOn" to arg(dueOn))
    /** `null` removes it. */
    suspend fun setTodo(id: String, completed: Boolean?) = run("update_mail_todo", "id" to arg(id), "completed" to arg(completed))
    suspend fun renameTodo(id: String, title: String) = run("rename_mail_todo", "id" to arg(id), "title" to arg(title))
    suspend fun extractTodos(accountId: String, messageId: String): ExtractionSummary =
        call("extract_mail_todos", "accountId" to arg(accountId), "messageId" to arg(messageId))
    /** Looks for to-dos in the recent mail that was not looked at yet, read or not. */
    suspend fun scanTodos(accountId: String? = null): ExtractionSummary = call("scan_recent_todos", "accountId" to arg(accountId))

    // Account sync over WebDAV

    suspend fun webDavStatus(): WebDavStatus = call("webdav_status")
    suspend fun previewWebDav(setup: WebDavSetup): WebDavPreview = call("preview_webdav_sync", "setup" to arg(setup))
    suspend fun confirmWebDav(token: String, choices: Map<String, WebDavChoice>) =
        run("confirm_webdav_sync", "token" to arg(token), "choices" to arg(choices))
    suspend fun cancelWebDav(token: String) = run("cancel_webdav_preview", "token" to arg(token))
    suspend fun webDavCertificate(url: String): WebDavCertificate = call("inspect_webdav_certificate", "url" to arg(url))
    suspend fun syncWebDav(): WebDavPreview? = call("sync_webdav_accounts")
    suspend fun disconnectWebDav() = run("disconnect_webdav")
    suspend fun webDavPasswords(): WebDavCredentialStatus = call("webdav_credentials_status")
    suspend fun prepareWebDavPasswords(accountIds: List<String>, recoveryKey: String?): WebDavCredentialBackup =
        call("prepare_webdav_credentials", "accountIds" to arg(accountIds), "recoveryKey" to arg(recoveryKey))
    suspend fun confirmWebDavPasswords(token: String) = run("confirm_webdav_credentials", "token" to arg(token))
    suspend fun retryWebDavPasswords(recoveryKey: String?): Boolean = call("retry_webdav_credentials", "recoveryKey" to arg(recoveryKey))
    suspend fun previewWebDavRestore(recoveryKey: String): WebDavCredentialRestore =
        call("preview_webdav_credential_restore", "recoveryKey" to arg(recoveryKey))
    suspend fun confirmWebDavRestore(token: String): List<WebDavCredentialRow> = call("confirm_webdav_credential_restore", "token" to arg(token))
    suspend fun cancelWebDavRestore(token: String) = run("cancel_webdav_credential_preview", "token" to arg(token))
    suspend fun disableWebDavPasswords(recoveryKey: String?): Boolean = call("disable_webdav_credentials", "recoveryKey" to arg(recoveryKey))

    /** Not in release builds: delivers the next letter of the fictional mailbox, as if it had just arrived. */
    suspend fun demoReceive() = run("demo_receive")

    /** Not in release builds: a picture of the fictional mailbox, as a data URL. */
    suspend fun demoPicture(url: String): String? = call("demo_picture", "url" to arg(url))
}
