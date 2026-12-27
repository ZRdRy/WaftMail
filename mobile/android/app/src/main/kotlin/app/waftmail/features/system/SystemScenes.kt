package app.waftmail.features.system

import androidx.compose.runtime.snapshotFlow
import app.waftmail.stores.app
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first

/** The states of these parts for pictures and tests. */
object SystemScenes {
    suspend fun show(name: String): Boolean {
        when (name) {
            "otp" -> runCatching { app.core.demoReceive() }
            "facelock" -> lock.lockNow()
            "lockscreen" -> {
                // Allow notifications and leave the app: they come a moment later.
                snapshotFlow { Presence.isOnScreen }.first { !it }
                delay(2_000)
                for (words in listOf("包裹", "周五评审", "spring issue", "照片")) app.sample(words)?.let { MailNotices.post(it) }
                runCatching { app.core.demoReceive() }
            }
            else -> return false
        }
        return true
    }
}
