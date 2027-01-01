package app.waftmail.stores

import androidx.annotation.DrawableRes
import app.waftmail.R
import app.waftmail.core.CoreError
import app.waftmail.core.CoreJson
import app.waftmail.core.FolderRole
import app.waftmail.core.MessageDetail
import app.waftmail.core.ThreadChange
import app.waftmail.core.ThreadSummary
import app.waftmail.core.TriageChange
import app.waftmail.ui.DateText
import app.waftmail.ui.Haptic
import app.waftmail.ui.MailCategory
import app.waftmail.ui.pluralText
import app.waftmail.ui.text
import kotlinx.coroutines.launch

/**
 * Everything the user can do to conversations. Each can be taken back from the note at the bottom, so
 * nothing asks first (deleting does, for those who turned that on).
 */
class MailActions(private val app: AppModel) {
    // Moving

    /** [quiet]: without a note, for a page that has its own way back. */
    fun archive(threads: List<ThreadSummary>, quiet: Boolean = false) =
        relocate(threads, ThreadChange.Archive, if (threads.size > 1) pluralText(R.plurals.messages_archived, threads.size, threads.size) else text(R.string.archived), R.drawable.ic_archive, quiet)

    /** From wherever they are. What was put off for later is there at once. */
    fun moveToInbox(threads: List<ThreadSummary>) {
        val note = if (threads.size > 1) pluralText(R.plurals.messages_back_in_inbox, threads.size, threads.size) else text(R.string.moved_back_to_inbox)
        relocate(threads, ThreadChange.MoveToInbox, note, R.drawable.ic_inbox)
    }

    /** [asked]: the user already confirmed. */
    fun trash(threads: List<ThreadSummary>, asked: Boolean = false, quiet: Boolean = false) {
        if (app.settings.confirmBeforeTrash && !asked) {
            return app.toasts.ask(Question(text(R.string.move_to_trash), text(R.string.you_can_still_restore_mail_from), text(R.string.move_to_trash_2), true) { trash(threads, true, quiet) })
        }
        val note = if (threads.size > 1) pluralText(R.plurals.messages_moved_to_trash, threads.size, threads.size) else text(R.string.moved_to_trash)
        relocate(threads, ThreadChange.Trash, note, R.drawable.ic_delete, quiet)
    }

    fun spam(threads: List<ThreadSummary>) {
        val note = if (threads.size > 1) pluralText(R.plurals.messages_moved_to_spam, threads.size, threads.size) else text(R.string.moved_to_spam)
        relocate(threads, ThreadChange.Spam, note, R.drawable.ic_gpp_maybe)
    }

    /** Only this message, for a warning that is about one letter: the rest of its conversation stays. */
    fun spam(message: MessageDetail) {
        Haptic.tap()
        app.attempt {
            app.core.setSpam(message.id, true)
            app.mailChanged(setOf(message.threadId))
            app.toasts.show(text(R.string.moved_to_spam), R.drawable.ic_gpp_maybe, 7.0) {
                app.attempt {
                    val isBack = app.core.undoSpam(message.id)
                    app.mailChanged(setOf(message.threadId))
                    if (!isBack) app.toasts.show(text(R.string.too_late_to_undo_you_can), R.drawable.ic_gpp_maybe)
                }
            }
        }
    }

    /** Back to the folder it was in, which is not always the inbox. */
    fun notSpam(threads: List<ThreadSummary>) {
        val note = if (threads.size > 1) pluralText(R.plurals.messages_removed_from_spam, threads.size, threads.size) else text(R.string.removed_from_spam)
        relocate(threads, ThreadChange.NotSpam, note, R.drawable.ic_inbox)
    }

    /** [onUndo] runs once it was taken back, for a page that offers something else then. */
    fun snooze(threads: List<ThreadSummary>, until: Long, undoTitle: String = text(R.string.undo), onUndo: (() -> Unit)? = null) {
        relocate(threads, ThreadChange.snooze(until), text(R.string.returns, DateText.future(until)), R.drawable.ic_schedule, undoTitle = undoTitle, onUndo = onUndo)
        app.attempt { app.core.setValue("snooze.last", until.toString()) }
    }

    fun move(threads: List<ThreadSummary>, to: MoveOption) {
        when (val place = to.destination) {
            MoveOption.Destination.Inbox -> moveToInbox(threads)
            MoveOption.Destination.Archive -> archive(threads)
            is MoveOption.Destination.Folder -> perform(
                threads, text(R.string.moved_to, to.name), R.drawable.ic_label,
                { thread -> listOfNotNull(place.ids[thread.accountId]?.let(ThreadChange::move)) }, MoveTargets::returnTrip,
            )
        }
        remember(to)
    }

    /** Makes a folder; the answer is what moves mail there. */
    suspend fun makeFolder(name: String, color: String, accountId: String): MoveOption {
        val id = app.core.createFolder(accountId, name)
        // The server has it from here on: a colour that isn't kept must not have it made once more.
        runCatching { app.core.updateFolder(id, color) }
        app.reload()
        return MoveOption("folder:$id", name, color, MoveOption.Destination.Folder(mapOf(accountId to id)))
    }

    // Marking

    fun setRead(threads: List<ThreadSummary>, read: Boolean, quiet: Boolean = false) {
        val note = if (read) text(R.string.marked_as_read) else text(R.string.marked_as_unread)
        perform(
            threads, note.takeIf { !quiet }, if (read) R.drawable.ic_drafts else R.drawable.ic_mail,
            { listOf(if (read) ThreadChange.Read else ThreadChange.Unread) }, { listOf(if (it.isUnread) ThreadChange.Unread else ThreadChange.Read) },
        )
    }

    fun setStarred(threads: List<ThreadSummary>, starred: Boolean) = perform(
        threads, if (starred) text(R.string.starred) else text(R.string.star_removed), R.drawable.ic_star,
        { listOf(if (starred) ThreadChange.Star else ThreadChange.Unstar) }, { listOf(if (it.isStarred) ThreadChange.Star else ThreadChange.Unstar) },
    )

    /** Files conversations under a category; later mail like them follows. */
    fun setCategory(threads: List<ThreadSummary>, category: MailCategory) {
        val ids = threads.map { it.id }
        Haptic.tap()
        app.attempt {
            app.core.setTriage(TriageChange(ids, category = category.id))
            app.mailChanged(ids.toSet())
            app.toasts.show(text(R.string.these_now_go_to, text(category.title)), R.drawable.ic_label) {
                app.attempt {
                    for (thread in threads) app.core.setTriage(TriageChange(listOf(thread.id), category = thread.triageCategory ?: "other"))
                    app.mailChanged(ids.toSet())
                }
            }
        }
    }

    fun setNeedsReply(threads: List<ThreadSummary>, needed: Boolean) {
        val ids = threads.map { it.id }
        Haptic.tap()
        app.attempt {
            app.core.setTriage(TriageChange(ids, needsReply = needed))
            app.mailChanged(ids.toSet())
            app.toasts.show(if (needed) text(R.string.marked_as_needs_reply) else text(R.string.removed_from_needs_reply), R.drawable.ic_reply) {
                app.attempt {
                    app.core.setTriage(TriageChange(ids, needsReply = !needed))
                    app.mailChanged(ids.toSet())
                }
            }
        }
    }

    fun markAllRead(list: MailList) {
        Haptic.tap()
        app.attempt {
            val result = app.core.markFolderRead(app.scoped, list.role, list.folderId)
            if (result.messageIds.isEmpty()) return@attempt app.toasts.show(text(R.string.no_unread_mail), R.drawable.ic_drafts)
            app.mailChanged()
            app.toasts.show(pluralText(R.plurals.messages_marked_as_read, result.threadCount, result.threadCount), R.drawable.ic_drafts) {
                app.attempt {
                    app.core.restoreUnread(result.messageIds)
                    app.mailChanged()
                }
            }
        }
    }

    // Drafts

    fun discardDrafts(threads: List<ThreadSummary>) {
        Haptic.tap()
        app.attempt {
            val gone = app.core.discardDrafts(threads.map { it.id })
            app.mailChanged()
            app.toasts.show(if (threads.size > 1) pluralText(R.plurals.drafts_discarded, threads.size, threads.size) else text(R.string.draft_discarded), R.drawable.ic_delete) {
                app.attempt {
                    app.core.restore(gone)
                    app.mailChanged()
                }
            }
        }
    }

    // Swipes

    /**
     * What a swipe does to a row, given where the row is. Among the drafts, deleting throws a draft away;
     * elsewhere a conversation with a half-written reply goes to the trash as it is.
     */
    fun perform(action: SwipeAction, thread: ThreadSummary, role: FolderRole? = null) {
        val one = listOf(thread)
        when (action) {
            SwipeAction.Archive -> if (thread.isArchived || thread.isTrash) moveToInbox(one) else archive(one)
            SwipeAction.Trash -> if (role == FolderRole.Drafts) discardDrafts(one) else if (thread.isTrash) moveToInbox(one) else trash(one)
            SwipeAction.Read -> setRead(one, thread.isUnread, quiet = true)
            SwipeAction.Star -> setStarred(one, !thread.isStarred)
            SwipeAction.Snooze -> app.router.present(SheetRoute.Snooze(one))
            SwipeAction.Move -> app.router.present(SheetRoute.Move(one))
        }
    }

    // Recent folders

    /** Destinations chosen before, latest first (shared with the desktop app's own list). */
    suspend fun recentTargets(): List<String> {
        val json = runCatching { app.core.value(RECENT) }.getOrNull() ?: return emptyList()
        return runCatching { CoreJson.decodeFromString<List<String>>(json) }.getOrDefault(emptyList())
    }

    private fun remember(option: MoveOption) {
        val keys = when (val place = option.destination) {
            MoveOption.Destination.Inbox -> listOf("inbox")
            MoveOption.Destination.Archive -> listOf("archive")
            is MoveOption.Destination.Folder -> place.ids.values.sorted()
        }
        app.scope.launch {
            val recent = (keys + recentTargets().filter { it !in keys }).take(12)
            runCatching { app.core.setValue(RECENT, CoreJson.encodeToString(recent)) }
        }
    }

    // Doing and undoing

    private fun relocate(
        threads: List<ThreadSummary>, change: ThreadChange, note: String, @DrawableRes icon: Int, quiet: Boolean = false,
        undoTitle: String = text(R.string.undo), onUndo: (() -> Unit)? = null,
    ) = perform(threads, note.takeIf { !quiet }, icon, { listOf(change) }, { MoveTargets.undo(change, it) }, undoTitle, onUndo)

    /** Takes [change] back from a conversation that was like [thread] before it. Without a note, for a page that has its own way back. */
    fun takeBack(change: ThreadChange, thread: ThreadSummary) {
        Haptic.tap()
        app.scope.launch {
            apply(listOf(thread), { isSpam(it.isSpam, listOf(change)) }, { MoveTargets.undo(change, it) }).second?.let { app.toasts.show(it) }
        }
    }

    /** Applies [change] to each conversation, and [undo] when the user takes it back. */
    private fun perform(
        threads: List<ThreadSummary>, note: String?, @DrawableRes icon: Int, change: (ThreadSummary) -> List<ThreadChange>,
        undo: (ThreadSummary) -> List<ThreadChange>, undoTitle: String = text(R.string.undo), onUndo: (() -> Unit)? = null,
    ) {
        if (threads.isEmpty()) return
        Haptic.tap()
        app.scope.launch {
            val (done, problem) = apply(threads, { it.isSpam }, change)
            fun takeBack() {
                app.scope.launch {
                    val wrong = apply(done, { isSpam(it.isSpam, change(it)) }, undo).second
                    if (wrong == null) onUndo?.invoke() else app.toasts.show(wrong)
                }
            }
            if (problem != null) app.toasts.show(problem, if (done.isEmpty()) null else ::takeBack)
            else if (note != null) app.toasts.show(note, icon, undoTitle = undoTitle, undo = ::takeBack)
        }
    }

    /** Returns the conversations it has changed, and what kept it from changing the others. */
    private suspend fun apply(
        threads: List<ThreadSummary>, spam: (ThreadSummary) -> Boolean, changes: (ThreadSummary) -> List<ThreadChange>,
    ): Pair<List<ThreadSummary>, CoreError?> {
        val done = ArrayList<ThreadSummary>()
        val problem = try {
            for ((batch, members) in threads.groupBy { spam(it) to changes(it) }) {
                var isSpam = batch.first
                for (change in batch.second) {
                    app.core.change(members.map { it.id }, change, isSpam)
                    isSpam = isSpam(isSpam, listOf(change))
                }
                done += members
            }
            null
        } catch (error: CoreError) {
            error
        }
        app.mailChanged(threads.mapTo(HashSet()) { it.id })
        return done to problem
    }

    /** Whether mail is spam once [changes] were made to it: the mail code wants to know which part of a conversation is meant. */
    private fun isSpam(spam: Boolean, changes: List<ThreadChange>) = changes.fold(spam) { before, change ->
        when (change) {
            ThreadChange.Spam -> true
            ThreadChange.NotSpam, ThreadChange.Unarchive, ThreadChange.MoveToInbox, ThreadChange.Trash -> false
            else -> before
        }
    }

    private companion object {
        const val RECENT = "moveTargets.v1"
    }
}
