package app.waftmail.features.mailbox

import androidx.compose.runtime.Immutable
import app.waftmail.R
import app.waftmail.core.Folder
import app.waftmail.core.FolderRole
import app.waftmail.core.Participant
import app.waftmail.core.ThreadSummary
import app.waftmail.ui.DateText
import app.waftmail.ui.displayName
import app.waftmail.ui.listed
import app.waftmail.ui.orBlankDraft
import app.waftmail.ui.pluralText
import app.waftmail.ui.text
import app.waftmail.ui.title

/** One line of a list. */
@Immutable
sealed interface ListLine {
    val id: String

    /** Rows that need other parts are made anew instead of being changed into each other. */
    val kind: String

    /** The heading of a day. */
    data class Heading(val title: String) : ListLine {
        override val id = "day:$title"
        override val kind get() = "day"
    }

    /** A conversation. [isLast]: the last one under its heading has no line below it. */
    data class Mail(val row: RowModel, val isLast: Boolean = false) : ListLine {
        override val id get() = row.thread.id
        override val kind get() = if (row.chips.isEmpty()) MAIL[0] else MAIL[1]
    }

    companion object {
        /** The kinds of rows with mail. */
        val MAIL = listOf("mail", "chips")
    }
}

/** What a row shows, worked out once when its mail changes and not while the list scrolls. */
@Immutable
data class RowModel(
    val thread: ThreadSummary, val role: FolderRole, val detail: RowDetail?,
    /** Whose name and picture stand at the front. */
    val person: Participant, val who: String,
    /** Messages in the conversation, when that is worth a number. */
    val count: Int?, val title: String, val preview: String, val time: String, val chips: List<RowChip>,
) {
    /** Everything the row says, as one sentence for TalkBack. */
    val spoken: String
        get() = buildList {
            if (thread.isUnread) add(text(R.string.word_unread))
            add(who)
            if (count != null) add(text(R.string.text_2, count))
            add(title)
            if (thread.securityRisk == "danger") add(text(R.string.risky))
            if (thread.securityRisk == "caution") add(text(R.string.needs_checking))
            if (preview.isNotEmpty()) add(preview)
            for (chip in chips) add(chip.spoken)
            if (thread.isStarred) add(text(R.string.starred))
            if (thread.isAnswered) add(text(R.string.replied))
            add(time)
        }.joinToString(", ")

    companion object {
        fun of(thread: ThreadSummary, role: FolderRole, detail: RowDetail?, labels: LabelIndex, folderId: String?, now: Long): RowModel {
            val recipients = when (role) {
                FolderRole.Drafts -> detail?.recipients.orEmpty()
                FolderRole.Sent -> thread.participants
                else -> emptyList()
            }
            val names = recipients.take(4).map { it.displayName }
            // The other side, also in a conversation the user started.
            val other = thread.participants.firstOrNull { !it.email.equals(thread.accountEmail, ignoreCase = true) } ?: thread.participants.firstOrNull() ?: Nobody
            return RowModel(
                thread, role, detail,
                person = when (role) {
                    FolderRole.Drafts -> recipients.firstOrNull() ?: Nobody
                    FolderRole.Sent -> recipients.firstOrNull() ?: Participant("", thread.accountEmail)
                    else -> other
                },
                who = when (role) {
                    FolderRole.Drafts -> if (detail == null) "" else names.listed.ifEmpty { text(R.string.no_recipients_yet) }
                    FolderRole.Sent -> if (names.isEmpty()) text(R.string.recipients_not_shown) else text(R.string.to_2, names.listed)
                    else -> other.displayName.ifEmpty { text(R.string.unknown_sender) }
                },
                count = thread.messageCount.takeIf { it > 1 && role != FolderRole.Sent && role != FolderRole.Drafts },
                title = thread.title,
                preview = thread.snippet.orBlankDraft,
                time = DateText.short(thread.lastDate, now),
                chips = RowChip.all(thread, detail, labels, folderId, now),
            )
        }

        private val Nobody = Participant("", "")
    }
}

/** The small labels under a row. */
@Immutable
sealed interface RowChip {
    data class Code(val code: String) : RowChip

    /** What became of sending a draft. */
    data class State(val delivery: RowDetail.Delivery) : RowChip
    data class Wake(val time: String) : RowChip

    /** Files whose names are still being read. */
    data object Files : RowChip
    data class File(val name: String) : RowChip
    data class More(val count: Int) : RowChip
    data class Photos(val count: Int) : RowChip
    data class Label(val label: RowLabel) : RowChip

    val spoken: String
        get() = when (this) {
            is Code -> text(R.string.code, code)
            is State -> text(delivery.words)
            is Wake -> text(R.string.returns, time)
            Files -> text(R.string.attachments)
            is File -> text(R.string.attachment, name)
            is More -> pluralText(R.plurals.more_attachments, count, count)
            is Photos -> pluralText(R.plurals.photos, count, count)
            is Label -> label.name
        }

    companion object {
        fun all(thread: ThreadSummary, detail: RowDetail?, labels: LabelIndex, folderId: String?, now: Long): List<RowChip> = buildList {
            // A login code is of use for a few minutes; next week it is only noise.
            val code = thread.otpCode
            if (!code.isNullOrEmpty() && now - thread.lastDate < 86_400_000 && !thread.isTrash && !thread.isSpam) add(Code(code))
            detail?.delivery?.let { add(State(it)) }
            thread.snoozeUntil?.let { add(Wake(DateText.future(it, now))) }
            if (detail != null) {
                detail.files.firstOrNull()?.let { add(File(it)) }
                if (detail.files.size > 1) add(More(detail.files.size - 1))
                if (detail.photos > 0) add(Photos(detail.photos))
            } else if (thread.hasAttachments) {
                add(Files)
            }
            labels.of(thread, folderId).mapTo(this, ::Label)
        }
    }
}

val RowDetail.Delivery.words: Int
    get() = when (this) {
        RowDetail.Delivery.Waiting -> R.string.pending_delivery
        RowDetail.Delivery.Failed -> R.string.not_sent_saved_as_draft
        RowDetail.Delivery.Uncertain -> R.string.delivery_status_needs_confirmation
    }

/** A label as a row shows it. */
@Immutable
data class RowLabel(val id: String, val name: String, val color: String?)

/** Finds the folders that a conversation's labels name. */
data class LabelIndex(private val byName: Map<Pair<String, String>, RowLabel> = emptyMap(), private val byId: Map<String, RowLabel> = emptyMap()) {
    fun of(thread: ThreadSummary, except: String?): List<RowLabel> {
        if (byId.isEmpty()) return emptyList()
        val found = thread.labels.mapNotNull { byName[thread.accountId to it] }
        val own = byId[thread.folderId]
        return (if (own == null || own in found) found else found + own).filter { it.id != except }
    }

    companion object {
        /** Of the labels that lists show; those the user or the service hides stay out of the rows too. */
        fun of(folders: List<Folder>): LabelIndex {
            val shown = folders.filter { it.role == FolderRole.Label.id && !it.isHidden && !it.isSystem }
            val labels = shown.map { RowLabel(it.id, it.name, it.color) }
            return LabelIndex(shown.zip(labels).associate { (folder, label) -> (folder.accountId to folder.remoteName) to label }, labels.associateBy { it.id })
        }
    }
}
