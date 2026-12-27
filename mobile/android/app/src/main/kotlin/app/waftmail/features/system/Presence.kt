package app.waftmail.features.system

import android.app.Activity
import android.app.Application
import android.os.Bundle
import android.os.PowerManager
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import app.waftmail.stores.Launch
import app.waftmail.stores.app
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * What happens around the time the app is on the screen: it receives mail as soon as it is back and now and
 * then while it is away, and what the user did last is finished after they left.
 */
object Presence : Application.ActivityLifecycleCallbacks {
    /** The windows that can be seen. Android may tell of the end of one when the next is long there. */
    private val shown = HashSet<Activity>()
    var isOnScreen by mutableStateOf(false)
        private set

    /** On the screen, and the user is in it: nothing of the system stands in front. */
    var isInFront by mutableStateOf(false)
        private set
    private var leftAt = Long.MIN_VALUE / 2

    /** The mail code looks for mail by itself and keeps its connections open. That is not worth the power while nobody is there. */
    private val isWatching = MutableStateFlow(false)

    fun listen() {
        (app.context as Application).registerActivityLifecycleCallbacks(this)
        app.scope.launch { snapshotFlow { app.isReady && isOnScreen && !app.isOffline }.collectLatest { if (it) receive() } }
        app.scope.launch { if (app.isOpened()) isWatching.collect { runCatching { app.core.setResting(!it) } } }
    }

    // Leaving and coming back

    override fun onActivityStarted(activity: Activity) {
        shown += activity
        isOnScreen = true
        isWatching.value = true
        app.setInUse(true)
        lock.returnsToScreen()
        MailNotices.didReturn()
    }

    override fun onActivityResumed(activity: Activity) {
        isInFront = true
        lock.comesToFront()
        SignInCodes.showHeld()
    }

    override fun onActivityPaused(activity: Activity) {
        isInFront = false
    }

    /** The user turns to the recent apps, or to a window beside this one. From among the recent apps this one can be swiped away: it ends at once then. */
    fun turnsAway() {
        if (!app.isReady) return
        MailJob.receive()
        app.scope.launch {
            val (mail, changes) = app.left()
            if (mail > 0) Sending.start()
            if (mail + changes > 0) MailJob.finishSoon()
            Returning.look()
        }
    }

    override fun onActivityStopped(activity: Activity) {
        shown -= activity
        if (activity.isChangingConfigurations || shown.isNotEmpty()) return
        isOnScreen = false
        leftAt = SystemClock.elapsedRealtime()
        app.setInUse(false)
        lock.leavesScreen()
        if (!app.isReady) return
        app.scope.launch {
            MailNotices.remember()
            MailNotices.postUnsent()
            SignInCodes.tell()
            Returning.look()
            MailNotices.tidy()
            if (app.accounts.isNotEmpty() || app.isAwaitingPage) MailJob.finish()
            Arriving.offerShortcuts()
            waitForCodes()
            if (!isOnScreen) isWatching.value = false
        }
    }

    override fun onActivityCreated(activity: Activity, state: Bundle?) {}
    override fun onActivitySaveInstanceState(activity: Activity, state: Bundle) {}
    override fun onActivityDestroyed(activity: Activity) {}

    /**
     * Mail that came while the app was away. The connections did not survive that: a mailbox that still
     * tried an old one gets a second chance.
     */
    private suspend fun receive() {
        if (Launch.isDemo || runCatching { app.core.sync() }.isSuccess) return
        delay(1_500)
        for (status in app.syncStatuses.values.toList()) if (status.state == "error" && !status.needsReauth) runCatching { app.core.sync(status.accountId) }
    }

    // While it is away

    /** What the user did last reaches the servers; returns whether all of it has. */
    suspend fun finish(): Boolean {
        if (!app.isOpened()) return true
        // Android may have ended the app in the middle of its work and started it again for the rest.
        if (!isOnScreen) MailNotices.postUnsent()
        // Android ends a job after ten minutes and holds that against the app.
        val isSent = withTimeoutOrNull(540_000) { app.sendsOut() } ?: false
        waitForCodes()
        return isSent || isOnScreen
    }

    /** Whoever left for a page that mails a login code gets it as a notification. */
    private suspend fun waitForCodes() {
        val display = app.context.getSystemService(PowerManager::class.java)
        while (app.settings.signInNotch && !isOnScreen && display.isInteractive && SystemClock.elapsedRealtime() - leftAt < WAIT) delay(1_000)
        // The user may have to fetch a code from yet another app first.
        while (app.isAwaitingPage && !isOnScreen) delay(1_000)
    }

    /** A mailbox that cannot be reached now is tried again next time, without a word about it. */
    suspend fun receiveInBackground() {
        if (isOnScreen || !app.isOpened()) return
        // One slow server must not cost the news from the others.
        val sync = app.scope.async { runCatching { app.core.sync() } }
        withTimeoutOrNull(20_000) { sync.await() }
        tellNews()
        app.sendsOut()
    }

    /** Notifications of the mail that came, and of what was put off until now. */
    suspend fun tellNews() {
        if (isOnScreen || !app.isOpened()) return
        Returning.look()
        MailNotices.postArrivals()
        MailNotices.tidy()
    }

    /** How long a login code may take, in milliseconds. */
    private const val WAIT = 60_000
}
