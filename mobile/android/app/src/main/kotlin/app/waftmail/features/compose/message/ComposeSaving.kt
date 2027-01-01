package app.waftmail.features.compose.message

import app.waftmail.core.DiscardedDrafts
import app.waftmail.features.compose.ComposeDesk
import app.waftmail.features.compose.message.ComposeModel.Kind
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.stores.app
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

// Keeping the message among the drafts: by itself when typing pauses, and when its page closes.

/** Between two attempts, after one that failed. */
const val RETRY_DELAY = 5_000L

fun ComposeModel.saveSoon(after: Long = 600) {
    pause?.cancel()
    pause = app.scope.launch {
        delay(after)
        // Once it has begun, the next change does not break it off.
        withContext(NonCancellable) { save(isTyping = true) }
    }
}

/**
 * Keeps what is new in the message. Returns whether everything is safe now. The mail server gets it at once, unless
 * it [isTyping].
 */
suspend fun ComposeModel.save(isTyping: Boolean = false): Boolean {
    pause?.cancel()
    if (phase != Phase.Ready || isLeaving || isDiscarded) return true
    val request = request
    val before = changes
    if (request == kept && hasDraft && (isTyping || !isHeldBack)) {
        isSaved = true
        return true
    }
    // Nobody would miss a message that is as it came. A draft is kept as it is now all the same: what was
    // written meanwhile and taken back must not stay in it.
    if (isUntouched && !(kind == Kind.Draft && hasDraft && !isEmpty)) return true
    return try {
        id = lane.withLock { app.core.saveDraft(request, isTyping) }
        hasDraft = true
        kept = request
        isHeldBack = isTyping
        saveProblem = null
        if (changes == before) isSaved = true
        dropReplacedDraft()
        true
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (error: Exception) {
        saveProblem = error.message.orEmpty()
        if (ComposeDesk.holds(this)) saveSoon(RETRY_DELAY)
        false
    }
}

/** A draft that was only on the server lives on here, once it is safe. There must not be two. */
suspend fun ComposeModel.dropReplacedDraft() {
    val old = replacedDraft ?: return
    replacedDraft = null
    lane.withLock { runCatching { app.core.discardDrafts(emptyList(), old) } }
}

/** Takes the message out of the drafts. The result brings it back. */
suspend fun ComposeModel.discard(): DiscardedDrafts? {
    pause?.cancel()
    isDiscarded = true
    try {
        return lane.withLock {
            val draft = if (hasDraft) id else replacedDraft
            val gone = draft?.let { app.core.discardDrafts(emptyList(), it) }
            hasDraft = false
            kept = null
            isSaved = false
            if (gone != null) app.mailChanged()
            gone
        }
    } catch (error: Exception) {
        isDiscarded = false
        throw error
    }
}
