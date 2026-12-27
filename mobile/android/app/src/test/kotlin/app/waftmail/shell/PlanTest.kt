package app.waftmail.shell

import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpRect
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import app.waftmail.stores.SheetSize
import app.waftmail.ui.Fold
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Which pages stand beside each other, and where, on each kind of display. */
class PlanTest {
    private fun upright(at: Int, isBent: Boolean = false, wide: Int = 0) = Fold((at - wide / 2).dp, (at + wide / 2).dp, isUpright = true, isBent)
    private fun across(at: Int, isBent: Boolean = false) = Fold(at.dp, at.dp, isUpright = false, isBent)
    private fun form(width: Int, height: Int, vararg folds: Fold) = plan(width.dp, height.dp, folds.toList()).form

    @Test fun aPhoneShowsOnePageAndTwoWhereItIsLong() {
        assertEquals(Form.OnePage, form(411, 914))
        assertEquals(Form.TwoPages, form(914, 411))
        // On its side, a small one has no room for two.
        assertEquals(Form.OnePage, form(640, 360))
    }

    @Test fun aFlipIsAPhoneThatCanSit() {
        assertEquals("closed", Form.OnePage, form(352, 355))
        assertEquals("open", Form.OnePage, form(360, 880, across(440)))
        assertEquals("half open", Form.Laptop, form(360, 880, across(440, isBent = true)))
    }

    @Test fun aBookHasAPageOnEachSide() {
        assertEquals("closed", Form.OnePage, form(412, 924))
        assertEquals("open", Form.TwoPages, form(851, 883, upright(425)))
        assertEquals("like a laptop", Form.Laptop, form(883, 851, across(425, isBent = true)))
        val half = plan(851.dp, 883.dp, listOf(upright(425, isBent = true, wide = 20)))
        assertEquals(Form.TwoPages, half.form)
        // Nothing lies in the gutter.
        assertEquals(415.dp, half.left.right)
        assertEquals(435.dp, half.right?.left)
    }

    @Test fun aWideFoldableHasTwoPagesInsideAndOneOutside() {
        assertEquals(Form.TwoPages, form(984, 696, upright(492)))
        assertEquals(Form.OnePage, form(481, 704))
    }

    @Test fun thereAreThreeColumnsWhereThereIsRoom() {
        assertEquals("a tablet", Form.ThreeColumns, form(1280, 800))
        assertEquals("a tablet on its end", Form.TwoPages, form(800, 1280))
        assertEquals("a half of its display", Form.TwoPages, form(640, 800))
        assertEquals("a third of its display", Form.OnePage, form(420, 800))
        assertEquals("folded twice", Form.ThreeColumns, form(1300, 911, upright(433), upright(866)))
    }

    @Test fun pagesMeetAtACreaseThatIsNear() {
        val near = plan(984.dp, 696.dp, listOf(upright(400, wide = 8)))
        assertEquals(396.dp, near.left.right)
        assertEquals(404.dp, near.right?.left)
        // One that is further away does not decide how wide a list is.
        assertEquals(380.dp, plan(984.dp, 696.dp, listOf(upright(492))).left.right)
    }

    @Test fun aHalfTooSmallIsNoPage() {
        assertEquals(Form.OnePage, form(360, 460, across(230, isBent = true)))
        assertEquals(Form.OnePage, form(520, 700, upright(260, isBent = true)))
    }

    @Test fun theListIsAsWideAsTheUserMadeIt() {
        assertEquals(340.dp, plan(900.dp, 700.dp, listWidth = 340.dp).left.width)
        assertEquals("not less than it needs", 280.dp, plan(900.dp, 700.dp, listWidth = 100.dp).left.width)
        assertEquals("nor more than the letter leaves", 560.dp, plan(900.dp, 700.dp, listWidth = 800.dp).left.width)
        assertNull(plan(411.dp, 914.dp, listWidth = 340.dp).right)
    }

    /** Every window a finger can drag to, with and without a crease in the middle. */
    private val windows = buildList {
        for (width in 220..1700 step 37) for (height in 220..1300 step 60) for (fold in listOf(null, upright(width / 2), upright(width / 2, true, 12), across(height / 2, true))) {
            add(plan(width.dp, height.dp, listOfNotNull(fold)))
        }
    }

    @Test fun pagesNeverOverlapNorLeaveTheWindow() {
        for (plan in windows) {
            val pages = listOfNotNull(plan.sidebar, plan.left, plan.right)
            for (page in pages) assertTrue("$plan", page.left >= 0.dp && page.top >= 0.dp && page.right <= plan.width && page.bottom <= plan.height)
            for (one in pages) for (other in pages) if (one !== other) assertTrue("$plan", areApart(one, other))
            if (plan.form == Form.Laptop) for (page in pages) assertTrue("$plan", page.height >= 240.dp)
            else if (pages.size > 1) for (page in pages) assertTrue("$plan", page.width >= 264.dp)
        }
    }

    @Test fun sheetsStayInTheWindow() {
        for (plan in windows) for (size in SheetSize.entries) for (isWriting in listOf(false, true)) {
            val place = plan.place(size, isWriting, top = 24.dp, bottom = 24.dp)
            assertTrue("$plan $size", place.left >= 0.dp && place.left + place.width <= plan.width + LITTLE)
            assertTrue("$plan $size", place.top >= 0.dp && place.bottom <= plan.height + LITTLE)
            assertTrue("$plan $size", place.width >= 180.dp && place.most >= 100.dp)
        }
    }

    private fun areApart(one: DpRect, other: DpRect) = one.right <= other.left || other.right <= one.left || one.bottom <= other.top || other.bottom <= one.top

    private companion object {
        /** What is lost in dividing. */
        val LITTLE: Dp = 0.01.dp
    }
}
