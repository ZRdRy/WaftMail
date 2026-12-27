package app.waftmail.features.system

import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.Icon
import android.net.Uri
import androidx.annotation.DrawableRes
import androidx.core.content.IntentCompat
import androidx.core.graphics.createBitmap
import app.waftmail.MainActivity
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.mail.MailLinks
import app.waftmail.stores.Composition
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.app
import app.waftmail.ui.text
import kotlinx.coroutines.launch

/** Where the app is opened from outside: from a notification, the menu of its icon, a mail address, or with something to send. */
object Arriving {
    enum class Place {
        Mail, Drafts, Compose, Search;

        val intent: Intent get() = Intent(app.context, MainActivity::class.java).setAction("app.waftmail.$name")
    }

    fun take(intent: Intent) {
        when (intent.action) {
            Place.Mail.intent.action -> {
                val info = NoticeInfo.of(intent)
                lock.whenUnlocked {
                    app.open(info.thread, info.message, info.account)
                    if (info.thread != null && info.reply != null) app.router.compose(Composition.Reply(info.thread, info.message, text = info.reply, to = info.sender))
                }
            }
            Place.Drafts.intent.action -> lock.whenUnlocked { app.router.visit(Route.Mails(MailList(FolderRole.Drafts))) }
            Place.Search.intent.action -> withMail { app.router.visit(Route.Search()) }
            Place.Compose.intent.action -> withMail { app.router.compose(Composition.New()) }
            Intent.ACTION_SENDTO, Intent.ACTION_VIEW -> {
                val letter = MailLinks.Letter.read(intent.dataString.orEmpty()) ?: return
                withMail { app.router.compose(letter.filled(intent), isGuest = true) }
            }
            Intent.ACTION_SEND, Intent.ACTION_SEND_MULTIPLE -> withMail { app.router.compose(MailLinks.Letter().filled(intent), isGuest = true) }
        }
    }

    /** Without a mailbox there is nothing to write from or to search. */
    private fun withMail(go: () -> Unit) {
        app.scope.launch { if (app.isOpened() && app.accounts.isNotEmpty()) lock.whenUnlocked(go) }
    }

    /**
     * What another app gave besides the address. Whoever else it wants written to is left out: the user would
     * not notice. So is a file of this app's own, which the other one has no business with.
     */
    private fun MailLinks.Letter.filled(intent: Intent): Composition.New {
        val files = IntentCompat.getParcelableArrayListExtra(intent, Intent.EXTRA_STREAM, Uri::class.java)
            ?: listOfNotNull(IntentCompat.getParcelableExtra(intent, Intent.EXTRA_STREAM, Uri::class.java))
        return Composition.New(
            people + intent.getStringArrayExtra(Intent.EXTRA_EMAIL).orEmpty(),
            subject.ifEmpty { intent.getStringExtra(Intent.EXTRA_SUBJECT).orEmpty() },
            this.text.ifEmpty { intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString().orEmpty() },
            files = files.filter { it.scheme == "content" && it.authority?.substringAfterLast('@')?.startsWith(app.context.packageName) == false }.map(Uri::toString),
        )
    }

    // The menu of the app's icon

    /** What it holds now, so that the system is only told when that changes. */
    private var offered: List<String>? = null

    fun offerShortcuts() {
        val all = if (app.accounts.isEmpty()) emptyList() else listOf(Place.Compose to text(R.string.compose), Place.Search to text(R.string.search))
        val names = all.map { it.second }
        if (names == offered) return
        offered = names
        app.context.getSystemService(ShortcutManager::class.java).dynamicShortcuts = all.map { (place, name) ->
            ShortcutInfo.Builder(app.context, place.name).setShortLabel(name).setIntent(place.intent)
                .setIcon(Icon.createWithAdaptiveBitmap(picture(if (place == Place.Compose) R.drawable.ic_edit_square else R.drawable.ic_search))).build()
        }
    }

    /** An icon in the colour of the app on a ground of its own, as home screens want it. */
    private fun picture(@DrawableRes icon: Int): Bitmap {
        val side = (108 * app.context.resources.displayMetrics.density).toInt()
        val picture = createBitmap(side, side)
        val canvas = Canvas(picture)
        canvas.drawColor(app.context.getColor(R.color.shortcut))
        app.context.getDrawable(icon)?.mutate()?.run {
            setTint(app.context.getColor(R.color.brand))
            setBounds(side * 7 / 20, side * 7 / 20, side * 13 / 20, side * 13 / 20)
            draw(canvas)
        }
        return picture
    }
}
