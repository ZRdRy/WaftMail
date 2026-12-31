package app.waftmail.features.search

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary

/**
 * The mail to go through, read in as it is needed: what is unread in the [inbox], the newest first. What was
 * read before only follows when the reader asks for it. [load] gets a page of mail.
 */
@Stable
class FlowMail(private val inbox: ThreadQuery, private val load: suspend (ThreadQuery) -> List<ThreadSummary>) {
    /** What to load next; `null` once everything it is about is known. */
    private var next by mutableStateOf<ThreadQuery?>(inbox.copy(onlyUnread = true))
    val isKnown get() = next == null

    /** Read mail is gone through as well. */
    var includesRead by mutableStateOf(false)
        private set

    /** Read mail is left in the inbox when the unread is done. */
    var hasRead by mutableStateOf(false)
        private set

    /** The next page of it. */
    suspend fun more(): List<ThreadSummary> {
        val query = next ?: return emptyList()
        val page = load(query)
        next = when {
            page.size == query.limit -> query.after(page.last())
            query.onlyUnread && includesRead -> inbox
            else -> null
        }
        return page
    }

    /** The newest of it, as some may have come since it was all known. */
    suspend fun latest(): List<ThreadSummary> = if (isKnown) load(inbox.copy(onlyUnread = !includesRead, limit = 20)) else emptyList()

    /** Looks whether the inbox has more than what is on the pile already. */
    suspend fun lookForRead(onPile: Set<String>) {
        if (!isKnown || includesRead) return
        val finds = load(inbox.copy(limit = onPile.size + 1)).any { it.id !in onPile }
        // The reader may have asked for it meanwhile.
        hasRead = finds && !includesRead
    }

    /** Goes on with what was read before. Mail that has come unread in the meantime stays in front of it. */
    fun goOn() {
        includesRead = true
        hasRead = false
        next = inbox.copy(onlyUnread = true)
    }
}
