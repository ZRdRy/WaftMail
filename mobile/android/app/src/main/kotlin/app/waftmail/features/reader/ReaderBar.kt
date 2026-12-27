package app.waftmail.features.reader

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.scrollable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.Question
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.stores.continueWriting
import app.waftmail.stores.editAgain
import app.waftmail.stores.forward
import app.waftmail.stores.reply
import app.waftmail.ui.BarIcon
import app.waftmail.ui.ButtonGroup
import app.waftmail.ui.FirstThatFits
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Semibold
import app.waftmail.ui.Shortcut
import app.waftmail.ui.Text
import app.waftmail.ui.atBottomEdge
import app.waftmail.ui.colors
import app.waftmail.ui.floating
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text

/** Something to do with the conversation on show. */
class ReaderDeed(@param:StringRes val name: Int, @param:DrawableRes val icon: Int, val shortcut: Shortcut, val run: () -> Unit)

/** What can be done with the conversation on show, wherever its buttons are. */
class ReaderDeeds(private val reader: Reader, private val conversation: Conversation, private val thread: ThreadSummary) {
    private val all = listOf(thread)

    /** Putting it away. */
    val filing: List<ReaderDeed> = buildList {
        val isAway = thread.isArchived || thread.isTrash || thread.isSpam
        if (isAway) {
            add(ReaderDeed(R.string.move_back_to_inbox, R.drawable.ic_inbox, Shortcut.Archive) { reader.leave { app.mail.moveToInbox(all) } })
        } else {
            add(ReaderDeed(R.string.archive_2, R.drawable.ic_archive, Shortcut.Archive) { reader.leave { app.mail.archive(all) } })
        }
        if (!thread.isTrash && !thread.isSpam) {
            add(ReaderDeed(R.string.snooze_2, R.drawable.ic_schedule, Shortcut.Snooze) { app.router.present(SheetRoute.Snooze(all)) })
        }
        if (!thread.isTrash) add(ReaderDeed(R.string.delete, R.drawable.ic_delete, Shortcut.Trash, ::trash))
    }

    /** Going on with what the user wrote. `null`: there is only the usual answer. */
    val ownMail: ReaderDeed? = conversation.latest?.let { latest ->
        when {
            latest.isDraft -> ReaderDeed(R.string.continue_writing, R.drawable.ic_edit_square, Shortcut.Reply) { app.continueWriting(latest.id) }
            conversation.isOnlySent -> ReaderDeed(R.string.edit_as_new, R.drawable.ic_edit_square, Shortcut.Reply) { app.editAgain(latest) }
            else -> null
        }
    }

    val aiReply: ReaderDeed? = conversation.latest?.takeIf { app.aiEnabled && ownMail == null && !it.isSent }?.let { latest ->
        ReaderDeed(R.string.ai_reply, R.drawable.ic_auto_awesome, Shortcut.AiReply) { app.router.present(SheetRoute.AiReply(thread.id, latest.id)) }
    }

    fun reply(all: Boolean = false) = conversation.latest?.let { app.reply(it, all) } ?: Unit
    fun forward() = conversation.latest?.let(app::forward) ?: Unit

    private fun trash() {
        if (!app.settings.confirmBeforeTrash) return reader.leave { app.mail.trash(all) }
        app.toasts.ask(
            Question(text(R.string.move_to_trash), text(R.string.you_can_still_restore_mail_from), text(R.string.move_to_trash_2), isDestructive = true) { reader.leave { app.mail.trash(all, asked = true) } },
        )
    }
}

/** The ways to answer, behind the button that answers. */
@Composable
private fun answerMenu(deeds: ReaderDeeds) = rememberMenu {
    item(text(R.string.reply), R.drawable.ic_reply) { deeds.reply() }
    item(text(R.string.reply_all), R.drawable.ic_reply_all) { deeds.reply(all = true) }
    item(text(R.string.forward), R.drawable.ic_forward) { deeds.forward() }
}

/**
 * The bar at the bottom of the reader, on a page as narrow as a phone: putting the conversation away, and
 * answering it.
 */
@Composable
fun ReaderBar(deeds: ReaderDeeds, modifier: Modifier = Modifier) {
    val room = LocalRoom.current
    Row(
        modifier.fillMaxWidth().padding(start = room.left + 20.dp, end = room.right + 20.dp).atBottomEdge(),
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        // On a wide page they stay together, near the thumb of the right hand.
        if (room.width >= 600.dp) Spacer(Modifier.weight(1f))
        Filing(deeds)
        if (room.width < 600.dp) Spacer(Modifier.weight(1f))
        Answers(deeds)
    }
}

@Composable
private fun Filing(deeds: ReaderDeeds) =
    ButtonGroup { for (deed in deeds.filing) BarIcon(deed.icon, str(deed.name), width = 48.dp, height = 48.dp, iconSize = 23.dp, onClick = deed.run) }

/** [isNarrow]: without words. */
@Composable
private fun Answers(deeds: ReaderDeeds, isNarrow: Boolean = false) {
    val own = deeds.ownMail
    if (own != null) return Answer(str(own.name), own.icon, isNarrow, onClick = own.run)
    deeds.aiReply?.let { ai -> RoundButton(ai.icon, str(ai.name), size = 48.dp, onClick = ai.run) }
    val menu = answerMenu(deeds)
    Answer(str(R.string.reply), R.drawable.ic_reply, isNarrow, menu.anchor, menu::open) { deeds.reply() }
}

@Composable
private fun Answer(title: String, @DrawableRes icon: Int, isNarrow: Boolean, modifier: Modifier = Modifier, onLongClick: (() -> Unit)? = null, onClick: () -> Unit) {
    val short: @Composable () -> Unit = { RoundButton(icon, title, modifier, 48.dp, isProminent = true, onLongClick = onLongClick, onClick = onClick) }
    if (isNarrow) return short()
    @Composable
    fun Long(size: TextUnit, gap: Dp) = Row(
        modifier.pressable(scale = 0.94f, corner = 24.dp, onLongClick = onLongClick, onClick = onClick).floating(CircleShape, colors.brand).height(48.dp)
            .padding(start = gap * 2, end = gap * 2.5f),
        Arrangement.spacedBy(gap), Alignment.CenterVertically,
    ) {
        Icon(icon, size = 21.dp, tint = Color.White)
        Text(title, size = size, weight = Semibold, color = Color.White, lines = 1)
    }
    FirstThatFits({ Long(17.sp, 8.dp) }, { Long(15.sp, 6.dp) }, short)
}

/**
 * The same for a letter that stands upright: at the edge of the half of the display that lies below it, with
 * a button that turns its pages. A finger that moves up and down anywhere on it scrolls the letter.
 */
@Composable
fun ReaderDeck(deeds: ReaderDeeds, reader: Reader) {
    val isNarrow = LocalRoom.current.width < 460.dp
    Row(
        Modifier.fillMaxWidth().scrollable(reader.scroll, Orientation.Vertical, reverseDirection = true), Arrangement.spacedBy(if (isNarrow) 8.dp else 10.dp),
        Alignment.CenterVertically,
    ) {
        Filing(deeds)
        Spacer(Modifier.weight(1f))
        PageTurner(reader)
        if (!isNarrow) Spacer(Modifier.weight(1f))
        Answers(deeds, isNarrow)
    }
}

/** Goes a page further down, and from the end on to the next conversation. Its ring closes as the letter is read. */
@Composable
private fun PageTurner(reader: Reader) {
    val scroll = reader.scroll
    val isAtEnd by remember(scroll) { derivedStateOf { !scroll.canScrollForward } }
    val ring = colors.brand
    RoundButton(
        if (isAtEnd) R.drawable.ic_arrow_forward else R.drawable.ic_keyboard_arrow_down, if (isAtEnd) str(R.string.next_message) else str(R.string.next_page),
        Modifier.drawWithContent {
            drawContent()
            val line = 2.5.dp.toPx()
            val read = if (scroll.maxValue in 1..<Int.MAX_VALUE) scroll.value / scroll.maxValue.toFloat() else 1f
            drawArc(ring, -90f, 360 * read, false, Offset(line / 2, line / 2), Size(size.width - line, size.height - line), style = Stroke(line, cap = StrokeCap.Round))
        },
        48.dp, isEnabled = !isAtEnd || reader.canStep(1),
    ) { reader.turnPage() }
}

/** The same at the top of a wide page. */
@Composable
fun ReaderTools(deeds: ReaderDeeds) {
    ButtonGroup { for (deed in deeds.filing) BarIcon(deed.icon, str(deed.name), onClick = deed.run) }
    deeds.aiReply?.let { ai -> RoundButton(ai.icon, str(ai.name), onClick = ai.run) }
    val own = deeds.ownMail
    if (own != null) {
        RoundButton(own.icon, str(own.name), isProminent = true, onClick = own.run)
    } else {
        val menu = answerMenu(deeds)
        RoundButton(R.drawable.ic_reply, str(R.string.reply), menu.anchor, isProminent = true, onLongClick = menu::open) { deeds.reply() }
    }
}
