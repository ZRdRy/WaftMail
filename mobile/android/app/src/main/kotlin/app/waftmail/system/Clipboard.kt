package app.waftmail.system

import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import android.os.PersistableBundle
import android.os.SystemClock
import app.waftmail.stores.app
import kotlin.math.abs
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The clipboard. Login codes leave it when they are no longer good. */
object Clipboard {
    /** How long a code is good for, as a rule. */
    const val CODE_LIFETIME = 600_000L
    private const val NAME = "Waft"

    /** [stamp]: when it was put there. [goesAnyway]: also if something else may lie there by then. */
    private class Secret(val stamp: Long, val until: Long, val goesAnyway: Boolean)

    private val manager get() = app.context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
    private var secret: Secret? = null
    private var forgetting: Job? = null

    /** When the words on it came there; `null` without any. It does not look at them: the system would tell the user. */
    val stamp: Long? get() = manager.primaryClipDescription?.takeIf { it.hasMimeType("text/*") }?.timestamp

    fun read(): String? = manager.primaryClip?.getItemAt(0)?.coerceToText(app.context)?.toString()

    fun put(words: String) = set(words, isSecret = false)

    fun putCode(code: String) = putSecret(code, CODE_LIFETIME, goesAnyway = false)

    /** What opens every mailbox at once. */
    fun putKey(key: String, lifetime: Long) = putSecret(key, lifetime, goesAnyway = true)

    private fun putSecret(words: String, lifetime: Long, goesAnyway: Boolean) {
        set(words, isSecret = true)
        secret = Secret(System.currentTimeMillis(), SystemClock.elapsedRealtime() + lifetime, goesAnyway)
        forgetting = app.scope.launch {
            delay(lifetime)
            tidy()
        }
    }

    /** Takes a secret away whose time is up. Only an app in front can see whether it is still there: this is called again then. */
    fun tidy() {
        val old = secret?.takeIf { it.until <= SystemClock.elapsedRealtime() } ?: return
        val there = manager.primaryClipDescription
        if (there == null && !old.goesAnyway) return
        if (there == null || there.label == NAME && abs(there.timestamp - old.stamp) < 1_000) manager.clearPrimaryClip()
        secret = null
    }

    private fun set(words: String, isSecret: Boolean) {
        forgetting?.cancel()
        secret = null
        val clip = ClipData.newPlainText(NAME, words)
        if (isSecret) {
            // The phone shows no picture of it.
            val key = if (Build.VERSION.SDK_INT >= 33) ClipDescription.EXTRA_IS_SENSITIVE else "android.content.extra.IS_SENSITIVE"
            clip.description.extras = PersistableBundle().apply { putBoolean(key, true) }
        }
        manager.setPrimaryClip(clip)
    }
}
