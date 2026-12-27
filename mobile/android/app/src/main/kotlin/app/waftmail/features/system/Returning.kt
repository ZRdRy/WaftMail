package app.waftmail.features.system

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.compose.runtime.snapshotFlow
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadQuery
import app.waftmail.stores.Launch
import app.waftmail.stores.app
import app.waftmail.ui.text
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** Brings mail that was put off back to the inbox when its time has come, and reminds of it: in the app, or with a notification. */
object Returning {
    /** When each conversation is due, as of the last look. The mail code brings them back as well, without saying so. */
    private var waiting = emptyMap<String, Long>()

    /** The time Android was asked to start the app at. */
    private var alarm: Long? = null
    private val line = Mutex()

    fun listen() {
        app.scope.launch {
            snapshotFlow { (app.isReady && Presence.isOnScreen) to app.mailRevision }.collectLatest { (isSeen, _) ->
                if (!isSeen) return@collectLatest
                // The pages load their mail first, and changes often come in numbers.
                delay(1_000)
                while (true) delay((look() ?: break) - System.currentTimeMillis())
            }
        }
    }

    /** Sees to what is due, and returns when the next is. */
    suspend fun look(): Long? = line.withLock {
        val query = ThreadQuery(folderRole = FolderRole.Snoozed, limit = 500)
        val times = (runCatching { app.core.threads(query) }.getOrNull() ?: return null).associate { it.id to (it.snoozeUntil ?: 0) }
        val now = System.currentTimeMillis()
        val due = (waiting + times).filterValues { it <= now }.keys
        waiting = times - due
        val next = waiting.values.minOrNull()
        if (next != alarm) wakeAt(next)
        // Whoever asked may have left meanwhile. The mail is back all the same.
        if (due.isNotEmpty()) withContext(NonCancellable) { bringBack(due) }
        next
    }

    private suspend fun bringBack(due: Set<String>) {
        if (runCatching { app.core.releaseSnoozes() }.isFailure) return
        app.mailChanged(due)
        val query = ThreadQuery(folderRole = FolderRole.Inbox, limit = due.size, threadIds = due.toList())
        val back = runCatching { app.core.threads(query) }.getOrNull().orEmpty()
        if (back.isEmpty()) return
        if (!Presence.isInFront || lock.isCovered) return MailNotices.postReturned(back)
        app.scope.launch {
            // What stands there now may be the only way to take something back.
            snapshotFlow { app.toasts.current == null }.first { it }
            val only = back.singleOrNull()
            app.toasts.show(text(R.string.snoozed_mail_is_back), R.drawable.ic_schedule, 6.0, text(R.string.open)) { app.open(only?.id, null, only?.accountId) }
        }
    }

    private fun wakeAt(time: Long?) {
        if (Launch.isDemo) return
        alarm = time
        val alarms = app.context.getSystemService(AlarmManager::class.java)
        fun wake(number: Int) = PendingIntent.getBroadcast(app.context, number, Intent(app.context, Alarm::class.java), PendingIntent.FLAG_IMMUTABLE)
        when {
            time == null -> for (number in 0..1) alarms.cancel(wake(number))
            Build.VERSION.SDK_INT < 31 || alarms.canScheduleExactAlarms() -> alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, time, wake(0))
            // Unless the user allows newer versions of Android to be exact, this may be ten minutes late, and an hour while the phone sleeps deeply.
            else -> {
                alarms.setWindow(AlarmManager.RTC_WAKEUP, time, 60_000, wake(0))
                alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, time, wake(1))
            }
        }
    }

    class Alarm : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val result = goAsync()
            SystemWork.listen()
            app.scope.launch {
                withTimeoutOrNull(8_000) { Presence.tellNews() }
                result.finish()
            }
        }
    }
}
