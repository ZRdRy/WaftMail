package app.waftmail.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.constrainHeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.offset
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.waftmail.R
import app.waftmail.stores.Route
import app.waftmail.stores.app
import kotlinx.coroutines.delay

/** The room a page has, and how far the system's own things reach into it from each side. */
@Immutable
data class Room(
    val width: Dp = 400.dp, val height: Dp = 800.dp, val left: Dp = 0.dp, val top: Dp = 0.dp, val right: Dp = 0.dp, val bottom: Dp = 0.dp,
    /** How high the keyboard stands in it, in pixels. It moves, so only a layout may ask. */
    val keyboard: () -> Int = { 0 },
    /** How much of it lies on the table while the display stands half open, if it goes on across the crease. */
    val desk: Dp = 0.dp,
) {
    /** The small display of a phone that folds, or a strip of a window. */
    val isShort get() = height < 480.dp

    /** Narrower than any phone, beside a letter. */
    val isNarrow get() = width < 340.dp

    /** Where what is on the page begins, below the buttons at the top. */
    val barBottom get() = top + 54.dp

    /** How far above the edge the bars at the bottom stand: at one height on all pages. */
    val rise get() = maxOf(bottom + 2.dp, 16.dp)
}

val LocalRoom = compositionLocalOf { Room() }

/** Where a display folds, as the window sees it: the strip that nothing should lie on, across or down. */
@Immutable
data class Fold(val start: Dp, val end: Dp, val isUpright: Boolean, val isBent: Boolean)

/** Those of this window. Only what fills all of it needs to ask. */
val LocalFolds = compositionLocalOf { emptyList<Fold>() }

/** The time, the battery and the bar for gestures. */
object SystemBars {
    /** While a photo fills the window. */
    var areOnBlack by mutableStateOf(false)
    var areHidden by mutableStateOf(false)

    /** Only what stands at the top: something of the app is there for a moment. */
    var isClockHidden by mutableStateOf(false)
}

/** The page something is on. */
val LocalPage = staticCompositionLocalOf<Route?> { null }

/** Something stands in front of the pages: the lock, a photo, a menu or a question. */
val LocalIsCovered = compositionLocalOf { false }

/** There is another page below this one. */
val LocalHasBack = compositionLocalOf { false }

/**
 * Stands at the bottom, at one height on all pages so that nothing moves from one to the next. While
 * the keyboard is there it stands on that.
 */
@Composable
fun Modifier.atBottomEdge(gap: Dp = 10.dp): Modifier {
    val room = LocalRoom.current
    return raised { maxOf(room.rise.roundToPx(), room.keyboard().let { if (it > 0) it + gap.roundToPx() else 0 }) }.leadsUnder(Key.DirectionUp, FocusDirection.Up)
}

/** Leaves free what the keyboard covers, or else what the system shows at the bottom. */
@Composable
fun Modifier.aboveKeyboard(): Modifier {
    val room = LocalRoom.current
    return raised { maxOf(room.bottom.roundToPx(), room.keyboard()) }
}

private fun Modifier.raised(by: Density.() -> Int) = layout { content, constraints ->
    val space = by()
    val placed = content.measure(constraints.offset(vertical = -space))
    layout(placed.width, constraints.constrainHeight(placed.height + space)) { placed.place(0, 0) }
}

/** What scrolls on this page, behind its bars. */
val LocalUnderBars = staticCompositionLocalOf { FocusRequester() }

@Composable
fun Modifier.underBars(): Modifier = focusRequester(LocalUnderBars.current)

/** The arrows of a keyboard would not find that from a bar: it begins as high up and ends as far down. */
@Composable
private fun Modifier.leadsUnder(arrow: Key, direction: FocusDirection): Modifier {
    val under = LocalUnderBars.current
    return onKeyEvent { it.key == arrow && it.type == KeyEventType.KeyDown && under.requestFocus(direction) }
}

/**
 * The buttons at the top of a page, floating above what scrolls below them. [scrolled]: how far that
 * has gone, in pixels; once something is below the buttons it fades out there.
 */
@Composable
fun PageBar(
    title: @Composable () -> Unit = {}, ground: Color = colors.paper, sky: Color = ground, scrolled: () -> Float = { 0f },
    leading: @Composable RowScope.() -> Unit = { BackButton() }, trailing: @Composable RowScope.() -> Unit = {},
) {
    val room = LocalRoom.current
    Layout(
        contents = listOf(
            { Row(verticalAlignment = Alignment.CenterVertically, content = leading) },
            title,
            { Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically, content = trailing) },
        ),
        // A screen reader begins here, though what scrolls below begins as high up.
        Modifier.semantics {
            isTraversalGroup = true
            traversalIndex = -1f
        }.leadsUnder(Key.DirectionDown, FocusDirection.Down).fillMaxWidth().fadedTop(room.top + 54.dp, ground, sky, scrolled),
    ) { (front, middle, end), constraints ->
        val loose = Constraints(maxWidth = constraints.maxWidth, maxHeight = 44.dp.roundToPx())
        val side = 16.dp.roundToPx()
        val left = side + room.left.roundToPx()
        val right = side + room.right.roundToPx()
        val gap = 8.dp.roundToPx()
        val first = front.map { it.measure(loose) }
        val last = end.map { it.measure(loose) }
        val from = left + first.sumOf { it.width } + if (first.any { it.width > 0 }) gap else 0
        val to = constraints.maxWidth - right - last.sumOf { it.width } - if (last.any { it.width > 0 }) gap else 0
        val name = middle.map { it.measure(loose.copy(maxWidth = maxOf(0, to - from))) }
        val top = (room.top + 2.dp).roundToPx()
        val height = 44.dp.roundToPx()
        layout(constraints.maxWidth, (room.top + 54.dp).roundToPx()) {
            first.forEach { it.place(left, top + (height - it.height) / 2) }
            last.forEach { it.place(constraints.maxWidth - right - it.width, top + (height - it.height) / 2) }
            // In the middle of the page for as long as there is room, not only of what is left between the buttons.
            name.forEach {
                val middleOfPage = (constraints.maxWidth - it.width) / 2
                val x = if (middleOfPage >= from && middleOfPage + it.width <= to) middleOfPage else from + (to - from - it.width) / 2
                it.place(x, top + (height - it.height) / 2)
            }
        }
    }
}

/** What scrolls below the bar at the top fades out there. */
private fun Modifier.fadedTop(height: Dp, ground: Color, sky: Color, scrolled: () -> Float) = drawBehind {
    val shown = (scrolled() / 28.dp.toPx()).coerceIn(0f, 1f)
    if (shown <= 0f) return@drawBehind
    // On a page that begins with the sky, the fade has its colour until that has scrolled away.
    val colour = lerp(sky, ground, ((scrolled() - 60.dp.toPx()) / 160.dp.toPx()).coerceIn(0f, 1f))
    val end = height.toPx() + 14.dp.toPx()
    // Down to where the title ends, next to nothing shows through.
    val title = 1 - 24.dp.toPx() / end
    drawRect(
        Brush.verticalGradient(0f to colour.copy(alpha = 0.97f * shown), title to colour.copy(alpha = 0.93f * shown), 1f to colour.copy(alpha = 0f), endY = end),
        size = size.copy(height = end),
    )
}

/** Below the bar at the bottom, so that it stands out from what scrolls behind it. */
@Composable
fun Modifier.fadedBottom(ground: Color = colors.paper): Modifier = drawBehind {
    drawRect(Brush.verticalGradient(0f to ground.copy(alpha = 0f), 0.45f to ground.copy(alpha = 0.72f), 1f to ground.copy(alpha = 0.96f)))
}

@Composable
fun BackButton(label: String = str(R.string.back), onClick: (() -> Unit)? = null) {
    val page = LocalPage.current
    if (!LocalHasBack.current && onClick == null) return
    RoundButton(R.drawable.ic_arrow_back, label) { onClick?.invoke() ?: page?.let(app.router::close) }
}

/** How far a list has scrolled, up to where it no longer matters. */
fun LazyListState.scrolled(): Float = if (firstVisibleItemIndex > 0) 10_000f else firstVisibleItemScrollOffset.toFloat()

/** A part of a page that opens and closes; what is below it glides to its new place. [closed]: the height left when it is. */
@Composable
fun Unfolding(isOpen: Boolean, modifier: Modifier = Modifier, closed: Dp = 0.dp, content: @Composable () -> Unit) {
    val open: State<Float> = animateFloatAsState(if (isOpen) 1f else 0f, Motion.standard())
    Unfolding({ open.value }, modifier, closed, content)
}

@Composable
fun Unfolding(open: () -> Float, modifier: Modifier = Modifier, closed: Dp = 0.dp, content: @Composable () -> Unit) {
    Box(modifier.clipToBounds().layout { child, constraints ->
        val part = open()
        val placed = child.measure(constraints.copy(minHeight = 0))
        val rest = closed.roundToPx()
        layout(placed.width, rest + ((placed.height - rest) * part).toInt()) {
            if (part > 0f) placed.placeWithLayer(0, 0) { alpha = open().coerceIn(0f, 1f) }
        }
    }) { content() }
}

@Composable
fun Gap(height: Dp) = Box(Modifier.height(height))

/** Nothing covers the page or sheet that this is part of. */
val isInFront: Boolean
    @Composable get() {
        val page = LocalPage.current
        val sheet = LocalSheet.current
        return if (sheet != null) app.router.isInFront(sheet.id) else if (page != null) app.router.isInFront(page) else app.router.front.isEmpty()
    }

/** Going back means something else on this page for now, such as to end picking. */
@Composable
fun OnBack(isEnabled: Boolean = true, act: () -> Unit) {
    // What was opened since then, on the page beside this one, closes first.
    val before = remember(isEnabled) { app.router.stack.mapTo(HashSet()) { it.key } }
    val isNext = isInFront && app.router.stack.lastOrNull()?.let { it.key in before } != false
    BackHandler(isEnabled && isNext && menus.open == null && app.toasts.question == null, act)
}

/**
 * [act] runs when the page shows, again when one of the [keys] changes, and when the app comes back: the
 * settings of the system may have changed meanwhile.
 */
@Composable
fun OnReturn(vararg keys: Any?, act: suspend () -> Unit) {
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(owner, *keys) { owner.repeatOnLifecycle(Lifecycle.State.RESUMED) { act() } }
}

/** Runs [work] while the page is composed, and again once a key is another one: not one frame shows what was before. */
@Suppress("RememberReturnType")
@Composable
fun AtOnce(vararg keys: Any?, work: () -> Unit) = remember(*keys) { work() }

/** The time in milliseconds, again at every full minute while the page is on the screen. */
@Composable
fun rememberMinute(): Long {
    val owner = LocalLifecycleOwner.current
    val now by produceState(System.currentTimeMillis(), owner) {
        owner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                value = System.currentTimeMillis()
                delay(60_000 - value % 60_000)
            }
        }
    }
    return now
}
