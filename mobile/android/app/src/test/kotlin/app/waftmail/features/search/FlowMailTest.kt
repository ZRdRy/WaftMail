package app.waftmail.features.search

import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary
import app.waftmail.thread
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** What lies on the pile while the inbox is gone through: unread mail, and the rest only when it is wanted. */
class FlowMailTest {
    /** The newest first, as the mail code hands them over. Every third one is unread. */
    private val some = (9 downTo 1).map { mail(it, isUnread = it % 3 == 0) }
    private var inbox = some
    private var asked = 0

    /** How long the mail code takes. */
    private var wait: suspend () -> Unit = {}
    private val pile = ArrayList<String>()

    private fun mail(at: Int, isUnread: Boolean) = thread("mail $at", date = at.toLong()).copy(isUnread = isUnread)

    private fun mailOf(step: Int) = FlowMail(ThreadQuery("work", FolderRole.Inbox, limit = step)) { query ->
        asked += 1
        assertEquals("work" to FolderRole.Inbox, query.accountId to query.folderRole)
        val page = inbox.filter { (it.isUnread || !query.onlyUnread) && it.lastDate < (query.before?.lastDate ?: Long.MAX_VALUE) }.take(query.limit)
        wait()
        page
    }

    private fun put(threads: List<ThreadSummary>) {
        pile += threads.map { it.id }.filter { it !in pile }
    }

    private suspend fun FlowMail.readAll() {
        while (!isKnown) put(more())
        lookForRead(pile.toSet())
    }

    @Test fun `only unread mail is gone through`() {
        for (step in listOf(1, 2, 3, 4, 50)) runBlocking {
            pile.clear()
            val mail = mailOf(step)
            mail.readAll()
            assertEquals("$step at once", listOf("mail 9", "mail 6", "mail 3"), pile)
            assertTrue("The rest is offered", mail.hasRead && !mail.includesRead)
        }
    }

    @Test fun `what comes in the meantime is only added when it is unread`() = runBlocking {
        val mail = mailOf(50)
        mail.readAll()
        inbox = listOf(mail(11, isUnread = true), mail(10, isUnread = false)) + inbox
        put(mail.latest())
        assertEquals(listOf("mail 9", "mail 6", "mail 3", "mail 11"), pile)
    }

    @Test fun `read mail follows when it is wanted`() {
        for (step in listOf(1, 2, 4, 50)) runBlocking {
            pile.clear()
            val mail = mailOf(step)
            mail.readAll()
            // One more has come since then.
            inbox = listOf(mail(10, isUnread = true)) + some
            mail.goOn()
            assertFalse("There is more to come", mail.isKnown)
            mail.readAll()
            assertEquals("$step at once", listOf(9, 6, 3, 10, 8, 7, 5, 4, 2, 1).map { "mail $it" }, pile)
            assertFalse("Nothing is left to offer", mail.hasRead)
            inbox = listOf(mail(11, isUnread = false)) + inbox
            assertEquals("Read mail that comes now is added too", "mail 11", mail.latest().first().id)
            inbox = some
        }
    }

    @Test fun `an inbox where all is read, or that is empty, has nothing on the pile`() = runBlocking {
        inbox = inbox.map { it.copy(isUnread = false) }
        val read = mailOf(50)
        read.readAll()
        assertTrue(pile.isEmpty() && read.hasRead)

        inbox = emptyList()
        val empty = mailOf(50)
        empty.readAll()
        assertTrue(pile.isEmpty() && !empty.hasRead)
        // It is offered as soon as there is some.
        inbox = listOf(mail(1, isUnread = false))
        empty.lookForRead(emptySet())
        assertTrue(empty.hasRead)
    }

    @Test fun `what was gone through is not offered again`() = runBlocking {
        inbox = inbox.filter { it.isUnread }
        val mail = mailOf(50)
        mail.readAll()
        assertFalse("The three on the pile are all there is", mail.hasRead)
    }

    /** The mail code answers late, when the reader has already asked for the rest. */
    @Test fun `read mail that is gone through is not offered`() = runBlocking {
        val mail = mailOf(50)
        mail.readAll()
        val answer = CompletableDeferred<Unit>()
        wait = { answer.await() }
        val before = asked
        val looking = async { mail.lookForRead(pile.toSet()) }
        while (asked == before) yield()
        mail.goOn()
        answer.complete(Unit)
        looking.await()
        assertTrue(mail.includesRead && !mail.hasRead)
    }
}
