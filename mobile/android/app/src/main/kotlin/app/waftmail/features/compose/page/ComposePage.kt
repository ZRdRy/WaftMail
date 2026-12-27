package app.waftmail.features.compose.page

import androidx.compose.animation.core.animateDpAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.draganddrop.dragAndDropTarget
import androidx.compose.foundation.gestures.BringIntoViewSpec
import androidx.compose.foundation.gestures.LocalBringIntoViewSpec
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.waftmail.R
import app.waftmail.features.compose.keyboard.ComposeBar
import app.waftmail.features.compose.keyboard.ComposePanels
import app.waftmail.features.compose.message.ComposeModel
import app.waftmail.features.compose.message.ComposeModel.Field
import app.waftmail.features.compose.message.ComposeModel.Kind
import app.waftmail.features.compose.message.ComposeModel.Phase
import app.waftmail.features.compose.message.ComposeModel.Stage
import app.waftmail.features.compose.message.openAgain
import app.waftmail.features.compose.message.save
import app.waftmail.features.compose.message.send
import app.waftmail.stores.app
import app.waftmail.ui.ButtonKind
import app.waftmail.ui.Deed
import app.waftmail.ui.Deeds
import app.waftmail.ui.Icon
import app.waftmail.ui.LocalRoom
import app.waftmail.ui.Motion
import app.waftmail.ui.OnBack
import app.waftmail.ui.Shortcut
import app.waftmail.ui.Text
import app.waftmail.ui.WideButton
import app.waftmail.ui.colors
import app.waftmail.ui.holdsNotes
import app.waftmail.ui.isInFront
import app.waftmail.ui.str
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** What a message is written on. */
val composePaper: Color @Composable get() = colors.pick(0xffffffff, 0xff191a1f)

/** The page: the buttons at the top, what is written, and the tools above the keyboard. */
@Composable
fun ComposePage(model: ComposeModel, id: String) {
    val room = LocalRoom.current
    val keyboard = model.keyboard
    val isReady = model.phase == Phase.Ready
    val scroll = rememberScrollState()
    val caret = remember(model) { CaretScroll(scroll) }
    val sources = rememberSources(model)
    val drop = remember(model) { ComposeDrop(model) }
    keyboard.Follow()
    // The text ends at the crease of a display that stands half open.
    val desk = animateDpAsState(room.desk, Motion.standard())
    val isInFront = isInFront
    Watch(model, isInFront, isLast = app.router.isLast(id))
    OnBack(keyboard.panel != null && room.desk == 0.dp, keyboard::closePanel)
    OnBack(model.isAsking) { model.isAsking = false }
    OnBack(model.drafting.isWriting, model.drafting::stop)
    if (isReady && isInFront && model[Field.To].isNotEmpty() && model.stage == Stage.Writing) {
        Deeds.Offer(mapOf(Shortcut.Send to Deed(str(R.string.send)) { app.scope.launch { model.send() } }))
    }
    val line = with(LocalDensity.current) { 48.dp.toPx() }
    CompositionLocalProvider(LocalBringIntoViewSpec provides remember(caret, line) { Calm(line) { caret.covered } }) {
        Layout(
            contents = listOf(
                { if (isReady) Written(model, caret) else Problem(model) },
                { ComposeHeader(model, sources) },
                { if (isReady) ComposeBar(model, hasTools = !room.isShort) },
                { if (isReady) ComposePanels(model, sources) },
                { DropSign(drop) },
                { Spacer(Modifier.holdsNotes(isInFront)) },
            ),
            Modifier.fillMaxSize().background(composePaper).dragAndDropTarget(drop::takes, drop)
                // Typing on a real keyboard needs no panel.
                .onPreviewKeyEvent { event ->
                    if (keyboard.panel != null && event.nativeKeyEvent.let { it.isPrintingKey && !it.isCtrlPressed }) keyboard.giveWay()
                    false
                },
        ) { parts, constraints ->
            val (page, header, bar, panels, sign) = parts
            val width = constraints.maxWidth
            val height = constraints.maxHeight
            val across = Constraints(width, width, 0, height)
            val top = header.map { it.measure(across) }
            val tools = bar.map { it.measure(across) }
            val panel = panels.map { it.measure(Constraints.fixed(width, keyboard.panelHeight)) }
            val above = top.maxOf { it.height }
            // What is below the page's own edge does not count: a sheet may stand clear of the keyboard.
            val well = maxOf(room.keyboard(), keyboard.kept.value.roundToInt())
            val edge = maxOf(well, room.bottom.roundToPx())
            val toolsTop = height - edge - tools.sumOf { it.height }
            val free = (height - above - maxOf(well, desk.value.roundToPx())).coerceAtLeast(0)
            val text = page.map { it.measure(Constraints.fixed(width, free)) }
            // Only now is it known how far the page can scroll.
            caret.fit(free, maxOf(0, above + free - toolsTop), 18.dp.roundToPx())
            val over = sign.map { it.measure(Constraints.fixed(width, height)) }
            val notes = parts[5].map { it.measure(Constraints.fixed(width, maxOf(0, toolsTop))) }
            layout(width, height) {
                text.forEach { it.place(0, above) }
                top.forEach { it.place(0, 0) }
                panel.forEach { it.place(0, height - keyboard.kept.value.roundToInt()) }
                tools.forEach { it.place(0, toolsTop) }
                over.forEach { it.place(0, 0) }
                notes.forEach { it.place(0, 0) }
            }
        }
    }
}

/** What is larger than a [line], like the text, keeps its own caret in view. The tools cover the lower end of the page. */
private class Calm(private val line: Float, private val covered: () -> Int) : BringIntoViewSpec {
    override fun calculateScrollDistance(offset: Float, size: Float, containerSize: Float): Float {
        val seen = containerSize - covered()
        return if (size > maxOf(seen / 2, line)) 0f else super.calculateScrollDistance(offset, size, seen)
    }
}

/** Everything that is written, on one page that scrolls. A tap below it goes on at the end of the text. */
@Composable
private fun Written(model: ComposeModel, caret: CaretScroll) {
    val margin = with(LocalDensity.current) { 18.dp.roundToPx() to 60.dp.roundToPx() }
    LaunchedEffect(caret) { caret.follow { if (model.drafting.isWriting) margin.second else margin.first } }
    Box(Modifier.fillMaxSize().pointerInput(model) { detectTapGestures { model.typeBelow() } }) {
        Column(Modifier.fillMaxWidth().verticalScroll(caret.state).then(caret.page)) {
            ComposeFields(model)
            ComposeText(model, caret)
        }
    }
}

/** What goes on around the page: what is typed counts as a change, typing starts, and nothing is lost when the app is left. */
@Composable
private fun Watch(model: ComposeModel, isInFront: Boolean, isLast: Boolean) {
    var hasStarted by remember(model) { mutableStateOf(false) }
    val front by rememberUpdatedState(isInFront)
    LaunchedEffect(model) {
        snapshotFlow { (Field.people + Field.Subject).map(model::typed) }.drop(1).collect { model.touch() }
    }
    // Typing starts once the page is up: where it was left, or where something is missing.
    val isReady = model.phase == Phase.Ready
    LaunchedEffect(model, isReady) {
        if (!isReady || hasStarted || model.drafting.isShown) return@LaunchedEffect
        delay(420)
        hasStarted = true
        if (model.focus != null || !front) return@LaunchedEffect
        val last = model.lastFocus
        if (last == null && model.kind == Kind.Draft) model.editor.moveToEnd()
        model.focus(last ?: if (model[Field.To].isEmpty()) Field.To else Field.Body)
    }
    // What was opened from the page is closed again.
    LaunchedEffect(isLast) {
        val field = model.goesOnAt ?: return@LaunchedEffect
        if (!isLast) return@LaunchedEffect
        model.goesOnAt = null
        delay(120)
        model.focus(field)
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { app.scope.launch { model.save() } }
}

/** The message cannot be opened: what is wrong, and a way on. */
@Composable
private fun Problem(model: ComposeModel) {
    val (reason, action) = when (val phase = model.phase) {
        is Phase.Failed -> phase.reason to str(R.string.retry)
        Phase.Unsure -> str(R.string.waft_couldnt_tell_whether_the_last) to str(R.string.keep_editing)
        else -> return
    }
    Column(Modifier.fillMaxSize().padding(horizontal = 40.dp), Arrangement.spacedBy(18.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        Icon(R.drawable.ic_error, size = 32.dp, tint = colors.ink4)
        Text(reason, size = 16.sp, color = colors.ink2, align = TextAlign.Center, isBalanced = true)
        WideButton(action, Modifier, ButtonKind.Soft, onClick = model::openAgain)
    }
}
