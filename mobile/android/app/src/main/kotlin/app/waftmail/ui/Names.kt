package app.waftmail.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.ui.graphics.Color
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.core.Participant
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.SwipeAction

/**
 * What the inbox is sorted into. [Reply] is not a category of its own: mail waiting for an answer is
 * also one of the others.
 */
enum class MailCategory(val id: String, @StringRes val title: Int) {
    Reply("reply", R.string.needs_reply),
    People("people", R.string.conversations),
    Notification("notification", R.string.notifications),
    Newsletter("newsletter", R.string.subscriptions),
    Receipt("receipt", R.string.bills_and_orders),
    Verification("verification", R.string.verification_code),
    Promotion("promotion", R.string.promotions),
    Other("other", R.string.other);

    companion object {
        /** Without the one that is none of its own. */
        val all = entries - Reply
    }
}

@get:StringRes
val FolderRole.title: Int
    get() = when (this) {
        FolderRole.Inbox -> R.string.inbox
        FolderRole.Starred -> R.string.starred_2
        FolderRole.Snoozed -> R.string.word_snoozed
        FolderRole.Sent -> R.string.sent
        FolderRole.Drafts -> R.string.drafts
        FolderRole.Archive -> R.string.archive
        FolderRole.Spam -> R.string.spam
        FolderRole.Trash -> R.string.trash
        FolderRole.Label -> R.string.folder
    }

@get:DrawableRes
val FolderRole.icon: Int
    get() = when (this) {
        FolderRole.Inbox -> R.drawable.ic_inbox
        FolderRole.Starred -> R.drawable.ic_star
        FolderRole.Snoozed -> R.drawable.ic_schedule
        FolderRole.Sent -> R.drawable.ic_send
        FolderRole.Drafts -> R.drawable.ic_description
        FolderRole.Archive -> R.drawable.ic_archive
        FolderRole.Spam -> R.drawable.ic_gpp_maybe
        FolderRole.Trash -> R.drawable.ic_delete
        FolderRole.Label -> R.drawable.ic_label
    }

/** What an empty list says: the title, and a word more where there is one. */
val FolderRole.empty: Pair<Int, Int?>
    get() = when (this) {
        FolderRole.Inbox -> R.string.all_caught_up to R.string.new_mail_will_appear_here
        FolderRole.Starred -> R.string.no_starred_messages_yet to R.string.star_the_messages_that_matter_and
        FolderRole.Snoozed -> R.string.no_snoozed_messages to R.string.swipe_right_on_a_message_and
        FolderRole.Sent -> R.string.no_sent_mail_yet to null
        FolderRole.Drafts -> R.string.no_drafts to R.string.messages_you_close_half_written_are
        FolderRole.Archive -> R.string.no_archived_mail to null
        FolderRole.Spam -> R.string.no_spam to null
        FolderRole.Trash -> R.string.trash_is_empty to null
        FolderRole.Label -> R.string.this_folder_is_empty to R.string.touch_and_hold_a_message_and
    }

@get:StringRes
val SwipeAction.title: Int
    get() = when (this) {
        SwipeAction.Archive -> R.string.archive_2
        SwipeAction.Trash -> R.string.delete
        SwipeAction.Read -> R.string.read_unread
        SwipeAction.Snooze -> R.string.later
        SwipeAction.Star -> R.string.star
        SwipeAction.Move -> R.string.move
    }

@get:DrawableRes
val SwipeAction.icon: Int
    get() = when (this) {
        SwipeAction.Archive -> R.drawable.ic_archive
        SwipeAction.Trash -> R.drawable.ic_delete
        SwipeAction.Read -> R.drawable.ic_drafts
        SwipeAction.Snooze -> R.drawable.ic_schedule
        SwipeAction.Star -> R.drawable.ic_star
        SwipeAction.Move -> R.drawable.ic_folder
    }

val SwipeAction.tint: Color
    get() = when (this) {
        SwipeAction.Archive -> Color(0xff1f9d57)
        SwipeAction.Trash -> Color(0xffe5383b)
        SwipeAction.Read -> Color(0xff2f74f0)
        SwipeAction.Snooze -> Color(0xffe08a0c)
        SwipeAction.Star -> Color(0xffd99a08)
        SwipeAction.Move -> Color(0xff6d5bd6)
    }

/** What to call them: the name, else what stands before the @. */
val Participant.displayName: String get() = name.ifEmpty { email.substringBefore('@') }

val ThreadSummary.title: String get() = subject.orNoSubject

/** A subject as it is shown. The mail code stores words of its own for a missing one, always in Chinese. */
val String.orNoSubject: String
    get() = when (this) {
        "", "(无主题)" -> text(R.string.no_subject)
        "(无主题草稿)" -> text(R.string.draft_without_a_subject)
        else -> this
    }

/** The beginning of a message as it is shown, with the same for a draft without text. */
val String.orBlankDraft: String get() = if (this == "(空白草稿)") text(R.string.empty_draft) else this

/** The symbol for a file, by its kind. */
@DrawableRes
fun fileIcon(filename: String, mimeType: String): Int = when {
    mimeType.startsWith("image/") -> R.drawable.ic_image
    mimeType.startsWith("video/") -> R.drawable.ic_movie
    mimeType.startsWith("audio/") -> R.drawable.ic_graphic_eq
    else -> when (filename.substringAfterLast('.', "").lowercase()) {
        "pdf", "doc", "docx", "txt", "md", "rtf", "pages" -> R.drawable.ic_description
        "xls", "xlsx", "csv", "numbers" -> R.drawable.ic_table
        "ppt", "pptx", "key" -> R.drawable.ic_slideshow
        "zip", "rar", "7z", "gz", "tar" -> R.drawable.ic_folder_zip
        "ics" -> R.drawable.ic_calendar_today
        else -> R.drawable.ic_draft
    }
}
