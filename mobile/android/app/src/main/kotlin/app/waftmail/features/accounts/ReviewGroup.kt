package app.waftmail.features.accounts

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.CoreText
import app.waftmail.core.SyncReviewItem
import app.waftmail.stores.Question
import app.waftmail.stores.app
import app.waftmail.ui.Cell
import app.waftmail.ui.CellGroup
import app.waftmail.ui.CellValue
import app.waftmail.ui.orNoSubject
import app.waftmail.ui.str
import app.waftmail.ui.text

/**
 * Changes the mail server did not take, or whose outcome nobody knows because the connection broke. The
 * mail code has put them aside: only the user can say what becomes of them.
 */
@Stable
private class Review(private val accountId: String) {
    var items by mutableStateOf(emptyList<SyncReviewItem>())
        private set

    suspend fun load() {
        items = AccountScenes.reviewItems(accountId) ?: runCatching { app.core.reviewItems() }.getOrNull()?.filter { it.accountId == accountId } ?: return
    }

    fun ask(item: SyncReviewItem) {
        val reason = CoreText.localized(item.reason)
        val keepServer = { settle(item, text(R.string.now_matches_the_server), R.drawable.ic_refresh) { app.core.dismissReviewItem(item.id) } }
        app.toasts.ask(
            if (item.retryable) {
                Question(
                    text(R.string.this_action_didnt_finish), text(R.string.submit_it_again_or_drop_it, reason), text(R.string.retry_change), other = text(R.string.use_server_state) to keepServer,
                ) { settle(item, text(R.string.submitted_again), R.drawable.ic_check) { app.core.retryReviewItem(item.id) } }
            } else {
                Question(text(R.string.this_action_didnt_finish), text(R.string.once_you_drop_it_the_mail, reason), text(R.string.use_server_state), run = keepServer)
            },
        )
    }

    private fun settle(item: SyncReviewItem, note: String, icon: Int, work: suspend () -> Unit) {
        items = items - item
        app.attempt {
            try {
                work()
            } catch (error: Exception) {
                load()
                throw error
            }
            app.toasts.show(note, icon)
            runCatching { app.core.sync(accountId) }
            app.reload()
            load()
        }
    }
}

@Composable
fun ReviewGroup(account: Account) {
    val review = remember { Review(account.id) }
    LaunchedEffect(app.mailRevision, app.syncStatuses[account.id]?.needsReview) { review.load() }
    Appearing(review.items.ifEmpty { null }) { items ->
        CellGroup(str(R.string.actions_to_review), str(R.string.these_actions_didnt_finish_tap_one)) {
            for (item in items) Cell("${str(item.title)} · ${item.subject.orNoSubject}", CoreText.localized(item.reason), onClick = { review.ask(item) }) { CellValue() }
        }
    }
}

private val SyncReviewItem.title: Int
    get() = when (action) {
        "read" -> R.string.mark_as_read_2
        "unread" -> R.string.mark_as_unread_2
        "star" -> R.string.add_star
        "unstar" -> R.string.remove_star
        "answered" -> R.string.mark_as_replied
        "saveSentCopy" -> R.string.save_a_copy_in_sent
        "archive" -> R.string.archive_2
        "unarchive" -> R.string.unarchive
        "notSpam" -> R.string.not_spam
        "trash" -> R.string.move_to_trash_3
        "spam" -> R.string.mark_as_spam
        "move" -> R.string.move
        else -> R.string.message_action
    }
