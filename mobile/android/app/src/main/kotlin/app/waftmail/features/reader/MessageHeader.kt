package app.waftmail.features.reader

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.MessageDetail
import app.waftmail.core.Participant
import app.waftmail.core.SecurityAnalysis
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.app
import app.waftmail.stores.isMine
import app.waftmail.stores.sender
import app.waftmail.system.Clipboard
import app.waftmail.ui.Avatar
import app.waftmail.ui.DateText
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Medium
import app.waftmail.ui.MenuBuilder
import app.waftmail.ui.Motion
import app.waftmail.ui.Semibold
import app.waftmail.ui.Slide
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.rememberMinute
import app.waftmail.ui.rememberSlide
import app.waftmail.ui.str
import app.waftmail.ui.text

/**
 * Who wrote a message, to whom and when. [thread]: set on the latest message, where the star of the
 * conversation stands. [fold] folds the message, with a tap beside the buttons; not for one that stands
 * alone.
 */
@Composable
fun MessageHeader(
    message: MessageDetail, thread: ThreadSummary?, verdict: SecurityAnalysis?, showsDetails: Boolean, onDetails: () -> Unit, fold: (() -> Unit)?,
    menu: MenuBuilder.() -> Unit,
) {
    val choices = rememberMenu(build = menu)
    val folding = str(R.string.collapse_this_message)
    Row(
        choices.anchor.combinedClickable(null, null, onClickLabel = if (fold == null) null else folding, onLongClick = choices::open) { fold?.invoke() },
    ) {
        Avatar(message.from.displayName, message.from.email)
        Column(Modifier.weight(1f).align(Alignment.CenterVertically).padding(start = 11.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(11.dp)) {
                Row(Modifier.weight(1f), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
                    Text(app.sender(message), Modifier.weight(1f, false), 16.5.sp, Semibold, lines = 1)
                    if (!message.isSent && !app.isMine(message.from.email)) SenderBadge(message, verdict)
                }
                Text(time(message), size = 13.5.sp, color = colors.ink3, hasEvenDigits = true, lines = 1)
            }
            Recipients(message, showsDetails, onDetails)
        }
        if (thread != null) StarButton(thread)
    }
}

@Composable
private fun Recipients(message: MessageDetail, showsDetails: Boolean, onDetails: () -> Unit) {
    val turned by animateFloatAsState(if (showsDetails) 180f else 0f, Motion.standard())
    val state = if (showsDetails) str(R.string.expanded) else str(R.string.collapsed)
    val name = str(R.string.recipients_and_date)
    Row(
        // A little larger than its words, for the finger.
        Modifier.offset(x = (-6).dp).pressable(scale = 0.98f, corner = 8.dp, onClick = onDetails).padding(horizontal = 6.dp, vertical = 2.dp).semantics {
            contentDescription = name
            stateDescription = state
        },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(recipients(message), Modifier.weight(1f, false), 13.5.sp, color = colors.ink3, lines = 1)
        Icon(R.drawable.ic_keyboard_arrow_down, Modifier.graphicsLayer { rotationZ = turned }, 16.dp, colors.ink3)
    }
}

@Composable
private fun recipients(message: MessageDetail): String {
    val shown = message.to.ifEmpty { message.cc }.take(2).map { if (app.isMine(it.email)) str(R.string.word_to_me) else it.displayName }
    // As on many mailing lists.
    if (shown.isEmpty()) return str(R.string.undisclosed_recipients)
    val names = shown.joinToString(str(R.string.text))
    val count = message.to.size + message.cc.size + message.bcc.size
    return if (count > shown.size) plural(R.plurals.to_and_others, count, names, count) else str(R.string.to_4, names)
}

@Composable
private fun time(message: MessageDetail): String {
    val now = rememberMinute()
    return when (DateText.days(message.date, now)) {
        0L -> DateText.time(message.date)
        in 1..6 -> "${DateText.short(message.date, now)} ${DateText.time(message.date)}"
        else -> DateText.short(message.date, now)
    }
}

@Composable
private fun StarButton(thread: ThreadSummary) {
    var isOn by remember(thread.isStarred) { mutableStateOf(thread.isStarred) }
    val jump: Slide = rememberSlide(1f)
    val name = str(R.string.star)
    Box(
        Modifier.offset(x = 10.dp, y = (-10).dp).pressable(scale = 0.8f, corner = 17.dp) {
            isOn = !isOn
            jump.put(if (isOn) 0.6f else 0.9f)
            jump.go(1f, spec = Motion.spring(0.42, 0.45f))
            app.mail.setStarred(listOf(thread), isOn)
        }.size(34.dp, 40.dp).semantics {
            contentDescription = name
            selected = isOn
        },
        Alignment.Center,
    ) {
        Icon(
            if (isOn) R.drawable.ic_star_fill else R.drawable.ic_star,
            Modifier.graphicsLayer {
                scaleX = jump.value
                scaleY = jump.value
            },
            22.dp, if (isOn) colors.amber else colors.ink3,
        )
    }
}

/** Everyone a message went to, and exactly when. */
@Composable
fun MessageDetails(message: MessageDetail, modifier: Modifier = Modifier) {
    val from = listOf(message.from)
    Layout(
        {
            People(str(R.string.from), from)
            message.replyTo?.takeIf { it.isNotEmpty() && it != from }?.let { People(str(R.string.reply_to), it) }
            People(str(R.string.to_3), message.to)
            People(str(R.string.cc), message.cc)
            People(str(R.string.bcc), message.bcc)
            Text(str(R.string.date_2), size = 14.sp, color = colors.ink3)
            Text(DateText.full(message.date), size = 14.sp)
        },
        modifier.background(colors.wash, RoundedCornerShape(18.dp)).padding(14.dp),
    ) { parts, constraints ->
        // Names on the left, as wide as the longest, and what belongs to them beside.
        val names = parts.filterIndexed { at, _ -> at % 2 == 0 }.map { it.measure(Constraints(maxWidth = constraints.maxWidth / 2)) }
        val left = names.maxOf { it.width } + 12.dp.roundToPx()
        val values = parts.filterIndexed { at, _ -> at % 2 == 1 }.map { it.measure(Constraints(maxWidth = constraints.maxWidth - left)) }
        val gap = 10.dp.roundToPx()
        val heights = names.zip(values) { name, value -> maxOf(name.height, value.height) }
        layout(constraints.maxWidth, heights.sum() + gap * (heights.size - 1)) {
            var y = 0
            heights.forEachIndexed { at, height ->
                names[at].place(0, y)
                values[at].place(left, y)
                y += height + gap
            }
        }
    }
}

@Composable
private fun People(title: String, people: List<Participant>) = people.forEachIndexed { at, person ->
    Text(if (at == 0) title else "", size = 14.sp, color = colors.ink3)
    Row(
        Modifier.pressable(scale = 0.98f, label = str(R.string.copy_address), corner = 6.dp) {
            Clipboard.put(person.email)
            Haptic.tap()
            app.toasts.show(text(R.string.copied_3, person.email), R.drawable.ic_content_copy)
        },
        Arrangement.spacedBy(5.dp), Alignment.Bottom,
    ) {
        val ink = colors.ink
        val words = buildAnnotatedString {
            if (person.name.isNotEmpty()) withStyle(SpanStyle(ink, fontWeight = Medium)) { append(person.name + " ") }
            append(person.email)
        }
        Text(words, Modifier.weight(1f, false), 14.sp, color = colors.ink2)
        Icon(R.drawable.ic_content_copy, Modifier.padding(bottom = 3.dp), 13.dp, colors.ink3)
    }
}
