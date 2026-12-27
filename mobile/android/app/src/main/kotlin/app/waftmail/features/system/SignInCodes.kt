package app.waftmail.features.system

import android.os.SystemClock
import android.view.accessibility.AccessibilityManager
import android.view.accessibility.AccessibilityManager.FLAG_CONTENT_CONTROLS
import android.view.accessibility.AccessibilityManager.FLAG_CONTENT_TEXT
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.core.net.toUri
import app.waftmail.core.CoreEvent
import app.waftmail.core.FolderRole
import app.waftmail.core.SignInNotch
import app.waftmail.core.ThreadChange
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary
import app.waftmail.mail.MailLinks
import app.waftmail.stores.Route
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.ui.Haptic
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * The login codes and sign-in links that arrive, from the moment they are shown until they are used. One
 * at a time: a newer one takes the place of the one before.
 */
object SignInCodes {
    /** [letter]: the conversation it came in. */
    class Arrival(val notch: SignInNotch, val letter: ThreadSummary?) {
        private val at = SystemClock.elapsedRealtime()

        /** For how many milliseconds it is still good, as a rule. */
        val rest get() = at + Clipboard.CODE_LIFETIME - SystemClock.elapsedRealtime()
        val isFresh get() = rest > 0
    }

    /** What the capsule at the top shows. It stays until the capsule has closed. */
    var arrival by mutableStateOf<Arrival?>(null)
        private set
    var isOpen by mutableStateOf(false)
        private set
    var isCopied by mutableStateOf(false)
        private set

    /** Came while the app was locked or not on the screen. */
    private var held: Arrival? = null

    /** Was seen, but not used yet. */
    private var unused: Arrival? = null

    /** The conversations on the screen, now and when the last one came. */
    private val inView get() = app.router.inView.filterIsInstance<Route.Letter>()
    private var inViewAtArrival = emptyList<Route.Letter>()
    private var timer: Job? = null

    fun listen() {
        app.onEvent { event -> if (event is CoreEvent.SignIn) app.scope.launch { receive(event.notch) } }
        // A code has served its purpose once its letter was opened or read, wherever that was.
        app.scope.launch { snapshotFlow { app.mailRevision to inView }.collect { closeIfDone() } }
        app.scope.launch { snapshotFlow { lock.isCovered }.collect { if (!it) showHeld() } }
    }

    // Arriving

    private suspend fun receive(notch: SignInNotch) {
        inViewAtArrival = inView
        val arrival = Arrival(notch, letterOf(notch))
        if (Presence.isOnScreen && !lock.isCovered) return show(arrival)
        held = arrival
        if (!Presence.isOnScreen) tell()
    }

    private suspend fun letterOf(notch: SignInNotch): ThreadSummary? {
        val thread = notch.threadId
        val query = ThreadQuery(folderRole = FolderRole.Inbox, onlyUnread = thread == null, limit = 20, threadIds = thread?.let(::listOf))
        return runCatching { app.core.threads(query) }.getOrNull()?.firstOrNull { it.id == thread || thread == null && it.otpCode == notch.payload }
    }

    /** The mail can be seen again: the one that came meanwhile is shown here, and no notification is needed. */
    fun showHeld() {
        if (lock.isCovered || !Presence.isOnScreen) return
        MailNotices.remove(setOfNotNull(held?.letter?.id, unused?.letter?.id))
        val arrival = held ?: return
        held = null
        app.scope.launch { if (arrival.isFresh && !isDone(arrival.letter?.id)) show(arrival) }
    }

    /**
     * Tells about the one nobody saw. One that was seen stays at hand in a notification as well: whoever
     * leaves now may be on the way to the page that asks for it.
     */
    suspend fun tell() {
        held?.takeIf { it.isFresh }?.run { letter?.let { MailNotices.post(it, notch.opensLink) } }
        unused?.takeIf { it.isFresh }?.let(MailNotices::keep)
    }

    private fun show(arrival: Arrival) {
        held = null
        unused = arrival.takeIf { !it.notch.opensLink }
        this.arrival = arrival
        isCopied = false
        isOpen = true
        Haptic.success()
        val reader = app.context.getSystemService(AccessibilityManager::class.java)
        val seconds = if (reader.isTouchExplorationEnabled) 45_000 else reader.getRecommendedTimeoutMillis(9_000, FLAG_CONTENT_CONTROLS or FLAG_CONTENT_TEXT)
        closeAfter(seconds.toLong())
    }

    // Using it

    /** The button: copies the code, or opens the link. */
    fun use() {
        val used = arrival ?: return
        if (!isOpen || isCopied) return
        unused = null
        if (used.notch.opensLink) {
            MailLinks.show(used.notch.payload.toUri())
            close()
        } else {
            Clipboard.putCode(used.notch.payload)
            Haptic.success()
            isCopied = true
            closeAfter(1_100)
        }
        app.scope.launch {
            // The row in the list changes once the finger is gone from the button above it.
            delay(600)
            // Another code in the same conversation: that one is still to be read.
            if (isOpen && !isCopied && arrival?.letter?.id == used.letter?.id) return@launch
            settle(used.letter?.id)
        }
    }

    /** The rest of the capsule: opens the letter. */
    fun open() {
        val opened = arrival ?: return
        if (!isOpen) return
        close()
        unused = null
        app.open(opened.letter?.id, opened.notch.messageId, opened.letter?.accountId)
    }

    /** The letter of a code that was used is read, and nothing tells about it any more. */
    suspend fun settle(thread: String?) {
        if (held?.letter?.id == thread) held = null
        if (unused?.letter?.id == thread) unused = null
        if (thread == null) return
        MailNotices.remove(setOf(thread))
        runCatching { app.core.change(listOf(thread), ThreadChange.Read) }
        app.mailChanged(setOf(thread))
    }

    // Leaving

    fun close() {
        timer?.cancel()
        isOpen = false
    }

    private fun closeAfter(time: Long) {
        timer?.cancel()
        timer = app.scope.launch {
            delay(time)
            close()
        }
    }

    /** The capsule has gone. */
    fun didClose() {
        if (!isOpen) arrival = null
    }

    /** While a finger is on it, it stays. */
    fun touched(isTouched: Boolean) {
        if (isTouched) timer?.cancel() else if (isOpen) closeAfter(if (isCopied) 1_100 else 6_000)
    }

    private suspend fun closeIfDone() {
        for (thread in setOfNotNull(unused?.letter?.id, arrival?.letter?.id?.takeIf { isOpen && !isCopied })) {
            if (!isDone(thread)) continue
            if (unused?.letter?.id == thread) unused = null
            if (arrival?.letter?.id == thread && !isCopied) close()
        }
    }

    /**
     * Whether the letter was read or put away, or the user went to it. In a conversation that was on the
     * screen already when the code came, a letter counts as read by itself: that says nothing.
     */
    private suspend fun isDone(thread: String?): Boolean {
        if (thread == null) return false
        val inView = inView
        if (inView.any { it.ref.id == thread }) return inView != inViewAtArrival
        val query = ThreadQuery(folderRole = FolderRole.Inbox, onlyUnread = true, threadIds = listOf(thread))
        return runCatching { app.core.threads(query) }.getOrNull()?.isEmpty() == true
    }
}
