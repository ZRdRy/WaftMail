package app.waftmail.features.search

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.ui.Bold
import app.waftmail.ui.Haptic
import app.waftmail.ui.Motion
import app.waftmail.ui.Text
import app.waftmail.ui.colors
import app.waftmail.ui.str
import kotlin.math.abs

private val CARD = RoundedCornerShape(34.dp)
private val SHADE = Color(0xff142c62)

/**
 * A finger that moves the top card sideways: right is done, left is later. One that sets out up or down is
 * left to what scrolls there.
 */
fun Modifier.throwsCards(pile: FlowPile): Modifier = pointerInput(pile) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        val tracker = VelocityTracker()
        tracker.addPointerInputChange(down)
        // What lies on the card takes this same touch for itself; what follows is still anyone's.
        awaitPointerEvent(PointerEventPass.Final)
        var over = 0f
        val first = awaitHorizontalTouchSlopOrCancellation(down.id) { change, past ->
            change.consume()
            over = past
        } ?: return@awaitEachGesture
        // The top one, also when it is still on its way back.
        val card = pile.top ?: return@awaitEachGesture
        card.isChosen = false
        val far = 96.dp.toPx()
        var isFar = abs(card.x.value) > far
        fun move(x: Float, y: Float) {
            // A key may have sent it away while the finger held it.
            if (card !== pile.top) return
            card.x.put(card.x.value + x)
            card.y.put(card.y.value + y * 0.25f)
            if (isFar == abs(card.x.value) > far) return
            isFar = !isFar
            if (isFar) Haptic.reached() else Haptic.receded()
        }
        move(over, 0f)
        val isLet = horizontalDrag(first.id) {
            tracker.addPointerInputChange(it)
            move(it.positionChange().x, it.positionChange().y)
            it.consume()
        }
        if (card.outcome != null) return@awaitEachGesture
        // A throw counts where the card would come to rest.
        val velocity = if (isLet) tracker.calculateVelocity().x else 0f
        val x = card.x.value
        val landing = x + velocity * 0.119f
        if (isLet && card === pile.top && abs(landing) > 120.dp.toPx() && landing > 0 == x > 0) {
            pile.finish(if (landing > 0) FlowOutcome.Archive else FlowOutcome.Snooze, velocity)
        } else {
            pile.release(card, velocity)
        }
    }
}

/**
 * Puts a card where the finger has it, a little tilted, and under those that lie on it a little lower and
 * smaller with each. While it moves only its layer changes. [depth]: how many lie on it.
 */
@Composable
fun Modifier.thrown(card: FlowCard, depth: Int): Modifier {
    val deep = animateFloatAsState(depth.toFloat(), Motion.spring(0.4))
    val shown = remember { Animatable(0f) }
    LaunchedEffect(shown) { shown.animateTo(1f, tween(250, easing = EaseOut)) }
    return layout { view, constraints ->
        val placed = view.measure(constraints)
        layout(placed.width, placed.height) {
            // One that has gone rests outside, but a display that unfolds is suddenly larger.
            if (card.outcome == null || card.isFlying) placed.placeWithLayer(0, 0) {
                transformOrigin = TransformOrigin(0.5f, 1f)
                scaleX = 1 - deep.value * 0.05f
                scaleY = scaleX
                rotationZ = (card.x.value / 26.dp.toPx()).coerceIn(-14f, 14f)
                translationX = card.x.value
                translationY = card.y.value + deep.value * 13.dp.toPx()
                alpha = shown.value
                shape = CARD
                // A shadow keeps the strength its card had first, unless its height changes as well.
                shadowElevation = 14.dp.toPx() * shown.value
                ambientShadowColor = SHADE
                spotShadowColor = SHADE.copy(alpha = 0.7f)
            }
        }
    }.background(colors.card, CARD).border(0.5.dp, colors.hairline, CARD)
}

/** Says on the card what letting go will do. */
@Composable
fun Stamps(card: FlowCard) = Row(Modifier.fillMaxWidth().padding(horizontal = 22.dp, vertical = 24.dp).clearAndSetSemantics {}, Arrangement.SpaceBetween) {
    // One that was chosen comes from the right as well, but means nothing by it.
    Stamp(FlowOutcome.Archive, -8f) { if (card.isChosen) 0f else card.x.value }
    Stamp(FlowOutcome.Snooze, 8f) { -card.x.value }
}

@Composable
private fun Stamp(outcome: FlowOutcome, tilt: Float, pull: () -> Float) = Text(
    str(outcome.title),
    Modifier.graphicsLayer {
        rotationZ = tilt
        alpha = pulled(pull())
    }.background(outcome.tint, CircleShape).padding(horizontal = 18.dp, vertical = 7.dp),
    19.sp, Bold, Color.White, lines = 1,
)

/** How clearly a card is on its way somewhere, from 0 to 1. */
fun Density.pulled(way: Float) = ((way - 24.dp.toPx()) / 80.dp.toPx()).coerceIn(0f, 1f)
