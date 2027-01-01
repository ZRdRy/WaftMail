package app.waftmail.features.mailbox

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.Composition
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Avatar
import app.waftmail.ui.Bold
import app.waftmail.ui.DateText
import app.waftmail.ui.Lifted
import app.waftmail.ui.MenuBuilder
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.filingMenu
import app.waftmail.ui.menus
import app.waftmail.ui.text
import kotlinx.coroutines.launch

/** What can be done with a conversation where it is: when its row is held, and behind the button for more of a swiped one. */
fun MenuBuilder.mailMenu(page: ListPage, thread: ThreadSummary) {
    if (page.role == FolderRole.Drafts) return draftMenu(page, thread)
    val router = app.router
    val spam = page.role == FolderRole.Spam
    val one = listOf(thread)
    side {
        item(text(R.string.reply), R.drawable.ic_reply) { router.compose(Composition.Reply(thread.id, spam = spam)) }
        item(text(R.string.reply_all), R.drawable.ic_reply_all) { router.compose(Composition.Reply(thread.id, all = true, spam = spam)) }
        item(text(R.string.forward), R.drawable.ic_forward) { router.compose(Composition.Forward(thread.id, spam = spam)) }
    }
    line()
    item(if (thread.isUnread) text(R.string.mark_as_read) else text(R.string.mark_as_unread), if (thread.isUnread) R.drawable.ic_drafts else R.drawable.ic_mail) {
        app.mail.setRead(one, thread.isUnread)
    }
    star(page, thread)
    if (page.canSnooze(thread)) item(text(R.string.snooze), R.drawable.ic_schedule) { router.present(SheetRoute.Snooze(one)) }
    line()
    if (page.role != FolderRole.Spam && page.role != FolderRole.Trash) filingMenu(thread, sorts = thread.isInInbox)
    item(text(R.string.move_to), R.drawable.ic_folder) { router.present(SheetRoute.Move(one)) }
    if (page.canPutBack(thread)) {
        val name = if (thread.isSpam && !thread.isTrash) R.string.not_spam else R.string.move_back_to_inbox
        item(text(name), R.drawable.ic_inbox) { page.putBack(one) }
    } else if (page.canArchive(thread)) {
        item(text(R.string.archive_2), R.drawable.ic_archive) { page.archive(one) }
    }
    line()
    if (page.canReport()) item(text(R.string.move_to_spam), R.drawable.ic_gpp_maybe) { page.spam(one) }
    if (page.role != FolderRole.Trash) item(text(R.string.delete), R.drawable.ic_delete, isDestructive = true) { page.trash(one) }
}

private fun MenuBuilder.draftMenu(page: ListPage, thread: ThreadSummary) {
    item(text(R.string.continue_writing), R.drawable.ic_edit_square) { page.continueWriting(thread) }
    star(page, thread)
    if (!page.canDiscard(thread)) return
    line()
    item(text(R.string.discard_draft), R.drawable.ic_delete, isDestructive = true) { page.discard(listOf(thread)) }
}

private fun MenuBuilder.star(page: ListPage, thread: ThreadSummary) =
    item(if (thread.isStarred) text(R.string.remove_star) else text(R.string.add_star), if (thread.isStarred) R.drawable.ic_star_fill else R.drawable.ic_star) {
        page.star(listOf(thread), !thread.isStarred)
    }

/** Opens the menu at the end of a row, once its button for more was tapped and it has slid back. */
@Composable
fun MenuOfRow(row: RowModel, page: ListPage, place: () -> Rect?) {
    LaunchedEffect(Unit) {
        val rect = place()
        page.menuRow = null
        if (rect != null) menus.open(Rect(rect.right - 60, rect.top, rect.right - 20, rect.bottom)) { mailMenu(page, row.thread) }
    }
}

// The card

/** Raises a row as a card that shows how its latest message begins. */
fun ListPage.lift(row: RowModel, place: Rect) {
    val page = this
    swiping.close()
    val words = PeekWords(row)
    menus.lift(place, Lifted(width - 32.dp, { open(row.thread) }) { MailPeek(row, words) }) { mailMenu(page, row.thread) }
}

/** The words of a conversation's latest message, for its card. */
class PeekWords(row: RowModel) {
    var text by mutableStateOf(row.preview)
        private set

    init {
        app.scope.launch {
            runCatching {
                val latest = app.core.thread(row.thread.id, spam = row.role == FolderRole.Spam)?.messages?.lastOrNull() ?: return@launch
                val words = tidy(app.core.body(latest.id, latest.bodyVersion ?: 0)?.textBody.orEmpty())
                if (words.isNotEmpty()) text = words
            }
        }
    }

    companion object {
        /** As much as the card can show: with its paragraphs, but without the gaps a layout leaves behind. */
        fun tidy(text: String): String {
            val lines = mutableListOf<String>()
            for (line in text.take(2000).split('\n')) {
                val words = line.trim()
                if (words.isNotEmpty() || lines.lastOrNull()?.isNotEmpty() == true) lines += words
            }
            return lines.joinToString("\n").take(700).trim()
        }
    }
}

@Composable
private fun MailPeek(row: RowModel, words: PeekWords) {
    val ground = colors.raised
    Box(
        Modifier.fillMaxWidth().background(ground).clipToBounds().drawWithContent {
            drawContent()
            // More than fits fades out.
            if (size.height >= HIGHEST.toPx() - 1) {
                val fade = 54.dp.toPx()
                drawRect(Brush.verticalGradient(listOf(ground.copy(alpha = 0f), ground), size.height - fade, size.height), Offset(0f, size.height - fade), Size(size.width, fade))
            }
        }.heightIn(min = 96.dp, max = HIGHEST).cutBelow(),
    ) {
        Column(Modifier.padding(horizontal = 20.dp, vertical = 18.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                Avatar(row.person.displayName, row.person.email, size = 32.dp)
                Column {
                    Text(row.who, size = 15.sp, weight = Bold, lines = 1)
                    Text(DateText.full(row.thread.lastDate), size = 13.sp, color = colors.ink3, lines = 1)
                }
            }
            Text(row.title, Modifier.padding(top = 12.dp, bottom = 6.dp), 19.sp, Bold, lines = 2)
            Text(words.text, size = 15.5.sp, color = colors.ink2, lineSpacing = 3f)
        }
    }
}

private val HIGHEST: Dp = 268.dp

/** Lets what is in it be as tall as it is, and shows its beginning. */
private fun Modifier.cutBelow() = layout { content, constraints ->
    val placed = content.measure(constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity))
    layout(placed.width, constraints.constrainHeight(placed.height)) { placed.place(0, 0) }
}
