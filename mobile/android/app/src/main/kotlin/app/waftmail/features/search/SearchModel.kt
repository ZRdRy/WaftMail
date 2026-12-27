package app.waftmail.features.search

import android.view.inputmethod.InputMethodManager
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import app.waftmail.R
import app.waftmail.core.ContactSuggestion
import app.waftmail.core.FindRequest
import app.waftmail.core.FolderRole
import app.waftmail.core.FoundAttachment
import app.waftmail.core.Participant
import app.waftmail.core.SearchResultItem
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.Route
import app.waftmail.stores.app
import app.waftmail.ui.DateText
import app.waftmail.ui.text
import app.waftmail.ui.title
import java.time.LocalDate
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.withContext

/** What narrows a search beside its words. */
enum class SearchFilter(@param:StringRes val title: Int, @param:DrawableRes val icon: Int) {
    Unread(R.string.word_unread, R.drawable.ic_mail),
    Files(R.string.attachments, R.drawable.ic_attach_file),
    Starred(R.string.word_starred, R.drawable.ic_star),
    Week(R.string.last_7_days, R.drawable.ic_calendar_today),
}

/** What is looked for. [scope]: the mailbox to look in; `null` looks in all. */
data class SearchQuestion(val text: String = "", val filters: List<SearchFilter> = emptyList(), val scope: String? = null) {
    val words get() = text.words()
    val isEmpty get() = text.isEmpty() && filters.isEmpty()

    /** Mail from before this is left out: today and the six days before it stay. */
    val since: Long? get() = if (SearchFilter.Week in filters) DateText.moment(LocalDate.now().minusDays(6).atStartOfDay()) else null
}

/** A conversation found, at its newest message that matches. */
data class MailHit(
    val threadId: String, val messageId: String, val isSpam: Boolean, val sender: Participant, val subject: String, val snippet: MarkedString, val date: Long,
    /** Where it is, unless that is the inbox. */
    val place: String? = null,
    /** It is a draft and nothing else: it opens to be written on. */
    val isDraft: Boolean = false,
) {
    /** The part of a conversation in the spam folder is read by itself. */
    val id get() = if (isSpam) "$threadId/spam" else threadId
}

class SearchAnswer(
    val question: SearchQuestion, val commands: List<SearchCommand>, val people: List<ContactSuggestion>, val files: List<FoundAttachment>, val mail: List<MailHit>,
    /** There is more mail than was asked for. */
    val isCut: Boolean,
)

/**
 * The state of the search page. It outlives a visit to a result, so going back finds the words, the
 * results and the place in them unchanged.
 */
class SearchModel(words: String) {
    val field = TextFieldState(words)
    var filters by mutableStateOf(emptyList<SearchFilter>())

    /** It begins in the mailbox of the page the search was opened from. */
    var scope by mutableStateOf((app.router.lists.dropLast(1).lastOrNull() as? Route.Mails)?.list?.folderId?.let(app::folder)?.accountId ?: app.scoped)
    val place = LazyListState()

    /** What was typed, as far as it can be looked for. */
    private var text by mutableStateOf(words)
    val question by derivedStateOf { SearchQuestion(text.trim(), filters, scope) }

    /** To the latest question that was answered; it stays on screen while the next is looked up. */
    var answer by mutableStateOf<SearchAnswer?>(null)
        private set
    var failure by mutableStateOf<String?>(null)
        private set

    /** The people written with most. */
    var frequent by mutableStateOf(emptyList<ContactSuggestion>())
        private set

    /** Follows what is typed. Letters still being turned into Chinese or Japanese are not the word yet. */
    suspend fun listen() = snapshotFlow { field.text.toString().takeUnless { field.composition != null && isConverting } }.filterNotNull().collect { text = it }

    fun type(words: String) = field.setTextAndPlaceCursorAtEnd(words)

    fun clear() {
        field.clearText()
        filters = emptyList()
    }

    /** Answers the current question; to be cancelled when that changes. */
    suspend fun look() {
        val question = question
        val before = answer
        if (question.isEmpty) {
            answer = null
            failure = null
            return
        }
        // Not for every letter of someone who types fast.
        if (before != null && before.question.text != question.text) delay(120)
        val isSame = before?.question == question
        try {
            val found = withContext(Dispatchers.Default) { Finder(question).answer(if (isSame) before.mail else emptyList()) }
            if (!isSame) place.requestScrollToItem(0)
            answer = found
            failure = null
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            // What the same question found before is still right.
            if (isSame) return
            answer = null
            failure = error.message ?: error.toString()
        }
    }

    suspend fun loadFrequent() {
        val people = runCatching { app.core.contacts("") }.getOrNull() ?: return
        val own = ownAddresses()
        frequent = people.filter { it.score > 0 && it.email.lowercase() !in own }.sortedByDescending { it.score }.take(7)
    }

    /** Keeps the words for the next visit, once they led somewhere. */
    fun remember() {
        if (question.text.isNotEmpty()) app.prefs.recentSearches = latest(question.text, app.prefs.recentSearches)
    }

    fun forget(words: String) {
        app.prefs.recentSearches -= words
    }

    companion object {
        /** [words] in front of the earlier searches, without the same one from before. */
        fun latest(words: String, earlier: List<String>): List<String> = (listOf(words) + earlier.filterNot { it.equals(words, ignoreCase = true) }).take(8)

        /** The keyboard in use turns letters into another script. */
        private val isConverting: Boolean
            get() {
                val keyboard = app.context.getSystemService(InputMethodManager::class.java).currentInputMethodSubtype ?: return false
                @Suppress("DEPRECATION") // Older keyboards say it only there.
                val language = keyboard.languageTag.ifEmpty { keyboard.locale }
                return language.startsWith("zh") || language.startsWith("ja")
            }
    }
}

/** Looks one question up. */
private class Finder(private val question: SearchQuestion) {
    private val own = ownAddresses()

    /**
     * [shown]: what the same question found before. Reading a message must not take it out of the unread
     * ones the reader is going through.
     */
    suspend fun answer(shown: List<MailHit>): SearchAnswer = coroutineScope {
        val people = async { people() }
        val files = async { files() }
        val items = app.core.find(
            FindRequest(
                question.text, question.scope, onlyUnread = SearchFilter.Unread in question.filters, hasAttachment = SearchFilter.Files in question.filters,
                onlyStarred = SearchFilter.Starred in question.filters, since = question.since, limit = LIMIT,
            ),
        )
        val hits = conversations(items)
        val found = hits.mapTo(HashSet()) { it.id }
        val wanted = hits + shown.filter { it.id !in found }
        val attachments = files.await()
        val threads = threads(wanted.mapTo(HashSet()) { it.threadId } + attachments.map { it.threadId })
        SearchAnswer(
            question, SearchCommand.matching(question.words, SearchCommand.all()).take(3), people.await(),
            // More were asked for than are shown: the filters are about the mail they came with.
            attachments.filter { passes(threads[it.threadId], it.date) }.take(3), placed(wanted, threads, recipients(threads.values)), items.size == LIMIT,
        )
    }

    /** One hit for each conversation: its newest message among [items]. */
    private fun conversations(items: List<SearchResultItem>): List<MailHit> = items.map {
        MailHit(it.threadId, it.messageId, it.isSpam, Participant(it.fromName, it.fromEmail), it.subject, MarkedString.ofSnippet(it.highlightedSnippet), it.date)
    }.distinctBy { it.id }

    private suspend fun threads(ids: Set<String>): Map<String, ThreadSummary> =
        if (ids.isEmpty()) emptyMap() else app.core.threads(ThreadQuery.of(ids)).associateBy { it.id }

    /** Adds where each conversation is and who it is with, and drops those that are gone. */
    private fun placed(hits: List<MailHit>, threads: Map<String, ThreadSummary>, writtenTo: Map<String, Participant>): List<MailHit> = hits.mapNotNull { hit ->
        val thread = threads[hit.threadId] ?: return@mapNotNull null
        val isOwn = hit.sender.email.lowercase() in own
        val other = if (isOwn) thread.participants.firstOrNull { it.email.lowercase() !in own } ?: writtenTo[thread.id] else null
        hit.copy(sender = other ?: hit.sender, place = placeOf(thread, hit.isSpam), isDraft = thread.isDraftAlone)
    }.sortedByDescending { it.date }

    /** Who the user's own mail without an answer went to: its senders name only the user. */
    private suspend fun recipients(threads: Collection<ThreadSummary>): Map<String, Participant> {
        val ids = threads.filter { thread -> thread.isSent && thread.participants.all { it.email.lowercase() in own } }.map { it.id }
        if (ids.isEmpty()) return emptyMap()
        val sent = runCatching { app.core.threads(ThreadQuery.of(ids).copy(folderRole = FolderRole.Sent)) }.getOrDefault(emptyList())
        return sent.mapNotNull { thread -> thread.participants.firstOrNull()?.let { thread.id to it } }.toMap()
    }

    private suspend fun files(): List<FoundAttachment> =
        if (question.words.isEmpty()) emptyList() else runCatching { app.core.findAttachments(question.text, question.scope) }.getOrDefault(emptyList())

    private fun passes(thread: ThreadSummary?, date: Long): Boolean {
        if (thread == null || SearchFilter.Unread in question.filters && !thread.isUnread || SearchFilter.Starred in question.filters && !thread.isStarred) return false
        return date >= (question.since ?: 0)
    }

    private suspend fun people(): List<ContactSuggestion> {
        // One letter fits nearly everyone.
        val words = question.words.take(3).filter { it.length > 1 || it[0] > '\u007f' }
        val people = words.flatMap { runCatching { app.core.contacts(it) }.getOrDefault(emptyList()) }.distinctBy { it.email }
        // Tapping a person looks for their address: with that in the field there is nothing left to tap.
        return people.filterNot { it.email.equals(question.text, ignoreCase = true) }.take(2)
    }

    private companion object {
        const val LIMIT = 200
    }
}

fun ownAddresses(): Set<String> = app.accounts.mapTo(HashSet()) { it.email.lowercase() }

/** The name of the place a conversation is in, `null` for the inbox. */
private fun placeOf(thread: ThreadSummary, isSpam: Boolean): String? {
    val role = when {
        thread.isTrash -> FolderRole.Trash
        thread.isSpam || isSpam -> FolderRole.Spam
        thread.snoozeUntil != null -> FolderRole.Snoozed
        thread.inInbox -> return null
        thread.isDraftAlone -> FolderRole.Drafts
        thread.isArchived -> FolderRole.Archive
        thread.isSent -> FolderRole.Sent
        else -> return app.folder(thread.folderId)?.name
    }
    return text(role.title)
}

/** A draft that belongs to no conversation yet. */
private val ThreadSummary.isDraftAlone get() = isDraft && messageCount <= 1
