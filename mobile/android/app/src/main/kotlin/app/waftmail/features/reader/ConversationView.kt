package app.waftmail.features.reader

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.app
import app.waftmail.ui.BlankState
import app.waftmail.ui.Bold
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.DateText
import app.waftmail.ui.Medium
import app.waftmail.ui.Motion
import app.waftmail.ui.Selectable
import app.waftmail.ui.Text
import app.waftmail.ui.TintedChip
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.cssColor
import app.waftmail.ui.plural
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import kotlinx.coroutines.launch

/**
 * The subject with what Waft knows about the mail under it, what is wrong with it if anything is, and the
 * messages. [onStart] hears where the message stands that the conversation was opened at, when that is
 * further down.
 */
@Composable
fun ConversationView(reader: Reader, modifier: Modifier = Modifier, onStart: (Float) -> Unit) {
    val conversation = reader.conversation
    val scope = rememberCoroutineScope()
    when (val phase = conversation.phase) {
        Conversation.Phase.Loading -> Box(modifier.height(1.dp))
        Conversation.Phase.Ready -> conversation.summary?.let { Conversing(reader, it, modifier, onStart) }
        Conversation.Phase.Gone -> BlankState(str(R.string.this_message_is_no_longer_here), str(R.string.it_may_have_been_deleted_on), modifier.padding(top = 60.dp))
        is Conversation.Phase.Failed -> BlankState(str(R.string.cant_open_this_message), phase.reason, modifier.padding(top = 60.dp)) {
            WideButton(str(R.string.retry), Modifier.width(160.dp), ButtonKind.Soft) { scope.launch { conversation.load() } }
        }
    }
}

@Composable
private fun Conversing(reader: Reader, thread: ThreadSummary, modifier: Modifier, onStart: (Float) -> Unit) = Column(modifier.fillMaxWidth()) {
    val conversation = reader.conversation
    LaunchedEffect(conversation, app.todosRevision) { conversation.loadTodos() }
    Selectable { Text(reader.search.marked(conversation.title), Modifier.semantics { heading() }, 25.sp, Bold, lineSpacing = 3f) }
    Tags(conversation, thread)
    val risky = conversation.risky
    val verdict = risky?.let(conversation::verdict)
    AnimatedVisibility(verdict != null, enter = fadeIn(Motion.standard()) + expandVertically(Motion.standard()), exit = fadeOut(Motion.quick()) + shrinkVertically(Motion.standard())) {
        if (risky != null && verdict != null) RiskCard(risky, SecurityReport(verdict)) { reader.perform { app.mail.spam(risky) } }
    }
    val hidden = conversation.hidden
    val shown = conversation.messages.filter { it.id !in hidden }
    val start = conversation.distantStart
    shown.forEachIndexed { at, message ->
        key(message.id) {
            Column(if (message.id == start) Modifier.onPlaced { onStart(it.positionInParent().y) } else Modifier) {
                if (at > 0) Hairline()
                MessageView(message, reader)
            }
        }
        if (at == 0 && hidden.isNotEmpty()) {
            Hairline()
            Box(Modifier.pressable(onClick = conversation::showAll).fillMaxWidth().heightIn(min = 48.dp), Alignment.Center) {
                Text(plural(R.plurals.show_all_messages, conversation.messages.size, conversation.messages.size), size = 15.sp, weight = Medium, color = colors.brandText)
            }
        }
    }
}

@Composable
private fun Hairline() = Box(Modifier.fillMaxWidth().height(0.5.dp).background(colors.hairline))

@Composable
private fun Tags(conversation: Conversation, thread: ThreadSummary) = FlowRow(
    Modifier.padding(top = 8.dp, bottom = 4.dp), Arrangement.spacedBy(7.dp), Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
) {
    for (label in app.labels(thread.accountId)) if (!label.isSystem && label.remoteName in thread.labels) TintedChip(label.name, cssColor(label.color) ?: colors.ink3)
    app.account(thread.accountId)?.let { account ->
        val count = conversation.messages.size
        val name = app.name(account)
        Box(Modifier.heightIn(min = 22.dp), Alignment.Center) {
            Text(if (count > 1) plural(R.plurals.messages, count, name, count) else name, size = 13.5.sp, color = colors.ink3, lines = 1)
        }
    }
    thread.snoozeUntil?.let { TintedChip(DateText.future(it), Color(0xffd97706), icon = R.drawable.ic_schedule) }
    TodoChip(conversation)
}
