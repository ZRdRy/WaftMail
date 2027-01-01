package app.waftmail.stores

import app.waftmail.core.ThreadChange
import app.waftmail.core.ThreadSummary
import app.waftmail.thread
import org.junit.Assert.assertEquals
import org.junit.Test

/** Every change can be taken back, to where the mail was. The mail code knows the folder, and every label the mail had there. */
class MoveTargetsTest {
    private val inbox = thread()
    private val filed = inbox.copy(inInbox = false, folderId = "a")
    private val archived = inbox.copy(inInbox = false, isArchived = true)
    private val snoozed = inbox.copy(inInbox = false, snoozeUntil = 5)
    private val spam = inbox.copy(inInbox = false, isSpam = true)
    private val trashed = inbox.copy(inInbox = false, isTrash = true)
    private val later = ThreadChange.snooze(5)

    private fun undo(change: ThreadChange, thread: ThreadSummary) = MoveTargets.undo(change, thread)

    @Test
    fun `each change is taken back its own way`() {
        for (thread in listOf(inbox, filed)) {
            assertEquals(listOf(ThreadChange.Unarchive), undo(ThreadChange.Archive, thread))
            assertEquals(listOf(ThreadChange.Restore), undo(ThreadChange.Trash, thread))
            assertEquals(listOf(ThreadChange.NotSpam), undo(ThreadChange.Spam, thread))
            assertEquals(listOf(ThreadChange.Unsnooze), undo(ThreadChange.snooze(9), thread))
        }
        assertEquals(listOf(ThreadChange.Restore, ThreadChange.Spam), undo(ThreadChange.Trash, spam))
        assertEquals(listOf(ThreadChange.Spam), undo(ThreadChange.NotSpam, spam))
        assertEquals(listOf(ThreadChange.NotSpam, ThreadChange.Trash), undo(ThreadChange.Spam, trashed))
        assertEquals(listOf(ThreadChange.Archive), undo(ThreadChange.Archive, archived))
    }

    @Test
    fun `what was put off is put off again`() {
        assertEquals(listOf(ThreadChange.Unarchive, later), undo(ThreadChange.Archive, snoozed))
        assertEquals(listOf(ThreadChange.Restore, later), undo(ThreadChange.Trash, snoozed))
        assertEquals(listOf(ThreadChange.NotSpam, later), undo(ThreadChange.Spam, snoozed))
        assertEquals(listOf(later), undo(ThreadChange.snooze(9), snoozed))
        assertEquals(listOf(later), undo(ThreadChange.Unsnooze, snoozed))
        assertEquals(listOf(ThreadChange.Unarchive, later), undo(ThreadChange.MoveToInbox, snoozed))
        assertEquals(listOf(ThreadChange.Archive, later), undo(ThreadChange.MoveToInbox, snoozed.copy(isArchived = true)))
    }

    @Test
    fun `a move goes back to where the mail was`() {
        assertEquals(listOf(ThreadChange.Unarchive), MoveTargets.returnTrip(inbox))
        assertEquals(listOf(ThreadChange.Trash), undo(ThreadChange.MoveToInbox, trashed))
        assertEquals(listOf(ThreadChange.Archive), undo(ThreadChange.MoveToInbox, archived))
        assertEquals(listOf(ThreadChange.move("a")), undo(ThreadChange.MoveToInbox, filed))
    }
}
