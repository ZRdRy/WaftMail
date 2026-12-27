package app.waftmail.features.settings

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import app.waftmail.ui.Haptic
import app.waftmail.ui.Icon
import app.waftmail.ui.Motion
import app.waftmail.ui.cardColor
import app.waftmail.ui.rememberSlide
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.sign

/** What becomes of a row that is pushed aside. [leaves]: it goes for good. */
class Push(@param:DrawableRes val icon: Int, val tint: Color, val name: String, val leaves: Boolean, val run: () -> Unit) {
    /** The same for those who do not swipe. */
    val action get() = CustomAccessibilityAction(name) {
        run()
        true
    }
}

/** A row that can be pushed aside. Once that is far enough, what the colour behind it says happens. */
@Composable
fun PushableRow(toLeft: Push?, toRight: Push? = null, content: @Composable () -> Unit) {
    val slide = rememberSlide()
    var width by remember { mutableIntStateOf(0) }
    val density = LocalDensity.current
    val enough = with(density) { minOf(width * 0.4f, 150.dp.toPx()) }
    val side by remember { derivedStateOf { sign(slide.value) } }
    val isEnough by remember(enough) { derivedStateOf { abs(slide.value) > enough } }
    val push = if (side < 0) toLeft else if (side > 0) toRight else null
    val drag = rememberDraggableState { by ->
        val wasEnough = isEnough
        val to = slide.value + by
        // With nothing to do on that side the row resists.
        slide.put(if ((if (to < 0) toLeft else toRight) == null) slide.value + by * 0.12f else to.coerceIn(-width.toFloat(), width.toFloat()))
        if (isEnough != wasEnough && push != null) if (isEnough) Haptic.reached() else Haptic.receded()
    }
    Box(
        Modifier.clipToBounds().onSizeChanged { width = it.width }.draggable(drag, Orientation.Horizontal, onDragStopped = { velocity ->
            val isFlung = velocity * side > with(density) { 900.dp.toPx() }
            val isBack = velocity * side < with(density) { -300.dp.toPx() }
            if (push == null || isBack || !isEnough && !isFlung) {
                slide.go(0f, velocity)
            } else if (push.leaves) {
                slide.go(side * width, velocity, Motion.quick()) { push.run() }
            } else {
                push.run()
                slide.go(0f)
            }
        }),
    ) {
        if (push != null) {
            val grown by animateFloatAsState(if (isEnough) 1.15f else 0.9f, Motion.quick())
            Box(Modifier.matchParentSize().background(push.tint).padding(horizontal = 24.dp), if (side < 0) Alignment.CenterEnd else Alignment.CenterStart) {
                Icon(push.icon, Modifier.graphicsLayer {
                    scaleX = grown
                    scaleY = grown
                }, 24.dp, Color.White)
            }
        }
        Box(Modifier.offset { IntOffset(slide.value.roundToInt(), 0) }.fillMaxWidth().background(cardColor)) { content() }
    }
}
