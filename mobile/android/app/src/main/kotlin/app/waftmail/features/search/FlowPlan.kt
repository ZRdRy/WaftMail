package app.waftmail.features.search

import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.layoutId
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpRect
import androidx.compose.ui.unit.IntRect
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import app.waftmail.ui.AtOnce
import app.waftmail.ui.Fold
import app.waftmail.ui.rememberSlide

/** The parts of the page that the layout puts in their places. A card on its way passes over everything but the buttons. */
enum class FlowPart(val z: Float = 0f) { Close, Progress, Undo, Cards(1f), Buttons(2f), Heading, Next, Pad }

/**
 * How going through the inbox is laid out in a window: its shape, and the two areas of it, within the room
 * the system leaves free.
 */
@Immutable
data class FlowPlan(
    val shape: Shape,
    /** For the cards and what stands above them. */
    val cards: DpRect,
    /** For the hand: the right page, the end of a low display, or the half on the table. */
    val hand: DpRect,
    /** Between the edge and the row at the top. */
    val top: Dp,
    /** Not as high as a phone that stands upright. */
    val isLow: Boolean,
) {
    enum class Shape {
        /** Everything below each other, as on a phone. */
        Column,

        /** On a display that is wide and low, the buttons stand beside the cards. */
        Side,

        /** The cards on the left page; on the right one what comes next, and the buttons. */
        Pages,

        /** Half folded on a table: the cards face the reader, the buttons lie under the hand. */
        Laptop,

        /** On the outside of a phone that folds, or in a small window: fewer buttons, and large ones. */
        Cover,
    }

    /** What a card has room for. */
    enum class CardSize {
        /** The letter, and below it what can be done with it. */
        Letter,

        /** A letter that is not high: what can be done with it stands beside its sender. */
        Low,

        /** The first lines; a tap opens the letter. */
        Note,
    }

    /** The buttons: how many are beside each other, how high each is at least, its symbol, and no wider than this. */
    data class Keys(val columns: Int, val height: Dp, val icon: Dp, val widest: Dp = Dp.Infinity)

    val keys
        get() = when (shape) {
            Shape.Column -> Keys(4, 62.dp, 20.dp, 92.dp)
            Shape.Side -> Keys(1, 44.dp, 20.dp)
            // Where there is room for it, a button is as large as the finger that has the whole page to rest on.
            Shape.Pages -> if (isLow) Keys(4, 56.dp, 20.dp) else Keys(2, 70.dp, 23.dp)
            Shape.Laptop -> if (hand.height < 320.dp) Keys(4, 70.dp, 23.dp) else Keys(4, 92.dp, 26.dp)
            Shape.Cover -> Keys(3, 60.dp, 22.dp)
        }

    val card: CardSize
        get() {
            val height = cards.height - top - 44.dp - gap - if (shape == Shape.Column || shape == Shape.Cover) keys.height + 32.dp else 20.dp
            return if (height < 230.dp) CardSize.Note else if (height < 330.dp) CardSize.Low else CardSize.Letter
        }

    /** Between the row at the top and the cards. */
    private val gap get() = if (isLow) 12.dp else 20.dp

    /**
     * Where everything goes. [progress]: how high that is; [buttons]: how high those are at a width.
     * [isOver]: everything is gone through, and nothing is left for them to do.
     */
    fun frames(progress: Dp, isOver: Boolean = false, buttons: (Dp) -> Dp): Map<FlowPart, DpRect> {
        val row = maxOf(44.dp, progress)
        val below = top + row + gap
        fun rect(x: Dp, y: Dp, width: Dp, height: Dp) = DpRect(x, y, x + maxOf(0.dp, width), y + maxOf(0.dp, height))
        fun round(x: Dp) = rect(x, top + (row - 44.dp) / 2, 44.dp, 44.dp)
        fun between(from: Dp, to: Dp) = rect(from, top + (row - progress) / 2, to - from, progress)
        fun pile(to: Dp, until: Dp) = rect(cards.left + 16.dp, below, to - cards.left - 16.dp, until - below)
        fun atBottom(of: DpRect, left: Dp, right: Dp) = buttons(right - left).let { rect(left, of.bottom - it, right - left, it) }
        return buildMap {
            put(FlowPart.Close, round(cards.left + 16.dp))
            when (shape) {
                Shape.Column, Shape.Cover -> {
                    val keys = atBottom(cards, cards.left + 16.dp, cards.right - 16.dp)
                    put(FlowPart.Undo, round(cards.right - 60.dp))
                    put(FlowPart.Progress, between(cards.left + 74.dp, cards.right - 74.dp))
                    put(FlowPart.Buttons, keys)
                    put(FlowPart.Cards, pile(cards.right - 16.dp, if (isOver && shape == Shape.Cover) cards.bottom - 12.dp else keys.top - 26.dp))
                }
                Shape.Side -> {
                    put(FlowPart.Undo, round((hand.left + hand.right) / 2 - 22.dp))
                    put(FlowPart.Progress, between(cards.left + 74.dp, cards.right))
                    put(FlowPart.Buttons, rect(hand.left + 14.dp, below, hand.width - 28.dp, hand.height - below))
                    put(FlowPart.Cards, pile(cards.right, cards.bottom - 20.dp))
                }
                Shape.Pages -> {
                    val keys = atBottom(hand, hand.left + 4.dp, hand.right - 16.dp)
                    put(FlowPart.Undo, round(hand.right - 60.dp))
                    put(FlowPart.Progress, between(cards.left + 74.dp, cards.right - 4.dp))
                    put(FlowPart.Buttons, keys)
                    put(FlowPart.Cards, pile(cards.right - 4.dp, cards.bottom - 20.dp))
                    put(FlowPart.Heading, rect(hand.left + 10.dp, top, hand.width - 84.dp, row))
                    put(FlowPart.Next, rect(hand.left + 4.dp, below - 12.dp, hand.width - 20.dp, (if (isOver) hand.bottom else keys.top) - 4.dp - below))
                }
                Shape.Laptop -> {
                    val keys = atBottom(hand, hand.left + 16.dp, hand.right - 16.dp)
                    put(FlowPart.Undo, round(cards.right - 60.dp))
                    put(FlowPart.Progress, between(cards.left + 74.dp, cards.right - 74.dp))
                    put(FlowPart.Buttons, keys)
                    put(FlowPart.Cards, pile(cards.right - 16.dp, cards.bottom - 28.dp))
                    put(FlowPart.Pad, rect(hand.left + 16.dp, hand.top + 8.dp, hand.width - 32.dp, keys.top - 22.dp - hand.top))
                }
            }
        }
    }
}

/** Two pages wider than this would be too far apart to see both at once. */
private val WIDEST = 1132.dp

/** The narrowest half of a book, and the lowest of a laptop. */
private val LEAST_PAGE = 280.dp
private val LEAST_HALF = 240.dp

/** For a window of this size between the bars of the system, [safeTop]: how high the upper one is. The [folds] are told in the same room. */
fun flowPlan(width: Dp, height: Dp, folds: List<Fold> = emptyList(), safeTop: Dp = 20.dp): FlowPlan {
    val isLow = height < 480.dp
    fun plan(shape: FlowPlan.Shape, cards: DpRect, hand: DpRect = DpRect(0.dp, 0.dp, 0.dp, 0.dp)) =
        // Without the bar of the system it would touch the edge of the display.
        FlowPlan(shape, cards, hand, maxOf(2.dp, 14.dp - safeTop), isLow)

    // A letter is easy to read up to this width.
    fun middle(bottom: Dp) = maxOf(0.dp, (width - 632.dp) / 2).let { DpRect(it, 0.dp, width - it, bottom) }

    val bent = folds.firstOrNull { it.isBent }
    if (bent != null && !bent.isUpright && bent.start >= LEAST_HALF && height - bent.end >= LEAST_HALF) {
        return plan(FlowPlan.Shape.Laptop, middle(bent.start), DpRect(0.dp, bent.end, width, height))
    }
    val book = bent?.takeIf { it.isUpright && it.start >= LEAST_PAGE && width - it.end >= LEAST_PAGE }
    if (book != null || width >= 740.dp) {
        val side = maxOf(0.dp, (width - WIDEST) / 2)
        // Between the pages is the crease of the display, if it has one near the middle.
        val crease = book ?: folds.firstOrNull { it.isUpright && (it.start + it.end - width) / 2 in (-48).dp..48.dp }
        val middle = if (crease == null) width / 2 else (crease.start + crease.end) / 2
        val half = maxOf(12.dp, if (crease == null) 0.dp else (crease.end - crease.start) / 2)
        return plan(FlowPlan.Shape.Pages, DpRect(side, 0.dp, middle - half, height), DpRect(middle + half, 0.dp, width - side, height))
    }
    if (isLow && (width < 480.dp || height < 300.dp)) return plan(FlowPlan.Shape.Cover, middle(height))
    if (isLow) return plan(FlowPlan.Shape.Side, DpRect(0.dp, 0.dp, width - 116.dp, height), DpRect(width - 116.dp, 0.dp, width, height))
    return plan(FlowPlan.Shape.Column, middle(height))
}

/** Where the parts were laid out last, and where they were before the window took another shape, in pixels. */
private class Places {
    val now = HashMap<Any?, IntRect>()
    var before = emptyMap<Any?, IntRect>()
}

/**
 * Puts the parts, each named with its [FlowPart], where the plan has room for them. They stay the same when
 * a display is folded or turned, and glide to their new places.
 */
@Composable
fun FlowLayout(plan: FlowPlan, isOver: Boolean, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val places = remember { Places() }
    val way = rememberSlide()
    AtOnce(plan.shape) {
        places.before = places.now.toMap()
        if (places.before.isNotEmpty()) way.put(1f)
    }
    SideEffect { if (way.value != 0f && !way.isMoving) way.go(0f) }
    Layout(content, modifier) { views, constraints ->
        fun height(part: FlowPart, width: Dp) = views.first { it.layoutId == part }.maxIntrinsicHeight(width.roundToPx()).toDp()
        val frames = plan.frames(height(FlowPart.Progress, 200.dp), isOver) { height(FlowPart.Buttons, it) }
        val placed = views.mapNotNull { view ->
            val part = view.layoutId as FlowPart
            val rect = with(frames[part] ?: return@mapNotNull null) { IntRect(left.roundToPx(), top.roundToPx(), right.roundToPx(), bottom.roundToPx()) }
            Triple(part, rect, view.measure(Constraints.fixed(rect.width, rect.height)))
        }
        layout(constraints.maxWidth, constraints.maxHeight) {
            places.now.clear()
            for ((part, rect, view) in placed) {
                places.now[part] = rect
                val from = places.before[part]
                view.placeWithLayer(rect.left, rect.top, part.z) {
                    if (from == null) {
                        if (places.before.isNotEmpty()) alpha = 1 - way.value
                    } else {
                        translationX = (from.center.x - rect.center.x) * way.value
                        translationY = (from.top - rect.top) * way.value
                    }
                }
            }
        }
    }
}

/** The buttons: in a row, two by two, or below each other over the whole height there is. */
@Composable
fun FlowKeys(keys: FlowPlan.Keys, modifier: Modifier = Modifier, content: @Composable () -> Unit) = Layout(content, modifier) { views, constraints ->
    val gap = 12.dp.roundToPx()
    val rows = (views.size + keys.columns - 1) / keys.columns
    val free = (constraints.maxWidth - gap * (keys.columns - 1)) / keys.columns
    val width = if (keys.widest == Dp.Infinity) free else minOf(free, keys.widest.roundToPx())
    val height = if (constraints.hasBoundedHeight) (constraints.maxHeight - gap * (rows - 1)) / rows else views.maxOf { it.maxIntrinsicHeight(width) }
    val placed = views.map { it.measure(Constraints.fixed(width, maxOf(0, height))) }
    val start = (constraints.maxWidth - width * keys.columns - gap * (keys.columns - 1)) / 2
    layout(constraints.maxWidth, rows * height + (rows - 1) * gap) {
        placed.forEachIndexed { at, view -> view.place(start + at % keys.columns * (width + gap), at / keys.columns * (height + gap)) }
    }
}
