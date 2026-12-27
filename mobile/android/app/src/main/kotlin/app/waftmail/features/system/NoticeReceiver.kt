package app.waftmail.features.system

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.widget.Toast
import androidx.annotation.DrawableRes
import androidx.core.app.NotificationCompat.Action
import androidx.core.app.RemoteInput
import androidx.core.text.htmlEncode
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.ComposeRequest
import app.waftmail.core.CoreError
import app.waftmail.core.MessageDetail
import app.waftmail.core.ThreadChange
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.ui.text
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** The buttons of a notification. [meaning]: for watches and cars. */
enum class NoticeAction(@param:DrawableRes val icon: Int, val meaning: Int) {
    Reply(R.drawable.ic_reply, Action.SEMANTIC_ACTION_REPLY),
    Archive(R.drawable.ic_archive, Action.SEMANTIC_ACTION_ARCHIVE),
    Read(R.drawable.ic_mark_email_read, Action.SEMANTIC_ACTION_MARK_AS_READ),
    Copy(R.drawable.ic_content_copy, Action.SEMANTIC_ACTION_NONE);

    val title: String
        get() = when (this) {
            Reply -> text(R.string.reply)
            Archive -> text(R.string.archive_2)
            Read -> text(R.string.mark_as_read)
            Copy -> text(R.string.copy_code)
        }

    companion object {
        /** Where the system puts what was written in the notification. */
        const val WORDS = "words"
    }
}

/** What a notification carries besides its text. */
data class NoticeInfo(
    val account: String? = null, val thread: String? = null, val message: String? = null,
    /** The address of the sender, the only one an answer goes to. */
    val sender: String? = null, val code: String? = null,
    /** Only in the one about an answer that was not sent. */
    val reply: String? = null,
) {
    /** Android keeps one of each kind for a name, and gives a later one of the same name to the earlier notification as well. */
    fun on(intent: Intent): Intent = intent.setIdentifier("$account $thread $message $reply").putExtra("account", account).putExtra("thread", thread)
        .putExtra("message", message).putExtra("sender", sender).putExtra("code", code).putExtra("reply", reply)

    companion object {
        fun of(intent: Intent) = NoticeInfo(
            intent.getStringExtra("account"), intent.getStringExtra("thread"), intent.getStringExtra("message"), intent.getStringExtra("sender"),
            intent.getStringExtra("code"), intent.getStringExtra("reply"),
        )
    }
}

/** Does what the user chooses in a notification, also when Android started the app only for that. */
class NoticeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = NoticeAction.entries.firstOrNull { it.name == intent.action } ?: return
        val info = NoticeInfo.of(intent)
        val words = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(NoticeAction.WORDS)?.toString().orEmpty()
        val result = goAsync()
        SystemWork.listen()
        app.scope.launch {
            try {
                // Android allows ten seconds. What reaches the server later is the job's to do.
                withTimeoutOrNull(8_000) { perform(action, info, words) }
                MailJob.finish()
            } finally {
                result.finish()
            }
        }
    }

    private suspend fun perform(action: NoticeAction, info: NoticeInfo, words: String) {
        if (action == NoticeAction.Copy && info.code != null) {
            Clipboard.putCode(info.code)
            // Newer versions of Android show themselves what was copied.
            if (Build.VERSION.SDK_INT < 33) Toast.makeText(app.context, text(R.string.code_copied), Toast.LENGTH_SHORT).show()
        }
        val thread = info.thread ?: return
        MailNotices.remove(setOf(thread))
        if (action == NoticeAction.Reply && words.isNotBlank() && !isInLine(words, info, thread) || !app.isOpened()) return
        when (action) {
            NoticeAction.Copy -> SignInCodes.settle(thread)
            NoticeAction.Archive -> change(thread, ThreadChange.Archive)
            NoticeAction.Read -> change(thread, ThreadChange.Read)
            NoticeAction.Reply -> {
                change(thread, ThreadChange.Read)
                if (app.settings.archiveAfterReply) change(thread, ThreadChange.Archive)
            }
        }
        MailNotices.tidy()
    }

    private suspend fun change(thread: String, change: ThreadChange) {
        runCatching { app.core.change(listOf(thread), change) }
        app.mailChanged(setOf(thread))
    }

    /** Puts the answer in line to be sent. Whatever keeps it from that, also when time is up, a notification brings the words back. */
    private suspend fun isInLine(words: String, info: NoticeInfo, thread: String): Boolean {
        var isInLine = false
        try {
            if (!app.isOpened()) return false
            val messages = app.core.thread(thread)?.messages.orEmpty()
            // The message may have a new id since then. Nobody but its sender gets the answer.
            val message = messages.firstOrNull { it.id == info.message }
                ?: messages.lastOrNull { !it.isSent && !it.isDraft && it.from.email.equals(info.sender, ignoreCase = true) } ?: return false
            val answer = answer(message, words, app.account(message.accountId) ?: return false)
            withContext(NonCancellable) {
                app.core.queueSend(answer, delay = 0)
                isInLine = true
            }
        } catch (_: CoreError) {
        } finally {
            if (!isInLine) MailNotices.postLost(words, info)
        }
        return isInLine
    }

    /** A short answer to the sender alone, without a quote. */
    private fun answer(message: MessageDetail, words: String, from: Account): ComposeRequest {
        val signature = if (app.prefs.addsSignature) from.signature.orEmpty() else ""
        val html = words.split('\n').joinToString("") { "<p>${it.htmlEncode().ifEmpty { "<br>" }}</p>" }
        val signed = "<br/><br/><div style=\"color:#6e6e73;font-size:13px;\">${signature.htmlEncode().replace("\n", "<br/>")}</div>"
        return ComposeRequest(
            accountId = from.id, to = listOf(message.from.email), cc = emptyList(), bcc = emptyList(),
            subject = if (message.subject.startsWith("re:", ignoreCase = true)) message.subject else "Re: ${message.subject}",
            htmlBody = if (signature.isEmpty()) html else html + signed, textBody = if (signature.isEmpty()) words else "$words\n\n$signature",
            inReplyTo = message.rfcMessageId, references = message.rfcMessageId, threadId = message.threadId, attachments = emptyList(),
        )
    }
}
