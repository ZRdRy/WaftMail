package app.waftmail.features.search

import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadChange
import app.waftmail.core.ThreadQuery
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app

/** The states of these pages for pictures and tests. */
object SearchScenes {
    suspend fun show(name: String): Boolean {
        val router = app.router
        when (name) {
            "search" -> {
                app.prefs.recentSearches = listOf("发票", "陈禾 评审", "灯塔")
                router.push(Route.Search())
            }
            "results" -> router.push(Route.Search("发票"))
            "todo" -> router.push(Route.Todos)
            "flow" -> router.present(SheetRoute.Flow)
            "flowread" -> {
                // Everything was read before.
                app.core.change(app.core.threads(ThreadQuery(folderRole = FolderRole.Inbox, onlyUnread = true)).map { it.id }, ThreadChange.Read)
                app.mailChanged()
                router.present(SheetRoute.Flow)
            }
            else -> return false
        }
        return true
    }
}
