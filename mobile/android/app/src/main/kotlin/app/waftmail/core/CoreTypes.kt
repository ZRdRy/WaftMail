package app.waftmail.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.jsonPrimitive

// Types this app adds to the mail code's own (Models.kt).

/** The mailbox views the mail code knows. Labels and the user's own folders are [Label]. */
@Serializable
enum class FolderRole(val id: String) {
    @SerialName("inbox") Inbox("inbox"),
    @SerialName("starred") Starred("starred"),
    @SerialName("snoozed") Snoozed("snoozed"),
    @SerialName("sent") Sent("sent"),
    @SerialName("drafts") Drafts("drafts"),
    @SerialName("archive") Archive("archive"),
    @SerialName("spam") Spam("spam"),
    @SerialName("trash") Trash("trash"),
    @SerialName("label") Label("label"),
}

/** What a list asks for (`list_threads`). */
@Serializable
data class ThreadQuery(
    val accountId: String? = null,
    val folderRole: FolderRole,
    val folderId: String? = null,
    val onlyUnread: Boolean = false,
    val hasAttachment: Boolean = false,
    val limit: Int = 100,
    val before: Cursor? = null,
    /** `reply`, or one of the category ids. */
    val triage: String? = null,
    val threadIds: List<String>? = null,
) {
    @Serializable
    data class Cursor(val lastDate: Long, val id: String)

    fun after(last: ThreadSummary) = copy(before = Cursor(last.lastDate, last.id))

    companion object {
        /** These conversations, wherever they are: a label that is not named takes in all. */
        fun of(ids: Collection<String>) = ThreadQuery(folderRole = FolderRole.Label, limit = ids.size, threadIds = ids.toList())
    }
}

/**
 * A change to whole conversations (`mutate_threads`). [Unarchive], [Restore] and [NotSpam] bring each message back to
 * the folder it was in, which is not always the inbox.
 */
@Serializable
data class ThreadChange(val action: String, val until: Long? = null, val folderId: String? = null) {
    companion object {
        val Archive = ThreadChange("archive")
        val Unarchive = ThreadChange("unarchive")
        val MoveToInbox = ThreadChange("moveToInbox")
        val Trash = ThreadChange("trash")
        val Restore = ThreadChange("restore")
        val Spam = ThreadChange("spam")
        val NotSpam = ThreadChange("notSpam")
        val Read = ThreadChange("read")
        val Unread = ThreadChange("unread")
        val Star = ThreadChange("star")
        val Unstar = ThreadChange("unstar")
        val Unsnooze = ThreadChange("unsnooze")

        fun snooze(until: Long) = ThreadChange("snooze", until = until)
        fun move(folderId: String) = ThreadChange("move", folderId = folderId)
    }
}

/** A mail body made safe for a web view (`prepare_mail_html`). */
@Serializable
data class PreparedMail(
    val html: String,
    /** The colours of its own `<body>`, which is not part of the HTML. */
    val pageStyle: String = "",
    /** It is a page of the kind that is laid out by the standard. */
    val isStandard: Boolean = false,
    /** Remote images it wants to load; while they are blocked, none of them can. */
    val remoteImages: Int,
    val trackers: Int,
    /** Quoted history is in elements of the class `waftmail-quote-block`. */
    val hasQuotes: Boolean = false,
    /** The mail has a look of its own for the dark appearance. */
    val declaresDarkScheme: Boolean = false,
)

/** How a mailing list lets the reader go. */
@Serializable
enum class UnsubscribeWay {
    @SerialName("oneClick") OneClick,
    @SerialName("page") Page,
    @SerialName("mail") Mail,
}

/** What is left to do after asking to unsubscribe. */
@Serializable
data class UnsubscribeOutcome(
    val kind: Kind,
    /** The sender's page, for [Kind.OpenPage]. */
    val url: String = "",
    val oneClickFailed: Boolean = false,
    /** The message to the list's address, for [Kind.ComposeMail]. */
    val to: List<String> = emptyList(),
    val subject: String = "",
    val body: String = "",
) {
    @Serializable
    enum class Kind {
        @SerialName("unsubscribed") Unsubscribed,
        @SerialName("openPage") OpenPage,
        @SerialName("composeMail") ComposeMail,
    }
}

/** What discarding drafts did, with what is needed to take it back. */
@Serializable
data class DiscardedDrafts(
    /** Drafts written in Waft; saving one again brings it back. */
    val requests: List<ComposeRequest>,
    val trashedMessages: List<String>,
    val trashedThreads: List<String>,
)

/** What went wrong with an AI request. */
@Serializable
data class AiFailure(
    val kind: Kind,
    val message: String,
    /** The service's own words. */
    val detail: String,
) {
    @Serializable
    enum class Kind {
        @SerialName("setup") Setup,
        @SerialName("key") Key,
        @SerialName("quota") Quota,
        @SerialName("model") Model,
        @SerialName("region") Region,
        @SerialName("refused") Refused,
        @SerialName("timeout") Timeout,
        @SerialName("network") Network,
        @SerialName("server") Server,
        @SerialName("rejected") Rejected,
        @SerialName("output") Output,
        @SerialName("cancelled") Cancelled,
        @SerialName("app") App,
        @SerialName("rate_limited") RateLimited,
        @SerialName("too_long") TooLong,
    }
}

/** Something the mail code reports on its own. */
sealed interface CoreEvent {
    data class SyncStatus(val status: SyncStatusPayload) : CoreEvent

    /** `null`: anything may have changed. */
    data class DataChanged(val change: DataChange?) : CoreEvent
    data class Delivery(val response: SendResponse) : CoreEvent
    data class MailArrived(val mail: NewMail) : CoreEvent
    data object TodosChanged : CoreEvent
    data object DecisionStatusChanged : CoreEvent

    /** A login code or link that just arrived. */
    data class SignIn(val notch: SignInNotch) : CoreEvent
    data class OpenUrl(val url: String) : CoreEvent
    data class OpenFile(val path: String) : CoreEvent
    data object AiConfigChanged : CoreEvent
    data object AccountSyncChanged : CoreEvent

    companion object {
        /** `null` for an event this app has no use for. */
        fun read(json: String): CoreEvent? = runCatching {
            val event = CoreJson.decodeFromString<JsonObject>(json)
            val payload = event["payload"]
            when (event.getValue("name").jsonPrimitive.content) {
                "sync-status" -> SyncStatus(read(payload))
                "data-changed" -> DataChanged(runCatching { read<DataChange>(payload) }.getOrNull())
                "delivery" -> Delivery(read(payload))
                "new-mail" -> MailArrived(read(payload))
                "sign-in-notch" -> SignIn(read(payload))
                "open-url" -> OpenUrl(read<Map<String, String>>(payload).getValue("url"))
                "open-file" -> OpenFile(read<Map<String, String>>(payload).getValue("path"))
                "todos-changed" -> TodosChanged
                "decision-status", "decision-backfill" -> DecisionStatusChanged
                "ai-config-changed" -> AiConfigChanged
                "account-sync-changed", "mail-credential-sync-changed" -> AccountSyncChanged
                else -> null
            }
        }.getOrNull()

        private inline fun <reified T> read(payload: JsonElement?): T = CoreJson.decodeFromJsonElement(requireNotNull(payload))
    }
}
