package app.waftmail.features.compose.keyboard

import androidx.annotation.DrawableRes
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.input.clearText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.features.compose.ai.AiProblem
import app.waftmail.features.compose.ai.Drafting
import app.waftmail.features.compose.keyboard.Keyboard.Companion.BAR_HEIGHT
import app.waftmail.features.compose.keyboard.Keyboard.Panel
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.message.ask
import app.waftmail.features.compose.page.SendButton
import app.waftmail.features.compose.page.composePaper
import app.waftmail.features.compose.text.HtmlText
import app.waftmail.stores.app
import app.waftmail.ui.BarIcon
import app.waftmail.ui.Field
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Keys
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Medium
import app.waftmail.ui.Motion
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.fadedBottom
import app.waftmail.ui.floating
import app.waftmail.ui.pressable
import app.waftmail.ui.shrinksToFit
import app.waftmail.ui.str

/** What the row above the keyboard is for at the moment. */
private enum class Use { Tools, Asking, Versions }

/** The row above the keyboard: the tools, or what to tell the AI, or the versions it wrote. */
@Composable
fun ComposeBar(model: ComposeModel, hasTools: Boolean) {
    val use = if (model.drafting.isShown) Use.Versions else if (model.isAsking) Use.Asking else Use.Tools
    if (use == Use.Tools && !hasTools) return
    val room = LocalRoom.current
    Row(
        Modifier.fadedBottom(composePaper).height(BAR_HEIGHT).padding(start = room.left + 12.dp, end = room.right + 12.dp, top = 8.dp, bottom = 8.dp),
        Arrangement.spacedBy(8.dp), Alignment.CenterVertically,
    ) {
        Crossfade(use, Modifier.weight(1f).floating(CircleShape).height(48.dp), Motion.quick()) { shown ->
            when (shown) {
                Use.Tools -> Row(Modifier.fillMaxSize().padding(horizontal = 6.dp), verticalAlignment = Alignment.CenterVertically) { Tools(model) { Spacer(Modifier.weight(1f)) } }
                Use.Asking -> AskBar(model)
                Use.Versions -> VersionBar(model.drafting)
            }
        }
        // Where the hand is anyway. Pressed on the half that stands upright, it would tilt that.
        if (room.desk > 0.dp) SendButton(model)
    }
}

/** Four tools, each with a panel in the keyboard's place, and after [between] the way back to the keyboard. */
@Composable
fun Tools(model: ComposeModel, hasWayBack: Boolean = true, width: Dp = 43.dp, between: @Composable () -> Unit = {}) {
    val keyboard = model.keyboard
    fun open(panel: Panel) {
        Haptic.tick()
        // There is nothing to change in an empty text: ask right away what to write.
        if (panel == Panel.Ai && keyboard.panel != Panel.Ai && model.editor.isBlank && app.aiEnabled) model.ask() else keyboard.toggle(panel)
    }
    @Composable
    fun Tool(@DrawableRes icon: Int, name: String, panel: Panel) = BarIcon(icon, name, width = width, iconSize = 23.dp, isOn = keyboard.panel == panel) { open(panel) }
    Tool(R.drawable.ic_format_size, str(R.string.format), Panel.Format)
    Tool(R.drawable.ic_attach_file, str(R.string.attachments_2), Panel.Attachments)
    Tool(R.drawable.ic_auto_awesome, str(R.string.write_with_ai), Panel.Ai)
    Tool(R.drawable.ic_add, str(R.string.insert), Panel.Insert)
    between()
    if (!hasWayBack) return
    val isPanel = keyboard.panel != null
    BarIcon(
        if (isPanel) R.drawable.ic_keyboard else R.drawable.ic_keyboard_arrow_down, if (isPanel) str(R.string.show_keyboard) else str(R.string.hide_keyboard),
        Modifier.alpha(if (keyboard.isOpen) 1f else 0f), width, iconSize = 23.dp, isEnabled = keyboard.isOpen,
    ) {
        Haptic.tick()
        if (isPanel) keyboard.show() else keyboard.hide()
    }
}

/** Telling the AI what to write. */
@Composable
private fun AskBar(model: ComposeModel) {
    val state = model.input(Field.Ask)
    val focus = model.requester(Field.Ask)
    val isEmpty = HtmlText.trimmed(state.text.toString()).isEmpty()
    LaunchedEffect(Unit) { focus.requestFocus() }
    fun go() {
        val wish = HtmlText.trimmed(state.text.toString())
        if (wish.isEmpty()) return
        state.clearText()
        model.isAsking = false
        model.drafting.write(wish)
    }
    Row(Modifier.fillMaxSize().padding(start = 14.dp, end = 4.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Icon(R.drawable.ic_auto_awesome, size = 21.dp, tint = colors.brand)
        Field(
            state, str(R.string.tell_ai_what_to_write), Modifier.weight(1f).onFocusChanged { if (it.isFocused) model.didFocus(Field.Ask) else model.didBlur(Field.Ask) },
            16.5.sp, keyboard = Keys.sentences(ImeAction.Go), focus = focus, placeholderColor = colors.ink3, onAction = ::go,
        )
        if (isEmpty) {
            BarIcon(R.drawable.ic_close, str(R.string.cancel), width = 40.dp, height = 40.dp, iconSize = 20.dp) { model.focus(Field.Body) }
        } else {
            Go(R.drawable.ic_arrow_upward, str(R.string.generate), ::go)
        }
    }
}

/** The round blue button at the end of the row. */
@Composable
private fun Go(@DrawableRes icon: Int, name: String, onClick: () -> Unit) =
    Box(Modifier.pressable(corner = 20.dp, onClick = onClick).background(colors.brand, CircleShape).size(40.dp).semantics { contentDescription = name }, Alignment.Center) {
        Icon(icon, size = 21.dp, tint = Color.White)
    }

/** While the AI writes, and afterwards: going through the versions, or having another one written. */
@Composable
private fun VersionBar(drafting: Drafting) = Row(Modifier.fillMaxSize().padding(start = 6.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
    val problem = drafting.problem
    when {
        drafting.isWriting -> {
            val beat by rememberInfiniteTransition().animateFloat(1f, 0.35f, infiniteRepeatable(tween(600, easing = LinearEasing), RepeatMode.Reverse))
            Icon(R.drawable.ic_auto_awesome, Modifier.padding(start = 10.dp, end = 7.dp).graphicsLayer { alpha = beat }, 20.dp, colors.brand)
            Text(str(R.string.writing), Modifier.weight(1f), 15.sp, color = colors.ink2, lines = 1)
            Word(str(R.string.stop), R.drawable.ic_stop_fill) { drafting.stop() }
        }
        problem != null -> Failed(drafting, problem)
        else -> {
            val count = drafting.versions.size
            val at = drafting.current
            BarIcon(R.drawable.ic_chevron_left, str(R.string.previous_version), width = 36.dp, isEnabled = at > 0) { drafting.show(at - 1) }
            val spoken = str(R.string.version_of, at + 1, count)
            Text("${at + 1}/$count", Modifier.semantics { contentDescription = spoken }, 14.sp, color = colors.ink2, hasEvenDigits = true, lines = 1)
            BarIcon(R.drawable.ic_chevron_right, str(R.string.next_version), width = 36.dp, isEnabled = at < count - 1) { drafting.show(at + 1) }
            Row(Modifier.weight(1f).shrinksToFit(), Arrangement.End) {
                Word(str(R.string.another)) { drafting.redo(Drafting.Revision.Different) }
                Word(str(R.string.shorter)) { drafting.redo(Drafting.Revision.Shorter) }
                Word(str(R.string.longer)) { drafting.redo(Drafting.Revision.Longer) }
            }
            Go(R.drawable.ic_check, str(R.string.use_this_version)) {
                Haptic.tick()
                drafting.accept()
            }
        }
    }
}

@Composable
private fun RowScope.Failed(drafting: Drafting, problem: AiProblem) {
    Text(problem.words, Modifier.weight(1f).padding(start = 12.dp), 14.sp, color = colors.ink2, lines = 2)
    if (problem.needsSettings) Word(str(R.string.set_up)) { drafting.openSettings() } else Word(str(R.string.retry)) { drafting.retry() }
    BarIcon(R.drawable.ic_close, str(R.string.dismiss), width = 40.dp, iconSize = 20.dp) { drafting.accept() }
}

@Composable
private fun Word(name: String, @DrawableRes icon: Int? = null, onClick: () -> Unit) = Row(
    Modifier.pressable(scale = 0.94f, corner = 12.dp) {
        Haptic.tick()
        onClick()
    }.height(44.dp).padding(horizontal = 8.dp),
    Arrangement.spacedBy(5.dp), Alignment.CenterVertically,
) {
    if (icon != null) Icon(icon, size = 17.dp)
    Text(name, size = 15.sp, weight = Medium, lines = 1)
}
