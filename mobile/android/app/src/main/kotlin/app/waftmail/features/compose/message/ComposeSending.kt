package app.waftmail.features.compose.message

import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.ThreadChange
import app.waftmail.features.compose.ComposeDesk
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.message.ComposeModel.OriginalState
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.features.compose.message.ComposeModel.Stage
import app.waftmail.features.compose.page.chooseSender
import app.waftmail.features.compose.page.goTo
import app.waftmail.features.compose.page.show
import app.waftmail.features.compose.rules.Recipient
import app.waftmail.features.compose.rules.SendCheck
import app.waftmail.features.compose.rules.SendWarning
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.features.compose.text.plainText
import app.waftmail.stores.Question
import app.waftmail.stores.Route
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull

// Sending: first a look at the message, then into the outbox.

suspend fun ComposeModel.send() {
    if (phase != Phase.Ready || stage != Stage.Writing) return
    if (drafting.isWriting) return app.toasts.show(text(R.string.ai_is_still_writing_wait_or), R.drawable.ic_auto_awesome)
    commitTyped()
    if (everyone.isEmpty()) {
        Haptic.warning()
        shakes++
        return focus(Field.To)
    }
    val bad = everyone.firstOrNull { !it.isSendable }
    if (bad != null) {
        Haptic.warning()
        val words = if (bad.lacksEnding) text(R.string.lacks_an_ending_like_com_fix, bad.email) else text(R.string.isnt_a_complete_address_fix_it, bad.email)
        return app.toasts.show(words, R.drawable.ic_error)
    }
    // The mailbox it was begun in may be gone.
    val account = account ?: return chooseSender(app.accounts.filter { it.canSend })
    if (!account.canSend) return askAboutReceiveOnly(account)
    if (!canGo()) return
    stage = Stage.Checking
    val checked = request
    val warnings = try {
        warnings(account)
    } finally {
        stage = Stage.Writing
    }
    // What was written meanwhile has not been looked at.
    if (request != checked || drafting.isWriting || !canGo()) return
    if (warnings.isEmpty()) deliver() else show(warnings)
}

/** Whether nobody has closed its page, and the original and every file are there. It says what is missing. */
private fun ComposeModel.canGo(): Boolean {
    when {
        !ComposeDesk.isOpen(this) -> {}
        originalState == OriginalState.Loading -> app.toasts.show(text(R.string.still_fetching_the_original_try_again), R.drawable.ic_error)
        originalState is OriginalState.Failed -> app.toasts.show(text(R.string.couldnt_get_the_original_retry_or), R.drawable.ic_error)
        isReadingFiles -> app.toasts.show(text(R.string.still_loading_attachments_try_again_shortly), R.drawable.ic_attach_file)
        else -> return true
    }
    return false
}

private fun ComposeModel.askAboutReceiveOnly(account: Account) {
    val others = app.accounts.filter { it.canSend && it.id != account.id }
    val other = {
        showsAllFields = true
        if (others.size == 1) setAccount(others[0].id) else chooseSender(others)
    }
    app.toasts.ask(
        Question(
            text(R.string.this_mailbox_only_receives_mail), text(R.string.sending_is_off_for_turn_it, account.email), text(R.string.turn_on_sending),
            other = if (others.isEmpty()) null else text(R.string.send_from_another_account) to other,
        ) { goTo(Route.Account(account.id)) },
    )
}

// The look before sending

private suspend fun ComposeModel.warnings(account: Account): List<SendWarning> {
    val words = editor.text.plainText
    val sending = SendCheck.Sending(account.email, everyone, subject, words, files.isNotEmpty())
    val warnings = SendCheck.warnings(openedCheck, sending, similarContacts())
    val lacksFile = files.isEmpty() && SendWarning.MissingAttachment !in warnings && HtmlText.trimmed(words).isNotEmpty() && seemsToLackAttachment(words)
    return if (lacksFile) warnings + SendWarning.MissingAttachment else warnings
}

/** Contacts named like the people the message goes to, to notice a slip after the `@`. */
private suspend fun ComposeModel.similarContacts(): List<Recipient> = everyone.flatMap { person ->
    runCatching { app.core.contacts("${person.email.substringBefore('@')}@") }.getOrDefault(emptyList()).map { Recipient(it.email, it.name) }
}

/** Asks the sorting model, if it is on and answers in time. */
private suspend fun ComposeModel.seemsToLackAttachment(words: String): Boolean = withTimeoutOrNull(2_500) {
    try {
        val config = app.core.decisionConfig()
        config.enabled && config.sendCheck && (app.core.checkDraft(subject, words) ?: 0.0) >= 0.7
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        false
    }
} ?: false

// Into the outbox

/** Not a part of the page, which may be closed meanwhile: what became of the message has to be known. */
suspend fun ComposeModel.deliver() {
    if (isLeaving || !canGo()) return
    pause?.cancel()
    stage = Stage.Queueing
    val message = request.copy(subject = HtmlText.trimmed(subject).ifEmpty { text(R.string.no_subject) })
    val queued = try {
        lane.withLock { app.core.queueSend(message, app.settings.sendDelaySeconds) }
    } catch (error: Exception) {
        stage = Stage.Writing
        app.toasts.show(error)
        return ComposeDesk.didStay(this)
    }
    stage = Stage.Sent
    id = queued.deliveryId
    hasDraft = true
    kept = message
    isHeldBack = false
    failure = null
    dropReplacedDraft()
    archiveAnswered()
    ComposeDesk.didSend(this, queued)
}

private suspend fun ComposeModel.archiveAnswered() {
    val id = threadId ?: return
    if (!app.settings.archiveAfterReply || inReplyTo == null) return
    val thread = runCatching { app.core.thread(id) }.getOrNull()?.summary?.takeIf { it.inInbox } ?: return
    archived = thread
    app.mail.archive(listOf(thread), quiet = true)
}

/** Takes the message back before it goes out. Returns `false` when it was too late. */
suspend fun ComposeModel.takeBack(deliveryId: String): Boolean {
    lane.withLock { app.core.undoSend(deliveryId) } ?: return false
    stage = Stage.Writing
    archived?.let { app.mail.takeBack(ThreadChange.Archive, it) }
    archived = null
    return true
}
