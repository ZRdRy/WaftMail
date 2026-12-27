package app.waftmail.features.system

import app.waftmail.core.AppSettings
import app.waftmail.core.MessageDetail
import app.waftmail.core.ThreadDetail
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.Prefs

/** A letter to tell about: the latest message of a conversation. */
data class Letter(val thread: ThreadSummary, val message: MessageDetail, val code: String? = message.otpCode, val hasSignInLink: Boolean = false) {
    /** Somebody is waiting for it to sign in. */
    val isSignIn get() = code != null || hasSignInLink

    /**
     * From a person rather than a system or a mailing list. The sorting model knows best; without it, the
     * same signs count that the mail code goes by.
     */
    val isPersonal: Boolean
        get() = when {
            isSignIn -> false
            thread.triageCategory != null -> thread.triageCategory == "people"
            else -> message.listUnsubscribe.isNullOrEmpty() && !isAutomated(message.from.email)
        }

    /** An answer goes to the sender, who is all that the notification shows. */
    val canBeAnswered get() = isPersonal && message.replyTo.orEmpty().all { it.email.equals(message.from.email, ignoreCase = true) }

    /** Login codes and links have a switch of their own; only a silenced mailbox keeps them quiet. */
    fun isWanted(scope: Prefs.NotifyScope, settings: AppSettings): Boolean = when {
        scope == Prefs.NotifyScope.None -> false
        isSignIn && settings.signInNotch -> true
        else -> settings.newMailNotifications && (scope == Prefs.NotifyScope.All || isSignIn || isPersonal)
    }

    companion object {
        fun of(detail: ThreadDetail, onlyUnread: Boolean = true): Letter? =
            detail.messages.filter { (it.isUnread || !onlyUnread) && !it.isSent && !it.isDraft && !it.isSpam }.maxByOrNull { it.date }?.let { Letter(detail.summary, it) }

        private val Automated = listOf(
            "noreply", "donotreply", "notification", "notifications", "notify", "mailerdaemon", "postmaster", "bounce", "bounces", "alert", "alerts",
            "newsletter", "automated",
        )

        private fun isAutomated(address: String): Boolean {
            val name = address.substringBefore('@').lowercase().filter { it in 'a'..'z' || it in '0'..'9' }
            return Automated.any { name.startsWith(it) || name.endsWith(it) }
        }

        /** What a stranger wrote, on one line and not too long, without the invisible characters that can turn text around. */
        fun line(words: String, limit: Int): String {
            val visible = StringBuilder(words.length)
            for (sign in words.codePoints()) when {
                Character.isWhitespace(sign) || Character.isSpaceChar(sign) -> if (visible.isNotEmpty() && !visible.endsWith(' ')) visible.append(' ')
                Character.getType(sign) == Character.CONTROL.toInt() || Character.getType(sign) == Character.FORMAT.toInt() && sign != JOINER -> {}
                else -> visible.appendCodePoint(sign)
            }
            val line = visible.trimEnd().toString()
            return if (line.codePointCount(0, line.length) <= limit) line else line.substring(0, line.offsetByCodePoints(0, limit - 1)) + "…"
        }

        /** Holds the parts of an emoji together. */
        private const val JOINER = 0x200d
    }
}
