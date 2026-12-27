package app.waftmail.mail

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The longest mails are taller than any view, which then follows the reader through them. */
class LongMailTest {
    @Test fun `what is on the screen is always in the part that the view shows`() {
        val screen = 2_400
        for (whole in listOf(TALLEST + 1, 300_000, 700_000, 1_687_841, 8_000_000)) for (seen in 0..whole - screen step 997) {
            val part = partInView(seen.toFloat(), whole)
            assertTrue("$seen of $whole", part <= seen && seen + screen <= part + TALLEST)
            assertTrue("$seen of $whole", part >= 0 && part + TALLEST <= whole)
        }
    }

    @Test fun `the view goes along with the reader, but not beyond the mail`() {
        assertEquals(0, partInView(-5_000f, 1_000_000))
        assertEquals(0, partInView(100_000f, 1_000_000))
        assertEquals(1, partInView(400_001f, 1_000_000) - partInView(400_000f, 1_000_000))
        assertEquals(1_000_000 - TALLEST, partInView(997_600f, 1_000_000))
    }
}
