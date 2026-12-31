package app.waftmail.features.mailbox

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import app.waftmail.R
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.SwipeAction
import app.waftmail.stores.ThreadRef
import app.waftmail.stores.app
import app.waftmail.stores.continueWriting
import app.waftmail.ui.Haptic
import app.waftmail.ui.RowSwipe
import app.waftmail.ui.Slide
import app.waftmail.ui.Swiping
import app.waftmail.ui.icon
import app.waftmail.ui.text
import app.waftmail.ui.tint
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** A list page at work: its mail, the rows picked, and what can be done with mail where it is. */
class ListPage(list: MailList) {
    val store = MailListStore(list)
    val pull = PullToFetch().also { it.fetch = ::fetch }

    /** Where it is scrolled to; kept here, so that a list goes on where it was when it comes back. */
    val scroll = LazyListState()

    /** How far the page has gone from its top, in pixels; less than nothing while it is pulled down. Only up to where nothing follows it. */
    val scrolled by derivedStateOf {
        val first = scroll.layoutInfo.visibleItemsInfo.firstOrNull()
        if (first?.index == 0) header = first.size
        val gone = when (first?.index) {
            null -> 0
            0 -> -first.offset
            1 -> header - first.offset
            else -> FAR
        }
        minOf(gone, FAR) - pull.pulled
    }

    /** How high the title and what belongs to it are. */
    private var header = 0

    /** Where the first mail begins while the page is at its top, in pixels: below the title and the name of the day. Far down until it was there. */
    val mailBegins by derivedStateOf {
        val shown = scroll.layoutInfo.visibleItemsInfo
        val mail = shown.firstOrNull { it.contentType in ListLine.MAIL }
        if (mail != null && shown[0].index == 0) beginning = mail.offset - shown[0].offset
        beginning
    }
    private var beginning = Int.MAX_VALUE

    /** The width of the page, for the card that rises from a row. */
    var width = 360.dp

    /** How far new contents have come after the filter or the category changed. */
    val reveal = Slide(1f, app.motion)

    var isPicking by mutableStateOf(false)
        private set

    /** 1 while rows are picked; between that and 0 they glide. */
    val picking = Slide(0f, app.motion)
    val isGliding get() = picking.isMoving
    var picked by mutableStateOf(emptySet<String>())

    val swiping = Swiping { row, toRight -> store.thread(row as? String)?.let { swipes(it, toRight) } }

    /** The row whose menu opens, after its button for more was tapped. */
    var menuRow by mutableStateOf<String?>(null)

    /** The rows a sheet was opened for; picking ends once it has done something to them. */
    private var handedOver = emptySet<String>()
    private var opening: Job? = null

    val role get() = store.list.role

    private suspend fun fetch(): PullToFetch.Outcome {
        if (app.isOffline) return PullToFetch.Outcome.Offline
        return try {
            val count = app.refresh()
            if (count > 0) PullToFetch.Outcome.Received(count) else PullToFetch.Outcome.NothingNew
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            app.toasts.show(error)
            PullToFetch.Outcome.Failed
        }
    }

    // Opening

    fun open(thread: ThreadSummary) {
        if (role == FolderRole.Drafts) return continueWriting(thread)
        // The row says at once that it was tapped.
        if (app.router.isSideBySide) app.router.reading = thread.id
        app.router.push(Route.Letter(ThreadRef(thread.id, spam = role == FolderRole.Spam, order = store.ids)), from = Route.Mails(store.list))
    }

    fun continueWriting(thread: ThreadSummary) {
        if (opening?.isActive == true) return
        opening = app.attempt {
            store.details.read(listOf(thread))
            val draft = store.details[thread]?.draftId ?: return@attempt store.reload()
            app.continueWriting(draft).join()
        }
    }

    // Picking

    /** Starts picking with this row, or adds it. */
    fun pick(id: String) {
        Haptic.tick()
        startPicking()
        picked = picked + id
    }

    fun startPicking() {
        swiping.close()
        isPicking = true
        picking.go(1f)
    }

    fun stopPicking() {
        isPicking = false
        picking.go(0f)
        picked = emptySet()
        handedOver = emptySet()
    }

    fun toggle(id: String) {
        picked = if (id in picked) picked - id else picked + id
    }

    /** It is picked, or open beside the list. */
    fun isTinted(id: String) = id in picked || !isPicking && app.router.isSideBySide && app.router.reading == id

    /** Somebody goes from letter to letter beside the list: the row of the one on show comes into view. */
    suspend fun follow(id: String) {
        if (!app.router.isSideBySide || isPicking) return
        // The header of the page is the first item.
        val index = store.lines.all.indexOfFirst { it.id == id } + 1
        if (index == 0) return
        val list = scroll.layoutInfo
        val seen = list.viewportStartOffset + list.beforeContentPadding..list.viewportEndOffset - list.afterContentPadding
        val row = list.visibleItemsInfo.firstOrNull { it.index == index }
        if (row != null && row.offset in seen && row.offset + row.size in seen) return
        scroll.animateScrollToItem(index, -(seen.last - seen.first) / 4)
    }

    val isAllPicked get() = picked.isNotEmpty() && picked.size == store.ids.size

    /** Everything in the list, also what was not scrolled to yet; or nothing again. */
    fun pickAll() {
        Haptic.tick()
        if (isAllPicked) {
            picked = emptySet()
            return
        }
        val shown = store.ids.toSet()
        picked = shown
        if (!store.hasMore) return
        app.scope.launch {
            store.loadAll()
            if (isPicking && picked == shown) picked = store.ids.toSet()
        }
    }

    /** Runs something on the rows picked, which ends the picking. */
    fun withPicked(work: (List<ThreadSummary>) -> Unit) {
        val threads = store.threads(picked)
        if (threads.isEmpty()) return
        stopPicking()
        work(threads)
    }

    /** Opens a sheet for the rows picked; they stay picked if it is closed without a choice. */
    fun present(sheet: (List<ThreadSummary>) -> SheetRoute) {
        val threads = store.threads(picked)
        if (threads.isEmpty()) return
        handedOver = picked
        app.router.present(sheet(threads))
    }

    /** Mail changed somewhere since [revision]: here, in the reader, on another device. */
    fun mailChanged(revision: Int) {
        val changed = app.changedThreads(revision)
        if (changed != null && changed.any { it in handedOver }) stopPicking()
        store.mailChanged(changed)
        if (isPicking) picked = picked.intersect(store.ids.toSet())
    }

    // Changing mail

    fun archive(threads: List<ThreadSummary>) {
        if (role == FolderRole.Inbox || role == FolderRole.Snoozed) store.leave(threads.map { it.id })
        app.mail.archive(threads)
    }

    /** Back to the inbox, from wherever they are. */
    fun putBack(threads: List<ThreadSummary>) {
        if (role in listOf(FolderRole.Archive, FolderRole.Snoozed, FolderRole.Spam, FolderRole.Trash)) store.leave(threads.map { it.id })
        val (spam, others) = threads.partition { it.isSpam && !it.isTrash }
        if (spam.isNotEmpty()) app.mail.notSpam(spam)
        if (others.isNotEmpty()) app.mail.moveToInbox(others)
    }

    fun trash(threads: List<ThreadSummary>) {
        if (role != FolderRole.Trash && !app.settings.confirmBeforeTrash) store.leave(threads.map { it.id })
        app.mail.trash(threads)
    }

    fun spam(threads: List<ThreadSummary>) {
        if (role in listOf(FolderRole.Inbox, FolderRole.Starred, FolderRole.Snoozed, FolderRole.Archive)) store.leave(threads.map { it.id })
        app.mail.spam(threads)
    }

    fun star(threads: List<ThreadSummary>, starred: Boolean) {
        if (role == FolderRole.Starred && !starred) store.leave(threads.map { it.id })
        app.mail.setStarred(threads, starred)
    }

    fun discard(threads: List<ThreadSummary>) {
        store.leave(threads.map { it.id })
        app.mail.discardDrafts(threads)
    }

    /** A login code that was used needs no more attention. */
    fun codeCopied(thread: ThreadSummary) {
        if (!thread.isUnread) return
        app.scope.launch {
            delay(700)
            app.mail.setRead(listOf(thread), true, quiet = true)
        }
    }

    // What changed elsewhere

    var seenRestarts = 0
    var seenReveals = 0
    private var seenRevision = app.mailRevision
    private var seenScope = app.scoped

    /** Brings the page up to date; called whenever something it depends on is different, and when it comes back. */
    fun update() {
        if (app.scoped != seenScope) {
            seenScope = app.scoped
            seenRevision = app.mailRevision
            stopPicking()
            if (store.list.folderId == null) store.restart()
        }
        if (app.mailRevision != seenRevision) {
            val before = seenRevision
            seenRevision = app.mailRevision
            mailChanged(before)
        }
        if (store.phase == MailListStore.Phase.Loading) store.reload()
    }

    // What is possible where

    fun canArchive(thread: ThreadSummary) = when (role) {
        FolderRole.Archive, FolderRole.Spam, FolderRole.Trash, FolderRole.Drafts -> false
        FolderRole.Sent -> thread.inInbox
        else -> !thread.isArchived
    }

    fun canPutBack(thread: ThreadSummary) = when (role) {
        FolderRole.Drafts -> false
        FolderRole.Sent -> thread.isArchived
        else -> !thread.isInInbox
    }

    fun canSnooze(thread: ThreadSummary) = when (role) {
        FolderRole.Spam, FolderRole.Trash, FolderRole.Drafts -> false
        FolderRole.Sent -> thread.inInbox
        else -> true
    }

    fun canReport() = role !in listOf(FolderRole.Spam, FolderRole.Trash, FolderRole.Sent, FolderRole.Drafts)
    fun canDiscard(thread: ThreadSummary) = store.details[thread]?.canDiscard ?: true

    // Swipes

    /**
     * The buttons at one side of a row, the outermost first: the kinds chosen in the settings, as far as
     * they make sense where the mail is.
     */
    fun swipes(thread: ThreadSummary, toRight: Boolean): List<RowSwipe> {
        val prefs = app.prefs
        val kinds = if (toRight) listOf(prefs.swipeRightFull, prefs.swipeRightSecond) else listOf(prefs.swipeLeftFull, prefs.swipeLeftSecond)
        val buttons = kinds.mapNotNull { swipe(it, thread) }.distinctBy { it.id }
        if (toRight) return buttons
        return buttons + RowSwipe("more", text(R.string.more), R.drawable.ic_more_horiz, Color(0xff7d8290), false) { menuRow = thread.id }
    }

    private fun swipe(kind: SwipeAction, thread: ThreadSummary): RowSwipe? {
        val one = listOf(thread)
        val back = RowSwipe("back", text(R.string.move_back), R.drawable.ic_inbox, SwipeAction.Archive.tint, role in listOf(FolderRole.Archive, FolderRole.Spam, FolderRole.Trash)) { putBack(one) }
        return when (kind) {
            SwipeAction.Archive -> when {
                canArchive(thread) -> RowSwipe("archive", text(R.string.archive_2), kind.icon, kind.tint, role == FolderRole.Inbox || role == FolderRole.Snoozed) { archive(one) }
                canPutBack(thread) -> back
                else -> null
            }
            SwipeAction.Trash -> when {
                role == FolderRole.Trash -> back
                role != FolderRole.Drafts -> RowSwipe("trash", text(R.string.delete), kind.icon, kind.tint, !app.settings.confirmBeforeTrash) { trash(one) }
                canDiscard(thread) -> RowSwipe("discard", text(R.string.discard), kind.icon, kind.tint, true) { discard(one) }
                else -> null
            }
            SwipeAction.Read -> if (role == FolderRole.Drafts) null else RowSwipe(
                "read", if (thread.isUnread) text(R.string.read) else text(R.string.unread_2), if (thread.isUnread) R.drawable.ic_drafts else R.drawable.ic_mail, kind.tint, false,
            ) { app.mail.setRead(one, thread.isUnread, quiet = true) }
            SwipeAction.Star -> RowSwipe(
                "star", if (thread.isStarred) text(R.string.remove_star) else text(R.string.star), kind.icon, kind.tint, role == FolderRole.Starred && thread.isStarred,
            ) { star(one, !thread.isStarred) }
            SwipeAction.Snooze -> if (canSnooze(thread)) RowSwipe("snooze", text(R.string.later), kind.icon, kind.tint, false) { app.router.present(SheetRoute.Snooze(one)) } else null
            SwipeAction.Move -> if (role == FolderRole.Drafts) null else RowSwipe("move", text(R.string.move), kind.icon, kind.tint, false) { app.router.present(SheetRoute.Move(one)) }
        }
    }
}

private const val FAR = 4000

/** In the inbox now, and not put away anywhere. */
val ThreadSummary.isInInbox: Boolean get() = inInbox && !isTrash && !isSpam && snoozeUntil == null
