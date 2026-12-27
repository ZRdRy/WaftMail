package app.waftmail.features.search

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.delete
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.MailTodo
import app.waftmail.core.Participant
import app.waftmail.features.mailbox.name
import app.waftmail.ui.Avatar
import app.waftmail.ui.DateText
import app.waftmail.ui.Field
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.Motion
import app.waftmail.ui.RequestSoon
import app.waftmail.ui.Semibold
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.displayName
import app.waftmail.ui.orNoSubject
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import app.waftmail.ui.title
import java.time.LocalDate
import java.time.temporal.ChronoUnit

/** The longest a to-do may be. */
private const val LONGEST = 160

/** The words of a to-do: they stay on one line, and end somewhere. */
val TodoTitle = InputTransformation {
    if (length > LONGEST) delete(LONGEST, length)
    for (at in 0 until length) if (charAt(at) == '\n') replace(at, at + 1, " ")
}

/**
 * One to-do: a circle to tick, its words (edited where they stand), the mail it came from and the day it
 * is due.
 */
@Composable
fun TodoRow(item: MailTodo, model: TodosModel, onOpen: (threadId: String) -> Unit) {
    val isTicked = model.isTicked(item)
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 13.dp), Arrangement.spacedBy(12.dp)) {
        Tick(isTicked) { model.toggle(item) }
        Column(Modifier.weight(1f), Arrangement.spacedBy(5.dp)) {
            if (model.editing == item.id) TitleField(item, model) else Text(
                item.title, Modifier.pressable(scale = 1f, label = str(R.string.edit), role = null, corner = 6.dp) { model.editing = item.id }.fillMaxWidth(),
                16.5.sp, color = if (isTicked) colors.ink3 else colors.ink, lineSpacing = 4f, decoration = if (isTicked) TextDecoration.LineThrough else null,
            )
            item.threadId?.let { Source(item.sourceSubject, model.senders[it]) { onOpen(it) } }
        }
        if (!item.completed) item.dueDay?.let { Due(it) }
    }
}

@Composable
private fun Tick(isOn: Boolean, onChange: () -> Unit) {
    val on = animateFloatAsState(if (isOn) 1f else 0f, Motion.spring(0.3, 0.62f))
    val name = str(R.string.done)
    val (ring, fill) = colors.ink4 to colors.positive
    Box(
        Modifier.toggleable(isOn, null, null, role = Role.Checkbox) { onChange() }.semantics { contentDescription = name }.size(25.dp).drawBehind {
            val line = 1.6.dp.toPx()
            val part = on.value.coerceIn(0f, 1f)
            drawCircle(ring, (size.width - line) / 2, alpha = 1 - part, style = Stroke(line))
            drawCircle(fill, size.width / 2 * (0.4f + 0.6f * on.value), alpha = part)
        },
        Alignment.Center,
    ) {
        Icon(R.drawable.ic_check, Modifier.graphicsLayer {
            alpha = on.value.coerceIn(0f, 1f)
            scaleX = 0.4f + 0.6f * on.value
            scaleY = scaleX
        }, 18.dp, Color.White)
    }
}

/** Grows with its words. The return key and leaving it keep them. */
@Composable
private fun TitleField(item: MailTodo, model: TodosModel) {
    val words = rememberTextFieldState(item.title)
    val focus = remember { FocusRequester() }
    var wasThere by remember { mutableStateOf(false) }
    fun leave() {
        if (model.editing == item.id) model.editing = null
    }
    focus.RequestSoon(0)
    DisposableEffect(Unit) { onDispose { model.rename(item, words.text.toString()) } }
    Field(
        words, str(R.string.to_dos),
        Modifier.fillMaxWidth().onFocusChanged { if (it.isFocused) wasThere = true else if (wasThere) leave() }
            .onPreviewKeyEvent { event -> (event.key == Key.Enter).also { if (it && event.type == KeyEventType.KeyDown) leave() } },
        16.5.sp, keyboard = Keys.sentences(ImeAction.Done), lines = TextFieldLineLimits.MultiLine(), focus = focus, lineSpacing = 4f, input = TodoTitle, onAction = ::leave,
    )
}

/** The mail it came from: whom that is from and what about. */
@Composable
private fun Source(subject: String, sender: Participant?, open: () -> Unit) {
    val line = listOfNotNull(sender?.displayName, subject.orNoSubject).joinToString(" · ")
    val label = str(R.string.open_original_message, line)
    Row(
        Modifier.pressable(scale = 0.98f, corner = 8.dp, onClick = open).clearAndSetSemantics {
            contentDescription = label
            role = Role.Button
            onClick { open(); true }
        }.heightIn(min = 20.dp),
        Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
    ) {
        if (sender != null) Avatar(sender.name, sender.email, size = 18.dp)
        Text(line, size = 13.5.sp, color = colors.ink3, lines = 1)
    }
}

/** When it is due, in a word for the days around today. */
@Composable
private fun Due(day: LocalDate) {
    val days = ChronoUnit.DAYS.between(LocalDate.now(), day)
    val words = when (days) {
        -1L -> str(R.string.yesterday)
        0L -> str(R.string.today)
        1L -> str(R.string.tomorrow)
        in 2L..6L -> DateText.weekday(day.dayOfWeek)
        else -> DateText.day(day)
    }
    Text(words, Modifier.padding(top = 3.dp), 13.5.sp, if (days <= 0) Semibold else FontWeight.Normal, if (days <= 0) colors.amber else colors.ink3, lines = 1)
}

private val MailTodo.dueDay get() = dueOn?.let { runCatching { LocalDate.parse(it) }.getOrNull() }
