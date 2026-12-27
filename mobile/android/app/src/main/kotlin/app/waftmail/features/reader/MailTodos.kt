package app.waftmail.features.reader

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.MailTodo
import app.waftmail.core.MessageDetail
import app.waftmail.stores.Route
import app.waftmail.stores.SettingsPage
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Motion
import app.waftmail.ui.Text
import app.waftmail.ui.TintedChip
import app.waftmail.ui.colors
import app.waftmail.ui.menus
import app.waftmail.ui.plural
import app.waftmail.ui.pluralText
import app.waftmail.ui.pressable
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Says under the subject that there is something to do about the mail. A tap lists it, to be ticked off
 * right there. Not among the words of the letter: nobody wrote it to the reader.
 */
@Composable
fun TodoChip(conversation: Conversation) {
    val menu = rememberMenu(312.dp) {}
    AnimatedVisibility(conversation.todos.isNotEmpty(), enter = fadeIn(Motion.standard()), exit = fadeOut(Motion.standard())) {
        val count = conversation.todos.count { !it.completed }
        TintedChip(
            if (count > 0) plural(R.plurals.to_dos_2, count, count) else str(R.string.to_dos_done), if (count > 0) colors.positive else colors.ink3,
            menu.anchor.pressable(corner = 7.dp) { menu.show { TodoList(conversation) } }, if (count > 0) R.drawable.ic_checklist else R.drawable.ic_check, opens = true,
        )
    }
}

/** The to-dos of one conversation. */
@Composable
private fun TodoList(conversation: Conversation) {
    Column(Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState()).padding(start = 18.dp, end = 18.dp, top = 10.dp, bottom = 8.dp)) {
        for (todo in conversation.todos) TodoRow(todo) { tick(todo, conversation) }
        Box(Modifier.padding(vertical = 6.dp).fillMaxWidth().height(0.5.dp).background(colors.hairline))
        Row(
            Modifier.pressable {
                menus.close()
                app.router.push(Route.Todos)
            }.fillMaxWidth().heightIn(min = 44.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(str(R.string.all_to_dos), Modifier.weight(1f), 16.sp)
            Icon(R.drawable.ic_chevron_right, size = 18.dp, tint = colors.ink3)
        }
    }
}

@Composable
private fun TodoRow(todo: MailTodo, onClick: () -> Unit) {
    val isDone = todo.completed
    Row(
        Modifier.pressable(scale = 0.985f, role = Role.Checkbox, onClick = onClick).semantics { toggleableState = ToggleableState(isDone) }
            .fillMaxWidth().padding(vertical = 10.dp),
        Arrangement.spacedBy(11.dp),
    ) {
        // Level with the first line, however large that is.
        val line = with(LocalDensity.current) { (16.sp * 1.3f).toDp() }
        Tick(isDone, Modifier.padding(top = maxOf(0.dp, (line - 23.dp) / 2)))
        Text(
            todo.title, Modifier.weight(1f), 16.sp, color = if (isDone) colors.ink3 else colors.ink, lineSpacing = 3f,
            decoration = if (isDone) TextDecoration.LineThrough else null,
        )
    }
}

/** The circle in front of a to-do, filled once it is done. */
@Composable
private fun Tick(isDone: Boolean, modifier: Modifier) {
    val filled by animateFloatAsState(if (isDone) 1f else 0f, Motion.spring(0.3, 0.7f))
    val line = colors.ink4
    val fill = colors.positive
    Box(
        modifier.size(23.dp).drawBehind {
            val part = filled.coerceIn(0f, 1f)
            val stroke = 1.6.dp.toPx()
            drawCircle(line, (size.minDimension - stroke) / 2, style = Stroke(stroke), alpha = 1 - part)
            drawCircle(fill, size.minDimension / 2 * (0.4f + 0.6f * filled), alpha = part)
        },
        Alignment.Center,
    ) { Icon(R.drawable.ic_check, Modifier.graphicsLayer { alpha = filled.coerceIn(0f, 1f) }, 16.dp, Color.White) }
}

private fun tick(todo: MailTodo, conversation: Conversation) {
    if (todo.completed) Haptic.tap() else Haptic.success()
    conversation.tick(todo, !todo.completed)
    if (!conversation.todos.all { it.completed }) return
    // Nothing is left to be done here. The tick is seen, then the list goes by itself.
    val open = menus.open
    app.scope.launch {
        delay(700)
        if (menus.open === open && conversation.todos.all { it.completed }) menus.close()
    }
}

/** Looks for something to do in a message. [isKnown]: something was found in it before. */
fun extractTodos(message: MessageDetail, isKnown: Boolean) {
    val toasts = app.toasts
    if (!app.aiEnabled) {
        return toasts.show(text(R.string.turn_on_ai_assistant_first), R.drawable.ic_auto_awesome, undoTitle = text(R.string.set_up)) { app.router.push(Route.Settings(SettingsPage.Ai)) }
    }
    app.attempt {
        toasts.show(text(R.string.extracting_to_dos), R.drawable.ic_auto_awesome, 60.0)
        val found = try {
            app.core.extractTodos(message.accountId, message.id)
        } finally {
            toasts.finish()
        }
        if (found.added > 0) {
            Haptic.success()
            toasts.show(pluralText(R.plurals.to_dos_found, found.added, found.added), R.drawable.ic_checklist, undoTitle = text(R.string.view)) { app.router.push(Route.Todos) }
        } else {
            toasts.show(if (isKnown) text(R.string.already_in_your_to_dos) else text(R.string.nothing_to_do_in_this_message), R.drawable.ic_checklist)
        }
    }
}
