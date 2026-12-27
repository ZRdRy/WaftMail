package app.waftmail.features.compose

import androidx.compose.runtime.snapshotFlow
import app.waftmail.R
import app.waftmail.core.CoreEvent
import app.waftmail.core.Delivery
import app.waftmail.core.FolderRole
import app.waftmail.core.QueuedDelivery
import app.waftmail.core.SendOutcome
import app.waftmail.core.SendResponse
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Ending
import app.waftmail.features.compose.message.ComposeModel.Kind
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.features.compose.message.RETRY_DELAY
import app.waftmail.features.compose.message.discard
import app.waftmail.features.compose.message.open
import app.waftmail.features.compose.message.save
import app.waftmail.features.compose.message.saveSoon
import app.waftmail.features.compose.message.takeBack
import app.waftmail.features.compose.page.SendFlight
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.stores.AppModel
import app.waftmail.stores.Composition
import app.waftmail.stores.Launch
import app.waftmail.stores.MailList
import app.waftmail.stores.Question
import app.waftmail.stores.Route
import app.waftmail.stores.Router
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.text
import kotlin.coroutines.resume
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * The messages that are being written: on a page of their own, or put aside at the bottom of the lists. It also
 * hears what became of mail that was sent.
 */
object ComposeDesk {
    /** Those put aside. Everything about them stays, down to the caret. */
    private val waiting = mutableListOf<ComposeModel>()

    /** The messages on the screen, by the sheet or page of the router each is on. */
    private val open = LinkedHashMap<String, ComposeModel>()

    // Opening

    /** The message on a page of the router: one that is waiting, just as it was, or a new one. */
    fun model(composition: Composition, page: String): ComposeModel = open.getOrPut(page) {
        val id = when (composition) {
            is Composition.Restored -> composition.request.draftId
            is Composition.Draft -> composition.messageId
            else -> null
        }
        waiting.firstOrNull { it.id == id }?.also(::takeOff) ?: ComposeModel().also { app.scope.launch { it.open(composition) } }
    }

    fun isOpen(model: ComposeModel) = model in open.values

    /** Whether the message is on the screen or waits to be taken up again. */
    fun holds(model: ComposeModel) = isOpen(model) || model in waiting

    /** The message on the screen. */
    val current: ComposeModel? get() = open.values.lastOrNull()

    /**
     * What opens the message on this page again once Android has ended the app: it is kept, unless there was
     * nothing to keep. [asked]: what the page was opened with.
     */
    fun again(page: String, asked: Composition): Composition? {
        val model = open[page]
        if (model?.isLeaving == true) return null
        if (model != null && (model.hasDraft || model.phase == Phase.Ready && !model.isUntouched)) return Composition.Draft(model.id)
        val first = model?.composition ?: asked
        return if (first is Composition.AiReply) Composition.Reply(first.threadId, first.messageId, first.all) else first
    }

    /** Leaves the bottom of the lists. */
    private fun takeOff(model: ComposeModel) {
        waiting -= model
        app.router.docked = app.router.docked.filter { it.id != model.dockId }
    }

    // Closing

    /** The page is gone. Unless something else was decided, the message waits at the bottom of the lists. */
    fun didClose(model: ComposeModel) {
        if (!isOpen(model)) return
        open.values.remove(model)
        model.drafting.leave()
        // It went out, or says so when it cannot.
        if (model.isLeaving) return
        model.commitTyped()
        when (model.ending) {
            Ending.Waiting -> putAside(model)
            Ending.Drafts -> keep(model, text(R.string.saved_to_drafts))
            Ending.Discarded -> throwAway(model)
        }
        model.ending = Ending.Waiting
    }

    /** Nobody would miss it, so nothing stays of it. A draft stays as it was opened. */
    private fun forget(model: ComposeModel) {
        if (model.kind == Kind.Draft && !model.isEmpty) app.scope.launch { save(model) } else app.attempt { model.discard() }
    }

    private fun putAside(model: ComposeModel) {
        if (model.phase != Phase.Ready || model.isUntouched) return forget(model)
        dock(model)
        app.scope.launch { save(model) }
    }

    /** Shows the message at the bottom of the lists. */
    private fun dock(model: ComposeModel) {
        if (model in waiting) return
        waiting += model
        app.router.docked += Router.Docked(
            model.dockId, HtmlText.trimmed(model.subject).ifEmpty { text(R.string.new_message) }, model.everyone.firstOrNull()?.let { text(R.string.to, it.title) }.orEmpty(),
            resume = { reopen(model) },
            close = {
                takeOff(model)
                keep(model, text(R.string.moved_to_drafts))
            },
        )
    }

    private fun reopen(model: ComposeModel) {
        // A second tap, before its page is there.
        val isComing = app.router.presented.any { ((it.sheet as? SheetRoute.Compose)?.composition as? Composition.Restored)?.request?.draftId == model.id }
        if (isComing) return
        model.isDiscarded = false
        if (model !in waiting) waiting += model
        app.router.compose(Composition.Restored(model.request))
    }

    /**
     * A message that cannot be kept stays at the bottom of the lists, and is tried again: nothing that was
     * written gets lost.
     */
    private suspend fun save(model: ComposeModel): Boolean {
        if (model.save()) {
            // While it is being written, the lists need not follow every pause.
            app.mailChanged()
            return true
        }
        if (!isOpen(model)) dock(model)
        model.saveSoon(RETRY_DELAY)
        app.toasts.show(text(R.string.draft_not_saved, model.saveProblem.orEmpty()), R.drawable.ic_error, 8.0, text(R.string.open)) { reopen(model) }
        return false
    }

    private fun keep(model: ComposeModel, note: String) {
        if (model.phase != Phase.Ready || model.isUntouched) return forget(model)
        app.scope.launch { if (save(model)) app.toasts.show(note, R.drawable.ic_draft, undoTitle = text(R.string.discard)) { throwAway(model) } }
    }

    private fun throwAway(model: ComposeModel) {
        app.attempt {
            val gone = model.discard()
            app.toasts.show(text(R.string.draft_discarded_2), R.drawable.ic_delete) {
                app.attempt {
                    if (gone != null) {
                        app.core.restore(gone)
                        model.hasDraft = true
                    }
                    reopen(model)
                }
            }
        }
    }

    // Sent mail

    /** The message is in the outbox: its page closes, and for a moment it can be taken back. */
    fun didSend(model: ComposeModel, queued: QueuedDelivery) {
        app.prefs.toldUnsent -= queued.deliveryId
        SendFlight.fly()
        open.entries.firstOrNull { it.value == model }?.let { app.router.dismiss(it.key) }
        // What the AI was asked for the answer has served its purpose.
        model.threadId?.let(app.router::stopAsking)
        if (queued.sendAt - System.currentTimeMillis() <= 500) return
        app.scope.launch {
            delay(260)
            val seconds = (queued.sendAt - System.currentTimeMillis()) / 1000.0
            app.toasts.countDown(text(R.string.sending), maxOf(1.0, seconds)) { takeBack(model, queued.deliveryId) }
        }
    }

    /** The message could not even be put into the outbox. Without its page, it waits at the bottom of the lists. */
    suspend fun didStay(model: ComposeModel) {
        if (isOpen(model)) model.save() else putAside(model)
    }

    private fun takeBack(model: ComposeModel, deliveryId: String) {
        app.attempt { if (model.takeBack(deliveryId)) reopen(model) else app.toasts.show(text(R.string.too_late_to_undo_its_already), R.drawable.ic_send) }
    }

    private var isListening = false

    /** Somebody looks at the pages. */
    private var isSeen: () -> Boolean = { true }

    /** From now on, mail that could not be sent is reported. So is what came back while nobody could be told. */
    fun listen(isSeen: () -> Boolean) {
        if (isListening) return
        isListening = true
        this.isSeen = isSeen
        app.onEvent { if (it is CoreEvent.Delivery) didDeliver(it.response) }
        // Among the fictional mail there is always some that was not sent.
        if (!Launch.isDemo) app.scope.launch {
            app.start().join()
            tellWhatCameBack()
        }
    }

    private fun didDeliver(response: SendResponse) {
        when (response.outcome) {
            SendOutcome.Sent -> {
                // The next message may be counting down already: its note is the only way to take it back.
                val note = app.toasts.current
                if (note == null || note.isCountdown && note.ends < System.currentTimeMillis() + 500) app.toasts.show(text(R.string.sent), R.drawable.ic_send, 1.8)
            }
            SendOutcome.Failed, SendOutcome.Uncertain -> app.scope.launch { tellWhatCameBack() }
            SendOutcome.Queued -> {}
        }
    }

    private val telling = Mutex()

    /** One after the other, each when somebody sees it. */
    private suspend fun tellWhatCameBack(): Unit = telling.withLock {
        while (app.phase == AppModel.Phase.Ready) {
            snapshotFlow { isSeen() && app.toasts.current == null && app.toasts.question == null }.first { it }
            val back = runCatching { app.core.deliveries() }.getOrDefault(emptyList()).filter { !it.isLeaving }
            val told = app.prefs.toldUnsent.intersect(back.mapTo(HashSet()) { it.id })
            val next = back.lastOrNull { it.id !in told }
            app.prefs.toldUnsent = told + listOfNotNull(next?.id)
            if (next == null) return
            // Its own page says so already.
            if (open.values.none { it.id == next.id }) tell(next)
        }
    }

    private fun tell(delivery: Delivery) {
        Haptic.warning()
        if (delivery.state == Delivery.State.Failed) {
            app.toasts.show(text(R.string.not_sent_draft_kept), R.drawable.ic_error, 10.0, text(R.string.open)) { app.router.compose(Composition.Draft(delivery.id)) }
        } else {
            app.toasts.ask(
                Question(
                    text(R.string.this_may_already_have_been_sent), text(R.string.waft_couldnt_tell_whether_the_last), text(R.string.check_sent),
                    other = text(R.string.keep_editing) to { app.router.compose(Composition.Draft(delivery.id, confirmUncertain = true)) },
                ) { app.router.go(Route.Mails(MailList(FolderRole.Sent))) },
            )
        }
    }
}
