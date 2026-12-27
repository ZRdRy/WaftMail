package app.waftmail.features.reader

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.InlineTextContent
import androidx.compose.foundation.text.appendInlineContent
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.Placeholder
import androidx.compose.ui.text.PlaceholderVerticalAlign
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.stores.Composition
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.system.Clipboard
import app.waftmail.ui.Field
import app.waftmail.ui.GivesWay
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.LocalOnSheet
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Medium
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Selectable
import app.waftmail.ui.SheetColumn
import app.waftmail.ui.SheetHeader
import app.waftmail.ui.Switch
import app.waftmail.ui.Text
import app.waftmail.ui.aboveKeyboard
import app.waftmail.ui.colors
import app.waftmail.ui.fillsSheet
import app.waftmail.ui.pressable
import app.waftmail.ui.str
import app.waftmail.ui.text
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Asks the AI about a passage of a message: on a sheet, or on the page beside the letter. */
@Composable
fun AskSheet(threadId: String, messageId: String?, quote: String) {
    val route = remember { SheetRoute.Ask(threadId, messageId, quote) }
    val answer = remember { app.router.memory(route) { Answer() } }
    val focus = remember { FocusRequester() }
    val fingers = LocalFocusManager.current
    val isPage = !LocalOnSheet.current
    val room = LocalRoom.current
    DisposableEffect(Unit) { onDispose { if (!app.router.isPresented(route)) answer.stop() } }
    fun close() = app.router.dismiss(route)
    fun ask(question: String) {
        fingers.clearFocus()
        Haptic.tap()
        answer.ask(question, quote, messageId.takeIf { answer.sendsMessage })
    }
    fun askTyped() {
        val words = answer.typed.text.trim().toString()
        if (words.isEmpty()) {
            focus.requestFocus()
            return
        }
        ask(words)
        answer.typed.clearText()
    }
    CompositionLocalProvider(LocalOnSheet provides true) {
        SheetColumn(
            (if (isPage) Modifier.fillMaxSize().background(colors.sheet).padding(top = room.top, start = room.left, end = room.right) else Modifier).aboveKeyboard(),
            least = { if (answer.phase == Answer.Phase.None) 0 else 120.dp.roundToPx() }, isFull = isPage,
        ) {
            GivesWay(3) { SheetHeader(str(R.string.ask_ai), onClose = ::close) }
            // A long answer scrolls, so that the next question stays in reach.
            Column(Modifier.fillsSheet().verticalScroll(rememberScrollState())) {
                Text(
                    quote, Modifier.padding(horizontal = 20.dp).fillMaxWidth().background(colors.wash, RoundedCornerShape(18.dp)).padding(horizontal = 16.dp, vertical = 12.dp),
                    15.sp, color = colors.ink2, lines = 3, lineSpacing = 3f,
                )
                if (answer.phase != Answer.Phase.None) {
                    Reply(answer, retry = { ask(answer.question) }) { app.router.compose(Composition.Reply(threadId, messageId, text = answer.text)) }
                }
            }
            GivesWay(2) {
                Row(Modifier.padding(start = 20.dp, end = 20.dp, top = 16.dp), Arrangement.spacedBy(8.dp)) {
                    Quick(str(R.string.explain), R.drawable.ic_help) { ask(text(R.string.explain_this_passage)) }
                    Quick(str(R.string.summarize_key_points), R.drawable.ic_format_list_bulleted) { ask(text(R.string.summarize_key_points)) }
                }
            }
            Row(
                Modifier.padding(start = 16.dp, end = 16.dp, top = 12.dp).background(colors.sheetCard, CircleShape).height(50.dp).padding(start = 18.dp, end = 5.dp),
                Arrangement.spacedBy(6.dp), Alignment.CenterVertically,
            ) {
                Field(answer.typed, str(R.string.or_just_ask), Modifier.weight(1f), 16.5.sp, keyboard = Keys.sentences(ImeAction.Send), focus = focus, label = str(R.string.question), onAction = ::askTyped)
                RoundButton(R.drawable.ic_arrow_upward, str(R.string.send), size = 40.dp, isProminent = true, onClick = ::askTyped)
            }
            GivesWay(1) { WholeMessage(answer, messageId != null) }
        }
    }
}

/** Whether the whole message goes along with the passage. */
@Composable
private fun WholeMessage(answer: Answer, isEnabled: Boolean) = Row(
    Modifier.alpha(if (isEnabled) 1f else 0.45f).toggleable(answer.sendsMessage && isEnabled, enabled = isEnabled, role = Role.Switch) {
        Haptic.tick()
        answer.sendsMessage = it
    }.fillMaxWidth().padding(start = 24.dp, end = 20.dp, top = 14.dp, bottom = 10.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Text(str(R.string.include_the_whole_message), Modifier.weight(1f), 15.sp, color = colors.ink2)
    Switch(answer.sendsMessage && isEnabled)
}

@Composable
private fun Quick(title: String, @DrawableRes icon: Int, onClick: () -> Unit) = Row(
    Modifier.pressable(corner = 20.dp, onClick = onClick).background(colors.sheetCard, CircleShape).height(40.dp).padding(horizontal = 16.dp),
    Arrangement.spacedBy(7.dp), Alignment.CenterVertically,
) {
    Icon(icon, size = 19.dp, tint = colors.brand)
    Text(title, size = 15.sp, weight = Medium, lines = 1)
}

@Composable
private fun Reply(answer: Answer, retry: () -> Unit, answerWith: () -> Unit) = Column(Modifier.fillMaxWidth().padding(start = 24.dp, end = 24.dp, top = 16.dp), Arrangement.spacedBy(10.dp)) {
    val phase = answer.phase
    when (phase) {
        is Answer.Phase.Failed -> Text(phase.reason, size = 15.sp, color = colors.danger, lineSpacing = 3f)
        Answer.Phase.Writing -> Growing(answer.text)
        else -> Selectable { Text(answer.text, size = 16.5.sp, lineSpacing = 5f) }
    }
    Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
        when (phase) {
            Answer.Phase.None -> {}
            Answer.Phase.Writing -> Act(str(R.string.stop), R.drawable.ic_stop_fill, answer::stop)
            is Answer.Phase.Failed -> Act(str(R.string.try_again), R.drawable.ic_refresh, retry)
            Answer.Phase.Done -> if (answer.text.isNotEmpty()) {
                Act(str(R.string.copy_2), R.drawable.ic_content_copy) {
                    Clipboard.put(answer.text)
                    app.toasts.show(text(R.string.copied_2), R.drawable.ic_content_copy)
                }
                Act(str(R.string.add_to_reply), R.drawable.ic_reply, answerWith)
            }
        }
    }
}

@Composable
private fun Act(title: String, @DrawableRes icon: Int, onClick: () -> Unit) = Row(
    Modifier.pressable(corner = 8.dp, onClick = onClick).height(44.dp), Arrangement.spacedBy(5.dp), Alignment.CenterVertically,
) {
    Icon(icon, size = 18.dp, tint = colors.ink2)
    Text(title, size = 14.5.sp, weight = Medium, color = colors.ink2, lines = 1)
}

/** Text that is still being written, with a dot that beats at its end. */
@Composable
private fun Growing(text: String) {
    val beat by rememberInfiniteTransition().animateFloat(1f, 0.2f, infiniteRepeatable(tween(450, easing = LinearEasing), RepeatMode.Reverse))
    val dot = InlineTextContent(Placeholder(12.sp, 12.sp, PlaceholderVerticalAlign.TextCenter)) {
        Box(Modifier.padding(start = 3.dp, top = 1.5.dp).size(9.dp).graphicsLayer { alpha = beat }.background(colors.brand, CircleShape))
    }
    val words = buildAnnotatedString {
        append(text)
        appendInlineContent("dot", " ")
    }
    Text(words, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, 16.5.sp, lineSpacing = 5f, inline = mapOf("dot" to dot))
}

/** What is asked, and the answer while it is being written. */
@Stable
private class Answer {
    sealed interface Phase {
        data object None : Phase
        data object Writing : Phase
        data object Done : Phase
        data class Failed(val reason: String) : Phase
    }

    val typed = TextFieldState()

    /** The whole message goes along, so that the answer knows what the passage is about. */
    var sendsMessage by mutableStateOf(true)
    var phase by mutableStateOf<Phase>(Phase.None)
        private set
    var question = ""
        private set
    var text by mutableStateOf("")
        private set
    private var request: String? = null

    fun ask(question: String, passage: String, messageId: String?) {
        stop()
        val id = UUID.randomUUID().toString()
        request = id
        this.question = question
        text = ""
        phase = Phase.Writing
        app.scope.launch {
            val end = try {
                val whole = app.core.ask(question, passage, messageId, id) { written -> if (request == id && written.length > text.length) text = written }
                if (request != id) return@launch
                text = whole
                Haptic.success()
                Phase.Done
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                Phase.Failed(error.message.orEmpty())
            }
            if (request != id) return@launch
            request = null
            phase = end
        }
    }

    /** Keeps what was written so far. */
    fun stop() {
        val id = request ?: return
        request = null
        phase = if (text.isEmpty()) Phase.None else Phase.Done
        app.scope.launch { runCatching { app.core.cancelAi(id) } }
    }
}
