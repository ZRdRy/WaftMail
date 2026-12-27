package app.waftmail.features.system

import androidx.compose.runtime.snapshotFlow
import app.waftmail.stores.app
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** What works without a page: the lock, the notifications, the login codes, and receiving mail while the app is away. */
object SystemWork {
    private var isListening = false

    /** Once, from wherever Android started the app. */
    fun listen() {
        if (isListening) return
        isListening = true
        MailNotices.listen()
        SignInCodes.listen()
        Presence.listen()
        Returning.listen()
        app.scope.launch { snapshotFlow { app.lockRequests }.drop(1).collect { lock.lockNow() } }
    }
}
