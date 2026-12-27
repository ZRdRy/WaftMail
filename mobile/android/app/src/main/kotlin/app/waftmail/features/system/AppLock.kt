package app.waftmail.features.system

import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.stores.app
import app.waftmail.system.DeviceLock
import app.waftmail.ui.Haptic
import app.waftmail.ui.menus
import app.waftmail.ui.text
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

val lock by lazy { AppLock() }

/**
 * Covers the mail and asks who holds the phone before the cover goes: at every launch, after the chosen
 * time away, and when the user locked it.
 */
class AppLock(
    private val isOn: () -> Boolean = { app.prefs.lock },
    private val minutesAway: () -> Int = { app.prefs.autoLockMinutes },
    private val isOwner: suspend () -> Boolean = { DeviceLock.ask(text(R.string.unlock_waft)) },
    private val now: () -> Long = SystemClock::elapsedRealtime,
    private val scope: CoroutineScope = app.scope,
) {
    enum class State {
        Open, Locked,

        /** The owner was recognised: the cover says so and goes. */
        Recognised,
    }

    var state by mutableStateOf(if (isOn()) State.Locked else State.Open)
        private set

    /** The system is asking for the finger, the face or the code. */
    var isAsking by mutableStateOf(false)
        private set
    val isCovered get() = state != State.Open

    /** Locked by hand, with the owner looking on: the cover comes softly, and the question waits for the button. */
    var isByHand by mutableStateOf(false)
        private set

    private var hasAsked = false

    /** Set while the app is not on the screen. */
    private var leftAt: Long? = null
    private var wish: (() -> Unit)? = null

    /** Away for so long that it has to be unlocked again. */
    private val isOverdue get() = isOn() && leftAt?.let { now() - it >= minutesAway() * 60_000L } == true

    /** Goes somewhere in the app: now, or as soon as the owner has unlocked it. Of several, only the last. */
    fun whenUnlocked(act: () -> Unit) {
        if (state == State.Locked || isOverdue) wish = act else act()
    }

    // The app comes and goes

    fun leavesScreen() {
        leftAt = now()
        // The phone's own question for the code may cover the app for a moment.
        if (isOn() && minutesAway() == 0 && !isAsking) lock()
    }

    fun returnsToScreen() {
        if (!isAsking && (state == State.Locked || isOverdue)) lock()
        leftAt = null
    }

    fun comesToFront() {
        if (state == State.Locked && !isByHand && !hasAsked) unlock()
    }

    // Locking and unlocking

    fun lockNow() {
        if (state == State.Open) lock(byHand = true)
    }

    private fun lock(byHand: Boolean = false) {
        isByHand = byHand
        hasAsked = false
        if (state == State.Locked) return
        app.toasts.question = null
        menus.close()
        state = State.Locked
    }

    fun unlock() {
        if (state != State.Locked || isAsking) return
        hasAsked = true
        isAsking = true
        scope.launch {
            val isOwner = try {
                isOwner()
            } finally {
                isAsking = false
            }
            if (!isOwner || state != State.Locked) return@launch
            Haptic.success()
            state = State.Recognised
            wish?.invoke()
            wish = null
            delay(260)
            if (state == State.Recognised) state = State.Open
        }
    }
}
