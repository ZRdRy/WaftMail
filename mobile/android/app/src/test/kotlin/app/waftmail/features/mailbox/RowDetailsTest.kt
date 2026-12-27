package app.waftmail.features.mailbox

import app.waftmail.core.ThreadDetail
import app.waftmail.message
import app.waftmail.thread
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** What rows know of the inside of their conversations, and until when. */
class RowDetailsTest {
    private var state: String? = "queued"
    private var reads = 0
    private val details = RowDetails { id ->
        reads += 1
        ThreadDetail(thread(id), listOf(message("1"), message("2", isDraft = true, state = state)))
    }

    @Test fun `an answer that has gone out is not waiting any more`() = runBlocking {
        val waiting = thread(count = 2, isDraft = true)
        details.read(listOf(waiting))
        assertEquals(RowDetail.Delivery.Waiting, details[waiting]?.delivery)
        // The same conversation, with as many letters and of the same time, only that none of them is a draft now.
        val sent = waiting.copy(isDraft = false)
        assertNull(details[sent])
        assertFalse(details.isMissing(sent))
    }

    @Test fun `a draft is read again when something became of it`() = runBlocking {
        val thread = thread(count = 2, isDraft = true)
        details.read(listOf(thread))
        details.read(listOf(thread))
        assertEquals(1, reads)
        state = "failed"
        details.invalidate(setOf("another"))
        assertFalse(details.isMissing(thread))
        details.invalidate(setOf(thread.id))
        assertTrue(details.isMissing(thread))
        details.read(listOf(thread))
        assertEquals(RowDetail.Delivery.Failed, details[thread]?.delivery)
        assertEquals(2, reads)
    }

    @Test fun `only files and drafts are read`() = runBlocking {
        details.read(listOf(thread("plain"), thread("files", hasFiles = true), thread("draft", isDraft = true)))
        assertEquals(2, reads)
        assertNull(details[thread("plain")])
    }
}
