package app.waftmail.ui

import android.os.SystemClock
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.tween
import androidx.compose.foundation.IndicationNodeFactory
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.interaction.FocusInteraction
import androidx.compose.foundation.interaction.HoverInteraction
import androidx.compose.foundation.interaction.InteractionSource
import androidx.compose.foundation.interaction.PressInteraction
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequesterModifierNode
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.ContentDrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.node.DelegatableNode
import androidx.compose.ui.node.DrawModifierNode
import androidx.compose.ui.node.invalidateDraw
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.launch

/**
 * Anything tappable that has its own look: it gives a little under the finger. It stands in front of
 * the background, which moves along. [standsFree]: there is room around it for the ring that shows the
 * focus of a keyboard. Inside something blue it would not be seen.
 */
@Composable
fun Modifier.pressable(
    isEnabled: Boolean = true, scale: Float = 0.95f, label: String? = null, role: Role? = Role.Button, corner: Dp = 14.dp,
    standsFree: Boolean = scale < 1, onLongClick: (() -> Unit)? = null, onClick: () -> Unit,
): Modifier = tapping(Give(scale, colors.brand, corner, if (standsFree) (-3).dp else 1.5.dp), isEnabled, label, role, onLongClick, onClick)

/** A row that is a button: it darkens under the finger, and a little under a pointer. */
@Composable
fun Modifier.tappable(
    isEnabled: Boolean = true, label: String? = null, role: Role? = Role.Button, onLongClick: (() -> Unit)? = null, onClick: () -> Unit,
): Modifier = tapping(darkening(), isEnabled, label, role, onLongClick, onClick)

/**
 * What is held and then moved is taken along: [take] is told where the finger took it. Held only, it is up
 * to whatever else hears about that.
 */
@Composable
fun Modifier.takenWhenHeld(key: Any?, canTake: () -> Boolean, take: (Offset) -> Boolean): Modifier {
    val may by rememberUpdatedState(canTake)
    val latest by rememberUpdatedState(take)
    return pointerInput(key) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            if (may() && movesAfterHold(down)) latest(down.position)
        }
    }
}

/** Whether the finger first stays in one place for long enough, and then moves. */
internal suspend fun AwaitPointerEventScope.movesAfterHold(down: PointerInputChange): Boolean {
    while (true) {
        val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: return false
        if (change.changedToUp()) return false
        val way = (change.position - down.position).getDistance()
        if (change.uptimeMillis - down.uptimeMillis < viewConfiguration.longPressTimeoutMillis) {
            if (way > viewConfiguration.touchSlop) return false
        } else if (way > viewConfiguration.touchSlop * 1.5f) {
            return true
        }
    }
}

/** Says whether it is a finger that scrolls. A wheel and the keys do that as well, but they never let go of what they pull. */
class Finger {
    internal var moved = 0L

    /** What it did is only heard of a moment later, when it may have left. */
    val isMoving get() = SystemClock.uptimeMillis() - moved < 100
}

fun Modifier.feels(finger: Finger): Modifier = pointerInput(finger) {
    awaitEachGesture {
        var way = Offset.Zero
        do {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            way += event.calculatePan()
            if (way.getDistance() >= viewConfiguration.touchSlop) finger.moved = SystemClock.uptimeMillis()
        } while (event.changes.any { it.pressed })
    }
}

/** While something leaves, it takes no touch any more: a button that is tapped twice acts once. */
fun Modifier.ignoresTouch(isLeaving: () -> Boolean): Modifier = pointerInput(Unit) {
    awaitPointerEventScope {
        while (true) {
            val event = awaitPointerEvent(PointerEventPass.Initial)
            if (isLeaving()) event.changes.forEach { it.consume() }
        }
    }
}

/** The same look for something that hears touches in its own way. */
@Composable
fun darkening(): IndicationNodeFactory = Darken(colors.wash2, colors.wash, colors.brand)

private fun Modifier.tapping(
    look: IndicationNodeFactory, isEnabled: Boolean, label: String?, role: Role?, onLongClick: (() -> Unit)?, onClick: () -> Unit,
) = if (onLongClick == null) {
    clickable(null, look, isEnabled, label, role, onClick)
} else {
    combinedClickable(null, look, isEnabled, label, role, onLongClick = onLongClick, onClick = onClick)
}

private data class Give(val scale: Float, val focus: Color, val corner: Dp, val inset: Dp) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = Node(interactionSource, this)

    private class Node(source: InteractionSource, val look: Give) : FeedbackNode(source) {
        private val given = Animatable(0f)

        override fun pressChanged() {
            coroutineScope.launch { if (isPressed) given.animateTo(1f, tween(80, easing = EaseOut)) else given.animateTo(0f, Motion.standard()) }
        }

        override fun ContentDrawScope.draw() {
            val content = this
            val factor = 1 - (1 - look.scale) * given.value
            if (factor == 1f) drawContent() else withTransform({ scale(factor, factor) }) { content.drawContent() }
            if (isFocused) drawFocus(look.focus, look.corner, look.inset)
        }
    }
}

private data class Darken(val pressed: Color, val pointed: Color, val focus: Color) : IndicationNodeFactory {
    override fun create(interactionSource: InteractionSource): DelegatableNode = Node(interactionSource, this)

    private class Node(source: InteractionSource, val look: Darken) : FeedbackNode(source) {
        private val shade = Animatable(0f)

        override fun pressChanged() {
            coroutineScope.launch { if (isPressed) shade.snapTo(1f) else shade.animateTo(0f, tween(300, easing = EaseOut)) }
        }

        override fun ContentDrawScope.draw() {
            if (isPointedAt) drawRect(look.pointed)
            if (shade.value > 0) drawRect(look.pressed, alpha = shade.value)
            drawContent()
            // Round like the card, whose corners would cut it off at the first row and the last one.
            if (isFocused) drawFocus(look.focus, 20.dp, 4.dp)
        }
    }
}

/** [inset]: how far from the edge the ring lies, below zero outside of it. */
private fun ContentDrawScope.drawFocus(color: Color, corner: Dp, inset: Dp) {
    val edge = inset.toPx()
    val area = Size(size.width - 2 * edge, size.height - 2 * edge)
    drawRoundRect(color, Offset(edge, edge), area, CornerRadius(minOf(corner.toPx() - minOf(edge, 0f), area.minDimension / 2)), style = Stroke(2.dp.toPx()))
}

/** The button that has the focus of a keyboard. */
var focusedButton: FocusRequesterModifierNode? = null
    private set

/** Hears what happens to something tappable. */
private abstract class FeedbackNode(private val source: InteractionSource) : Modifier.Node(), DrawModifierNode, FocusRequesterModifierNode {
    protected var isPressed = false
        private set
    protected var isPointedAt = false
        private set
    protected var isFocused = false
        private set(value) {
            field = value
            if (value) focusedButton = this else if (focusedButton === this) focusedButton = null
        }

    protected abstract fun pressChanged()

    override fun onDetach() {
        isFocused = false
    }

    override fun onAttach() {
        coroutineScope.launch {
            source.interactions.collect { interaction ->
                val wasPressed = isPressed
                when (interaction) {
                    is PressInteraction.Press -> isPressed = true
                    is PressInteraction.Release, is PressInteraction.Cancel -> isPressed = false
                    is HoverInteraction.Enter -> isPointedAt = true
                    is HoverInteraction.Exit -> isPointedAt = false
                    is FocusInteraction.Focus -> isFocused = true
                    is FocusInteraction.Unfocus -> isFocused = false
                }
                if (wasPressed != isPressed) pressChanged()
                invalidateDraw()
            }
        }
    }
}
