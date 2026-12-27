package app.waftmail.features.reader

import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.core.MailTodo
import app.waftmail.core.MessageDetail
import app.waftmail.core.SecurityAnalysis
import app.waftmail.core.ThreadChange
import app.waftmail.core.ThreadDetail
import app.waftmail.core.ThreadSummary
import app.waftmail.mail.MailBody
import app.waftmail.mail.MailTranslation
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.app
import app.waftmail.ui.title
import kotlinx.coroutines.CancellationException

/** The conversation on screen: its messages, which of them are unfolded, and their bodies. */
@Stable
class Conversation(val ref: ThreadRef) {
    sealed interface Phase {
        data object Loading : Phase
        data object Ready : Phase

        /** It is no longer on the phone, deleted here or elsewhere. */
        data object Gone : Phase
        data class Failed(val reason: String) : Phase
    }

    val id get() = ref.id
    var phase by mutableStateOf<Phase>(Phase.Loading)
        private set
    var summary by mutableStateOf<ThreadSummary?>(null)
        private set

    /** The oldest first. */
    var messages by mutableStateOf(emptyList<MessageDetail>())
        private set
    var unfolded by mutableStateOf(emptySet<String>())
        private set

    /** The middle of a long conversation stays away until it is asked for. */
    private var showsAll by mutableStateOf(false)

    /** What is to be done about it, found in its messages. */
    val todos = mutableStateListOf<MailTodo>()

    /** What was ticked here, until the mail code says the same. */
    private val ticks = HashMap<String, Boolean>()

    /** The verdicts of messages that came without one. */
    private val verdicts = mutableStateMapOf<String, SecurityAnalysis>()
    private val bodies = HashMap<String, MailBody>()
    private val translations = HashMap<String, MailTranslation>()
    private var isRead = false

    /** The message the bars at the top and the bottom act on: the latest that is not a draft. */
    val latest: MessageDetail? get() = messages.lastOrNull { !it.isDraft } ?: messages.lastOrNull()

    /** The subject, translated while the message it came with is. */
    val title: String get() = latest?.let { translation(it).subject } ?: summary?.title.orEmpty()

    /** Nobody has written back: there is nothing to answer yet, only something to write anew. */
    val isOnlySent: Boolean get() = messages.all { it.isSent || it.isDraft }

    // Loading

    suspend fun load() {
        if (phase is Phase.Failed) phase = Phase.Loading
        try {
            if (!read()) phase = Phase.Gone
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            if (phase != Phase.Ready) phase = Phase.Failed(error.message ?: error.toString())
        }
    }

    /**
     * Reads it again after something changed. `false`: there is nothing left of it; what is on screen
     * stays until the page leaves or calls [close].
     */
    suspend fun refresh(): Boolean = try {
        read()
    } catch (error: CancellationException) {
        throw error
    } catch (_: Exception) {
        true
    }

    fun close() {
        phase = Phase.Gone
    }

    private suspend fun read(): Boolean {
        val detail = app.core.thread(ref.id, ref.spam)?.takeIf { it.messages.isNotEmpty() } ?: return false
        // Before the page is first drawn, so that nothing moves down for them.
        if (phase != Phase.Ready) loadTodos()
        take(detail)
        return true
    }

    /** Shows what the mailbox has of it now, and leaves folded and unfolded what the reader did. */
    private fun take(detail: ThreadDetail) {
        val sorted = detail.messages.sortedBy { it.date }
        val known = messages.mapTo(HashSet()) { it.id }
        val latest = sorted.lastOrNull { !it.isDraft } ?: sorted.last()
        if (known.isEmpty()) {
            val opened = sorted.firstOrNull { it.id == ref.messageId } ?: latest
            unfolded = setOf(opened.id)
            if (middle(sorted).any { it.id == opened.id }) showsAll = true
        } else if (latest.id !in known || sorted.none { it.id in unfolded }) {
            unfolded = unfolded + latest.id
        }
        messages = sorted
        summary = detail.summary
        phase = Phase.Ready
    }

    /** The message it was opened at, when that stands too far down to be seen at once. */
    val distantStart: String? get() = ref.messageId?.takeIf { showsAll && messages.indexOfFirst { message -> message.id == it } > 2 }

    /**
     * Mail that was opened is read. Without a note, and only once: marked as unread again, it stays that
     * way.
     */
    fun markRead() {
        val thread = summary ?: return
        if (!thread.isUnread || isRead || !app.settings.markReadOnOpen) return
        isRead = true
        app.attempt {
            app.core.change(listOf(thread.id), ThreadChange.Read, spamScope = thread.isSpam)
            app.mailChanged(setOf(thread.id))
        }
    }

    // What is to be done

    suspend fun loadTodos() {
        val all = runCatching { app.core.todos() }.getOrNull() ?: return
        val found = all.filter { it.threadId == id }
        ticks.entries.removeAll { (id, isDone) -> found.none { it.id == id && it.completed != isDone } }
        val now = found.map { it.copy(completed = ticks[it.id] ?: it.completed) }
        // The mail code has what is done at the end. Here nothing changes places under a finger.
        val known = todos.mapNotNull { old -> now.firstOrNull { it.id == old.id } }
        val wanted = known + now.filter { new -> todos.none { it.id == new.id } }
        if (wanted != todos.toList()) {
            todos.clear()
            todos += wanted
        }
    }

    /** Ticks one off, or takes the tick back. */
    fun tick(todo: MailTodo, isDone: Boolean) {
        mark(todo.id, isDone)
        app.attempt {
            try {
                app.core.setTodo(todo.id, completed = isDone)
            } catch (error: Exception) {
                mark(todo.id, !isDone)
                ticks -= todo.id
                throw error
            }
        }
    }

    private fun mark(id: String, isDone: Boolean) {
        val at = todos.indexOfFirst { it.id == id }
        if (at < 0) return
        ticks[id] = isDone
        todos[at] = todos[at].copy(completed = isDone)
    }

    // Folding

    fun toggle(message: MessageDetail) {
        unfolded = if (message.id in unfolded) unfolded - message.id else unfolded + message.id
    }

    /** The first message and the last ones say most of what a long conversation is about. */
    val hidden: Set<String> get() = if (showsAll) emptySet() else middle(messages).mapTo(HashSet()) { it.id }

    fun showAll() {
        showsAll = true
    }

    /** Unfolds the messages in view that have these words in them; of many, the latest. */
    suspend fun unfoldWith(words: String) {
        val away = hidden
        for (message in messages.filter { it.id !in unfolded && !it.isDraft && it.id !in away }.takeLast(12)) {
            val mail = body(message)
            mail.load()
            if (places(words, mail.content.text).isNotEmpty()) unfolded = unfolded + message.id
        }
    }

    // What belongs to a message

    /** Kept while the conversation is open, so that folding and unfolding a message loses nothing. */
    fun body(message: MessageDetail): MailBody {
        bodies[message.id]?.takeIf { it.message.bodyVersion == message.bodyVersion }?.let { return it }
        translations -= message.id
        return MailBody(message).also { bodies[message.id] = it }
    }

    fun translation(message: MessageDetail): MailTranslation {
        val body = body(message)
        return translations.getOrPut(message.id) { MailTranslation(body) }
    }

    /** Of the messages in view, the oldest first. */
    val openBodies: List<MailBody>
        get() {
            val away = hidden
            return messages.filter { it.id in unfolded && it.id !in away }.map(::body)
        }

    // What the mail code thinks of it

    fun verdict(message: MessageDetail): SecurityAnalysis? = message.securityAnalysis ?: verdicts[message.id]

    /** Asks for a verdict on a message that has none yet. */
    suspend fun judge(message: MessageDetail) {
        if (verdict(message) != null || message.isSent || message.isDraft) return
        runCatching { app.core.analyzeSecurity(message.id) }.onSuccess { verdicts[message.id] = it }
    }

    /** The message to warn about at the top: the worst one, of equals the latest. */
    val risky: MessageDetail?
        get() {
            val received = messages.asReversed().filter { !it.isSent && !it.isDraft }
            return received.firstOrNull { verdict(it)?.riskLevel == "danger" } ?: received.firstOrNull { verdict(it)?.riskLevel == "caution" }
        }

    companion object {
        fun middle(messages: List<MessageDetail>): List<MessageDetail> = if (messages.size > 7) messages.subList(1, messages.size - 3) else emptyList()
    }
}
