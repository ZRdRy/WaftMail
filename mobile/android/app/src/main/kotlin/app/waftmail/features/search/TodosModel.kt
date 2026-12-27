package app.waftmail.features.search

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.MailTodo
import app.waftmail.core.Participant
import app.waftmail.core.ThreadQuery
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.pluralText
import app.waftmail.ui.text
import app.waftmail.ui.title
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The to-do list and what is being done to it. The screen changes first, the mail code follows. */
class TodosModel {
    /** In the mail code's order: by due date, then the newest. `null` until it was read. */
    var items by mutableStateOf<List<MailTodo>?>(null)
        private set

    /** Why there is nothing to show, when reading the list went wrong. */
    var failure by mutableStateOf<String?>(null)
        private set

    /** Who wrote the mail each came from, by conversation. */
    var senders by mutableStateOf(emptyMap<String, Participant>())
        private set
    var isScanning by mutableStateOf(false)
        private set

    /** The page shows those that are done. */
    var showsDone by mutableStateOf(false)

    /** A new one that is being typed. */
    val newTitle = TextFieldState()

    /** The one whose words are being changed. */
    var editing by mutableStateOf<String?>(null)
    val place = LazyListState()

    /** Just ticked: these stay a moment longer, so the tick is seen before the row leaves. */
    private val leaving = mutableStateMapOf<String, Job>()

    /** Removed ones; the note still offers to bring them back. */
    private var removed by mutableStateOf(emptySet<String>())

    val openCount get() = rows(done = false).size

    fun rows(done: Boolean): List<MailTodo> = items.orEmpty().filter { it.completed == done && it.id !in removed }

    fun isTicked(item: MailTodo) = item.completed != (item.id in leaving)

    /** Reads the list for the page; what it showed before stays when that fails. */
    suspend fun refresh() = try {
        load()
        failure = null
    } catch (error: CancellationException) {
        throw error
    } catch (error: Exception) {
        failure = error.message ?: error.toString()
    }

    private suspend fun load() {
        val list = app.core.todos()
        items = list
        val unknown = list.mapNotNullTo(HashSet()) { it.threadId } - senders.keys
        if (unknown.isEmpty()) return
        val own = ownAddresses()
        val threads = runCatching { app.core.threads(ThreadQuery.of(unknown)) }.getOrDefault(emptyList())
        senders += threads.mapNotNull { thread ->
            val sender = thread.participants.firstOrNull { it.email.lowercase() !in own } ?: thread.participants.firstOrNull()
            sender?.let { thread.id to it }
        }
    }

    // One to-do

    /** Ticks it off, or opens it again. A second tap while it is still there takes that back. */
    fun toggle(item: MailTodo) {
        Haptic.success()
        leaving.remove(item.id)?.let { return it.cancel() }
        leaving[item.id] = app.scope.launch {
            delay(360)
            leaving -= item.id
            val done = !item.completed
            set(listOf(item.id), done)
            app.toasts.show(if (done) text(R.string.completed) else text(R.string.moved_back_to_pending)) { set(listOf(item.id), !done) }
        }
    }

    private fun set(ids: List<String>, completed: Boolean) = change({ if (it.id in ids) it.copy(completed = completed) else it }) {
        for (id in ids) app.core.setTodo(id, completed)
    }

    fun rename(item: MailTodo, words: String) {
        val title = words.words().joinToString(" ")
        if (title.isEmpty() || title == item.title) return
        change({ if (it.id == item.id) it.copy(title = title) else it }) { app.core.renameTodo(item.id, title) }
    }

    /** On the screen at once, and back again when the mail code could not do it. */
    private fun change(row: (MailTodo) -> MailTodo, send: suspend () -> Unit) {
        val before = items
        items = before?.map(row)
        app.attempt {
            try {
                send()
            } catch (error: Exception) {
                items = before
                throw error
            }
        }
    }

    /** Returns the id of the new one. */
    suspend fun add(title: String): String {
        val id = app.core.addTodo(title)
        load()
        return id
    }

    // Removing

    /**
     * The mail code removes for good, so it is told only when the note, and with it the way back, is gone.
     * An open one counts as done until then: it leaves the other pages too.
     */
    fun remove(list: List<MailTodo>, note: String) {
        val ids = list.map { it.id }
        val open = list.filterNot { it.completed }.map { it.id }
        if (ids.isEmpty()) return
        Haptic.tap()
        removed += ids
        if (open.isNotEmpty()) app.attempt { for (id in open) app.core.setTodo(id, true) }
        app.toasts.show(note, R.drawable.ic_delete, onEnd = { forget(ids) }) {
            removed -= ids.toSet()
            if (open.isNotEmpty()) set(open, false)
        }
    }

    private fun forget(ids: List<String>) = app.attempt { for (id in ids) app.core.setTodo(id, null) }

    // Looking in the mail

    /** Has the AI look for to-dos in the inbox mail of the last hours or days. */
    fun scan() {
        if (isScanning) return
        isScanning = true
        Haptic.tap()
        val hours = app.settings.todoScanHours
        val note = if (hours > 48) pluralText(R.plurals.looking_at_mail_from_the_last, hours / 24, hours / 24) else pluralText(R.plurals.looking_at_mail_from_the_last_2, hours, hours)
        app.toasts.show(note, R.drawable.ic_auto_awesome, 6.0)
        app.attempt {
            try {
                val before = items.orEmpty().mapTo(HashSet()) { it.id }
                app.core.scanTodos()
                load()
                val added = items.orEmpty().filter { it.id !in before && !it.completed }.map { it.id }
                if (added.isEmpty()) return@attempt app.toasts.show(text(R.string.no_new_to_dos), R.drawable.ic_checklist)
                app.toasts.show(pluralText(R.plurals.to_dos_found, added.size, added.size), R.drawable.ic_checklist) {
                    removed += added
                    forget(added)
                }
            } finally {
                isScanning = false
            }
        }
    }
}
