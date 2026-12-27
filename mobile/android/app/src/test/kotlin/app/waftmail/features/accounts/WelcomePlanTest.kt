package app.waftmail.features.accounts

import androidx.compose.ui.unit.dp
import app.waftmail.ui.Fold
import app.waftmail.ui.Room
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Where the picture and the buttons of the welcome page stand. */
class WelcomePlanTest {
    private fun plan(width: Int, height: Int, fold: Fold? = null) = WelcomePlan.of(Room(width.dp, height.dp, top = 24.dp, bottom = 24.dp), fold)

    @Test fun onAPhoneTheButtonsAreWithinReachOfTheThumb() {
        val plan = plan(412, 900)
        assertEquals(1f, plan.mark.size)
        assertTrue(plan.mark.y < 450 && plan.way.y > 750)
        assertEquals(listOf(206f, 206f), listOf(plan.mark.x, plan.way.x))
    }

    @Test fun aLowWindowHasThemSideBySide() {
        val plan = plan(900, 300)
        assertTrue(plan.mark.x < 450 && plan.way.x > 450)
        assertTrue(plan.mark.size < 1)
    }

    @Test fun nothingLiesOnTheFold() {
        val book = plan(880, 900, Fold(430.dp, 450.dp, isUpright = true, isBent = true))
        assertTrue(book.mark.x < 430 && book.way.x - book.way.size / 2 >= 450)
        val table = plan(880, 900, Fold(440.dp, 460.dp, isUpright = false, isBent = true))
        assertTrue(table.mark.y + WelcomePlan.MARK / 2 * table.mark.size < 440 && table.way.y > 460)
    }

    @Test fun thePictureShrinksBeforeItLeavesTheWindow() {
        for (height in 300..900 step 50) for (width in 220..1000 step 60) {
            val plan = plan(width, height)
            val half = WelcomePlan.MARK / 2 * plan.mark.size
            assertTrue("$width × $height", plan.mark.y - half >= 24)
            assertTrue("$width × $height", plan.mark.size > 0)
        }
    }
}
