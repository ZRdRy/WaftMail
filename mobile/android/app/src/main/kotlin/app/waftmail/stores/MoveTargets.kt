package app.waftmail.stores

import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.Folder
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadChange
import app.waftmail.core.ThreadSummary
import app.waftmail.ui.text

/** Where conversations can be moved to. */
data class MoveOption(val id: String, val name: String, val color: String? = null, val destination: Destination) {
    sealed interface Destination {
        data object Inbox : Destination
        data object Archive : Destination

        /** The folder of each mailbox the conversations come from, by mailbox. */
        data class Folder(val ids: Map<String, String>) : Destination
    }
}

/**
 * The desktop app's rules for moving mail (native/apps/waftmail/src/move_targets.rs): what is offered,
 * and the way back.
 */
object MoveTargets {
    /**
     * The inbox when one of them is elsewhere, the archive when one isn't archived, then the folders whose
     * full path exists exactly once in every mailbox they come from. The folder they are all in already is
     * left out.
     */
    fun options(threads: List<ThreadSummary>, folders: List<Folder>, accounts: List<Account>): List<MoveOption> {
        if (threads.isEmpty()) return emptyList()
        val options = mutableListOf<MoveOption>()
        if (threads.any { !it.inInbox || it.isTrash || it.isSpam }) options += MoveOption("inbox", text(R.string.inbox), destination = MoveOption.Destination.Inbox)
        if (threads.any { !it.isArchived || it.isTrash || it.isSpam }) options += MoveOption("archive", text(R.string.archive), destination = MoveOption.Destination.Archive)
        val sources = threads.mapTo(HashSet()) { it.accountId }
        val gmail = accounts.filter { it.capabilities.labels }.mapTo(HashSet()) { it.id }
        val owners = LinkedHashMap<List<String>, MutableMap<String, MutableList<Folder>>>()
        for (folder in folders) {
            if (folder.role != FolderRole.Label.id || folder.accountId !in sources) continue
            val isGmailLabel = folder.accountId in gmail && !folder.isSystem
            // Only a server's listing says whether two mailboxes share a path.
            if (sources.size > 1) {
                val listed = folder.pathSegments.orEmpty()
                if ("" in listed || listed.isEmpty() && !isGmailLabel) continue
            }
            owners.getOrPut(segments(folder, isGmailLabel), ::LinkedHashMap).getOrPut(folder.accountId, ::mutableListOf) += folder
        }
        for ((path, byAccount) in owners) {
            if (!sources.all { byAccount[it]?.size == 1 }) continue
            val ids = byAccount.mapValues { it.value.first().id }
            if (threads.all { ids[it.accountId] == it.folderId }) continue
            val first = threads.firstNotNullOfOrNull { byAccount[it.accountId]?.first() }
            options += MoveOption(
                "folder:" + ids.values.sorted().joinToString("|"), path.joinToString(" › "), first?.color, MoveOption.Destination.Folder(ids),
            )
        }
        return options
    }

    /** A folder's path: from the server's listing, else from a Gmail label's name, else its name. */
    fun segments(folder: Folder, gmail: Boolean): List<String> {
        val name = folder.imapPath ?: folder.name
        val path = folder.pathSegments ?: if (gmail) name.split('/') else listOf(name)
        return if (path.isEmpty() || "" in path) listOf(name) else path
    }

    /** The changes that take [change] back from a conversation that was like [thread] before it. */
    fun undo(change: ThreadChange, thread: ThreadSummary): List<ThreadChange> {
        val reminder = thread.snoozeUntil?.let(ThreadChange::snooze)
        // The mail code noted the folder each message was in, which is not always the inbox.
        return when {
            change == ThreadChange.Archive && !thread.isArchived && !thread.isTrash && !thread.isSpam -> listOfNotNull(ThreadChange.Unarchive, reminder)
            change == ThreadChange.Trash && !thread.isTrash -> listOfNotNull(ThreadChange.Restore, if (thread.isSpam) ThreadChange.Spam else reminder)
            change == ThreadChange.Spam && !thread.isSpam -> listOfNotNull(ThreadChange.NotSpam, if (thread.isTrash) ThreadChange.Trash else reminder)
            change.action == "snooze" || change == ThreadChange.Unsnooze -> listOf(reminder ?: ThreadChange.Unsnooze)
            else -> returnTrip(thread)
        }
    }

    /** The changes that bring a conversation back to where it is now, once it was moved. */
    fun returnTrip(thread: ThreadSummary): List<ThreadChange> {
        val until = thread.snoozeUntil
        return when {
            thread.isTrash -> listOf(ThreadChange.Trash)
            thread.isSpam -> listOf(ThreadChange.Spam)
            until != null -> listOf(if (thread.isArchived) ThreadChange.Archive else ThreadChange.Unarchive, ThreadChange.snooze(until))
            thread.inInbox -> listOf(ThreadChange.Unarchive)
            thread.isArchived || thread.folderId.isEmpty() -> listOf(ThreadChange.Archive)
            else -> listOf(ThreadChange.move(thread.folderId))
        }
    }
}
