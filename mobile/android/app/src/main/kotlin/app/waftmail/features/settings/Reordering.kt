package app.waftmail.features.settings

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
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
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import app.waftmail.ui.Haptic
import app.waftmail.ui.Motion
import app.waftmail.ui.Slide
import app.waftmail.ui.rememberSlide
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * Lets rows of a list be put into another order: one that is held rises and follows the finger, and its
 * neighbours make room for it. Rows are known by their keys in the list.
 */
@Stable
class Reordering(private val list: LazyListState, private val scope: CoroutineScope, private val settling: Slide) {
    /** The row in the hand, or on its way to its place. */
    private var moving by mutableStateOf<String?>(null)
    private var isHeld by mutableStateOf(false)

    /** The rows it is among, as they stand at the moment. */
    private var order by mutableStateOf(emptyList<String>())

    /** Where its upper edge is in the list. */
    private var top by mutableFloatStateOf(0f)

    /** Its last step: until the list is laid out again it still is where it was, by its index, and not yet at its new offset. */
    private var left = -1
    private var next = 0
    private var scrolling: Job? = null

    fun isMoving(key: String) = key == moving
    fun isInHand(key: String) = isHeld && key == moving

    /** The rows in the order to show them. */
    fun <T> arranged(rows: List<T>, key: (T) -> String): List<T> = if (isHeld) rows.sortedBy { order.indexOf(key(it)) } else rows

    /** How far from its place a row is drawn. */
    fun shift(key: String): Float = if (key != moving) 0f else if (isHeld) place?.let { top - it.offset } ?: 0f else settling.value

    private val place get() = list.layoutInfo.visibleItemsInfo.firstOrNull { it.key == moving }

    private fun lift(key: String, rows: List<String>) {
        moving = key
        order = rows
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

    /** [y]: where the finger is on the place of the row, and [grip] where it took the row. */
    private fun drag(y: Float, grip: Float) {
        top = y + (place?.offset ?: return) - grip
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
        settling.put(place?.let { top - if (it.index == left) next else it.offset } ?: 0f)
        isHeld = false
        settling.go(0f, spec = Motion.quick()) { if (moving == row && !isHeld) moving = null }
        onMove(order)
    }

    /** Goes on the place of a row. [rows]: the keys of all it can be among. */
    @Composable
    fun handle(key: String, rows: List<String>, onMove: (List<String>) -> Unit): Modifier {
        val among by rememberUpdatedState(rows)
        val moved by rememberUpdatedState(onMove)
        return Modifier.pointerInput(key) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
                if (among.size < 2 || !staysDown(down)) return@awaitEachGesture
                lift(key, among)
                try {
                    while (true) {
                        val change = awaitPointerEvent(PointerEventPass.Initial).changes.firstOrNull { it.id == down.id } ?: break
                        drag(change.position.y, down.position.y)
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

@Composable
fun rememberReordering(list: LazyListState): Reordering {
    val scope = rememberCoroutineScope()
    val settling = rememberSlide()
    return remember(list) { Reordering(list, scope, settling) }
}
