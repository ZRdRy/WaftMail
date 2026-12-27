package app.waftmail.ui

import androidx.annotation.DrawableRes
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.awaitHorizontalTouchSlopOrCancellation
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.requiredWidth
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChange
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.waftmail.stores.app
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlin.math.sign

/** A button behind a row that is swiped. [leaves]: the row surely goes away, and slides out with the swipe. */
class RowSwipe(val id: String, val title: String, @param:DrawableRes val icon: Int, val tint: Color, val leaves: Boolean, val run: () -> Unit)

/**
 * The one row of a list that is swiped, or stands open. [offers]: the buttons at one side of a row, which it
 * knows by its key in the list, the outermost first; `null` for what cannot be swiped.
 */
@Stable
class Swiping(val offers: (row: Any, toRight: Boolean) -> List<RowSwipe>?) {
    var id by mutableStateOf<Any?>(null)
        private set
    var buttons by mutableStateOf(emptyList<RowSwipe>())
        private set

    /** Letting go now does what the first button says. */
    var isFull by mutableStateOf(false)
        private set
    private var slide = Slide(0f, app.motion)
    val offset get() = slide.value

    /** It is done with, and on its way out or back. */
    private var isOver = false
    private var width = 0f

    fun begin(row: Any, width: Float) {
        if (id != row) {
            slide = Slide(0f, app.motion)
            id = row
        }
        isOver = false
        this.width = width
    }

    fun drag(by: Float, density: Density) {
        val row = id ?: return
        if (isOver) return
        val to = offset + by
        if (buttons.isEmpty() || offset == 0f || sign(to) != sign(offset)) buttons = if (to == 0f) emptyList() else offers(row, to > 0).orEmpty()
        // Without anything to do on that side the row resists.
        slide.put(if (buttons.isEmpty()) to.coerceIn(-width * 0.06f, width * 0.06f) else to.coerceIn(-width, width))
        val full = buttons.isNotEmpty() && abs(offset) > with(density) { maxOf(open + 56.dp.toPx(), minOf(width * 0.52f, 250.dp.toPx())) }
        if (full == isFull) return
        isFull = full
        if (full) Haptic.reached() else Haptic.receded()
    }

    fun release(velocity: Float, density: Density): Unit = with(density) {
        if (isOver) return
        val side = sign(offset)
        val isOpening = velocity * side > 380.dp.toPx()
        val isClosing = velocity * side < -380.dp.toPx()
        val first = buttons.firstOrNull()
        val wasFull = isFull
        isFull = false
        when {
            wasFull && first != null && !isClosing -> run(first, velocity)
            first != null && !isClosing && (isOpening || abs(offset) > open / 2) -> slide.go(side * open, velocity)
            else -> close(velocity)
        }
    }

    /** How far the row stands open for its buttons. */
    private val Density.open get() = (BUTTON * buttons.size + GAP).toPx()

    fun close(velocity: Float = 0f) {
        if (id == null) return
        val row = id
        isOver = true
        slide.go(0f, velocity) { if (id == row && offset == 0f) forget() }
    }

    fun run(button: RowSwipe, velocity: Float = 0f) {
        val row = id
        isOver = true
        if (!button.leaves) {
            button.run()
            return slide.go(0f) { if (id == row) forget() }
        }
        isFull = true
        slide.go(sign(offset) * width, velocity, Motion.quick()) {
            button.run()
            // Should it still be there, it comes back.
            if (id == row) slide.go(sign(offset) * width, spec = Motion.standard()) { close() }
        }
    }

    /** The row is gone, or back in its place. */
    fun forget() {
        id = null
        buttons = emptyList()
        isFull = false
    }

    companion object {
        val BUTTON = 76.dp
        val GAP = 8.dp
    }
}

/**
 * Hears the swipes for all rows of a list, which costs the rows nothing. A touch anywhere else closes
 * the row that stands open, and does no more than that. [sides]: how far the rows keep from the edges.
 */
fun Modifier.swipesRows(swiping: Swiping, list: LazyListState, sides: Dp = 0.dp, isAble: () -> Boolean = { true }): Modifier = pointerInput(swiping, sides) {
    awaitEachGesture {
        val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
        if (!isAble()) return@awaitEachGesture
        val y = down.position.y + list.layoutInfo.viewportStartOffset
        val item = list.layoutInfo.visibleItemsInfo.firstOrNull { y >= it.offset && y < it.offset + it.size }
        val open = swiping.id
        val x = down.position.x
        val isOnButtons = open != null && open == item?.key &&
            if (swiping.offset > 0) x < sides.toPx() + swiping.offset else x > size.width - sides.toPx() + swiping.offset
        if (open != null && !isOnButtons) down.consume()
        if (open != item?.key) swiping.close()
        val row = item?.key?.takeIf { swiping.offers(it, false) != null } ?: return@awaitEachGesture
        val tracker = VelocityTracker()
        tracker.addPointerInputChange(down)
        // The row takes this same touch for itself; what follows is still anyone's.
        awaitPointerEvent(PointerEventPass.Final)
        var over = 0f
        val first = awaitHorizontalTouchSlopOrCancellation(down.id) { change, past ->
            change.consume()
            over = past
        }
        if (first == null) {
            if (open == row && !isOnButtons) swiping.close()
            return@awaitEachGesture
        }
        swiping.begin(row, size.width.toFloat())
        swiping.drag(over, this)
        val isLet = horizontalDrag(first.id) {
            tracker.addPointerInputChange(it)
            swiping.drag(it.positionChange().x, this)
            it.consume()
        }
        if (isLet) swiping.release(tracker.calculateVelocity().x, this) else swiping.close()
    }
}

/** What lies behind a row that is swiped: one tile for each thing to do, which grow into the room it leaves. */
@Composable
fun SwipeButtons(swiping: Swiping, modifier: Modifier = Modifier) {
    val buttons = swiping.buttons
    val full by animateFloatAsState(if (swiping.isFull) 1f else 0f, Motion.quick())
    Layout(
        {
            for (button in buttons) {
                Box(Modifier.pressable(scale = 0.94f, corner = 20.dp) { swiping.run(button) }.clip(RoundedCornerShape(20.dp)).background(button.tint), Alignment.Center) {
                    Column(Modifier.requiredWidth(Swiping.BUTTON - Swiping.GAP), Arrangement.spacedBy(3.dp), Alignment.CenterHorizontally) {
                        Icon(button.icon, size = 22.dp, tint = Color.White)
                        Text(button.title, size = 12.5.sp, weight = Medium, color = Color.White, lines = 1)
                    }
                }
            }
        },
        modifier,
    ) { tiles, constraints ->
        val gap = Swiping.GAP.toPx()
        val revealed = abs(swiping.offset)
        val isLeft = swiping.offset > 0
        val height = (constraints.maxHeight - 8.dp.roundToPx()).coerceAtLeast(0)
        val each = ((revealed - gap * (tiles.size + 1)) / tiles.size.coerceAtLeast(1)).coerceAtLeast(0f)
        // All the way, the first one has all of it.
        val first = each + (revealed - 2 * gap - each).coerceAtLeast(0f) * full
        val placed = tiles.mapIndexed { at, tile -> tile.measure(Constraints.fixed((if (at == 0) first else each).roundToInt(), height)) }
        layout(constraints.maxWidth, constraints.maxHeight) {
            var from = gap
            placed.forEachIndexed { at, tile ->
                val x = if (isLeft) from else constraints.maxWidth - from - tile.width
                tile.placeWithLayer(x.roundToInt(), 4.dp.roundToPx()) {
                    alpha = (tile.width / 40.dp.toPx()).coerceIn(0f, 1f) * if (at == 0) 1f else 1 - full
                }
                from += tile.width + gap
            }
        }
    }
}

/** Moves the row while it is the one that is swiped. */
fun Modifier.swiped(swiping: Swiping): Modifier = graphicsLayer { translationX = swiping.offset }

/** A row that can be swiped, with its buttons behind it. [id]: its key in the list. */
@Composable
fun SwipedRow(swiping: Swiping, id: Any, modifier: Modifier = Modifier, content: @Composable () -> Unit) = Box(modifier) {
    val isSwiped = swiping.id == id
    if (isSwiped) SwipeButtons(swiping, Modifier.matchParentSize())
    Box(if (isSwiped) Modifier.swiped(swiping) else Modifier) { content() }
}
