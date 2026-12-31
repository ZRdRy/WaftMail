package app.waftmail.features.search

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpRect
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import app.waftmail.features.search.FlowPlan.CardSize
import app.waftmail.features.search.FlowPlan.Shape
import app.waftmail.ui.Fold
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Where everything lies while the inbox is gone through, on each display. */
class FlowPlanTest {
    /** The room between the bars of the system, the crease in it, and what is to become of it. */
    private class Display(
        val name: String, width: Int, height: Int, val shape: Shape, val card: CardSize = CardSize.Letter, val fold: Fold? = null, safeTop: Dp = 20.dp,
    ) {
        val whole = DpRect(0.dp, 0.dp, width.dp, height.dp)
        val plan = flowPlan(whole.width, whole.height, listOfNotNull(fold), safeTop)

        fun frames(isOver: Boolean = false): Map<FlowPart, DpRect> {
            val keys = plan.keys
            val rows = if (keys.columns < 3) 4 / keys.columns else 1
            return plan.frames(30.dp, isOver) { keys.height * rows + 12.dp * (rows - 1) }
        }
    }

    private fun upright(at: Dp, isBent: Boolean = false, wide: Dp = 0.dp) = Fold(at - wide / 2, at + wide / 2, isUpright = true, isBent)
    private fun across(at: Dp, isBent: Boolean = false, high: Dp = 0.dp) = Fold(at - high / 2, at + high / 2, isUpright = false, isBent)

    private val phone = Display("a phone", 402, 778, Shape.Column)
    private val book = Display("a book", 867, 635, Shape.Pages, fold = upright(475.5.dp, isBent = true, wide = 40.dp))
    private val tablet = Display("a tablet", 1376, 988, Shape.Pages)

    /** The outside of a phone that folds, and windows as small as that. */
    private val small = listOf(
        Display("a flip, closed", 411, 330, Shape.Cover, CardSize.Note), Display("a small window", 330, 360, Shape.Cover, CardSize.Note),
        Display("the upper half of a phone", 411, 440, Shape.Cover, CardSize.Low), Display("a strip", 700, 280, Shape.Cover, CardSize.Note),
    )
    private val displays = small + listOf(
        phone, book, tablet, Display("a small phone", 360, 600, Shape.Column), Display("a large phone", 440, 860, Shape.Column),
        Display("a phone on its side", 867, 364, Shape.Pages, CardSize.Low), Display("a small phone on its side", 662, 392, Shape.Side, CardSize.Low),
        Display("a flip, open", 411, 866, Shape.Column, fold = across(433.dp)), Display("a flip, half open", 411, 866, Shape.Laptop, fold = across(433.dp, isBent = true)),
        Display("a fold, open", 791, 772, Shape.Pages, fold = upright(395.5.dp)), Display("a fold, a book", 791, 772, Shape.Pages, fold = upright(395.5.dp, isBent = true)),
        Display("a fold on its side", 820, 743, Shape.Pages, fold = across(371.dp)),
        Display("a fold, a laptop", 820, 743, Shape.Laptop, CardSize.Low, across(371.dp, isBent = true)),
        Display("a narrow fold, open", 673, 793, Shape.Column, fold = upright(336.5.dp)),
        Display("a narrow fold, a book", 673, 793, Shape.Pages, fold = upright(336.5.dp, isBent = true)),
        Display("a wide fold, open", 867, 635, Shape.Pages, fold = upright(475.5.dp, wide = 40.dp)),
        Display("a wide fold, upright", 669, 832, Shape.Column, fold = across(390.dp, high = 40.dp)),
        Display("a wide fold, a laptop", 669, 832, Shape.Laptop, CardSize.Low, across(390.dp, isBent = true, high = 40.dp)),
        Display("a tablet, upright", 800, 1232, Shape.Pages), Display("half of a tablet", 680, 988, Shape.Column), Display("a third of it", 375, 988, Shape.Column),
    )

    private infix fun DpRect.overlaps(other: DpRect) = left < other.right && other.left < right && top < other.bottom && other.top < bottom
    private infix fun DpRect.isIn(whole: DpRect) = left >= whole.left && top >= whole.top && right <= whole.right && bottom <= whole.bottom

    @Test fun `every display has its shape`() {
        for (display in displays) {
            assertEquals(display.name, display.shape, display.plan.shape)
            assertEquals(display.name, display.card, display.plan.card)
        }
    }

    @Test fun `everything has its place`() {
        for (display in displays) for (isOver in listOf(false, true)) {
            // Nothing is left for the buttons then: they are gone, and others have their room.
            val frames = display.frames(isOver).filterKeys { !isOver || it != FlowPart.Buttons }
            val parts = frames.keys.toList()
            for ((at, part) in parts.withIndex()) {
                val frame = frames.getValue(part)
                assertTrue("${display.name}: $part $frame", frame isIn display.whole && frame.width >= 44.dp && frame.height >= 30.dp)
                for (other in parts.drop(at + 1)) assertTrue("${display.name}: $part and $other", !(frame overlaps frames.getValue(other)))
                val fold = display.fold?.takeIf { it.isBent || it.isUpright && display.shape == Shape.Pages } ?: continue
                val crease = if (fold.isUpright) DpRect(fold.start, 0.dp, fold.end, display.whole.bottom) else DpRect(0.dp, fold.start, display.whole.right, fold.end)
                assertTrue("${display.name}: $part lies on the crease", !(frame overlaps crease))
            }
            assertEquals(display.name, display.shape == Shape.Pages, FlowPart.Next in frames)
            assertEquals(display.name, display.shape == Shape.Laptop, FlowPart.Pad in frames)
        }
    }

    @Test fun `a letter is easy to read`() {
        for (display in displays - small.toSet()) {
            val cards = display.frames().getValue(FlowPart.Cards)
            assertTrue("${display.name}: $cards", cards.width >= 260.dp && cards.width <= 600.dp && cards.height >= 230.dp)
        }
    }

    @Test fun `a phone has them where the iPhone has them`() {
        val frames = phone.plan.frames(30.dp) { 60.dp }
        fun rect(x: Int, y: Int, width: Int, height: Int) = DpRect(x.dp, y.dp, (x + width).dp, (y + height).dp)
        assertEquals(rect(16, 2, 44, 44), frames[FlowPart.Close])
        assertEquals(rect(342, 2, 44, 44), frames[FlowPart.Undo])
        assertEquals(rect(74, 9, 254, 30), frames[FlowPart.Progress])
        assertEquals(rect(16, 66, 370, 626), frames[FlowPart.Cards])
        assertEquals(rect(16, 718, 370, 60), frames[FlowPart.Buttons])
    }

    @Test fun `without a bar the row keeps away from the edge`() {
        for ((width, height, below) in listOf(Triple(381, 635, 78), Triple(593, 432, 70), Triple(867, 635, 78))) {
            val frames = flowPlan(width.dp, height.dp, safeTop = 0.dp).frames(30.dp) { 60.dp }
            assertEquals(14.dp, frames.getValue(FlowPart.Close).top)
            assertEquals(14.dp, frames.getValue(FlowPart.Undo).top)
            assertEquals(below.dp, frames.getValue(FlowPart.Cards).top)
        }
    }

    @Test fun `the two pages of a large display stay together`() {
        val frames = tablet.frames()
        val close = frames.getValue(FlowPart.Close)
        val undo = frames.getValue(FlowPart.Undo)
        assertEquals(1100.dp, undo.right - close.left)
        assertEquals("In the middle", tablet.whole.width, close.left + undo.right)
    }

    @Test fun `at the end the list has the whole page`() {
        assertTrue(book.frames(isOver = true).getValue(FlowPart.Next).bottom > 600.dp)
        assertTrue(book.frames().getValue(FlowPart.Next).bottom < 480.dp)
    }

    @Test fun `the buttons are as large as there is room`() {
        fun keys(name: String) = displays.first { it.name == name }.plan.keys
        assertEquals("Three lines have room", 4 to 70.dp, keys("a phone").run { columns to height })
        assertEquals(3 to 60.dp, keys("a flip, closed").run { columns to height })
        assertEquals(4 to 92.dp, keys("a flip, half open").run { columns to height })
        assertEquals(2 to 70.dp, keys("a fold, a book").run { columns to height })
        assertEquals("Two rows would leave nothing of the list", 4 to 56.dp, keys("a phone on its side").run { columns to height })
        val low = flowPlan(820.dp, 560.dp, listOf(across(270.dp, isBent = true)))
        assertEquals("The pad needs its room too", Shape.Laptop to 70.dp, low.shape to low.keys.height)
    }
}
