package app.waftmail.features.mailbox

import androidx.compose.runtime.Immutable
import app.waftmail.core.Participant
import app.waftmail.core.ThreadDetail
import app.waftmail.core.ThreadSummary
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope

/**
 * What a row shows from inside its conversation: the names of the files, and where a draft was going
 * and what became of it.
 */
@Immutable
data class RowDetail(
    val files: List<String> = emptyList(), val photos: Int = 0, val recipients: List<Participant> = emptyList(), val delivery: Delivery? = null,
    /** The draft to go on writing. */
    val draftId: String? = null,
) {
    enum class Delivery { Waiting, Failed, Uncertain }

    /** Mail that is on its way out, or may be out already, cannot be thrown away. */
    val canDiscard get() = delivery != Delivery.Waiting && delivery != Delivery.Uncertain

    companion object {
        fun of(conversation: ThreadDetail): RowDetail {
            val attached = conversation.messages.flatMap { it.attachments }.filter { !it.isInline }
            val pictures = attached.count { it.mimeType.startsWith("image/") }
            // One picture is a file with a name; several are "6 photos".
            val photos = if (pictures > 1) pictures else 0
            val files = attached.filter { photos == 0 || !it.mimeType.startsWith("image/") }.map { it.filename }
            val draft = conversation.messages.lastOrNull { it.isDraft } ?: return RowDetail(files, photos)
            val delivery = when (draft.localState) {
                "queued" -> Delivery.Waiting
                "failed" -> Delivery.Failed
                "uncertain" -> Delivery.Uncertain
                else -> null
            }
            return RowDetail(files, photos, draft.to + draft.cc + draft.bcc, delivery, draft.id)
        }
    }
}

/** Reads the details of rows and keeps them while their conversations stay the same. */
class RowDetails(private val conversation: suspend (String) -> ThreadDetail?) {
    private class Entry(val lastDate: Long, val messageCount: Int, val detail: RowDetail)

    private val entries = HashMap<String, Entry>()

    /** Drafts that may have changed since they were read. */
    private val outdated = HashSet<String>()

    /** Only files and drafts have details. What was read of a draft is over when the letter has gone out. */
    private val ThreadSummary.hasDetails get() = hasAttachments || isDraft

    operator fun get(thread: ThreadSummary): RowDetail? = if (thread.hasDetails) entries[thread.id]?.detail else null

    fun isMissing(thread: ThreadSummary): Boolean {
        if (!thread.hasDetails) return false
        val entry = entries[thread.id]
        return entry == null || thread.id in outdated || entry.lastDate != thread.lastDate || entry.messageCount != thread.messageCount
    }

    /** The state of a draft changes without a new message; `null` means any may have. */
    fun invalidate(changed: Set<String>?) {
        for ((id, entry) in entries) if (entry.detail.draftId != null && (changed == null || id in changed)) outdated += id
    }

    suspend fun read(threads: List<ThreadSummary>) {
        val missing = threads.filter(::isMissing)
        if (missing.isEmpty()) return
        coroutineScope {
            missing.map { thread -> async { thread to runCatching { conversation(thread.id) }.getOrNull()?.let(RowDetail::of) } }.awaitAll()
        }.forEach { (thread, detail) ->
            if (detail == null) return@forEach
            entries[thread.id] = Entry(thread.lastDate, thread.messageCount, detail)
            outdated -= thread.id
        }
    }
}
