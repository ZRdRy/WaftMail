package app.waftmail.features.reader

import app.waftmail.R
import app.waftmail.core.MessageDetail
import app.waftmail.core.ThreadChange
import app.waftmail.core.ThreadSummary
import app.waftmail.core.UnsubscribeOutcome
import app.waftmail.core.UnsubscribeWay
import app.waftmail.mail.MailLinks
import app.waftmail.stores.Composition
import app.waftmail.stores.Question
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.displayName
import app.waftmail.ui.text

/**
 * The mailing list a conversation came from, and how it lets the reader go: with one request, on a page of
 * its own, or by a message to it.
 */
class MailingList(private val message: MessageDetail, private val way: UnsubscribeWay) {
    /** Mail in the inbox is archived once its list was asked. */
    fun leave(thread: ThreadSummary, reader: Reader) {
        val title = text(R.string.unsubscribe_from, message.from.displayName)
        val go = { ask(thread, reader) }
        when (way) {
            UnsubscribeWay.OneClick ->
                app.toasts.ask(Question(title, text(R.string.waft_sends_the_unsubscribe_request_for), text(R.string.unsubscribe_and_archive), run = go))
            UnsubscribeWay.Page -> app.toasts.ask(Question(title, text(R.string.you_can_only_unsubscribe_from_this), text(R.string.open_unsubscribe_page), run = go))
            // Nothing leaves before the user sends it.
            UnsubscribeWay.Mail -> go()
        }
    }

    private fun ask(thread: ThreadSummary, reader: Reader) {
        val toasts = app.toasts
        val sender = message.from.displayName
        app.attempt {
            toasts.show(text(R.string.unsubscribing), R.drawable.ic_notifications_off, 30.0)
            val outcome = try {
                app.core.unsubscribe(message.id)
            } finally {
                toasts.finish()
            }
            when (outcome.kind) {
                UnsubscribeOutcome.Kind.Unsubscribed -> {
                    Haptic.success()
                    if (!thread.inInbox || thread.isTrash) return@attempt toasts.show(text(R.string.unsubscribed_from, sender), R.drawable.ic_notifications_off)
                    reader.leave { app.mail.archive(listOf(thread), quiet = true) }
                    toasts.show(text(R.string.unsubscribed_archived, sender), R.drawable.ic_notifications_off, 6.0) { app.mail.takeBack(ThreadChange.Archive, thread) }
                }
                UnsubscribeOutcome.Kind.OpenPage -> {
                    if (outcome.oneClickFailed) toasts.show(text(R.string.couldnt_unsubscribe_directly_finish_on_the), R.drawable.ic_error, 6.0)
                    MailLinks.open(outcome.url, "", message)
                }
                UnsubscribeOutcome.Kind.ComposeMail ->
                    app.router.compose(Composition.New(outcome.to, outcome.subject, outcome.body, message.accountId))
            }
        }
    }

    companion object {
        /**
         * From the latest message that says how to leave its list. Answers of the user's own that came after
         * it do not hide it.
         */
        suspend fun of(conversation: Conversation): MailingList? {
            for (message in conversation.messages.asReversed()) {
                if (message.isSent || message.isDraft || message.listUnsubscribe == null) continue
                val way = runCatching { app.core.unsubscribeWay(message) }.getOrNull() ?: continue
                // Junk must not learn that someone reads it.
                return if (message.isSpam && way != UnsubscribeWay.Page) null else MailingList(message, way)
            }
            return null
        }
    }
}
