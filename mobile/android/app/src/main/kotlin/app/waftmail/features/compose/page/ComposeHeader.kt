package app.waftmail.features.compose.page

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.compose.keyboard.Tools
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Ending
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.message.ComposeModel.Kind
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.features.compose.message.ComposeModel.Stage
import app.waftmail.features.compose.message.saveAsTemplate
import app.waftmail.features.compose.message.send
import app.waftmail.stores.app
import app.waftmail.ui.Bold
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.LocalSheet
import app.waftmail.ui.RoundButton
import app.waftmail.ui.Spinner
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.rememberMenu
import app.waftmail.ui.str
import app.waftmail.ui.text
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Closing and sending, always in reach, and what else can be done with the message. In a low window the tools
 * stand here as well, to leave the text more room.
 */
@Composable
fun ComposeHeader(model: ComposeModel, sources: Sources) {
    val room = LocalRoom.current
    val page = LocalSheet.current?.id
    val paper = composePaper
    val isReady = model.phase == Phase.Ready
    fun close(ending: Ending) {
        model.ending = ending
        if (page != null) app.router.dismiss(page)
    }
    val menu = rememberMenu {
        side {
            item(text(R.string.undo), R.drawable.ic_undo, isEnabled = model.editor.history.canUndo, staysOpen = true) { model.editor.history.undo() }
            item(text(R.string.redo), R.drawable.ic_redo, isEnabled = model.editor.history.canRedo, staysOpen = true) { model.editor.history.redo() }
        }
        line()
        item(text(R.string.set_aside_for_now), R.drawable.ic_bottom_panel_open) { close(Ending.Waiting) }
        item(text(R.string.save_draft_and_close), R.drawable.ic_draft) { close(Ending.Drafts) }
        item(text(R.string.save_body_as_template), R.drawable.ic_download, isEnabled = !model.editor.isBlank) { model.saveAsTemplate() }
        line()
        item(text(R.string.discard), R.drawable.ic_delete, isDestructive = true) { close(Ending.Discarded) }
    }
    // On the small display of a phone that folds, everything still fits beside each other.
    val isTight = room.isShort && room.width < 480.dp
    val margin = if (isTight) 10.dp else 16.dp
    Row(
        Modifier.drawBehind {
            drawRect(paper)
            // What scrolls below it fades out.
            val fade = 12.dp.toPx()
            drawRect(Brush.verticalGradient(listOf(paper, paper.copy(alpha = 0f)), size.height, size.height + fade), Offset(0f, size.height), size.copy(height = fade))
        }.padding(start = room.left + margin, end = room.right + margin, top = room.top + if (room.isShort) 8.dp else 14.dp, bottom = if (room.isShort) 4.dp else 8.dp),
        Arrangement.spacedBy(if (isTight) 2.dp else 8.dp), Alignment.CenterVertically,
    ) {
        RoundButton(R.drawable.ic_close, str(R.string.close)) { close(Ending.Drafts) }
        if (isTight) Box(Modifier.weight(1f)) else Note(model, Modifier.weight(1f).padding(start = 4.dp))
        if (!isReady) return@Row
        if (room.isShort) Tools(model, hasWayBack = !isTight, width = if (isTight) ((room.width - 168.dp) / 4).coerceIn(34.dp, 43.dp) else 43.dp)
        RoundButton(R.drawable.ic_more_horiz, str(R.string.more), menu.anchor, onClick = menu::open)
        if (room.desk == 0.dp) SendButton(model)
    }
}

/** What is being written, and whether it is safe. */
@Composable
private fun Note(model: ComposeModel, modifier: Modifier) = Column(modifier) {
    val title = when (model.kind) {
        Kind.New -> str(R.string.new_message)
        Kind.Reply -> str(R.string.reply)
        Kind.Forward -> str(R.string.forward)
        Kind.Draft -> str(R.string.draft)
    }
    Text(title, Modifier.semantics { heading() }, weight = Bold, lines = 1)
    if (model.saveProblem != null) {
        Text(str(R.string.not_saved_yet_retrying), size = 12.sp, color = colors.amber, lines = 1)
    } else if (model.isSaved) {
        Text(str(R.string.draft_saved), size = 12.sp, color = colors.ink3, lines = 1)
    }
}

@Composable
internal fun SendButton(model: ComposeModel) {
    val isReady = model[Field.To].isNotEmpty()
    val shown by animateFloatAsState(if (isReady) 1f else 0.38f, tween(200))
    // Sending usually takes no time to speak of. Only when it does, the button says so.
    var isSlow by remember { mutableStateOf(false) }
    val isAtWork = model.stage == Stage.Checking || model.stage == Stage.Queueing
    LaunchedEffect(isAtWork) {
        isSlow = false
        if (!isAtWork) return@LaunchedEffect
        delay(300)
        isSlow = true
    }
    Box(Modifier.size(44.dp), Alignment.Center) {
        if (isSlow) {
            Spinner(color = colors.brand)
        } else {
            RoundButton(R.drawable.ic_arrow_upward, str(R.string.send), Modifier.graphicsLayer { alpha = shown }, isProminent = true) { app.scope.launch { model.send() } }
        }
    }
}
