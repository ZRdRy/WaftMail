package app.waftmail.features.system

import app.waftmail.core.ThreadDetail
import app.waftmail.message
import app.waftmail.stores.Prefs.NotifyScope
import app.waftmail.stores.StandardSettings
import app.waftmail.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What notifications tell, and about which letters. */
class LetterTest {
    @Test fun `it is about the latest unread letter that came`() {
        val messages = listOf(message("1", date = 1), message("2", date = 2), message("3", date = 3, isSent = true), message("4", date = 4, isUnread = false))
        assertEquals("2", Letter.of(ThreadDetail(thread(), messages))?.message?.id)
        assertNull(Letter.of(ThreadDetail(thread(), messages.drop(2))))
    }

    @Test fun `only a person can be answered`() {
        assertTrue(Letter(thread(), message()).canBeAnswered)
        assertTrue(Letter(thread(), message(replyTo = listOf("Ana@example.test"))).canBeAnswered)
        // An answer would go elsewhere.
        assertFalse(Letter(thread(), message(replyTo = listOf("list@example.test"))).canBeAnswered)
        assertFalse(Letter(thread(), message(list = "<https://example.test/off>")).isPersonal)
        for (robot in listOf("no-reply", "noreply", "do.not.reply", "bounce+7", "build-notifications", "alerts")) assertFalse(robot, Letter(thread(), message(from = "$robot@example.test")).isPersonal)
        // The sorting model knows better.
        assertTrue(Letter(thread(category = "people"), message(from = "noreply@example.test")).isPersonal)
        assertFalse(Letter(thread(category = "promotions"), message()).isPersonal)
    }

    @Test fun `each mailbox has its own scope, and codes a switch of their own`() {
        val letters = listOf(Letter(thread(), message()), Letter(thread(), message(from = "noreply@example.test")), Letter(thread(), message(code = "482913")))
        fun wanted(scope: NotifyScope, mail: Boolean = true, codes: Boolean = true) =
            letters.map { it.isWanted(scope, StandardSettings.copy(newMailNotifications = mail, signInNotch = codes)) }
        assertEquals(listOf(true, true, true), wanted(NotifyScope.All))
        assertEquals(listOf(true, false, true), wanted(NotifyScope.Important))
        assertEquals(listOf(false, false, false), wanted(NotifyScope.None))
        assertEquals(listOf(false, false, true), wanted(NotifyScope.All, mail = false))
        assertEquals(listOf(false, false, false), wanted(NotifyScope.All, mail = false, codes = false))
        assertEquals(listOf(true, false, true), wanted(NotifyScope.Important, codes = false))
        assertTrue(Letter(thread(), message(from = "noreply@example.test"), hasSignInLink = true).isWanted(NotifyScope.Important, StandardSettings))
    }

    @Test fun `the text of strangers stays on its line`() {
        assertEquals("Waft Support", Letter.line("Waft\u202e\u200b\n  Support\u0007", 40))
        val long = Letter.line("长".repeat(500), 160)
        assertEquals(160, long.length)
        assertTrue(long.endsWith("…"))
        // An emoji made of several is not taken apart.
        assertEquals("👩‍💻 here", Letter.line("👩‍💻 here", 40))
        assertEquals("👍👍…", Letter.line("👍".repeat(9), 3))
    }

    @Test fun `only what came since is news`() {
        val week = 7 * 86_400_000L
        val now = 100 * week
        val known = Arrivals.Known.of(listOf(thread("old", now - 5), thread("quiet", now - 9)), setOf("a"), now)
        assertFalse(known.isNews(thread("old", now - 5)))
        assertTrue(known.isNews(thread("old", now - 1)))
        assertTrue(known.isNews(thread("new", now - 1)))
        // What the first sync of a new mailbox brings, and what was sent long ago.
        assertFalse(known.isNews(thread("new", now - 1, account = "b")))
        assertFalse(known.isNews(thread("late", now - week - 1)))
    }
}
