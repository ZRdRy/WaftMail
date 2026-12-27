package app.waftmail.features.system

import app.waftmail.core.CoreClient
import app.waftmail.core.CoreJson
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary
import kotlinx.serialization.Serializable

/**
 * Tells which mail came since the user last saw the inbox, also when the app was not running in between.
 * What the inbox held then is kept with the mail.
 */
class Arrivals(private val core: CoreClient) {
    @Serializable
    data class Known(
        /** The conversations by id, with the date of their latest message. */
        val threads: Map<String, Long>,
        /** Older ones are not in the list. */
        val since: Long,
        /** The mailboxes whose mail had arrived. What the first sync of a new one brings is not news. */
        val accounts: Set<String>,
    ) {
        fun isNews(thread: ThreadSummary): Boolean {
            if (thread.accountId !in accounts) return false
            val date = threads[thread.id] ?: return thread.lastDate > since
            return date != thread.lastDate
        }

        companion object {
            /** Mail that was sent long ago and shows up only now is not news either. */
            fun of(inbox: List<ThreadSummary>, accounts: Set<String>, now: Long) = Known(
                inbox.associate { it.id to it.lastDate }, maxOf(now - WEEK, if (inbox.size < LIMIT) 0 else inbox.last().lastDate), accounts,
            )
        }
    }

    /** Everything in the inbox has been seen. */
    suspend fun remember() {
        inbox()?.let { save(it) }
    }

    /**
     * The unread mail that came since, the newest first. It counts as known from now on. [certain] is new
     * in any case: it may have been stored just before the user looked away.
     */
    suspend fun take(certain: String?): List<ThreadSummary> {
        val inbox = inbox() ?: return emptyList()
        val known = runCatching { core.value(KEY)?.let { CoreJson.decodeFromString<Known>(it) } }.getOrNull()
        save(inbox)
        return inbox.filter { it.isUnread && (it.id == certain || known?.isNews(it) == true) }
    }

    private suspend fun inbox() = runCatching { core.threads(ThreadQuery(folderRole = FolderRole.Inbox, limit = LIMIT)) }.getOrNull()

    private suspend fun save(inbox: List<ThreadSummary>) {
        runCatching {
            val accounts = core.accounts().filter { it.lastSyncedAt != null }.mapTo(HashSet()) { it.id }
            core.setValue(KEY, CoreJson.encodeToString(Known.of(inbox, accounts, System.currentTimeMillis())))
        }
    }

    private companion object {
        const val KEY = "arrivals.known"
        const val LIMIT = 300
        const val WEEK = 7 * 86_400_000L
    }
}
