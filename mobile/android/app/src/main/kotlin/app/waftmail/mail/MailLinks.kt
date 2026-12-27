package app.waftmail.mail

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import androidx.core.net.toUri
import app.waftmail.R
import app.waftmail.core.CoreText
import app.waftmail.core.MessageDetail
import app.waftmail.stores.Composition
import app.waftmail.stores.Question
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.text
import java.net.URLDecoder

/** Opens the links of a mail, after the mail code has had a look at where they lead. */
object MailLinks {
    /** [words]: those it stood behind. [isBeside]: in a window next to the mail, as far as the device has room for two. */
    fun open(address: String, words: String, message: MessageDetail, isBeside: Boolean = false) {
        val url = address.trim().toUri()
        when (url.scheme?.lowercase()) {
            null -> app.toasts.show(text(R.string.invalid_link_address), R.drawable.ic_error)
            "mailto" -> {
                val letter = Letter.read(address.trim()) ?: return
                app.router.compose(Composition.New(letter.people, letter.subject, letter.text, message.accountId))
            }
            "http", "https" -> app.attempt {
                val warning = app.core.linkWarning(message.id, address, words) ?: return@attempt show(url, isBeside)
                val host = runCatching { app.core.linkPreview(address).host }.getOrNull() ?: url.host ?: address
                Haptic.warning()
                app.toasts.ask(
                    Question(
                        text(R.string.open_this_link), text(R.string.website, CoreText.localized(warning), host), text(R.string.open_anyway), isDestructive = true,
                    ) { show(url, isBeside) },
                )
            }
        }
    }

    /** Hands an address to the reader's browser. */
    fun show(url: Uri, isBeside: Boolean = false) {
        val intent = Intent(Intent.ACTION_VIEW, url.normalizeScheme()).addCategory(Intent.CATEGORY_BROWSABLE).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        if (isBeside) intent.addFlags(Intent.FLAG_ACTIVITY_LAUNCH_ADJACENT)
        try {
            app.context.startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            app.toasts.show(text(R.string.no_app_can_open_this_link), R.drawable.ic_error)
        }
    }

    /**
     * What a link such as `mailto:ana@example.com?subject=…` wants written. It may only fill in what the
     * reader then sees: whoever else it names, or a file it would attach, is left out.
     */
    data class Letter(val people: List<String> = emptyList(), val subject: String = "", val text: String = "") {
        companion object {
            fun read(address: String): Letter? {
                if (!address.startsWith("mailto:", ignoreCase = true)) return null
                val rest = address.substring(7).substringBefore('#')
                val fields = rest.substringAfter('?', "").split('&').map { decoded(it.substringBefore('=')) to decoded(it.substringAfter('=', "")) }
                fun values(name: String) = fields.filter { it.first.equals(name, ignoreCase = true) }.map { it.second }
                return Letter(
                    (listOf(decoded(rest.substringBefore('?'))) + values("to")).flatMap { it.split(',') }.map(String::trim).filter(String::isNotEmpty),
                    values("subject").firstOrNull().orEmpty(),
                    values("body").firstOrNull().orEmpty().replace("\r\n", "\n"),
                )
            }

            private fun decoded(words: String) = runCatching { URLDecoder.decode(words.replace("+", "%2B"), "UTF-8") }.getOrDefault(words)
        }
    }
}
