package app.waftmail.features.search

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.ScrollState
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.translate
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.core.Participant
import app.waftmail.core.ThreadChange
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary
import app.waftmail.mail.MailBody
import app.waftmail.mail.MailTranslation
import app.waftmail.stores.Composition
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.SwipeAction
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.Motion
import app.waftmail.ui.Slide
import app.waftmail.ui.text
import app.waftmail.ui.tint
import java.time.LocalDate
import java.time.ZoneId
import kotlin.math.abs
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** Where a card goes when it leaves the pile. [place]: that in words, unless the [title] says it. */
enum class FlowOutcome(@param:StringRes val title: Int, @param:DrawableRes val icon: Int, private val action: SwipeAction, @param:StringRes val place: Int? = null) {
    Archive(R.string.done, R.drawable.ic_check, SwipeAction.Archive, R.string.to_archive),
    Snooze(R.string.later, R.drawable.ic_schedule, SwipeAction.Snooze, R.string.tomorrow_9_am),
    Trash(R.string.delete, R.drawable.ic_delete, SwipeAction.Trash);

    val tint get() = action.tint
}

/** One conversation of the pile. */
@Stable
class FlowCard internal constructor(thread: ThreadSummary) {
    val id = thread.id
    var thread by mutableStateOf(thread)
        internal set

    /** The latest message someone sent, read before the card comes to the top: as it was written, and in the reader's own language. */
    var translation by mutableStateOf<MailTranslation?>(null)
        internal set
    val message get() = translation?.mail?.message

    /** `null` while the card is on the pile. */
    var outcome by mutableStateOf<FlowOutcome?>(null)
        internal set

    /** Where a finger or a throw has taken it, in pixels from its place on the pile. */
    val x = Slide(0f, app.motion)
    val y = Slide(0f, app.motion)
    var isFlying by mutableStateOf(false)
        internal set

    /** It was taken out of the pile, and is on its way to the top. */
    var isChosen by mutableStateOf(false)
        internal set

    /** How far its letter was read. */
    val scroll = ScrollState(0)

    /** Where the pile last sent its mail. Until that was seen there, finding it elsewhere means nothing. */
    internal var belongsInInbox = true
    internal val isSettled = MutableStateFlow(true)
    internal var sending: Job? = null
    internal var wasUnread = thread.isUnread
    internal var preparedFor: Long? = null

    /** Until its message is read: the last one who takes part, other than the reader. */
    val sender: Participant
        get() = message?.from ?: thread.participants.lastOrNull { !it.email.equals(thread.accountEmail, true) } ?: thread.participants.lastOrNull() ?: Participant("", "")

    /** Somebody waits for an answer, and it can be written for the reader. */
    val canBeAnswered get() = app.aiEnabled && thread.needsReply

    /** The message can be read again when it is needed. */
    internal fun forget() {
        translation = null
        preparedFor = null
    }
}

/**
 * The unread mail of the inbox as a pile of cards, the newest first. What was read before only follows when
 * the reader asks for it at the end, see [FlowMail].
 *
 * A card leaves the moment it is thrown, and the mail follows through [app.waftmail.stores.MailActions].
 * After every change of mail the pile looks where its conversations really are: one that is back in the
 * inbox (taken back from the note, say) returns to the top, one that left it some other way (archived after
 * a reply) goes. So there is one truth, whichever button was used.
 */
@Stable
class FlowPile {
    /** Still to go through, the top one first. */
    var queue by mutableStateOf(emptyList<FlowCard>())
        private set

    /** Gone through, the latest last. */
    var done by mutableStateOf(emptyList<FlowCard>())
        private set
    var failure by mutableStateOf<String?>(null)
        private set
    var isLoaded by mutableStateOf(false)
        private set

    /** The room the cards move in, in pixels. */
    var room = Size(1080f, 2400f)

    private val inbox = ThreadQuery(app.scoped, FolderRole.Inbox, limit = 50)
    private val mail = FlowMail(inbox, app.core::threads)

    /** Read mail is gone through as well. */
    val includesRead get() = mail.includesRead

    /** Read mail is left in the inbox when the unread is done. */
    val hasRead get() = mail.hasRead

    /** Conversations there were to go through when they began to load. */
    private var total = 0

    val top get() = queue.firstOrNull()
    val remaining get() = if (mail.isKnown) queue.size else maxOf(queue.size, total - done.size)
    val progress get() = done.size / maxOf(1f, (done.size + remaining).toFloat())
    val isFinished get() = isLoaded && queue.isEmpty() && mail.isKnown

    /** Three cards of the pile, those in the air, and the last one that left, ready to come back. */
    val drawn get() = done.filter { it.isFlying || it === done.last() } + queue.take(3)

    /** Nothing moves on the pile, or over it. What takes a moment to set up waits for that. */
    val isCalm get() = done.none { it.isFlying && abs(it.x.value) < room.width } && (top == null || top?.x?.value == 0f)

    fun count(outcome: FlowOutcome) = done.count { it.outcome == outcome }

    // Loading

    /** Loads the pile the first time, and looks where its conversations are from then on. */
    suspend fun update() {
        try {
            if (isLoaded) follow() else total = app.foldersOf(FolderRole.Inbox).sumOf { it.unreadCount }
            loadMore()
            mail.lookForRead(ids)
            failure = null
            isLoaded = true
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            failure = error.message ?: error.toString()
        }
        prepare()
    }

    /** Goes on with what was read before, once the unread is done. */
    suspend fun goOn() {
        if (!isFinished || !hasRead) return
        mail.goOn()
        total = done.size + app.foldersOf(FolderRole.Inbox).sumOf { it.totalCount }
        update()
    }

    /** Shows more of what comes next than the few cards that are always there. */
    suspend fun readOn() {
        runCatching { loadMore(queue.size + 1) }
    }

    private suspend fun loadMore(count: Int = 8) {
        while (queue.size < count && !mail.isKnown) add(mail.more())
    }

    private val ids get() = (queue + done).mapTo(HashSet()) { it.id }

    private fun add(threads: List<ThreadSummary>) {
        val known = ids
        queue = queue + threads.filter { it.id !in known }.map(::FlowCard)
    }

    /** Reads the messages of the next cards, before they are needed. */
    private fun prepare() {
        val own = ownAddresses()
        for (card in queue.take(4)) {
            if (card.preparedFor == card.thread.lastDate) continue
            card.preparedFor = card.thread.lastDate
            app.scope.launch {
                val messages = runCatching { app.core.thread(card.id) }.getOrNull()?.messages?.filterNot { it.isDraft }
                // Tried again with the next change.
                if (messages == null) return@launch card.forget()
                val message = messages.lastOrNull { it.from.email.lowercase() !in own } ?: messages.lastOrNull()
                card.translation = message?.let { MailTranslation(MailBody(it)) }
            }
        }
    }

    // Following the mail

    private suspend fun follow() {
        val cards = queue + done
        val here = app.core.threads(inbox.copy(limit = maxOf(1, cards.size), threadIds = cards.map { it.id })).associateBy { it.id }
        val latest = mail.latest()
        val gone = ArrayList<FlowCard>()
        for (card in cards) {
            val thread = here[card.id]
            if (thread != null && card.outcome == null) card.thread = thread
            if ((thread != null) == card.belongsInInbox) {
                card.isSettled.value = true
            } else if (card.isSettled.value) {
                card.belongsInInbox = thread != null
                if (thread != null) putBack(card) else gone += card
            }
        }
        if (gone.isNotEmpty()) {
            val places = app.core.threads(ThreadQuery.of(gone.map { it.id })).associateBy { it.id }
            for (card in gone) if (card.outcome == null) {
                val place = places[card.id]
                leave(card, if (place == null || place.isTrash) FlowOutcome.Trash else if (place.snoozeUntil != null) FlowOutcome.Snooze else FlowOutcome.Archive)
            }
        }
        // Mail that came in the meantime goes to the bottom.
        add(latest)
    }

    /** Changes the mail of a card and waits until that was seen, one change after the other: the mail code may run two calls in any order. */
    private fun send(card: FlowCard, toInbox: Boolean, change: () -> Unit) {
        val before = card.sending
        card.sending = app.scope.launch {
            before?.join()
            card.belongsInInbox = toInbox
            card.isSettled.value = false
            change()
            if (withTimeoutOrNull(4_000) { card.isSettled.first { it } } != null) return@launch
            // It could not be changed: the card goes where its mail still is.
            card.isSettled.value = true
            update()
        }
    }

    // By hand

    /** Sends the top card away. [velocity]: sideways, of the finger that threw it. */
    fun finish(outcome: FlowOutcome, velocity: Float = 0f) {
        val card = top ?: return
        val thread = card.thread
        // Asks first; the card goes when the mail has.
        if (outcome == FlowOutcome.Trash && app.settings.confirmBeforeTrash) return app.mail.trash(listOf(thread), quiet = true)
        leave(card, outcome, velocity)
        send(card, toInbox = false) {
            when (outcome) {
                FlowOutcome.Archive -> app.mail.archive(listOf(thread), quiet = true)
                FlowOutcome.Trash -> app.mail.trash(listOf(thread), asked = true, quiet = true)
                // At once until tomorrow morning; the note offers another time.
                FlowOutcome.Snooze -> app.mail.snooze(listOf(thread), tomorrow(), text(R.string.change)) {
                    card.belongsInInbox = true
                    putBack(card)
                    app.router.present(SheetRoute.Snooze(listOf(thread)))
                }
            }
            if (thread.isUnread && outcome != FlowOutcome.Snooze) app.mail.setRead(listOf(thread), true, quiet = true)
        }
        app.scope.launch {
            runCatching { loadMore() }
            prepare()
        }
    }

    /** Brings the last card back. */
    fun stepBack() {
        val card = done.lastOrNull() ?: return
        val wasSnoozed = card.outcome == FlowOutcome.Snooze
        // The note about it has nothing to offer any more.
        if (wasSnoozed && app.toasts.current?.isCountdown == false) app.toasts.finish()
        val thread = card.thread
        val change = when (card.outcome) {
            FlowOutcome.Trash -> ThreadChange.Trash
            FlowOutcome.Snooze -> ThreadChange.snooze(tomorrow())
            else -> ThreadChange.Archive
        }
        putBack(card)
        send(card, toInbox = true) {
            app.mail.takeBack(change, thread)
            if (card.wasUnread) app.mail.setRead(listOf(thread), false, quiet = true)
        }
        prepare()
    }

    /** Takes a card out of the pile and lays it on top. It comes from the right, where it was chosen. */
    fun bring(card: FlowCard) {
        if (card === top || card !in queue) return
        Haptic.tick()
        card.isChosen = true
        card.x.put(room.width)
        queue = listOf(card) + (queue - card)
        arrive(card)
        prepare()
    }

    // With the top card. The keys do not say which one they mean.

    fun toggleStar() {
        val card = top ?: return
        app.mail.setStarred(listOf(card.thread), !card.thread.isStarred)
        card.thread = card.thread.copy(isStarred = !card.thread.isStarred)
    }

    /** Shows it in the reader's own language, or again as it was written. */
    fun toggleTranslation() {
        val translation = top?.translation?.takeIf { it.language != null } ?: return
        if (translation.state == MailTranslation.State.Original) translation.translate() else translation.showOriginal()
    }

    fun reply() {
        val card = top ?: return
        app.router.compose(Composition.Reply(card.id, card.message?.id))
    }

    /** Has the answer written. */
    fun answer() {
        val card = top?.takeIf { it.canBeAnswered } ?: return
        app.router.present(SheetRoute.AiReply(card.id, card.message?.id))
    }

    // Moving

    /** Lets go of a card that was not thrown far enough. */
    fun release(card: FlowCard, velocity: Float) {
        card.x.go(0f, velocity, Motion.spring(0.38, 0.8f, 1f))
        card.y.go(0f, spec = Motion.spring(0.38, 0.8f, 1f))
    }

    private fun leave(card: FlowCard, outcome: FlowOutcome, velocity: Float = 0f) {
        card.wasUnread = card.thread.isUnread
        card.isChosen = false
        card.outcome = outcome
        card.isFlying = true
        queue = queue - card
        done = done + card
        val to = away(outcome)
        // Never slower than this, in widths of the room a second.
        val least = 2.2f * room.width
        val speed = when (outcome) {
            FlowOutcome.Archive -> maxOf(velocity, least)
            FlowOutcome.Snooze -> minOf(velocity, -least)
            FlowOutcome.Trash -> 0f
        }
        val spring = Motion.spring(0.5, threshold = 1f)
        card.x.go(to.x, speed, spring) { if (outcome != FlowOutcome.Trash) land(card) }
        card.y.go(to.y, if (outcome == FlowOutcome.Trash) 0.6f * room.height else 0f, spring) { if (outcome == FlowOutcome.Trash) land(card) }
    }

    private fun land(card: FlowCard) {
        card.isFlying = false
        // Far down the way back they need no letters.
        done.dropLast(3).forEach(FlowCard::forget)
    }

    private fun putBack(card: FlowCard) {
        val outcome = card.outcome ?: return
        if (!card.isFlying) {
            card.x.put(away(outcome).x)
            card.y.put(away(outcome).y)
        }
        card.outcome = null
        card.isFlying = false
        done = done - card
        queue = listOf(card) + queue
        arrive(card)
    }

    /** One frame later, for a card that was not drawn until now to start from outside. */
    private fun arrive(card: FlowCard) {
        app.motion.launch {
            withFrameNanos {}
            if (card.outcome != null) return@launch
            card.x.go(0f, spec = Motion.spring(0.44, threshold = 1f)) { card.isChosen = false }
            card.y.go(0f, spec = Motion.spring(0.44, threshold = 1f))
        }
    }

    private fun away(outcome: FlowOutcome) = when (outcome) {
        FlowOutcome.Archive -> Offset(1.5f * room.width, 0f)
        FlowOutcome.Snooze -> Offset(-1.5f * room.width, 0f)
        FlowOutcome.Trash -> Offset(0f, room.height)
    }

    private fun tomorrow() = LocalDate.now().plusDays(1).atTime(9, 0).atZone(ZoneId.systemDefault()).toInstant().toEpochMilli()
}
