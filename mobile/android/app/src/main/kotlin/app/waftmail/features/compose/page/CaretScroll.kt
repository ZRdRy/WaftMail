package app.waftmail.features.compose.page

import android.graphics.Rect
import androidx.compose.foundation.ScrollState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.snapshots.Snapshot
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import app.waftmail.ui.Motion
import kotlin.math.roundToInt
import kotlinx.coroutines.channels.Channel

/** Scrolls the page so that the caret stays in view: the text is as high as it needs to be, and never scrolls itself. */
@Stable
class CaretScroll(val state: ScrollState) {
    private var whole: LayoutCoordinates? = null
    private var text: LayoutCoordinates? = null
    private var caret: Rect? = null

    /** How much of the page is in view, and how much of that the tools cover. */
    private var height = 0
    var covered = 0
        private set
    private val moves = Channel<Unit>(Channel.CONFLATED)

    /** Belong on what is scrolled, and on the text in it. */
    val page = Modifier.onPlaced { whole = it }
    val words = Modifier.onPlaced { text = it }

    /** `null`: nothing is typed in the text. */
    fun show(caret: Rect?) {
        this.caret = caret?.let(::Rect)
        if (caret != null) moves.trySend(Unit)
    }

    /** Where the page has to stand for the caret to be in view, with some room around it. */
    private fun wanted(margin: Int): Int {
        val now = Snapshot.withoutReadObservation { state.value }
        val caret = caret ?: return now
        val whole = whole?.takeIf { it.isAttached } ?: return now
        val text = text?.takeIf { it.isAttached } ?: return now
        val top = whole.localPositionOf(text, Offset.Zero).y.roundToInt()
        val seen = height - covered
        // With hardly more than a line in view, that line is in the middle.
        val margin = minOf(margin, maxOf(0, seen - caret.height()) / 2)
        return when {
            top + caret.bottom + margin > now + seen -> top + caret.bottom + margin - seen
            top + caret.top - margin < now -> maxOf(0, top + caret.top - margin)
            else -> now
        }
    }

    /** The page has been measured for this height. As the keyboard rises, the caret rises with it, in the same frame. */
    fun fit(height: Int, covered: Int, margin: Int) {
        val shrinks = height - covered < this.height - this.covered
        this.height = height
        this.covered = covered
        if (shrinks) (wanted(margin) - Snapshot.withoutReadObservation { state.value }).let { if (it > 0) state.dispatchRawDelta(it.toFloat()) }
    }

    /** Follows the caret as long as the page is there. */
    suspend fun follow(margin: () -> Int) {
        for (move in moves) {
            // The page makes room for a new line first.
            withFrameNanos {}
            val wanted = wanted(margin())
            if (wanted != state.value) state.animateScrollTo(wanted, Motion.quick())
        }
    }
}
