package app.waftmail.features.compose.message

import android.net.Uri
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.ComposeRequest
import app.waftmail.core.CoreError
import app.waftmail.core.CoreText
import app.waftmail.core.Delivery
import app.waftmail.core.MessageDetail
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.message.ComposeModel.Kind
import app.waftmail.features.compose.message.ComposeModel.OriginalState
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.features.compose.rules.AddressRules
import app.waftmail.features.compose.rules.Recipient
import app.waftmail.features.compose.rules.ReplyFields
import app.waftmail.features.compose.rules.SendCheck
import app.waftmail.features.compose.text.ComposeBody
import app.waftmail.features.compose.text.HtmlCleaner
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.features.compose.text.KeptOriginal
import app.waftmail.features.compose.text.ReplyQuote
import app.waftmail.features.compose.text.RichText
import app.waftmail.stores.Composition
import app.waftmail.stores.app
import app.waftmail.ui.text
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

// How a message comes to the page: empty, as an answer, from the drafts, or taken back.

/** An earlier attempt to send the draft may have worked. */
private class Unsure : Exception()

/** The mail to answer or forward is not there any more. */
private fun Gone() = CoreError(text(R.string.could_not_find_the_original_message))

suspend fun ComposeModel.open(composition: Composition) {
    this.composition = composition
    phase = Phase.Opening
    kind = when (composition) {
        is Composition.New -> Kind.New
        is Composition.Reply, is Composition.AiReply -> Kind.Reply
        is Composition.Forward -> Kind.Forward
        is Composition.Draft -> Kind.Draft
        is Composition.Restored -> if (composition.request.inReplyTo == null) Kind.New else Kind.Reply
    }
    try {
        when (composition) {
            is Composition.New -> openNew(composition)
            is Composition.Reply -> openReply(composition)
            is Composition.Forward -> openAnswer(original(composition.threadId, composition.messageId, composition.spam) ?: throw Gone(), ReplyFields.Mode.Forward)
            is Composition.AiReply -> {
                val original = original(composition.threadId, composition.messageId) ?: throw Gone()
                openAnswer(original, if (composition.all) ReplyFields.Mode.ReplyAll else ReplyFields.Mode.Reply)
                drafting.reply(original.message, composition)
            }
            is Composition.Draft -> openDraft(composition.messageId, composition.confirmUncertain)
            is Composition.Restored -> {
                fill(composition.request)
                // One that was never a draft is a new message with something in it already.
                if (composition.request.draftId == null) isSigned = app.prefs.addsSignature else cameWithText = true
                finishOpening()
            }
        }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (unsure: Unsure) {
        phase = Phase.Unsure
    } catch (error: Exception) {
        phase = Phase.Failed(error.message.orEmpty())
    }
}

/** Opens it again after it failed, or although an earlier attempt to send it may have worked. */
fun ComposeModel.openAgain() {
    val last = composition ?: return
    val next = if (phase == Phase.Unsure && last is Composition.Draft) last.copy(confirmUncertain = true) else last
    app.scope.launch { open(next) }
}

private suspend fun ComposeModel.openNew(new: Composition.New) {
    this[Field.To] = new.to.flatMap(AddressRules::parse)
    subject = new.subject
    accountId = sender(new.from)
    isSigned = app.prefs.addsSignature
    put(new.text)
    if (this[Field.To].isEmpty()) lookup.loadFavourites()
    finishOpening()
    // Another app must not have the files of this one sent.
    attach(new.files.map(Uri::parse).filter { it.authority?.startsWith(app.context.packageName) != true })
}

private fun ComposeModel.finishOpening() {
    phase = Phase.Ready
    opened = request
    openedCheck = openedCheck.copy(account = account?.email.orEmpty())
    showsAllFields = this[Field.Cc].isNotEmpty() || this[Field.Bcc].isNotEmpty()
    app.scope.launch { learnNames() }
}

private fun ComposeModel.put(words: String) {
    cameWithText = HtmlText.trimmed(words).isNotEmpty()
    body = ComposeBody(if (cameWithText) RichText.plain(words) else RichText())
    editor.load(body.text)
}

/** The mailbox a new message goes out from: the wanted one, else the one chosen in the settings, else the one on screen. */
private fun sender(wanted: String?): String = sender(listOf(wanted, app.prefs.defaultFrom, app.scoped).mapNotNull(app::account), app.accounts)

/**
 * The first of the [choices], else the one of the [accounts] that was added first, wherever it stands among
 * them. One that only receives is passed over if another sends.
 */
internal fun sender(choices: List<Account>, accounts: List<Account>): String {
    val oldest = accounts.sortedBy { it.createdAt }
    val working = oldest.filter { !it.needsReauth } + oldest
    return (choices.firstOrNull { it.canSend } ?: working.firstOrNull { it.canSend } ?: choices.firstOrNull() ?: working.firstOrNull())?.id.orEmpty()
}

// Answers

/** The mail to answer or forward, with the conversation it is in. */
private class Original(val message: MessageDetail, val conversation: List<MessageDetail>)

/** Without the message itself, the latest of the conversation takes its place; of [sender], if that is known. */
private suspend fun original(thread: String, message: String?, spam: Boolean = false, sender: String? = null): Original? {
    val all = app.core.thread(thread, spam)?.messages.orEmpty()
    val found = all.firstOrNull { it.id == message } ?: ReplyFields.latest(all.filter { sender == null || it.from.email.equals(sender, ignoreCase = true) })
    return found?.let { Original(it, all) }
}

private suspend fun ComposeModel.openReply(reply: Composition.Reply) {
    val original = original(reply.threadId, reply.messageId, reply.spam, reply.to)
    if (original != null) return openAnswer(original, if (reply.all) ReplyFields.Mode.ReplyAll else ReplyFields.Mode.Reply, reply.text)
    if (reply.text.isEmpty()) throw Gone()
    // What was written already is worth more than the mail it answers.
    kind = Kind.New
    openNew(Composition.New(listOfNotNull(reply.to), text = reply.text))
}

private suspend fun ComposeModel.openAnswer(original: Original, mode: ReplyFields.Mode, words: String = "") {
    val message = original.message
    val account = app.account(message.accountId) ?: throw CoreError(text(R.string.the_original_messages_account_could_not))
    val fields = ReplyFields.of(message, mode, account.email, app.accounts.filter { it.id != account.id }.map { it.email })
    val names = original.conversation.flatMap { listOf(it.from) + it.to + it.cc + it.replyTo.orEmpty() }
        .filter { it.name.isNotEmpty() && it.name != it.email }.asReversed().associate { it.email.lowercase() to it.name }
    fun named(addresses: List<String>) = addresses.map { Recipient(it, names[it.lowercase()].orEmpty()) }

    accountId = account.id
    this[Field.To] = named(fields.to)
    this[Field.Cc] = named(fields.cc)
    subject = fields.subject
    inReplyTo = fields.answers
    references = fields.answers
    notice = fields.notice
    threadId = message.threadId
    isSigned = app.prefs.addsSignature
    put(words)
    if (mode == ReplyFields.Mode.Forward) {
        files = message.attachments.mapIndexed { at, file -> ComposeFile(file.filename, file.mimeType, file.size, awaited = at) }
    } else {
        openedCheck = SendCheck.Opened(recipients = everyone, isReply = true, notice = notice)
    }
    answered = message
    originalState = OriginalState.Loading
    finishOpening()
    fetchOriginal()
}

/** Brings in the text of the original and its files. They are usually on the phone. */
fun ComposeModel.fetchOriginal() {
    val message = answered ?: return
    originalState = OriginalState.Loading
    app.scope.launch {
        try {
            val quote = quote(message)
            asOpened { original = quote?.let(::KeptOriginal) }
            if (files.any { it.awaited != null }) {
                val copies = app.core.forwardAttachments(message.id)
                // One that was taken out meanwhile stays out.
                asOpened { files = files.map { if (it.awaited == null) it else ComposeFile(copies[it.awaited]).copy(id = it.id) } }
            }
            originalState = OriginalState.Settled
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            originalState = OriginalState.Failed(error.message.orEmpty())
        }
    }
}

private suspend fun ComposeModel.quote(message: MessageDetail): ReplyQuote? {
    val version = message.bodyVersion
    val isMissing = message.htmlBody.isEmpty() && message.textBody.isEmpty() && version != null
    val body = if (isMissing) app.core.body(message.id, version) ?: throw Gone() else null
    val whole = if (body == null) message else message.copy(htmlBody = body.htmlBody, textBody = body.textBody)
    val cleaner = if (kind == Kind.Forward) HtmlCleaner.forward else HtmlCleaner.quote
    return withContext(Dispatchers.Default) { ReplyQuote.of(whole, cleaner) }
}

/** Goes on without the original that could not be fetched. */
fun ComposeModel.leaveOriginalOut() {
    files = files.filter { it.awaited == null }
    originalState = OriginalState.Settled
}

/** Changes that are part of opening the message do not count as the writer's own. */
private fun ComposeModel.asOpened(change: () -> Unit) {
    val wasUntouched = isUntouched
    change()
    if (wasUntouched) opened = request
}

// Drafts

private suspend fun ComposeModel.openDraft(messageId: String, confirmUncertain: Boolean) {
    val sent = app.core.deliveries().firstOrNull { it.id == messageId }
    if (sent?.isLeaving == true) throw CoreError(text(R.string.waiting_to_be_sent_cant_be))
    if (sent?.state == Delivery.State.Uncertain && !confirmUncertain) throw Unsure()
    val request = app.core.editDraft(messageId, confirmUncertain) ?: throw CoreError(text(R.string.draft_not_found_it_may_have))
    fill(request)
    if (sent?.state == Delivery.State.Failed) failure = ComposeFailure(sent.date, CoreText.localized(sent.detail.orEmpty()))
    if (id != messageId) replacedDraft = messageId
    finishOpening()
    if (replacedDraft == null) {
        hasDraft = true
        kept = opened
    }
}

private fun ComposeModel.fill(request: ComposeRequest) {
    fun people(addresses: List<String>) = addresses.map { AddressRules.parse(it).firstOrNull() ?: Recipient(it) }
    request.draftId?.let { id = it }
    accountId = request.accountId
    this[Field.To] = people(request.to)
    this[Field.Cc] = people(request.cc)
    this[Field.Bcc] = people(request.bcc)
    // Sent or stored without one, it got these words in its place.
    subject = request.subject.takeIf { it != "(无主题)" && it != text(R.string.no_subject) }.orEmpty()
    inReplyTo = request.inReplyTo
    references = request.references
    threadId = request.threadId
    files = request.attachments.map(::ComposeFile)
    body = if (HtmlText.trimmed(request.htmlBody).isEmpty()) ComposeBody(RichText.plain(request.textBody)) else ComposeBody.of(request.htmlBody)
    original = body.original
    isSigned = body.signature != null
    editor.load(body.text)
    if (inReplyTo != null) openedCheck = SendCheck.Opened(recipients = everyone, isReply = true)
}

/** The names of people of whom only the address is known. */
private suspend fun ComposeModel.learnNames() {
    for (person in everyone) {
        if (person.name.isNotEmpty() || !person.isSendable) continue
        val known = runCatching { app.core.contacts(person.email) }.getOrNull()?.firstOrNull { it.email.lowercase() == person.id } ?: continue
        if (known.name.isNotEmpty()) replace(person, Recipient(person.email, known.name))
    }
}
