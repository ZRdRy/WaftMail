package app.waftmail.features.mailbox

import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadChange
import app.waftmail.core.ThreadQuery
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.Router
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import java.util.UUID
import kotlinx.coroutines.delay

/** Opens one state of the lists or of the mailboxes page, for tests and screenshots. */
object MailboxScenes {
    suspend fun show(name: String): Boolean {
        val router = app.router
        val role = FolderRole.entries.firstOrNull { it.id == name && it != FolderRole.Label }
        when (name) {
            "inbox" -> router.show(listOf(Route.Mails(MailList.Inbox)))
            "peek", "pick", "unread", "otp", "far", "swipe" -> prepare(name)
            "offline" -> app.goOffline()
            "compact" -> app.updateSettings { it.copy(listDensity = "list") }
            "boxes" -> router.show(emptyList())
            "label" -> app.labels().firstOrNull()?.let { router.show(listOf(Route.Mails(MailList(FolderRole.Label, it.id)))) }
            "scoped" -> app.scoped = app.accounts.firstOrNull { it.needsReauth }?.id
            "snooze" -> app.sample("评审")?.let { router.present(SheetRoute.Snooze(listOf(it))) }
            "move" -> app.sample("评审")?.let { router.present(SheetRoute.Move(listOf(it))) }
            "movefolder" -> app.sample("评审")?.let {
                router.present(SheetRoute.Move(listOf(it)))
                delay(900)
                router.present(SheetRoute.NewFolder(it.accountId, threads = listOf(it)))
            }
            "folder" -> app.labels().firstOrNull()?.let {
                router.show(emptyList())
                router.present(SheetRoute.EditFolder(it))
            }
            "newfolder" -> app.labels().firstOrNull()?.let {
                router.show(emptyList())
                router.present(SheetRoute.NewFolder(it.accountId))
            }
            "empty" -> {
                app.core.change(app.core.threads(ThreadQuery(folderRole = FolderRole.Inbox)).map { it.id }, ThreadChange.Archive)
                app.mailChanged()
            }
            "dock", "docks" -> router.docked = (if (name == "dock") listOf("周三的访谈") else listOf("明年续租的事", "周三的访谈")).map { title ->
                val id = UUID.randomUUID().toString()
                Router.Docked(id, title, "给 苏黎", {}) { router.docked = router.docked.filter { it.id != id } }
            }
            else -> if (role != null) router.show(listOf(Route.Mails(MailList(role)))) else return false
        }
        return true
    }

    /** Brings the inbox into a state once its mail is there. */
    private suspend fun prepare(name: String) {
        val page = app.router.memory(Route.Mails(MailList.Inbox)) { ListPage(MailList.Inbox) }
        while (page.store.phase == MailListStore.Phase.Loading) delay(20)
        fun find(words: String) = page.store.threads.firstOrNull { words in it.subject }
        when (name) {
            "pick" -> for (words in listOf("包裹", "冷启动", "Q1")) find(words)?.let { page.pick(it.id) }
            "unread" -> page.store.show(MailListStore.Filter.Unread)
            "far" -> {
                delay(400)
                page.scroll.scrollToItem(8)
            }
            "swipe" -> {
                delay(400)
                val density = page.pull.density
                page.swiping.begin((find("春季") ?: page.store.threads[1]).id, 400 * density.density)
                page.swiping.drag(-180 * density.density, density)
                page.swiping.release(0f, density)
            }
            "peek" -> page.store.threads.firstOrNull()?.let { page.menuRow = it.id }
            "otp" -> {
                val fetch = page.pull.fetch
                page.pull.fetch = {
                    app.core.demoReceive()
                    fetch()
                    PullToFetch.Outcome.Received(1)
                }
                delay(400)
                page.pull.startFromMenu()
            }
        }
    }
}
