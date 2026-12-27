package app.waftmail.shell

import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.KeyboardShortcutInfo
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.stores.AppModel
import app.waftmail.stores.Composition
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.Router
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Deed
import app.waftmail.ui.Deeds
import app.waftmail.ui.Shortcut
import app.waftmail.ui.menus
import app.waftmail.ui.pluralText
import app.waftmail.ui.text

/** What the keys of a keyboard do: what works on every page, and what the pages in view can do. */
object Commands {
    /** Whether the key was one of ours. */
    fun run(event: KeyEvent): Boolean {
        val shortcut = Shortcut.of(event) ?: return false
        val deed = of(shortcut) ?: return false
        deed.run()
        return true
    }

    private fun of(shortcut: Shortcut): Deed? {
        if (app.phase != AppModel.Phase.Ready || app.accounts.isEmpty() || app.toasts.question != null || menus.open != null || Pages.isCovered) return null
        val sheet = (app.router.front.lastOrNull() as? Router.Presented)?.sheet ?: return Deeds.of(shortcut) ?: everywhere(shortcut)
        // Going through the inbox has keys of its own, and a message is sent from the sheet it is written on. Everything else needs a page in front.
        return if (sheet == SheetRoute.Flow || shortcut == Shortcut.Send) Deeds.of(shortcut) else null
    }

    private fun everywhere(shortcut: Shortcut): Deed? = when (shortcut) {
        Shortcut.Compose -> Deed(text(R.string.compose_new_message)) { app.router.compose(Composition.New(from = app.scoped)) }
        Shortcut.Search -> Deed(text(R.string.search_mail)) { if (app.router.inView.none { it is Route.Search }) app.router.push(Route.Search()) }
        Shortcut.Receive -> Deed(text(R.string.check_mail_now), ::receive)
        Shortcut.Settings -> place(text(R.string.settings), Route.Settings(SettingsPage.Root))
        Shortcut.Inbox -> place(text(R.string.inbox), Route.Mails(MailList.Inbox))
        Shortcut.Starred -> place(text(R.string.word_starred), Route.Mails(MailList(FolderRole.Starred)))
        Shortcut.Later -> place(text(R.string.later), Route.Mails(MailList(FolderRole.Snoozed)))
        Shortcut.Todos -> place(text(R.string.to_dos), Route.Todos)
        else -> null
    }

    private fun place(name: String, route: Route) = Deed(name) { app.router.go(route) }

    private fun receive() {
        app.attempt {
            val count = app.refresh()
            app.toasts.show(if (count > 0) pluralText(R.plurals.new_messages_2, count, count) else text(R.string.no_new_mail), R.drawable.ic_refresh)
        }
    }

    /** For the list the system shows on a keyboard's own key for help. */
    fun listed(): KeyboardShortcutGroup {
        val infos = Shortcut.entries.mapNotNull { shortcut ->
            val name = of(shortcut)?.name ?: return@mapNotNull null
            if (shortcut.key == 0) return@mapNotNull KeyboardShortcutInfo(name, checkNotNull(shortcut.letter), 0)
            KeyboardShortcutInfo(name, shortcut.key, (if (shortcut.isPlain) 0 else KeyEvent.META_CTRL_ON) or if (shortcut.isShifted) KeyEvent.META_SHIFT_ON else 0)
        }
        return KeyboardShortcutGroup(text(R.string.mail), infos)
    }
}
