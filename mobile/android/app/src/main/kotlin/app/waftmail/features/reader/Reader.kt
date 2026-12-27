package app.waftmail.features.reader

import androidx.compose.foundation.ScrollState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.core.MessageDetail
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.Prefs.AfterDone
import app.waftmail.stores.Route
import app.waftmail.stores.Router
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.SheetSize
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.app
import app.waftmail.ui.Motion
import app.waftmail.ui.Slide
import app.waftmail.ui.turnPage
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** What the reader knows, for as long as it is open. */
@Stable
class Reading(
    /** How it was opened; [conversation] is the one on show now. */
    val ref: ThreadRef,
) {
    var conversation by mutableStateOf(Conversation(ref))

    /** The conversations of the list it was opened from. */
    var order by mutableStateOf(ref.order)

    companion object {
        fun of(ref: ThreadRef) = app.router.memory(Route.Letter(ref)) { Reading(ref) }
    }
}

/** The page of a conversation: which one is on show, the way from it to others, and what its parts ask of it. */
@Stable
class Reader(
    /** What is to be on show. Beside a list it changes with every letter that is opened there. */
    private var ref: ThreadRef,
    val scroll: ScrollState, private val scope: CoroutineScope,
) {
    var reading by mutableStateOf(Reading.of(ref))
        private set
    val conversation: Conversation get() = reading.conversation
    val search = MailSearch()
    var list by mutableStateOf<MailingList?>(null)
        private set
    var isFinding by mutableStateOf(false)

    /** Which way the last step went: 1 is on to the next one, and 0 to another one altogether. */
    var direction by mutableIntStateOf(0)
        private set

    /** How far the conversation has come in: from 0 to 1. */
    val arrival = Slide(1f, scope)
    private var isLeaving = false

    /**
     * Something is under way that may take the conversation from where it is, such as a sheet to move it:
     * the page is done with it when that happens.
     */
    private var leavesWhenMoved = false
    private var patience: Job? = null
    private val page get() = Route.Letter(ref)

    // From one conversation to the next

    /** Another one was opened from the list beside it. What is on show stays until that one is there. */
    suspend fun turn(to: ThreadRef) {
        if (to == reading.ref) return
        val next = Reading.of(to)
        ref = to
        next.conversation.load()
        arrive(next.conversation, 0)
        reading = next
    }

    private suspend fun arrive(next: Conversation, way: Int) {
        if (next.id != conversation.id) app.router.stopAsking(conversation.id)
        direction = way
        list = null
        isFinding = false
        isLeaving = false
        leavesWhenMoved = false
        scroll.scrollTo(0)
        arrival.put(0f)
        arrival.go(1f, spec = if (way == 0) Motion.spring(0.2, 1f) else Motion.standard())
    }

    /** What there is to do once the conversation is there. */
    suspend fun opened() {
        val conversation = conversation
        // Not before the page has come in: the list below it would change in full view.
        app.scope.launch {
            delay(500)
            conversation.markRead()
        }
        list = MailingList.of(conversation)
    }

    fun canStep(way: Int) = neighbour(way) != null

    private fun neighbour(way: Int): String? {
        val at = reading.order.indexOf(conversation.id)
        return if (at < 0) null else reading.order.getOrNull(at + way)
    }

    /** Goes on to the next conversation in one direction. `false`: there is none. */
    suspend fun step(way: Int): Boolean {
        val reading = reading
        while (true) {
            val id = neighbour(way) ?: return false
            var next = Conversation(ThreadRef(id, ref.spam)).also { it.load() }
            // Words are found in the spam folder as well as elsewhere.
            if (next.phase == Conversation.Phase.Gone) next = Conversation(ThreadRef(id, !ref.spam)).also { it.load() }
            // One that was deleted meanwhile is passed over.
            if (next.phase == Conversation.Phase.Gone) {
                reading.order -= id
                continue
            }
            arrive(next, way)
            reading.conversation = next
            return true
        }
    }

    fun go(way: Int) {
        scope.launch { step(way) }
    }

    /** The next page of it, and from the end on to the next conversation. */
    fun turnPage() {
        if (scroll.canScrollForward) scope.launch { scroll.turnPage(1) } else go(1)
    }

    /**
     * The conversation is dealt with: on to the next one or back to the list, as the settings say, and only
     * then does it move, so that the list shows it go.
     */
    fun leave(act: () -> Unit) {
        // The answer of a server may come when the reader has left by hand.
        if (!app.router.isInView(page)) return act()
        if (isLeaving) return
        isLeaving = true
        app.scope.launch {
            if (app.prefs.afterDone == AfterDone.Next && (step(1) || step(-1))) return@launch act()
            app.router.close(page)
            // Beside it, the list is in view all the time.
            if (!app.router.isSideBySide) delay(320)
            act()
        }
    }

    /** The message it was opened at stands [y] pixels below the subject. It is gone to once. */
    fun start(y: Float) {
        if (started === conversation) return
        started = conversation
        scope.launch { scroll.scrollTo(y.toInt()) }
    }

    private var started: Conversation? = null

    // What its parts ask of it

    /** Does something that may take the conversation away; the page goes on if it did. */
    fun perform(change: () -> Unit) {
        expectMove()
        change()
        stopExpecting(4_000)
    }

    fun showSource(message: MessageDetail) = app.router.present(SheetRoute.Own("source", SheetSize.Large) { SourceSheet(message) })

    // Changes from elsewhere

    suspend fun refresh() {
        val conversation = conversation
        val before = conversation.summary?.let(::placeOf)
        val isThere = conversation.refresh()
        if (leavesWhenMoved && (!isThere || conversation.summary?.let(::placeOf) != before)) {
            leavesWhenMoved = false
            leave {}
        } else if (!isThere) {
            conversation.close()
        }
    }

    /**
     * Sheets that can take the conversation elsewhere close before their change arrives; one that was only
     * closed changes nothing.
     */
    fun watch(top: Router.Entry?) {
        when ((top as? Router.Presented)?.sheet) {
            is SheetRoute.Snooze, is SheetRoute.Move, is SheetRoute.Security -> if (app.router.isInView(page)) expectMove()
            // It lies on the one for moving.
            is SheetRoute.NewFolder -> {}
            else -> if (leavesWhenMoved) stopExpecting(1_500)
        }
    }

    private fun expectMove() {
        patience?.cancel()
        leavesWhenMoved = true
    }

    private fun stopExpecting(after: Long) {
        patience?.cancel()
        patience = scope.launch {
            delay(after)
            leavesWhenMoved = false
        }
    }

    /** Where a conversation is kept. */
    private fun placeOf(thread: ThreadSummary) =
        listOf(thread.folderId, thread.inInbox, thread.isArchived, thread.isTrash, thread.isSpam, thread.snoozeUntil)
}
