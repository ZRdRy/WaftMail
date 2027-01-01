package app.waftmail.stores

import android.app.Activity
import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.AndroidUiDispatcher
import app.waftmail.core.Account
import app.waftmail.core.AppSettings
import app.waftmail.core.CoreBridge
import app.waftmail.core.CoreClient
import app.waftmail.core.CoreEvent
import app.waftmail.core.CoreText
import app.waftmail.core.Folder
import app.waftmail.core.FolderRole
import app.waftmail.core.StartupIssue
import app.waftmail.core.SyncStatusPayload
import app.waftmail.core.ThreadQuery
import app.waftmail.core.ThreadSummary
import app.waftmail.core.TriageCounts
import app.waftmail.core.arranged
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The mail code's own defaults, shown until the saved settings are read. They stand above [app], which is made with them. */
val StandardSettings = AppSettings(
    language = "", theme = "system", listDensity = "card", shortcutPreset = "modern", blockRemoteImages = false, blockTrackers = true,
    darkenMessages = true, sendDelaySeconds = 10, newMailNotifications = true, showNotificationDetails = true, signInNotch = true,
    markReadOnOpen = true, archiveAfterReply = false, confirmBeforeTrash = false, textZoom = 1.0, closeToTray = false, launchAtLogin = false,
    startMinimized = false, menuBarMode = false, autoExtractTodos = false, todoScanHours = 24, todoRules = "",
)

/** The one model of the running app. */
val app = AppModel()

/**
 * What every page shares: the mailboxes, the settings, and what the mail code is doing. Pages load their
 * own mail with [core], again whenever [mailRevision] changes.
 */
class AppModel {
    sealed interface Phase {
        data object Opening : Phase
        data class Failed(val issue: StartupIssue) : Phase
        data object Ready : Phase
    }

    /** Of the whole app, given as it starts. */
    lateinit var context: Context

    /** The window, while there is one. For what the system shows in front of it. */
    var activity: Activity? = null

    /** For what must go on when its page is left. */
    val scope: CoroutineScope = MainScope()

    /** For movements that no page owns: it knows the frames of the display. */
    val motion by lazy { CoroutineScope(SupervisorJob() + AndroidUiDispatcher.Main) }
    val core = CoreClient()
    val prefs by lazy { Prefs(Launch.prefs(context)) }
    val router = Router()
    val toasts = Toasts()
    val mail = MailActions(this)

    var phase by mutableStateOf<Phase>(Phase.Opening)
        private set
    var accounts by mutableStateOf(emptyList<Account>())
        private set

    /** Of every mailbox, hidden ones included. */
    var folders by mutableStateOf(emptyList<Folder>())
        private set
    var settings by mutableStateOf(StandardSettings)
        private set
    var triage by mutableStateOf(TriageCounts(0, emptyMap()))
        private set
    var openTodos by mutableIntStateOf(0)
        private set
    val syncStatuses = mutableStateMapOf<String, SyncStatusPayload>()
    var isOffline by mutableStateOf(false)
        private set
    var aiEnabled by mutableStateOf(false)
        private set

    private var chosen by mutableStateOf<String?>(null)

    /** The mailbox the lists show; `null` shows all of them together. */
    var scoped: String?
        get() = chosen
        set(value) {
            if (value == chosen) return
            chosen = value
            refreshCounts()
        }

    /** The page of a mail service lies over the app and will answer to it: Android must not put it to sleep. */
    var isAwaitingPage = false

    /** Goes up when the user wants the app locked at once. */
    var lockRequests by mutableIntStateOf(0)
        private set

    fun lockNow() {
        lockRequests += 1
    }

    /** Goes up when mail may have changed: load what you show again. */
    var mailRevision by mutableIntStateOf(0)
        private set
    var todosRevision by mutableIntStateOf(0)
        private set

    private var starting: Job? = null

    /** The conversations of the latest changes, the newest last; `null` when it may be any. */
    private val changes = ArrayDeque<Set<String>?>()
    private var isSavingSettings = false
    private var isSavingOrder = false

    /** Goes up when the mailboxes are put into another order here, and again when that has been saved. */
    private var orders = 0
    private var pendingChange: Job? = null
    private var pendingThreads: Set<String>? = emptySet()
    private val listeners = mutableListOf<(CoreEvent) -> Unit>()

    // Starting

    /** Opens the mailbox, once; also called by what runs without a page. The main thread has the first page to build meanwhile. */
    fun start(): Job = starting ?: scope.launch(start = CoroutineStart.UNDISPATCHED) {
        // Goes on for as long as the app runs, so it must not be a part of the start.
        scope.launch { for (event in CoreBridge.events) receive(event) }
        val issue = CoreBridge.start(context) { Launch.coreOptions(context) }
        if (issue != null) {
            phase = Phase.Failed(issue)
            return@launch
        }
        try {
            coroutineScope {
                launch { settings = core.settings() }
                launch { loadTemplates() }
                reload()
            }
            phase = Phase.Ready
            followLanguage()
        } catch (error: Exception) {
            phase = Phase.Failed(StartupIssue("", error.message ?: error.toString()))
        }
        watchNetwork()
    }.also { starting = it }

    /** The app is on the screen, or left it: only then does the mail code announce what arrives. */
    fun setInUse(isInUse: Boolean) {
        scope.launch {
            start().join()
            if (phase == Phase.Ready) runCatching { core.setInUse(isInUse) }
        }
    }

    private fun watchNetwork() {
        val manager = context.getSystemService(ConnectivityManager::class.java)
        isOffline = manager.activeNetwork == null
        manager.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = say(false)
            override fun onLost(network: Network) = say(true)
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) = say(!capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET))
            private fun say(offline: Boolean) {
                scope.launch { if (!isPretendingOffline) isOffline = offline }
            }
        })
    }

    private var isPretendingOffline = false

    /** The state without a network, for a picture of it. */
    fun goOffline() {
        isPretendingOffline = true
        isOffline = true
    }

    /** Hears every event of the mail code, for the life of the app. */
    fun onEvent(listener: (CoreEvent) -> Unit) {
        listeners += listener
    }

    // Mailboxes

    fun account(id: String?): Account? = accounts.firstOrNull { it.id == id }

    /** The name the user gave a mailbox, else the one it came with. */
    fun name(account: Account): String =
        settings.accountOrganization?.get(account.id)?.alias.orEmpty().ifEmpty { account.displayName.ifEmpty { account.email } }

    fun folder(id: String?): Folder? = folders.firstOrNull { it.id == id }

    /** The user's own folders and labels that lists show, in order. */
    fun labels(accountId: String? = null): List<Folder> =
        folders.filter { it.role == FolderRole.Label.id && !it.isHidden && (accountId == null || it.accountId == accountId) }

    /** Unread mail of a mailbox's inbox, or of all of them. */
    fun unread(accountId: String?): Int = accounts.sumOf { if (accountId == null || it.id == accountId) it.unreadCount else 0 }

    /**
     * One folder of this kind for each mailbox on show. A mailbox may have several, the server's and the app's own;
     * each of them counts all mail of the kind.
     */
    fun foldersOf(role: FolderRole): List<Folder> = folders.filter { it.role == role.id && (scoped == null || it.accountId == scoped) }.distinctBy { it.accountId }

    /** The server turned the saved password or login down: nothing comes until the user helps. */
    fun isLockedOut(account: Account): Boolean = account.needsReauth || syncStatuses[account.id]?.needsReauth == true

    /** Puts the mailboxes into another order: at once on screen, then with the mail. */
    fun arrangeAccounts(ids: List<String>) {
        val arranged = accounts.arranged(ids)
        if (arranged == accounts) return
        accounts = arranged
        orders += 1
        if (isSavingOrder) return
        isSavingOrder = true
        attempt {
            try {
                var saved = emptyList<String>()
                // Each save replaces the whole order, so an earlier one must not come last.
                while (accounts.map { it.id } != saved) {
                    saved = accounts.map { it.id }
                    core.reorderAccounts(saved)
                }
            } finally {
                isSavingOrder = false
                orders += 1
                // In the order that is kept now, also if this one could not be.
                scope.launch { loadAccounts() }
            }
        }
    }

    /** What was asked for before the mailboxes were put into another order here may still come in the old one. It doesn't bring that back. */
    private suspend fun loadAccounts() {
        val asked = orders
        val latest = runCatching { core.accounts() }.getOrNull() ?: return
        accounts = if (isSavingOrder || asked != orders) latest.arranged(accounts.map { it.id }) else latest
    }

    /** Everything the pages share, again from the mail code. */
    suspend fun reload() = coroutineScope {
        val loading = launch { loadAccounts() }
        val folders = async { runCatching { core.folders() }.getOrNull() }
        val statuses = async { runCatching { core.syncStatuses() }.getOrNull() }
        val ai = async { runCatching { core.aiConfig() }.getOrNull() }
        val saved = async { runCatching { core.settings() }.getOrNull() }
        val counts = async { reloadCounts() }
        loading.join()
        SiteIcons.load(accounts)
        folders.await()?.let { this@AppModel.folders = it }
        statuses.await()?.let { all ->
            syncStatuses.keys.retainAll(all.mapTo(HashSet()) { it.accountId })
            for (status in all) syncStatuses[status.accountId] = status
        }
        ai.await()?.let { aiEnabled = it.enabled && it.hasApiKey }
        // The names and groups of the mailboxes are kept with the settings, but change on their own.
        saved.await()?.let { settings = settings.copy(accountOrganization = it.accountOrganization) }
        counts.await()
        if (scoped != null && account(scoped) == null) scoped = null
    }

    private suspend fun reloadCounts() = coroutineScope {
        val counts = async { runCatching { core.triageCounts(scoped) }.getOrNull() }
        val todos = async { runCatching { core.todos() }.getOrNull() }
        counts.await()?.let { triage = it }
        todos.await()?.let { all -> openTodos = all.count { !it.completed } }
    }

    private fun refreshCounts() {
        scope.launch { reloadCounts() }
    }

    // Settings

    /** Changes settings: at once on screen, then with the mail. */
    fun updateSettings(change: (AppSettings) -> AppSettings) {
        val before = settings
        settings = change(before)
        if (settings == before || isSavingSettings) return
        isSavingSettings = true
        attempt {
            var kept = before
            try {
                // Each save replaces all the settings, so an earlier one must not come last.
                while (settings != kept) {
                    val wanted = settings
                    val saved = core.saveSettings(wanted)
                    if (settings == wanted) settings = saved
                    kept = saved
                }
            } catch (error: Exception) {
                settings = kept
                throw error
            } finally {
                isSavingSettings = false
            }
        }
    }

    /** The mail code writes notifications and translates on its own: it has to know the language of the app. */
    fun followLanguage() {
        if (phase == Phase.Ready) updateSettings { it.copy(language = CoreText.language(context)) }
    }

    /** Reply templates are kept with the mail, as the desktop app does. */
    private suspend fun loadTemplates() {
        val json = runCatching { core.value(Templates.KEY) }.getOrNull()
        var last: Job? = null
        prefs.keepTemplates(json?.let(Templates::read).orEmpty()) { templates ->
            val earlier = last
            last = scope.launch {
                earlier?.join()
                runCatching { core.setValue(Templates.KEY, Templates.write(templates)) }
            }
        }
    }

    // Work

    /** Runs [work] and shows what went wrong, if anything did. */
    fun attempt(work: suspend CoroutineScope.() -> Unit): Job = scope.launch {
        try {
            work()
        } catch (error: CancellationException) {
            throw error
        } catch (error: Exception) {
            toasts.show(error)
        }
    }

    /** Fetches new mail of the mailbox on screen, or of all. Returns how many messages came. */
    suspend fun refresh(): Int {
        val count = core.sync(scoped)
        reload()
        mailChanged()
        return count
    }

    /** Tells the pages to load their mail again now, after a change made here. */
    fun mailChanged(threads: Set<String>? = null) {
        changes += threads
        if (changes.size > 32) changes.removeFirst()
        mailRevision += 1
        scope.launch {
            val counts = launch { reloadCounts() }
            loadAccounts()
            runCatching { core.folders() }.onSuccess { folders = it }
            counts.join()
        }
    }

    /**
     * The conversations that changed after [revision], or `null` when it may be any. A page is told once
     * when several changes come close together.
     */
    fun changedThreads(revision: Int): Set<String>? {
        val missed = mailRevision - revision
        if (missed > changes.size) return null
        val all = HashSet<String>()
        for (threads in changes.takeLast(missed)) all += threads ?: return null
        return all
    }

    // Events

    private fun receive(event: CoreEvent) {
        when (event) {
            is CoreEvent.SyncStatus -> syncStatuses[event.status.accountId] = event.status
            is CoreEvent.DataChanged -> {
                val threads = event.change?.threadIds
                pendingThreads = if (threads == null) null else pendingThreads?.plus(threads)
                // A sync writes many small changes: gather them, so a list is drawn once.
                if (pendingChange == null) {
                    pendingChange = scope.launch {
                        delay(120)
                        val changed = pendingThreads
                        pendingChange = null
                        pendingThreads = emptySet()
                        mailChanged(changed)
                    }
                }
            }
            CoreEvent.TodosChanged -> {
                todosRevision += 1
                refreshCounts()
            }
            CoreEvent.AiConfigChanged -> scope.launch { runCatching { core.aiConfig() }.onSuccess { aiEnabled = it.enabled && it.hasApiKey } }
            CoreEvent.AccountSyncChanged -> scope.launch { reload() }
            else -> {}
        }
        for (listener in listeners) listener(event)
    }

    /** The conversation of the fictional mailbox whose subject contains [words], wherever it is. */
    suspend fun sample(words: String): ThreadSummary? {
        for (role in listOf(FolderRole.Inbox, FolderRole.Snoozed, FolderRole.Drafts, FolderRole.Sent, FolderRole.Archive, FolderRole.Spam, FolderRole.Trash)) {
            runCatching { core.threads(ThreadQuery(folderRole = role)) }.getOrNull()?.firstOrNull { words in it.subject }?.let { return it }
        }
        return null
    }
}
