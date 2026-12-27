package app.waftmail.features.mailbox

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.core.Folder
import app.waftmail.core.FolderRole
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary
import app.waftmail.stores.MailList
import app.waftmail.stores.app
import app.waftmail.ui.DateText
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/**
 * The mail of one list: pages of conversations from the mail code, and the lines drawn from them.
 *
 * Reads run one after the other, and what is on screen stays until the next answer is complete, so the
 * list never flickers or jumps while mail arrives.
 */
class MailListStore(val list: MailList) {
    enum class Filter { All, Unread, Attachments }

    sealed interface Phase {
        data object Loading : Phase
        data object Ready : Phase
        data class Failed(val reason: String) : Phase
    }

    /** What the list shows. [glides]: rows that go or move do so step by step; not when it is other mail altogether. */
    data class Lines(val all: List<ListLine>, val glides: Boolean)

    var lines by mutableStateOf(Lines(emptyList(), false))
        private set
    var phase by mutableStateOf<Phase>(Phase.Loading)
        private set
    var hasMore by mutableStateOf(false)
        private set

    /** The category on show; `null` shows them all. */
    var category by mutableStateOf<String?>(null)
        private set
    var filter by mutableStateOf(Filter.All)
        private set

    /** Goes up when new contents came after the filter, the category or the mailbox changed: they fade in. */
    var reveals by mutableIntStateOf(0)
        private set

    /** Goes up when the list shows other mail than before and should start at its top. */
    var restarts by mutableIntStateOf(0)
        private set

    var threads = emptyList<ThreadSummary>()
        private set
    private var models = HashMap<String, RowModel>()
    val details = RowDetails { app.core.thread(it, spam = list.role == FolderRole.Spam) }
    private var labels = LabelIndex()
    private var drawnAt = 0L

    /** Conversations the user just sent away: off the screen before the mail code has moved them. */
    private val leaving = HashSet<String>()

    /** Those the mail code has moved by now: the next answer says where they are. */
    private val settled = HashSet<String>()
    private var wantsReload = false

    /** How many more rows to read. */
    private var wantsMore = 0
    private var working: Job? = null
    private var isFresh = true
    private var detailWork: Job? = null

    /** The row whose appearance asks for the next page. */
    private var moreAt: String? = null

    /** The folder of a label's list. */
    val folder: Folder? get() = app.folder(list.folderId)

    /** The conversations as they are listed. */
    val ids: List<String> get() = shown.map { it.id }

    private val shown: List<ThreadSummary> get() = if (leaving.isEmpty()) threads else threads.filter { it.id !in leaving }

    fun threads(ids: Set<String>): List<ThreadSummary> = shown.filter { it.id in ids }
    fun row(id: String?): RowModel? = models[id]
    fun thread(id: String?): ThreadSummary? = row(id)?.thread

    val isFiltered get() = filter != Filter.All || category != null

    // Choosing what to show

    fun show(category: String?) {
        if (category == this.category) return
        this.category = category
        restart()
    }

    fun show(filter: Filter) {
        if (filter == this.filter) return
        this.filter = filter
        restarts += 1
        restart()
    }

    /** Reads the list from its beginning: another mailbox, category or filter. */
    fun restart() {
        isFresh = true
        reload()
    }

    // Loading

    /** Reads the pages on show again. */
    fun reload() {
        wantsReload = true
        work()
    }

    /** Called as a row comes on screen. */
    fun appeared(id: String) {
        if (id == moreAt) loadMore()
    }

    fun loadMore() {
        if (!hasMore) return
        moreAt = null
        wantsMore = PAGE
        work()
    }

    /** Reads the rest of the list too. */
    suspend fun loadAll() {
        if (!hasMore) return
        wantsMore = MOST
        work()
        working?.join()
    }

    /** Mail changed somewhere. What this list hid ahead of time will be as the mail code says. */
    fun mailChanged(changed: Set<String>?) {
        if (changed != null) settled += changed.intersect(leaving)
        details.invalidate(changed)
        reload()
    }

    /** Labels were renamed or recoloured, or a new day began: the same mail, drawn again. */
    fun redraw(folders: List<Folder>? = null) {
        val next = folders?.let(LabelIndex::of) ?: labels
        if (next == labels && DateText.days(drawnAt, System.currentTimeMillis()) == 0L) return
        labels = next
        models.clear()
        if (phase == Phase.Ready) draw(glides = false)
    }

    private fun work() {
        if (working != null) return
        working = app.scope.launch {
            // Whose folder it is, is known when the app has started.
            if (list.folderId != null) app.start().join()
            while (wantsReload || wantsMore > 0) {
                if (wantsReload) {
                    wantsReload = false
                    read()
                } else {
                    val count = wantsMore
                    wantsMore = 0
                    readMore(count)
                }
            }
            working = null
        }
    }

    private fun query(limit: Int) = ThreadQuery(
        accountId = folder?.accountId ?: app.scoped, folderRole = list.role, folderId = list.folderId, onlyUnread = filter == Filter.Unread,
        hasAttachment = filter == Filter.Attachments, limit = limit, triage = if (list.role == FolderRole.Inbox) category else null,
    )

    private suspend fun read() {
        val isFresh = isFresh
        val query = query(0)
        val settled = settled.toSet()
        try {
            var (found, hasMore) = readPages(if (isFresh) null else threads)
            if (!isFresh && filter == Filter.Unread) found = keepingJustRead(found)
            details.read(neededFirst(found))
            // At the start of the app, what else the rows need is read at the same time.
            if (phase == Phase.Loading) app.start().join()
            // Something else was asked for meanwhile, or newer mail is about to be read.
            if (query != query(0)) return
            if (wantsReload && !isFresh && System.currentTimeMillis() - drawnAt < 1000) return
            val isFirst = phase == Phase.Loading
            if (isFirst) labels = LabelIndex.of(app.folders)
            this.isFresh = false
            leaving -= settled
            leaving.retainAll(found.mapTo(HashSet()) { it.id })
            this.settled -= settled
            threads = found
            this.hasMore = hasMore
            phase = Phase.Ready
            draw(glides = !isFresh)
            if (isFresh && !isFirst) reveals += 1
            readRemainingDetails()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            if (query != query(0)) return
            if (threads.isEmpty() || isFresh) phase = Phase.Failed(error.message ?: error.toString()) else app.toasts.show(error)
        }
    }

    /** The first page, or as many rows as [loaded] has, which stay even when new mail comes above them. */
    private suspend fun readPages(loaded: List<ThreadSummary>?): Pair<List<ThreadSummary>, Boolean> {
        // The mail code lists by date; what sleeps is listed by when it wakes, so all of it is needed.
        if (list.role == FolderRole.Snoozed) {
            val all = mutableListOf<ThreadSummary>()
            var next = query(200)
            while (all.size < 2000) {
                val page = app.core.threads(next)
                all += page
                if (page.size < 200) break
                next = next.after(page.last())
            }
            return all.sortedWith(compareBy({ it.snoozeUntil ?: 0 }, { it.id })) to false
        }
        val wanted = maxOf(PAGE, loaded?.size ?: 0)
        // More than is shown tells whether there are others.
        val found = app.core.threads(query(wanted + if (loaded == null) 1 else 30))
        val last = loaded?.lastOrNull()?.let { last -> found.indexOfLast { it.id == last.id } } ?: 0
        val count = minOf(found.size, maxOf(wanted, last + 1))
        return found.take(count) to (found.size > count)
    }

    private suspend fun readMore(count: Int) {
        val last = threads.lastOrNull() ?: return
        if (!hasMore) return
        val query = query(count + 1)
        try {
            val found = app.core.threads(query.after(last))
            details.read(neededFirst(found))
            if (query != query(count + 1) || last.id != threads.lastOrNull()?.id) return
            val known = threads.mapTo(HashSet()) { it.id }
            threads = threads + found.take(count).filter { it.id !in known }
            hasMore = found.size > count
            draw(glides = false)
            readRemainingDetails()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (error: Exception) {
            app.toasts.show(error)
        }
    }

    /**
     * The rows whose files are read before they are shown, so nothing on the screen shifts later: as many
     * as it holds, and every draft, which has no name to show without.
     */
    private fun neededFirst(threads: List<ThreadSummary>) = if (list.role == FolderRole.Drafts) threads else threads.take(FIRST_SCREEN)

    /** With only unread mail on show, what is read meanwhile stays until the filter changes. */
    private suspend fun keepingJustRead(found: List<ThreadSummary>): List<ThreadSummary> {
        val present = found.mapTo(HashSet()) { it.id }
        val missing = threads.map { it.id }.filter { it !in present && it !in leaving }
        if (missing.isEmpty()) return found
        val kept = app.core.threads(query(missing.size).copy(onlyUnread = false, threadIds = missing))
        return (found + kept).sortedWith(compareByDescending<ThreadSummary> { it.lastDate }.thenByDescending { it.id })
    }

    /** The files of the rows further down, while the user looks at the first ones. */
    private fun readRemainingDetails() {
        detailWork?.cancel()
        val waiting = threads.filter(details::isMissing)
        if (waiting.isEmpty()) return
        detailWork = app.scope.launch {
            for (part in waiting.chunked(20)) {
                details.read(part)
                if (!isActive) return@launch
                draw(glides = false)
            }
        }
    }

    // Drawing

    private fun draw(glides: Boolean) {
        val next = drawLines()
        if (next != lines.all) lines = Lines(next, glides)
    }

    private fun drawLines(): List<ListLine> {
        val now = System.currentTimeMillis()
        drawnAt = now
        val next = ArrayList<ListLine>()
        var heading: String? = null
        val fresh = HashMap<String, RowModel>()
        fun endGroup() {
            val last = next.lastOrNull() as? ListLine.Mail ?: return
            next[next.lastIndex] = last.copy(isLast = true)
        }
        for (thread in shown) {
            val detail = details[thread]
            val row = models[thread.id]?.takeIf { it.thread == thread && it.detail == detail } ?: RowModel.of(thread, list.role, detail, labels, list.folderId, now)
            fresh[thread.id] = row
            val day = if (list.role == FolderRole.Snoozed) null else DateText.group(thread.lastDate, now)
            if (day != null && day != heading) {
                endGroup()
                next += ListLine.Heading(day)
                heading = day
            }
            next += ListLine.Mail(row)
        }
        endGroup()
        models = fresh
        moreAt = if (hasMore) next.getOrNull(next.size - 1 - minOf(20, next.size / 2))?.id else null
        return next
    }

    // Leaving

    /** Takes rows away at once, for a change that surely moves them out of this list. */
    fun leave(ids: Collection<String>) {
        leaving += ids
        draw(glides = true)
        // If the change failed, they are still here.
        app.scope.launch {
            delay(5000)
            if (ids.none { it in leaving }) return@launch
            leaving -= ids.toSet()
            reload()
        }
    }

    private companion object {
        const val PAGE = 60

        /** More than anyone means to pick at once. */
        const val MOST = 1000
        const val FIRST_SCREEN = 14
    }
}
