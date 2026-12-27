package app.waftmail.features.system

import app.waftmail.stores.AppModel
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.ThreadRef
import kotlinx.coroutines.delay

val AppModel.isReady get() = phase == AppModel.Phase.Ready

/** Waits for the mailbox to be open, and opens it where the app runs without its pages. False when it cannot be opened. */
suspend fun AppModel.isOpened(): Boolean {
    start().join()
    return isReady
}

/** Goes to a conversation from outside the pages, over whatever is open; without one, to the inbox. */
fun AppModel.open(thread: String?, message: String?, account: String?) {
    if (thread != null) return router.visit(Route.Letter(ThreadRef(thread, messageId = message)))
    if (scoped != null && account != null && scoped != account) scoped = null
    router.visit(Route.Mails(MailList.Inbox))
}

/** Letters and changes of the user's that have not reached the servers yet. */
suspend fun AppModel.left(): Pair<Int, Int> =
    (runCatching { core.outboxCount() }.getOrNull() ?: 0) to (runCatching { core.leavingChanges() }.getOrNull() ?: 0)

/** Waits until what the user did has reached the servers, as far as it does right now. Whether all of it has. */
suspend fun AppModel.sendsOut(): Boolean {
    var last = 0 to 0
    var changedAt = System.nanoTime()
    while (!isOffline) {
        val left = left()
        if (left == 0 to 0) return true
        if (left != last) {
            last = left
            changedAt = System.nanoTime()
        }
        // What a server refuses for now stays in line. Mail to send is worth all the time there is.
        if (left.first == 0 && System.nanoTime() - changedAt > 10_000_000_000) return false
        delay(400)
    }
    return false
}
