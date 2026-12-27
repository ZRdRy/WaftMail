package app.waftmail.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.BringIntoViewSpec
import androidx.compose.foundation.gestures.LocalBringIntoViewSpec
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyItemScope
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset

/** As wide as rows are easy to read, and from where on there is room for two columns of them. */
private val COLUMN = 640.dp
private val TWO_COLUMNS = 720.dp

/**
 * A page of cells: their groups scroll under a bar with the title. What is in [beside] stands next to the
 * rest where there is room for it, else below.
 */
@Composable
fun CellPage(title: String, beside: @Composable () -> Unit = {}, content: @Composable () -> Unit) {
    val room = LocalRoom.current
    val scroll = rememberScrollState()
    val (top, bottom) = room.barBottom + 14.dp to room.rise + 10.dp
    Box(Modifier.fillMaxSize().background(colors.group)) {
        BetweenBars(top, bottom) {
            Columns(content, beside, Modifier.underBars().clearOfKeyboard().fillMaxSize().verticalScroll(scroll).padding(room.left, top, room.right, bottom))
        }
        PageBar({ BarTitle(title) }, ground = colors.group, scrolled = { scroll.value.toFloat() })
    }
}

/** The same page for long lists, and for rows that can be swiped away or dragged to another place. */
@Composable
fun CellList(
    title: String, list: LazyListState = rememberLazyListState(), bottom: Dp = 10.dp, trailing: @Composable RowScope.() -> Unit = {},
    above: @Composable BoxScope.() -> Unit = {}, content: LazyListScope.() -> Unit,
) {
    val room = LocalRoom.current
    val margin = maxOf(0.dp, (room.width - room.left - room.right - COLUMN) / 2)
    val edges = PaddingValues(room.left + margin, room.barBottom + 14.dp, room.right + margin, room.rise + bottom)
    Box(Modifier.fillMaxSize().background(colors.group)) {
        BetweenBars(edges.calculateTopPadding(), edges.calculateBottomPadding()) { LazyColumn(Modifier.underBars().clearOfKeyboard().fillMaxSize(), list, edges, content = content) }
        above()
        PageBar({ BarTitle(title) }, ground = colors.group, scrolled = { list.scrolled() }, trailing = trailing)
    }
}

/** How the rows of such a list come, go and make room for each other. */
@Composable
fun LazyItemScope.gliding(places: Boolean = true): Modifier = Modifier.animateItem(Motion.quick(), if (places) Motion.standard() else null, Motion.quick())

@Composable
private fun Columns(first: @Composable () -> Unit, second: @Composable () -> Unit, modifier: Modifier) = Layout(listOf(first, second), modifier) { (one, other), constraints ->
    val whole = constraints.maxWidth
    val areTwo = other.isNotEmpty() && whole >= TWO_COLUMNS.roundToPx()
    val width = minOf(if (areTwo) whole / 2 else whole, COLUMN.roundToPx())
    val left = one.map { it.measure(Constraints.fixedWidth(width)) }
    val right = other.map { it.measure(Constraints.fixedWidth(width)) }
    val heights = left.sumOf { it.height } to right.sumOf { it.height }
    val start = (whole - if (areTwo) 2 * width else width) / 2
    layout(whole, constraints.constrainHeight(if (areTwo) maxOf(heights.first, heights.second) else heights.first + heights.second)) {
        var y = 0
        for (group in left) {
            group.place(start, y)
            y += group.height
        }
        if (areTwo) y = 0
        for (group in right) {
            group.place(if (areTwo) start + width else start, y)
            y += group.height
        }
    }
}

/** What is brought into view, the field that is written in or the row a keyboard has come to, stands clear of the bars over the page. */
@Composable
fun BetweenBars(top: Dp, bottom: Dp, content: @Composable () -> Unit) {
    val density = LocalDensity.current
    val spec = remember(density, top, bottom) { with(density) { BetweenBars(top.toPx(), bottom.toPx(), 14.dp.toPx()) } }
    CompositionLocalProvider(LocalBringIntoViewSpec provides spec, content = content)
}

private class BetweenBars(private val top: Float, private val bottom: Float, private val gap: Float) : BringIntoViewSpec {
    override fun calculateScrollDistance(offset: Float, size: Float, containerSize: Float): Float {
        val seen = containerSize - top - bottom
        // It does not touch them, or the keyboard, where there is room for that.
        val gap = minOf(gap, maxOf(0f, seen - size) / 2)
        return super.calculateScrollDistance(offset - top - gap, size + 2 * gap, seen)
    }
}

/** What scrolls ends where the keyboard begins. */
@Composable
fun Modifier.clearOfKeyboard(): Modifier {
    val room = LocalRoom.current
    return layout { content, constraints ->
        val keyboard = room.keyboard()
        val placed = content.measure(constraints.offset(vertical = -keyboard))
        layout(placed.width, constraints.constrainHeight(placed.height + keyboard)) { placed.place(0, 0) }
    }
}
