package app.waftmail.ui

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.zIndex
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/** What a finger does to take a row along. */
enum class Grip {
    Hold,

    /** Held only, the row opens its menu. */
    HoldAndMove,

    /** The row has a handle for it. */
    Touch,
}

/**
 * Lets rows of a list be put into another order: the one in the hand rises and follows the finger, and its
 * neighbours make room for it. Rows are known by their keys in the list, and may also stand side by side.
 */
@Stable
class Reordering(private val list: LazyListState, private val scope: CoroutineScope, private val settling: Slide) {
    /** The row in the hand, or on its way to its place. */
    private var moving by mutableStateOf<String?>(null)
    private var isHeld by mutableStateOf(false)

    /** The rows it is among, as they stand at the moment. */
    private var order by mutableStateOf(emptyList<String>())

    /** The place of the first of them in the list. */
    private var first = 0

    /** Where the finger wants its upper edge in the list, or its left one. */
    private var top by mutableFloatStateOf(0f)

    /** Its last step: until the list is laid out again it still is where it was, by its index, and not yet at its new offset. */
    private var left = -1
    private var next = 0
    private var scrolling: Job? = null

    fun isMoving(key: String) = key == moving
    fun isInHand(key: String) = isHeld && key == moving

    /** The rows in the order to show them. */
    fun <T> arranged(rows: List<T>, key: (T) -> String): List<T> =
        if (isHeld) rows.sortedBy { row -> order.indexOf(key(row)).takeIf { it >= 0 } ?: order.size } else rows

    /** How far from its place a row is drawn. */
    fun shift(key: String): Float = if (key != moving) 0f else if (isHeld) place?.let { edge(it.size) - it.offset } ?: 0f else settling.value

    private val place get() = list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == moving }

    /** Where that edge is: as far as the finger wants it, but never over what stands before the rows or after them. */
    private fun edge(size: Int): Float {
        val rows = list.layoutInfo.visibleItemsInfo
        val before = rows.firstOrNull { it.index == first }?.offset?.toFloat() ?: Float.NEGATIVE_INFINITY
        val after = rows.firstOrNull { it.index == first + order.lastIndex }?.let { (it.offset + it.size - size).toFloat() } ?: Float.POSITIVE_INFINITY
        return top.coerceIn(before, maxOf(before, after))
    }

    private fun lift(key: String, rows: List<String>) {
        moving = key
        order = rows
        first = (place?.index ?: 0) - rows.indexOf(key)
        top = place?.offset?.toFloat() ?: 0f
        left = -1
        isHeld = true
        Haptic.hold()
        scrolling = scope.launch {
            // At the edge of what can be seen the list goes on by itself.
            while (true) {
                withFrameNanos {}
                val row = place ?: continue
                val info = list.layoutInfo
                val below = top + row.size - (info.viewportEndOffset - info.afterContentPadding)
                val by = if (top < 0) top else if (below > 0) below else continue
                if (list.dispatchRawDelta((by * 0.14f).coerceIn(-28f, 28f)) != 0f) makeRoom()
            }
        }
    }

    /** [finger]: where it is on the place of the row, and [start] where it took the row. */
    private fun drag(finger: Offset, start: Offset) {
        val way = finger - start
        top = (place?.offset ?: return) + if (list.layoutInfo.orientation == Orientation.Vertical) way.y else way.x
        makeRoom()
    }

    private fun makeRoom() {
        val rows = list.layoutInfo.visibleItemsInfo
        val row = place ?: return
        if (row.index == left) return
        left = -1
        val at = order.indexOf(moving)
        val above = rows.firstOrNull { at > 0 && it.key == order[at - 1] }
        val below = rows.firstOrNull { at < order.lastIndex && it.key == order[at + 1] }
        val to = if (above != null && top < above.offset + above.size / 2) {
            next = above.offset
            at - 1
        } else if (below != null && top + row.size > below.offset + below.size / 2) {
            next = below.offset + below.size - row.size
            at + 1
        } else {
            return
        }
        left = row.index
        order = order.toMutableList().apply { add(to, removeAt(at)) }
        Haptic.tick()
        // The list keeps the first row it shows where it is, and would follow it.
        list.requestScrollToItem(list.firstVisibleItemIndex, list.firstVisibleItemScrollOffset)
    }

    private fun drop(onMove: (List<String>) -> Unit) {
        scrolling?.cancel()
        val row = moving
        settling.put(place?.let { edge(it.size) - if (it.index == left) next else it.offset } ?: 0f)
        isHeld = false
        settling.go(0f, spec = Motion.quick()) { if (moving == row && !isHeld) moving = null }
        onMove(order)
    }

    /** Goes on the place of a row. [rows]: the keys of all it can be among. */
    @Composable
    fun handle(key: String, rows: List<String>, grip: Grip = Grip.Hold, onMove: (List<String>) -> Unit): Modifier {
        val among by rememberUpdatedState(rows)
        val moved by rememberUpdatedState(onMove)
        return Modifier.pointerInput(key, grip) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                val isTaken = among.size > 1 && when (grip) {
                    Grip.Hold -> staysDown(down)
                    Grip.HoldAndMove -> movesAfterHold(down)
                    Grip.Touch -> true
                }
                // Another finger may have one already.
                if (!isTaken || isHeld) return@awaitEachGesture
                if (grip == Grip.HoldAndMove) menus.close()
                lift(key, among)
                try {
                    while (true) {
                        val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                        drag(change.position, down.position)
                        // Nothing else hears of it: it is no tap, and no scrolling.
                        change.consume()
                        if (change.changedToUpIgnoreConsumed()) break
                    }
                } finally {
                    drop(moved)
                }
            }
        }
    }
}

/** Whether the finger stays in one place for long enough. If it moves earlier, it scrolls the list or pushes the row aside. */
private suspend fun AwaitPointerEventScope.staysDown(down: PointerInputChange): Boolean = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
    // The touch itself is consumed by the row, which waits for a tap. Only what comes after it counts.
    awaitPointerEvent(PointerEventPass.Final)
    while (true) {
        val change = awaitPointerEvent(PointerEventPass.Final).changes.firstOrNull { it.id == down.id } ?: break
        val hasMoved = change.isConsumed || (change.position - down.position).getDistance() > viewConfiguration.touchSlop
        if (hasMoved || change.changedToUpIgnoreConsumed()) break
    }
} == null

/**
 * A row of a card drawn row by row that can be dragged to another place. [inset]: where the line above it
 * starts. [hold] goes on its place, and [handle] as well, on the part at its end.
 */
@Composable
fun LazyItemScope.MovableRow(
    key: String, isFirst: Boolean, isLast: Boolean, reordering: Reordering, inset: Dp, hold: Modifier, handle: Modifier? = null, content: @Composable () -> Unit,
) {
    val isMoving = reordering.isMoving(key)
    val rise by animateFloatAsState(if (reordering.isInHand(key)) 1f else 0f, Motion.quick())
    Box(gliding(!isMoving).zIndex(if (isMoving) 1f else 0f).then(hold)) {
        // The card goes on where the row was taken from.
        if (isMoving) Box(Modifier.matchParentSize().cardRow(isFirst, isLast, inset))
        Box(Modifier.padding(horizontal = 16.dp).graphicsLayer {
            translationY = reordering.shift(key)
            scaleX = 1 + 0.02f * rise
            scaleY = 1 + 0.02f * rise
            shadowElevation = 12.dp.toPx() * rise
            shape = CardShape
        }.cardRow(isFirst || isMoving, isLast || isMoving, inset, margin = 0.dp, color = lerp(cardColor, colors.raised, rise))
            .border(0.5.dp, colors.hairline.copy(alpha = colors.hairline.alpha * rise), CardShape)) { content() }
        if (handle != null) Box(Modifier.matchParentSize().padding(end = 16.dp).wrapContentWidth(Alignment.End).width(56.dp).then(handle))
    }
}

@Composable
fun rememberReordering(list: LazyListState): Reordering {
    val scope = rememberCoroutineScope()
    val settling = rememberSlide()
    return remember(list) { Reordering(list, scope, settling) }
}
