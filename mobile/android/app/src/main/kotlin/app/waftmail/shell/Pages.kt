package app.waftmail.shell

import android.content.Intent
import androidx.compose.runtime.Composable
import app.waftmail.BuildConfig
import app.waftmail.features.accounts.AccountPage
import app.waftmail.features.accounts.AccountScenes
import app.waftmail.features.accounts.AddMailboxSheet
import app.waftmail.features.accounts.BackupPage
import app.waftmail.features.accounts.FixAccountSheet
import app.waftmail.features.accounts.WelcomePage
import app.waftmail.features.compose.AiReplySheet
import app.waftmail.features.compose.ComposeDesk
import app.waftmail.features.compose.ComposeScenes
import app.waftmail.features.compose.ComposeSheet
import app.waftmail.features.mailbox.DropBoard
import app.waftmail.features.mailbox.FolderSheet
import app.waftmail.features.mailbox.ListPage
import app.waftmail.features.mailbox.MailListPage
import app.waftmail.features.mailbox.MailListStore
import app.waftmail.features.mailbox.MailboxScenes
import app.waftmail.features.mailbox.MailboxesPage
import app.waftmail.features.mailbox.MoveSheet
import app.waftmail.features.mailbox.SnoozeSheet
import app.waftmail.features.reader.AskSheet
import app.waftmail.features.reader.BilingualPage
import app.waftmail.features.reader.NothingOpen
import app.waftmail.features.reader.ReaderPage
import app.waftmail.features.reader.ReaderScenes
import app.waftmail.features.reader.SecuritySheet
import app.waftmail.features.search.FlowPage
import app.waftmail.features.search.SearchPage
import app.waftmail.features.search.SearchScenes
import app.waftmail.features.search.TodosPage
import app.waftmail.features.settings.ReleaseNotesSheet
import app.waftmail.features.settings.SettingsScenes
import app.waftmail.features.settings.SettingsScreen
import app.waftmail.features.system.Arriving
import app.waftmail.features.system.Presence
import app.waftmail.features.system.SystemLayers
import app.waftmail.features.system.SystemScenes
import app.waftmail.features.system.SystemWork
import app.waftmail.features.system.lock
import app.waftmail.stores.AppModel
import app.waftmail.stores.Launch
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.SheetSize
import app.waftmail.stores.app
import kotlinx.coroutines.launch

/**
 * Which composable shows which page. The areas of the app (packages below `features`) know nothing of
 * each other: they open pages through the router, and only this file names them.
 */
object Pages {
    @Composable fun Mailboxes() = MailboxesPage()

    @Composable fun Page(route: Route) = when (route) {
        is Route.Mails -> MailListPage(route.list)
        is Route.Letter -> ReaderPage(route.ref)
        is Route.Search -> SearchPage(route.query)
        Route.Todos -> TodosPage()
        is Route.Account -> AccountPage(route.id)
        is Route.Settings -> if (route.page == SettingsPage.Backup) BackupPage() else SettingsScreen(route.page)
    }

    /** Beside a list that nothing was opened from yet. */
    @Composable fun NothingOpen(beside: Route?) =
        if (beside == Route.Settings(SettingsPage.Root)) SettingsScreen(SettingsPage.General) else NothingOpen()

    /** Over the page beside the lists, while mail is dragged there. */
    @Composable fun Board() = DropBoard()

    @Composable fun Sheet(route: SheetRoute) = when (route) {
        is SheetRoute.Own -> route.content()
        is SheetRoute.Snooze -> SnoozeSheet(route.threads)
        is SheetRoute.Move -> MoveSheet(route.threads)
        is SheetRoute.EditFolder -> FolderSheet(route.folder, route.folder.accountId, route.folder.name)
        is SheetRoute.NewFolder -> FolderSheet(null, route.accountId, route.name, route.threads)
        is SheetRoute.Security -> SecuritySheet(route.message)
        is SheetRoute.Ask -> AskSheet(route.threadId, route.messageId, route.quote)
        is SheetRoute.AiReply -> AiReplySheet(route.threadId, route.messageId)
        is SheetRoute.Compose -> ComposeSheet(route.composition)
        is SheetRoute.AddMailbox -> AddMailboxSheet(route.start)
        is SheetRoute.FixAccount -> FixAccountSheet(route.id)
        SheetRoute.ReleaseNotes -> ReleaseNotesSheet()
        SheetRoute.Flow -> FlowPage()
        is SheetRoute.Bilingual -> BilingualPage(route.ref, route.messageId)
    }

    fun size(route: SheetRoute): SheetSize = when (route) {
        is SheetRoute.Snooze, is SheetRoute.EditFolder, is SheetRoute.NewFolder, is SheetRoute.AiReply, is SheetRoute.Ask, is SheetRoute.FixAccount,
        SheetRoute.ReleaseNotes,
        -> SheetSize.Fitted
        is SheetRoute.Move, is SheetRoute.Security -> SheetSize.Medium
        is SheetRoute.Compose, is SheetRoute.AddMailbox -> SheetSize.Large
        SheetRoute.Flow, is SheetRoute.Bilingual -> SheetSize.Full
        is SheetRoute.Own -> route.size
    }

    /** In front of the pages, below the sheets. It comes by itself while there is no mailbox, and goes when there is one. */
    @Composable fun Welcome() {
        if (app.phase == AppModel.Phase.Ready) WelcomePage()
    }

    /** Above everything, sheets included. */
    @Composable fun Overlay() = SystemLayers()

    /** The mail is locked: nobody reads the pages, or does anything with them. */
    val isCovered get() = lock.isCovered

    fun uncover() = lock.unlock()

    /** Where the user is, for when Android ends the app and brings it back. */
    fun save(): String = app.router.save(ComposeDesk::again)
    fun restore(saved: String) = app.router.restore(saved)

    /** Goes where a notification, another app or the menu of the app's icon wants. */
    fun arrive(intent: Intent) = Arriving.take(intent)

    /** What became of mail that was sent, and what arrives, is told on every page from the start. */
    fun listen() {
        ComposeDesk.listen { Presence.isInFront && !isCovered }
        SystemWork.listen()
    }

    /** Something else has the user's attention, for a moment or for good. */
    fun turnAway() = Presence.turnsAway()

    /** The app opens with a list that fills itself once it can. Other pages count on what they show being there. */
    val canBuildEarly get() = app.router.presented.isEmpty() && app.router.path.all { it is Route.Mails && it.list.folderId == null }

    /** The page the app opens with has what it shows. */
    val isReady: Boolean
        get() {
            if (app.phase != AppModel.Phase.Ready) return app.phase is AppModel.Phase.Failed
            val route = app.router.path.lastOrNull() as? Route.Mails ?: return true
            return app.accounts.isEmpty() || app.router.memory(route) { ListPage(route.list) }.store.phase != MailListStore.Phase.Loading
        }

    /** Opens the state of a page a debug build was launched for, see [Launch]. */
    fun showScene() {
        if (!BuildConfig.HAS_DEMO) return
        val name = Launch.takeScene() ?: return
        app.scope.launch {
            MailboxScenes.show(name) || ReaderScenes.show(name) || ComposeScenes.show(name) || SearchScenes.show(name) || SettingsScenes.show(name) ||
                AccountScenes.show(name) || SystemScenes.show(name)
        }
    }
}
