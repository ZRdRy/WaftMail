package app.waftmail.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameMillis
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.R
import app.waftmail.stores.Question
import app.waftmail.stores.Toasts
import app.waftmail.stores.app
import kotlin.math.ceil

/** The notes stand at the bottom of this view while it is on the screen. For a page with buttons where they would be otherwise. */
fun Modifier.holdsNotes(holds: Boolean = true): Modifier = composed {
    val id = remember { Any() }
    DisposableEffect(holds) { onDispose { app.toasts.rooms.remove(id) } }
    if (holds) onGloballyPositioned { app.toasts.rooms[id] = it.boundsInRoot() } else this
}

/**
 * The note at the bottom of the window. [floor]: from where to where the window has room for it across,
 * in pixels; [fold]: the strip a bent display has no room at, from top to bottom.
 */
@Composable
fun NoteLayer(floor: IntRange, fold: IntRange?) {
    val toasts = app.toasts
    val current = toasts.current
    // The one that leaves goes on being shown until it is gone.
    var shown by remember { mutableStateOf<List<Toasts.Toast>>(emptyList()) }
    if (current != null && current !in shown) shown = shown + current
    val bars = WindowInsets.systemBars
    val ime = WindowInsets.ime
    for (toast in shown) key(toast) {
        val out = rememberSlide(1f)
        val drag = rememberSlide()
        val isLeaving = toast !== current
        LaunchedEffect(isLeaving) {
            if (isLeaving) out.go(1f, spec = Motion.quick()) { shown = shown - toast } else out.go(0f, spec = Motion.spring(0.42, 0.82f))
        }
        val dragging = rememberDraggableState { drag.put((drag.value + it).coerceAtLeast(-6f)) }
        Box(
            Modifier.fillMaxSize().layout { note, constraints ->
                val side = 16.dp.roundToPx()
                val room = toasts.rooms.values.firstOrNull()
                val from = room?.left?.toInt() ?: floor.first
                val to = room?.right?.toInt() ?: floor.last
                val width = minOf(460.dp.roundToPx(), to - from - 2 * side)
                val placed = note.measure(Constraints(0, maxOf(0, width), 0, constraints.maxHeight))
                val edge = maxOf(bars.getBottom(this) + 2.dp.roundToPx(), 16.dp.roundToPx())
                val keyboard = ime.getBottom(this)
                var bottom = when {
                    room != null -> room.bottom.toInt() - 10.dp.roundToPx()
                    keyboard > edge -> constraints.maxHeight - keyboard - 10.dp.roundToPx() - 50.dp.roundToPx()
                    else -> constraints.maxHeight - edge - 62.dp.roundToPx()
                }
                // Not on a fold: above it.
                if (fold != null && bottom > fold.first && bottom - placed.height < fold.last) bottom = fold.first - 8.dp.roundToPx()
                layout(constraints.maxWidth, constraints.maxHeight) { placed.place(from + (to - from - placed.width) / 2, bottom - placed.height) }
            },
        ) {
            Note(
                toast,
                Modifier.graphicsLayer {
                    translationY = out.value * (size.height + 44.dp.toPx()) + drag.value
                    alpha = (1 - out.value).coerceIn(0f, 1f)
                }.draggable(dragging, Orientation.Vertical, onDragStopped = { velocity ->
                    if (drag.value > 26.dp.value * 2 || velocity > 700) toasts.finish()
                    drag.go(0f, spec = Motion.quick())
                }),
            )
        }
    }
}

@Composable
private fun Note(toast: Toasts.Toast, modifier: Modifier) {
    val shape = RoundedCornerShape(24.dp)
    val hasButton = toast.undo != null
    Row(
        modifier.shadow(16.dp, shape, ambientColor = Color(0x4d080e22), spotColor = Color(0x4d080e22)).background(colors.pick(0xf01e212a, 0xf53a3e4a), shape)
            .heightIn(min = 48.dp).padding(start = 16.dp, end = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
        Arrangement.spacedBy(10.dp), Alignment.CenterVertically,
    ) {
        if (toast.isCountdown) CountdownRing(toast.ends, toast.seconds) else Icon(toast.icon, size = 21.dp, tint = Color(0xff9cc4ff))
        Text(
            toast.text, Modifier.weight(1f, false).padding(top = 9.dp, bottom = 9.dp, end = if (hasButton) 0.dp else 10.dp), 15.5.sp, color = Color.White,
            lines = if (hasButton) 2 else 3,
        )
        if (hasButton) {
            Box(Modifier.pressable(corner = 17.dp) { app.toasts.undoCurrent() }.background(Color.White.copy(alpha = 0.15f), CircleShape).heightIn(min = 34.dp).padding(horizontal = 16.dp), Alignment.Center) {
                Text(toast.undoTitle, size = 15.5.sp, weight = Semibold, color = Color.White, lines = 1)
            }
        }
    }
}

/** Seconds left, inside a ring that empties. */
@Composable
fun CountdownRing(ends: Long, seconds: Double, modifier: Modifier = Modifier) {
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(ends) { while (now < ends) withFrameMillis { now = System.currentTimeMillis() } }
    val left = ((ends - now) / 1000.0).coerceAtLeast(0.0)
    Box(modifier.size(25.dp), Alignment.Center) {
        Canvas(Modifier.size(25.dp)) {
            val line = 2.6.dp.toPx()
            val room = Size(size.width - line, size.height - line)
            drawArc(Color.White.copy(alpha = 0.2f), 0f, 360f, false, Offset(line / 2, line / 2), room, style = Stroke(line))
            drawArc(Color(0xff7fb6ff), -90f, (360 * left / maxOf(seconds, 0.1)).toFloat(), false, Offset(line / 2, line / 2), room, style = Stroke(line, cap = StrokeCap.Round))
        }
        Text(ceil(left).toInt().toString(), size = 12.sp, weight = Semibold, color = Color.White, hasEvenDigits = true)
    }
}

/** What has to be answered before something happens, in the middle of the window or of the page [floor] and [ceiling] leave. */
@Composable
fun QuestionLayer(floor: IntRange, ceiling: IntRange?) {
    val open = app.toasts.question
    var shown by remember { mutableStateOf(open) }
    if (open != null) shown = open
    val question = shown ?: return
    val grown = rememberSlide()
    LaunchedEffect(question, open == null) {
        if (open != null) grown.go(1f, spec = Motion.spring(0.32, 0.88f)) else grown.go(0f, spec = Motion.spring(0.2)) { if (app.toasts.question == null) shown = null }
    }
    val bars = WindowInsets.systemBars
    val ime = WindowInsets.ime
    fun answer(act: () -> Unit) {
        app.toasts.question = null
        act()
    }
    Box(
        Modifier.fillMaxSize().graphicsLayer { alpha = grown.value.coerceIn(0f, 1f) }.background(Color.Black.copy(alpha = if (colors.isDark) 0.5f else 0.28f))
            .pointerInput(question) { detectTapGestures { app.toasts.question = null } },
    ) {
        QuestionCard(
            question,
            Modifier.layout { card, constraints ->
                val side = 28.dp.roundToPx()
                val top = maxOf(bars.getTop(this), ceiling?.first ?: 0)
                val bottom = minOf(constraints.maxHeight - maxOf(bars.getBottom(this), ime.getBottom(this)), ceiling?.last ?: constraints.maxHeight)
                val width = minOf(330.dp.roundToPx(), floor.last - floor.first - 2 * side)
                val placed = card.measure(Constraints(width, width, 0, maxOf(0, bottom - top - 16.dp.roundToPx())))
                layout(constraints.maxWidth, constraints.maxHeight) {
                    placed.place(floor.first + (floor.last - floor.first - placed.width) / 2, top + (bottom - top - placed.height) / 2)
                }
            }.graphicsLayer {
                val size = 0.9f + 0.1f * grown.value
                scaleX = size
                scaleY = size
            },
            ::answer,
        )
    }
}

@Composable
private fun QuestionCard(question: Question, modifier: Modifier, answer: (() -> Unit) -> Unit) {
    Column(
        modifier.floating(RoundedCornerShape(32.dp), elevation = 24.dp).ignoresTouch { app.toasts.question == null }.pointerInput(Unit) { detectTapGestures {} }
            .semantics { paneTitle = question.title }.padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 16.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(question.title, Modifier.padding(horizontal = 8.dp).semantics { heading() }, 18.sp, Semibold, align = TextAlign.Center, isBalanced = true)
        if (question.text != null) {
            Text(question.text, Modifier.padding(start = 8.dp, end = 8.dp, top = 7.dp), 14.5.sp, color = colors.ink2, align = TextAlign.Center, lineSpacing = 2f)
        }
        Column(Modifier.padding(top = 20.dp).fillMaxWidth(), Arrangement.spacedBy(8.dp)) {
            WideButton(question.confirm, kind = if (question.isDestructive) ButtonKind.Destructive else ButtonKind.Prominent, height = 47.dp) { answer(question.run) }
            question.other?.let { (title, run) -> WideButton(title, kind = ButtonKind.Soft, height = 47.dp) { answer(run) } }
            WideButton(str(R.string.cancel), kind = ButtonKind.Soft, height = 47.dp) { answer {} }
        }
    }
}
