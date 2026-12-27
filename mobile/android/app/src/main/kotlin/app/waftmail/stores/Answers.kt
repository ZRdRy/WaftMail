package app.waftmail.stores

import app.waftmail.R
import app.waftmail.core.ComposeRequest
import app.waftmail.core.Delivery
import app.waftmail.core.MessageBody
import app.waftmail.core.MessageDetail
import app.waftmail.ui.displayName
import app.waftmail.ui.text

// Answering a message, from wherever it is on show.

fun AppModel.reply(message: MessageDetail, all: Boolean = false) =
    router.compose(Composition.Reply(message.threadId, message.id, all, message.isSpam))

fun AppModel.forward(message: MessageDetail) = router.compose(Composition.Forward(message.threadId, message.id, message.isSpam))

/** Goes on with a draft, unless it is on its way: opened, it would not go out any more. */
fun AppModel.continueWriting(draft: String) = attempt {
    val delivery = core.deliveries().firstOrNull { it.id == draft }
    when {
        delivery?.isLeaving == true -> toasts.show(text(R.string.waiting_to_be_sent_cant_be), R.drawable.ic_send)
        delivery?.state == Delivery.State.Uncertain -> toasts.ask(
            Question(text(R.string.this_may_already_have_been_sent), text(R.string.waft_couldnt_tell_whether_the_last), text(R.string.keep_editing)) {
                router.compose(Composition.Draft(draft, confirmUncertain = true))
            },
        )
        else -> router.compose(Composition.Draft(draft))
    }
}

/** Writes a sent message anew, with its people, words and files, apart from its conversation. */
fun AppModel.editAgain(message: MessageDetail) {
    // What was not delivered is still a draft of its own.
    if (message.localState != null && message.localState != "queued") {
        continueWriting(message.id)
        return
    }
    attempt {
        var body = MessageBody(message.htmlBody, message.textBody, emptyMap())
        if (body.htmlBody.isEmpty() && body.textBody.isEmpty()) message.bodyVersion?.let { core.body(message.id, it) }?.let { body = it }
        val hasFiles = message.attachments.isNotEmpty()
        if (hasFiles) toasts.show(text(R.string.preparing_the_original_attachments), R.drawable.ic_attach_file, 30.0)
        val files = try {
            if (hasFiles) core.forwardAttachments(message.id) else emptyList()
        } finally {
            if (hasFiles) toasts.finish()
        }
        router.compose(
            Composition.Restored(
                ComposeRequest(
                    accountId = message.accountId, to = message.to.map { it.email }, cc = message.cc.map { it.email }, bcc = message.bcc.map { it.email },
                    subject = message.subject, htmlBody = body.htmlBody, textBody = body.textBody, attachments = files,
                ),
            ),
        )
    }
}

/** Whether an address is one of the user's own. */
fun AppModel.isMine(email: String): Boolean = accounts.any { it.email.equals(email, ignoreCase = true) }

fun AppModel.sender(message: MessageDetail): String = if (message.isSent || isMine(message.from.email)) text(R.string.me) else message.from.displayName
