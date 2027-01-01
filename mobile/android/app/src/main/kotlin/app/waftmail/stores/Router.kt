package app.waftmail.stores

import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.core.AiReplyPreset
import app.waftmail.core.ComposeRequest
import app.waftmail.core.CoreJson
import app.waftmail.core.Folder
import app.waftmail.core.FolderRole
import app.waftmail.core.MessageDetail
import app.waftmail.core.ProviderKind
import app.waftmail.core.ThreadSummary
import java.util.UUID
import kotlinx.serialization.Serializable

/**
 * What a list of conversations shows. Which mailbox it covers is [AppModel.scope], except for a label,
 * which belongs to one mailbox. [folderId]: of a label or a folder of the user's own.
 */
@Serializable
data class MailList(val role: FolderRole, val folderId: String? = null) {
    companion object {
        val Inbox = MailList(FolderRole.Inbox)
    }
}

/** A conversation to read. */
@Serializable
data class ThreadRef(
    val id: String,
    /** The part of the conversation that is in the spam folder. */
    val spam: Boolean = false,
    /** The message to open at, from a search result or a notification. */
    val messageId: String? = null,
    /** The conversations of the list it was opened from, for "previous" and "next". */
    val order: List<String> = emptyList(),
) {
    /** With only so many of its neighbours on either side, where there is little room to keep it. */
    fun lean(most: Int): ThreadRef = order.indexOf(id).let { at -> copy(order = order.subList(maxOf(0, at - most), minOf(order.size, at + most))) }
}

enum class SettingsPage {
    Root, General, Notifications, Swipes, Lock, Reading, ImageSenders, Writing, Translation, Ai, AiReply, Todos, Contacts, Backup, Shortcuts, About, AccountOrder,
}

/** A page on top of the mailboxes page. */
@Serializable
sealed interface Route {
    @Serializable data class Mails(val list: MailList) : Route
    @Serializable data class Letter(val ref: ThreadRef) : Route
    @Serializable data class Search(val query: String = "") : Route
    @Serializable data object Todos : Route
    @Serializable data class Settings(val page: SettingsPage) : Route
    @Serializable data class Account(val id: String) : Route

    /** Other pages are opened from it. With room for two, it stands on the left and they on the right. */
    val isList: Boolean
        get() = when (this) {
            is Mails, is Search, Todos -> true
            is Settings -> page == SettingsPage.Root
            is Letter, is Account -> false
        }
}

/** What to write. */
@Serializable
sealed interface Composition {
    /** A new message, filled in as far as it is known. */
    @Serializable
    data class New(
        val to: List<String> = emptyList(), val subject: String = "", val text: String = "", val from: String? = null,
        /** Files another app shares, as addresses to read them at. */
        val files: List<String> = emptyList(),
    ) : Composition

    /** Without the message, the answer goes to the latest one of the conversation. */
    @Serializable
    data class Reply(
        val threadId: String, val messageId: String? = null, val all: Boolean = false, val spam: Boolean = false,
        /** What was written already. It is put above the quote. */
        val text: String = "",
        /** The address [text] was written to. It goes to nobody else, whatever became of the message. */
        val to: String? = null,
    ) : Composition

    @Serializable
    data class Forward(val threadId: String, val messageId: String? = null, val spam: Boolean = false) : Composition

    /** A reply the AI drafts first, with the wording chosen in the AI reply sheet. */
    @Serializable
    data class AiReply(
        val threadId: String, val messageId: String? = null, val all: Boolean = false, val intent: AiReplyPreset, val tone: AiReplyPreset?,
        val instruction: String = "",
    ) : Composition

    /** A saved draft. [confirmUncertain]: the reader knows an earlier attempt to send it may have gone through. */
    @Serializable
    data class Draft(val messageId: String, val confirmUncertain: Boolean = false) : Composition

    /** A message taken back before it went out. */
    @Serializable
    data class Restored(val request: ComposeRequest) : Composition

    /** It belongs to a conversation, which is good to have in view meanwhile. */
    val isAnswer get() = this is Reply || this is Forward || this is AiReply
}

/** Where adding a mailbox starts. */
sealed interface AddMailboxStart {
    data object Providers : AddMailboxStart
    data class Provider(val kind: ProviderKind) : AddMailboxStart

    /** Restoring the mailboxes of another device from its backup. */
    data object Backup : AddMailboxStart
}

/** What stands in front of the pages. */
sealed interface SheetRoute {
    /** It covers the whole window, as a page does. */
    val isWhole get() = this == Flow || this is Bilingual

    /** Few words say what it shows, so it can be opened again once Android has ended the app. */
    @Serializable
    sealed interface Lasting : SheetRoute

    data class Snooze(val threads: List<ThreadSummary>) : SheetRoute
    data class Move(val threads: List<ThreadSummary>) : SheetRoute

    /** The name and the colour of a folder. */
    data class EditFolder(val folder: Folder) : SheetRoute

    /**
     * A new folder in a mailbox. [threads]: what the sheet for moving, below this one, wants to move; it
     * goes into the folder as soon as that is there.
     */
    data class NewFolder(val accountId: String, val name: String = "", val threads: List<ThreadSummary> = emptyList()) : SheetRoute
    data class Security(val message: MessageDetail) : SheetRoute

    /** Asking the AI about a passage of a letter. Beside the letter it is a page. */
    @Serializable data class Ask(val threadId: String, val messageId: String?, val quote: String) : Lasting
    @Serializable data class AiReply(val threadId: String, val messageId: String?) : Lasting
    @Serializable data class Compose(val composition: Composition) : Lasting
    data class AddMailbox(val start: AddMailboxStart) : SheetRoute
    data class FixAccount(val id: String) : SheetRoute
    data object ReleaseNotes : SheetRoute

    /** Going through the inbox one conversation at a time. */
    @Serializable data object Flow : Lasting

    /** A message beside its translation. The conversation is one that is open. */
    @Serializable data class Bilingual(val ref: ThreadRef, val messageId: String) : Lasting

    /** Something of a page that has a sheet of its own: it is drawn by [content], and knows its name by [key]. */
    data class Own(val key: String, val size: SheetSize = SheetSize.Fitted, val content: @Composable () -> Unit) : SheetRoute {
        override fun equals(other: Any?) = other is Own && other.key == key
        override fun hashCode() = key.hashCode()
    }
}

/** How much room a sheet takes: as much as its content needs, two thirds with more to pull up, nearly all, or all of it. */
enum class SheetSize { Fitted, Medium, Large, Full }

/**
 * Where the user is, and the way anywhere else. Pages and sheets lie on one stack in the order they were opened, however
 * they stand in the window: going back closes the last one, so it always leads to where the user just was.
 */
class Router {
    /** A page or a sheet that is open. It keeps its [key] for as long as it is, wherever it stands. */
    sealed interface Entry {
        val key: Any
    }

    /** How a page came to be open. */
    enum class Way {
        /** From another page, or from a sheet. */
        Page,

        /** Chosen from the mailboxes, or with a key. Nothing that was open before stands beside it. */
        Place,

        /** From outside the app, such as from a notification. The next one takes its place. */
        Visit,
    }

    @Serializable
    data class Step(val id: Int, val route: Route, val way: Way = Way.Page) : Entry {
        override val key: Any get() = id
        val isList get() = route.isList
    }

    data class Presented(
        val sheet: SheetRoute, val id: String = UUID.randomUUID().toString(),
        /** Of a message: the mail that was open is good to have in view meanwhile, and moves to the left page. */
        val isBeside: Boolean = sheet is SheetRoute.Compose && sheet.composition.isAnswer,
        /** Another app asked for it. Going back leads there. */
        val isGuest: Boolean = false,
    ) : Entry {
        override val key: Any get() = id
    }

    /** A message put aside at the bottom of the lists while its writer looks something up. */
    class Docked(val id: String, val title: String, val detail: String, val resume: () -> Unit, val close: () -> Unit)

    /** Everything that is open. The app opens in the inbox, one step in from the mailboxes page. */
    var stack by mutableStateOf(listOf<Entry>(Step(1, Home.route)))
        private set
    private var lastId = 1

    /** The pages of it. */
    val steps: List<Step> by derivedStateOf { stack.filterIsInstance<Step>() }
    val path: List<Route> get() = steps.map { it.route }

    /** The pages that others are opened from. */
    val lists: List<Route> get() = path.filter { it.isList }

    /** The sheets of it. */
    val presented: List<Presented> by derivedStateOf { stack.filterIsInstance<Presented>() }
    var docked by mutableStateOf(emptyList<Docked>())

    /** The conversation on the screen. The reader may have gone on from the one it was opened with. */
    var reading by mutableStateOf<String?>(null)

    // The window

    /** There are two pages, as on a tablet or an open foldable: the lists on the left, what was opened from them on the right. */
    var isSideBySide by mutableStateOf(false)
        private set

    /** The mailboxes have a column of their own beside the lists. */
    var hasSidebar by mutableStateOf(false)
        private set

    /** A message is written on the right page, with the mail in view on the left one. Else on a sheet. */
    var writesOnPage by mutableStateOf(false)
        private set

    /** The AI is asked on the left page, beside the letter. Else on a sheet. */
    var asksOnPage by mutableStateOf(false)
        private set

    /** The window has another shape now. */
    fun reshape(isSideBySide: Boolean, hasSidebar: Boolean = false, writesOnPage: Boolean = false, asksOnPage: Boolean = false) {
        val message = writing.takeIf { !writesOnPage }
        this.isSideBySide = isSideBySide
        this.hasSidebar = hasSidebar
        this.writesOnPage = writesOnPage
        this.asksOnPage = asksOnPage
        val at = stack.indexOf(message ?: return)
        val last = stack.indexOfLast { it is Step }
        if (last < at) return
        // There is no page for it any more. What is being written comes before what was opened beside it, with its own sheets.
        val own = stack.drop(at + 1).takeWhile { it is Presented }
        change(stack.take(at) + stack.subList(at + 1 + own.size, last + 1) + message.copy(isBeside = true) + own + stack.drop(last + 1))
    }

    /** Where in the window everything stands, each from the lowest to the topmost. */
    private inner class Places(stack: List<Entry>) {
        /** The lists, or the only page there is. */
        val left = ArrayList<Entry>()

        /** What was opened from them, and the messages that are written there. */
        val right = ArrayList<Entry>()

        /** What covers the pages: the sheets. Where there is only one page, what was opened from a sheet covers that too. */
        val front = ArrayList<Entry>()

        /** What was on the right page is on the left one, beside the answer. */
        var isReadingOnLeft = false

        init {
            for (entry in stack) when {
                !isSideBySide -> if (front.isEmpty() && entry is Step) left += entry else front += entry
                entry is Step -> open(entry)
                entry is Presented -> present(entry)
            }
            // Beside the mailboxes there is always a list.
            if (hasSidebar && left.none { it is Step && it.isList }) left.add(0, Home)
        }

        private fun open(step: Step) {
            // The sheets it was opened from wait until it is closed.
            front.clear()
            if (step.isList) {
                left += step
                if (step.way != Way.Page || step.route is Route.Settings) right.removeAll { it is Step }
            } else if (right.any { it is Presented }) {
                // Beside the message that is being written.
                left += step
            } else {
                right += step
                // Another letter is not what is asked about.
                if (step.route is Route.Letter) left.removeAll { it is Presented }
            }
        }

        private fun present(sheet: Presented) {
            if (sheet.sheet is SheetRoute.Compose && writesOnPage && front.none { (it as Presented).sheet.isWhole }) {
                front.clear()
                val read = if (sheet.isBeside) right.takeLastWhile { it is Step } else emptyList()
                right.removeAll(read)
                left += read
                if (read.isNotEmpty()) isReadingOnLeft = true
                right += sheet
            } else if (sheet.sheet is SheetRoute.Ask && asksOnPage && front.isEmpty()) {
                left += sheet
            } else {
                front += sheet
            }
        }
    }

    private val places by derivedStateOf { Places(stack) }
    val left: List<Entry> get() = places.left
    val right: List<Entry> get() = places.right
    val front: List<Entry> get() = places.front
    val isReadingOnLeft: Boolean get() = places.isReadingOnLeft

    /** The sheets that are back in front once what was opened from them is closed. Until then they are out of sight. */
    val waiting: List<Entry> get() = if (isSideBySide && front.isEmpty()) Places(stack.dropLast(1)).front else emptyList()

    /** The message on the right page. */
    val writing: Presented? by derivedStateOf { places.right.lastOrNull() as? Presented }

    /** The pages on the right page. */
    val opened: List<Step> by derivedStateOf { places.right.filterIsInstance<Step>() }

    /** What was chosen from the mailboxes. */
    val place: Route get() = (steps.lastOrNull { it.isList && it.way != Way.Page } ?: steps.firstOrNull { it.isList } ?: Home).route

    /** Whether no other page covers this one. A sheet may. */
    fun isInView(page: Route): Boolean = page in inView

    /** The pages that no other one covers. */
    val inView: List<Route>
        get() = (if (isSideBySide) listOf(left.lastOrNull(), right.lastOrNull()) else listOf(steps.lastOrNull())).mapNotNull { (it as? Step)?.route }

    /** Whether nothing at all covers this page. */
    fun isInFront(page: Route): Boolean = front.lastOrNull().let { if (it == null) isInView(page) else (it as? Step)?.route == page }

    /** Whether nothing covers this sheet, or the page it became. */
    fun isInFront(sheet: String): Boolean = front.lastOrNull().let { if (it == null) left.lastOrNull()?.key == sheet || right.lastOrNull()?.key == sheet else it.key == sheet }

    /** Whether nothing was opened after this sheet, wherever in the window. */
    fun isLast(sheet: String): Boolean = stack.lastOrNull()?.key == sheet

    // Opening

    /**
     * Opens a page. [from]: the one it was chosen on, which may still be in view beside what was opened from it before.
     * There a letter takes the place of another one, and a page of the settings that of another.
     */
    fun push(route: Route, from: Route? = null) {
        if (isInFront(route)) return
        val at = stack.indexOfLast { from != null && (it as? Step)?.route == from }
        val above = if (at < 0) emptyList() else stack.drop(at + 1)
        val kept = above.dropLastWhile { entry ->
            if (entry is Step) !entry.isList && !route.isList && (entry.route is Route.Letter) == (route is Route.Letter) else (entry as Presented).sheet is SheetRoute.Ask
        }
        // It may be open already, below a message. Otherwise a letter goes on in the page of the one before.
        val same = kept.firstOrNull { (it as? Step)?.route == route }
        val page = same ?: above.drop(kept.size).firstOrNull { (it as? Step)?.route is Route.Letter }
        change(stack.dropLast(above.size) + (kept - setOfNotNull(same)) + Step((page as? Step)?.id ?: ++lastId, route))
    }

    /** Goes to a place chosen from the mailboxes, or with a key. */
    fun go(route: Route) {
        if (isInFront(route)) return
        // Going to and fro between lists leaves no trail: from the last time nothing was opened.
        val passed = stack.filterIndexed { at, entry -> (entry as? Step)?.route == route && (stack.getOrNull(at + 1) as? Step)?.let { it.way != Way.Page } == true }
        change(stack - passed.toSet() + Step(++lastId, route, Way.Place))
    }

    /** Goes to a page from outside the app. Those that were opened this way before do not pile up. */
    fun visit(route: Route) {
        if (isInFront(route)) return
        val shown = steps.lastOrNull { it.route is Route.Letter && isInFront(it.route) }
        if (shown != null && route is Route.Letter && route.ref.id == reading) {
            // The conversation is on the screen, but maybe not the message.
            if (route.ref.messageId == null) return
            val there = Route.Letter(route.ref.copy(order = (shown.route as Route.Letter).ref.order))
            return change(stack.map { if (it == shown) shown.copy(route = there) else it })
        }
        change(stack.dropLastWhile { it is Step && it.way == Way.Visit } + Step(++lastId, route, Way.Visit))
    }

    /** Begins anew with these pages: nothing that was open makes sense any more. */
    fun show(path: List<Route>) = change(path.map { Step(++lastId, it) })

    fun present(sheet: SheetRoute) {
        // Another passage of the letter takes the place of the one before.
        if (sheet is SheetRoute.Ask) stopAsking(sheet.threadId)
        change(stack + Presented(sheet))
    }

    /** [isGuest]: another app asked for it. */
    fun compose(composition: Composition, isGuest: Boolean = false) = change(stack + Presented(SheetRoute.Compose(composition), isGuest = isGuest))

    fun isPresented(sheet: SheetRoute) = presented.any { it.sheet == sheet }

    // Closing

    /** There is something that going back would close. */
    val canGoBack: Boolean get() = stack.isNotEmpty() && !(hasSidebar && (stack.singleOrNull() as? Step)?.isList == true)

    /** Closes what was opened last, and returns it. */
    fun back(): Entry? {
        if (!canGoBack) return null
        return stack.last().also { change(stack.dropLast(1)) }
    }

    /** Closes a page, wherever it stands. What was opened from a list goes with it, except that a letter stays beside the list below. */
    fun close(page: Route) = take(stack.indexOfLast { (it as? Step)?.route == page }) { entry ->
        if (entry is Step) page.isList && !entry.isList && entry.route !is Route.Letter else page is Route.Letter && (entry as Presented).sheet is SheetRoute.Ask
    }

    /** Closes a sheet together with everything on it. */
    fun dismiss(id: String) = take(stack.indexOfFirst { it.key == id }) { it is Presented && it.sheet !is SheetRoute.Compose }
    fun dismiss(sheet: SheetRoute) = presented.firstOrNull { it.sheet == sheet }?.let { dismiss(it.id) } ?: Unit

    /** What the AI was asked about a conversation, or for: that is over once another one is on show, or an answer has gone out. */
    fun stopAsking(conversation: String) = change(
        stack.filterNot { entry ->
            when (val sheet = (entry as? Presented)?.sheet) {
                is SheetRoute.Ask -> sheet.threadId == conversation
                is SheetRoute.AiReply -> sheet.threadId == conversation
                else -> false
            }
        },
    )

    /** Takes an entry out, and what directly follows it as far as it [belongs] to it. */
    private fun take(at: Int, belongs: (Entry) -> Boolean) {
        if (at >= 0) change(stack.take(at) + stack.drop(at + 1).dropWhile(belongs))
    }

    private fun change(new: List<Entry>) {
        // Nobody goes back further than this. The messages among them stay.
        val old = new.filterIsInstance<Step>().dropLast(MOST_PAGES).toSet()
        // With what was between them gone, a page may lie on itself. Going back would seem to do nothing.
        stack = new.filterIndexed { at, entry -> entry !in old && (entry !is Step || (new.getOrNull(at + 1) as? Step)?.route != entry.route) }
        forget()
    }

    private val memory = HashMap<Any, Any>()

    /** What a page or a sheet knows, for as long as it is open. */
    @Suppress("UNCHECKED_CAST")
    fun <T : Any> memory(of: Any, make: () -> T): T = memory.getOrPut(of, make) as T

    private fun forget() {
        memory.keys.retainAll(path.toSet() + presented.map { it.sheet } + listOfNotNull(Home.route.takeIf { hasSidebar }))
    }

    // When the app comes back after Android has ended it

    @Serializable
    private class Saved(val stack: List<Kept>, val lastId: Int)

    /** One of the stack: a page, or a sheet. That keeps its id, by which Android brings what another app was asked for, such as a photo. */
    @Serializable
    private class Kept(val page: Step? = null, val sheet: SheetRoute.Lasting? = null, val id: String = "", val isBeside: Boolean = false)

    /** [written] says how a message is opened again, by its page and by how it was opened. */
    fun save(written: (String, Composition) -> Composition?): String {
        val last = (steps.lastOrNull { it.route is Route.Letter }?.route as? Route.Letter)?.ref
        fun ThreadRef.kept() = lean(if (this == last) 100 else 10)
        fun kept(entry: Entry): Kept? = when (entry) {
            is Step -> Kept(if (entry.route is Route.Letter) entry.copy(route = Route.Letter(entry.route.ref.kept())) else entry)
            is Presented -> when (val sheet = entry.sheet) {
                is SheetRoute.Compose -> written(entry.id, sheet.composition)?.let { SheetRoute.Compose(it) }
                is SheetRoute.Bilingual -> sheet.copy(ref = sheet.ref.kept())
                else -> sheet as? SheetRoute.Lasting
            }?.let { Kept(sheet = it, id = entry.id, isBeside = entry.isBeside) }
        }

        fun saved(stack: List<Kept>) = CoreJson.encodeToString(Saved(stack, lastId))
        val all = stack.mapNotNull(::kept)
        // Android does not take much, and would end the app over it.
        return saved(all).takeIf { it.length < 100_000 } ?: saved(all.filter { it.page != null })
    }

    fun restore(saved: String) {
        val all = runCatching { CoreJson.decodeFromString<Saved>(saved) }.getOrNull() ?: return
        lastId = all.lastId
        stack = all.stack.mapNotNull { one -> one.page ?: one.sheet?.let { Presented(it, one.id, one.isBeside) } }
    }

    companion object {
        /** What stands beside the mailboxes when nothing was opened from them. */
        val Home = Step(0, Route.Mails(MailList.Inbox))
        private const val MOST_PAGES = 24
    }
}
