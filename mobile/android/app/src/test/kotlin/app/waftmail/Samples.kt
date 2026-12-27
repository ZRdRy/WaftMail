package app.waftmail

import app.waftmail.core.MessageDetail
import app.waftmail.core.Participant
import app.waftmail.core.ThreadSummary

/** A conversation and a letter as the mail code hands them over, with only what a test is about filled in. */
fun thread(id: String = "t", date: Long = 0, account: String = "a", category: String? = null, count: Int = 1, isDraft: Boolean = false, hasFiles: Boolean = false) =
    ThreadSummary(
        id = id, accountId = account, accountColor = "", accountEmail = "me@example.test", subject = "", snippet = "", participants = emptyList(), lastDate = date,
        messageCount = count, isUnread = true, isStarred = false, isAnswered = false, isImportant = false, inInbox = true, isArchived = false, isTrash = false,
        isSpam = false, isSent = false, isDraft = isDraft, hasAttachments = hasFiles, trackerCount = 0, labels = emptyList(), folderId = "f", needsReply = false,
        triageCategory = category,
    )

fun message(
    id: String = "m", from: String = "ana@example.test", date: Long = 0, isUnread: Boolean = true, isSent: Boolean = false, isDraft: Boolean = false,
    list: String? = null, replyTo: List<String>? = null, code: String? = null, state: String? = null,
) = MessageDetail(
    id = id, threadId = "t", accountId = "a", rfcMessageId = "", subject = "", snippet = "", from = Participant("", from),
    replyTo = replyTo?.map { Participant("", it) }, to = emptyList(), cc = emptyList(), bcc = emptyList(), date = date, isUnread = isUnread, isStarred = false,
    isAnswered = false, isSent = isSent, isDraft = isDraft, isSpam = false, htmlBody = "", textBody = "", trackerCount = 0, trackerVendors = emptyList(),
    otpCode = code, listUnsubscribe = list, attachments = emptyList(), localState = state,
)
