package app.waftmail.features.accounts

import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import app.waftmail.R
import app.waftmail.core.Account
import app.waftmail.core.AddPasswordAccountRequest
import app.waftmail.core.AuthMethod
import app.waftmail.core.CoreError
import app.waftmail.core.ProviderKind
import app.waftmail.core.ProviderPreset
import app.waftmail.core.SyncProgress
import app.waftmail.features.accounts.ConnectionIssue.Remedy
import app.waftmail.stores.AddMailboxStart
import app.waftmail.stores.MailList
import app.waftmail.stores.Route
import app.waftmail.stores.SheetRoute
import app.waftmail.stores.app
import app.waftmail.ui.Haptic
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Adding a mailbox: what was filled in, what is known about its servers, and how far the connection has
 * come. What was typed stays until the mailbox is connected.
 */
@Stable
class AddMailboxModel(start: AddMailboxStart) {
    enum class Page { Services, Form, Connecting, Connected, Backup }

    /** The steps of connecting, in the order they happen. */
    enum class Step { Servers, Login, Folders, Receiving, Done }

    /** The other way in: the mailboxes of another device, from its backup. */
    val backup = BackupModel()

    var page by mutableStateOf(if (start == AddMailboxStart.Backup) Page.Backup else Page.Services)
        private set

    /**
     * What the form asks for. It may be another service than the one that was picked: many companies have
     * their mail at one of the services on the list.
     */
    var service by mutableStateOf(MailService.Other)
        private set

    /** Signing in happens on the service's web page. */
    var signsInOnWeb by mutableStateOf(false)
        private set
    val address = AddressEntry()
    val secret = TextFieldState()
    val servers = ServerEntry()
    var showsServers by mutableStateOf(false)

    var search by mutableStateOf<ServerSearch>(ServerSearch.Idle)
        private set
    private var issue by mutableStateOf<ConnectionIssue?>(null)
    var step by mutableStateOf(Step.Servers)
        private set

    /** The mailbox that was just added. */
    var added by mutableStateOf<Account?>(null)
        private set

    private var presets by mutableStateOf(emptyList<ProviderPreset>())
    private var picked by mutableStateOf<MailService?>(null)

    private var seenAddress = ""

    /** The servers as they were found or came with the service, to tell them from what the user wrote. */
    private var knownServers = ServerDraft()
    private var searching: Job? = null
    private var attempt: Attempt? = null

    /** Mailboxes on their way out again, which takes until their first sync has ended. */
    private val unwanted = HashSet<String>()

    /**
     * One go at connecting, which the user can turn away from. The mail code finishes it all the same, so
     * what comes of it has to be looked at.
     */
    private class Attempt {
        var isStopped = false
            private set
        private var isOver = false

        fun stop() {
            if (isOver || isStopped) return
            isStopped = true
            WebSignIn.close()
        }

        fun end() {
            isOver = true
        }
    }

    init {
        if (start is AddMailboxStart.Provider) pick(MailService.of(start.kind))
    }

    /** Where going back leads. Once the mailbox is in, there is nothing left to turn away from. */
    val back: Page?
        get() = when (page) {
            Page.Form, Page.Backup -> Page.Services
            Page.Connecting -> Page.Form.takeIf { step <= Step.Login }
            Page.Services, Page.Connected -> null
        }

    fun goBack() {
        val to = back ?: return
        attempt?.stop()
        page = to
    }

    /** A careless swipe would throw away what was typed, or what is on its way. */
    val holdsSheet: Boolean
        get() = when (page) {
            Page.Connecting -> true
            Page.Form -> address.input.text.isNotBlank() || secret.text.isNotEmpty()
            Page.Backup -> backup.work != null || backup.entry.form.hasInput
            Page.Services, Page.Connected -> false
        }

    /** No service was picked: the address tells where the mailbox is. */
    val isOther: Boolean get() = picked?.kind == ProviderKind.CustomImap

    /** Zoho keeps its mailboxes in several places, and only their owner knows in which. */
    val offersZohoPlans: Boolean get() = service.kind == ProviderKind.Zoho && (search as? ServerSearch.Finished) == null

    /** The services this build of the mail code knows, in the order they are offered. */
    val services: List<MailService> get() = if (presets.isEmpty()) MailService.all else MailService.all.filter { preset(it.kind) != null }

    private fun preset(kind: ProviderKind) = presets.firstOrNull { it.id == kind }

    /** Whether this build may sign in on the web page of a service. */
    fun canSignInOnWeb(kind: ProviderKind): Boolean = preset(kind)?.oauthConfigured != false

    suspend fun load() {
        if (presets.isNotEmpty()) return
        presets = runCatching { app.core.providerPresets() }.getOrDefault(emptyList())
        if (service.kind != ProviderKind.CustomImap) use(service)
    }

    // Filling in

    /** Opens the form of a service. What was typed there before is still there. */
    fun pick(service: MailService) {
        if (picked?.kind != service.kind || isOther && signsInOnWeb) {
            picked = service
            address.draft = AddressDraft(domains = service.domains)
            secret.words = ""
            issue = null
            startOver()
        }
        page = Page.Form
    }

    fun openBackup() {
        page = Page.Backup
    }

    /** The address has been typed. It says where the mailbox is, whatever service was picked. */
    fun addressEntered() {
        addressChanged()
        address.draft = address.draft.settled()
        val owner = if (isOther) null else address.draft.mailDomain?.let(service::betterMatch)
        if (owner != null) {
            picked = owner
            address.draft = AddressDraft(address.draft.address, owner.domains).settled()
            use(owner)
        }
        searchServers()
    }

    /** What was found out about another domain does not count for this one. */
    fun addressChanged() {
        if (address.draft.address == seenAddress) return
        seenAddress = address.draft.address
        issue = null
        if (search.domain != null && search.domain != address.draft.mailDomain) startOver()
    }

    /** Google also takes a password made for this app. */
    fun signInWithPassword() {
        signsInOnWeb = false
    }

    private fun startOver() {
        searching?.cancel()
        search = ServerSearch.Idle
        if (isOther && servers.draft != knownServers) service = MailService.Other else use(picked ?: MailService.Other)
    }

    private fun use(service: MailService) {
        val preset = preset(service.kind)
        this.service = service
        signsInOnWeb = service.kind == ProviderKind.Outlook || preset?.signsInOnWeb == true
        know(preset?.let { ServerDraft.of(it.servers) } ?: ServerDraft())
        showsServers = false
    }

    private fun know(draft: ServerDraft) {
        knownServers = draft
        servers.draft = draft
    }

    /** The servers of another data centre of Zoho; the last one of the plans leaves them to be filled in. */
    fun useZoho(plan: ZohoPlan) {
        know(servers.draft.run { copy(imap = imap.copy(host = plan.incoming), smtp = smtp.copy(host = plan.outgoing)) })
        showsServers = plan == ZohoPlan.Other
    }

    // Looking for the servers

    /** Starts looking as soon as there is an address, while the password is still being typed. */
    fun searchServers(again: Boolean = false) {
        val domain = address.draft.mailDomain ?: return
        if (!isOther || servers.draft != knownServers || !again && search.domain == domain) return
        issue = null
        searching?.cancel()
        val owner = MailService.owning(domain)
        if (owner != null) {
            use(owner)
            search = ServerSearch.Known(domain, owner.kind)
            return
        }
        search = ServerSearch.Running(domain)
        searching = app.scope.launch {
            val outcome = try {
                ServerSearch.Finished(domain, app.core.discoverServers(address.draft.address))
            } catch (error: CancellationException) {
                throw error
            } catch (error: Exception) {
                ServerSearch.Failed(domain, (error as? CoreError)?.words ?: error.toString())
            }
            take(outcome)
        }
    }

    private fun take(outcome: ServerSearch) {
        // Whoever has filled in the servers meanwhile knows better.
        if (servers.draft != knownServers) {
            search = ServerSearch.Idle
            return
        }
        search = outcome
        if (outcome is ServerSearch.Finished) {
            val host = outcome.result.provider
            if (host != null && host != ProviderKind.Outlook) service = MailService.of(host)
            know(servers.draft.filled(outcome.result))
        }
        if (shownIssue?.concernsServers == true) showsServers = true
    }

    /** What connecting ran into, else what the search has to say. */
    val shownIssue: ConnectionIssue?
        get() {
            val found = issue ?: search.issue(servers.draft.isReceiveOnly) ?: return null
            if (found.remedy == Remedy.SignInWithMicrosoft && !canSignInOnWeb(ProviderKind.Outlook)) return NoMicrosoft
            return if (found.remedy == Remedy.EditServers && showsServers) found.copy(remedy = null) else found
        }

    /**
     * The search found nothing a password should be sent to, and the user has not looked at the servers:
     * connecting would lead nowhere.
     */
    val isBlocked: Boolean get() = isOther && !showsServers && (search as? ServerSearch.Finished)?.result?.isWorthTrying == false

    // Connecting

    /** Goes ahead with what was filled in, or returns the field that still needs something. */
    fun connect(): EntryField? {
        addressEntered()
        issue = null
        val draft = address.draft
        when {
            signsInOnWeb -> return null
            draft.address.isEmpty() -> return EntryField.Address
            !draft.isComplete -> {
                issue = ConnectionIssue(Phrase(R.string.incomplete_email_address), Phrase(R.string.include_the_part_after_the_as))
                return EntryField.Address
            }
            isBlocked -> return null
            service.secret.cleaned(secret.words).isEmpty() -> return EntryField.Secret
        }
        if (showsServers) servers.draft.missingField?.let { return it }
        mailbox(draft.address)?.let {
            issue = alreadyAdded(it)
            return null
        }
        val hasSeenServers = showsServers
        start({ ConnectionIssue.read(it, service.secret, app.isOffline, HomeNetwork.hasHost(servers.draft.incoming.host)) }) { addWithPassword(it, hasSeenServers) }
        return null
    }

    /** Signs in on the web page of the service. */
    fun signInOnWeb(kind: ProviderKind = service.kind) {
        issue = null
        start({ ConnectionIssue.readWebSignIn(it, app.isOffline) }) { addOnWeb(kind) }
    }

    /** What the button on the issue does. */
    fun resolve(remedy: Remedy) {
        when (remedy) {
            Remedy.ReceiveOnly -> {
                servers.draft = servers.draft.copy(isReceiveOnly = true)
                issue = null
                if (secret.text.isNotEmpty()) connect()
            }
            Remedy.SignInWithMicrosoft -> signInOnWeb(ProviderKind.Outlook)
            Remedy.SearchAgain -> searchServers(again = true)
            Remedy.EditServers -> showsServers = true
            Remedy.ChooseAnother -> page = Page.Services
            is Remedy.RenewLogin -> app.router.present(SheetRoute.FixAccount(remedy.accountId))
            is Remedy.ShowMailbox -> {
                app.scoped = remedy.accountId
                app.router.go(Route.Mails(MailList.Inbox))
            }
            Remedy.OpenSettings -> {}
        }
    }

    /** Starts over with another mailbox. */
    fun addAnother() {
        picked = null
        page = Page.Services
    }

    private fun start(explain: (Throwable) -> ConnectionIssue, add: suspend (Attempt) -> Account?) {
        val attempt = Attempt()
        this.attempt = attempt
        step = Step.Servers
        page = Page.Connecting
        app.scope.launch {
            try {
                val account = add(attempt)
                when {
                    account == null -> returnFrom(attempt, null)
                    attempt.isStopped -> discard(account)
                    else -> {
                        attempt.end()
                        finish(account)
                    }
                }
            } catch (error: CancellationException) {
                throw error
            } catch (obstacle: Obstacle) {
                returnFrom(attempt, obstacle.issue)
            } catch (error: Exception) {
                returnFrom(attempt, explain(error))
            }
        }
    }

    private suspend fun addWithPassword(attempt: Attempt, hasSeenServers: Boolean): Account? {
        load()
        if (isOther) {
            searchServers(again = search is ServerSearch.Failed)
            searching?.join()
            if ((search as? ServerSearch.Finished)?.result?.isWorthTrying == false && !hasSeenServers) throw Obstacle(null)
        }
        val draft = servers.draft
        if (draft.missingField != null) {
            showsServers = isOther
            throw Obstacle(if (isOther) null else ConnectionIssue(Phrase(R.string.couldnt_connect), Phrase(R.string.please_try_again)))
        }
        if (!HomeNetwork.mayReach(draft.incoming.host) || !draft.isReceiveOnly && !HomeNetwork.mayReach(draft.smtp.host)) throw Obstacle(ConnectionIssue.NotAllowed)
        pause()
        if (attempt.isStopped) return null
        advance(Step.Login)
        keepRecentMailOnly()
        val email = address.draft.address
        return app.core.addAccount(
            AddPasswordAccountRequest(
                provider = service.kind, email = email, password = service.secret.cleaned(secret.words), color = color(service.kind), serverConfig = draft.config(email),
            ),
        )
    }

    private suspend fun addOnWeb(kind: ProviderKind): Account? {
        advance(Step.Login)
        keepRecentMailOnly()
        val account = WebSignIn.run(kind, color(kind)) ?: return null
        // The web page decides which account it is, so only now can it turn out to be here already.
        val known = mailbox(account.email, besides = account.id) ?: return account
        discard(account)
        throw Obstacle(alreadyAdded(known))
    }

    private suspend fun finish(account: Account) {
        secret.words = ""
        advance(Step.Folders)
        app.reload()
        // The first sync has begun by itself. Its first signs are worth waiting for, but not for long.
        wait(6_000) { app.folders.any { it.accountId == account.id } || progress(account.id) != null || hasSynced(account.id) }
        advance(Step.Receiving)
        wait(3_000) { (progress(account.id)?.completed ?: 0) > 0 || hasSynced(account.id) }
        advance(Step.Done)
        pause()
        added = app.account(account.id) ?: account
        Haptic.success()
        page = Page.Connected
    }

    private fun returnFrom(attempt: Attempt, issue: ConnectionIssue?) {
        if (attempt.isStopped) return
        attempt.end()
        this.issue = issue
        shownIssue?.let {
            if (it.concernsServers && isOther) showsServers = true
            Haptic.warning()
        }
        page = Page.Form
    }

    /** The mailbox with this address that is here to stay. */
    private fun mailbox(address: String, besides: String? = null): Account? =
        app.accounts.firstOrNull { it.email.equals(address, ignoreCase = true) && it.id != besides && it.id !in unwanted }

    /** Takes back a mailbox nobody wants: the user turned away, or has it already. */
    private suspend fun discard(account: Account) {
        unwanted += account.id
        runCatching { app.core.removeAccount(account.id) }
        app.reload()
    }

    private fun advance(to: Step) {
        Haptic.tick()
        step = to
    }

    private fun progress(id: String): SyncProgress? = app.syncStatuses[id]?.progress

    private fun hasSynced(id: String) = app.syncStatuses[id]?.state in listOf("idle", "error")

    /** Long enough to see a step before the next one. */
    private suspend fun pause() = delay(350)

    private suspend fun wait(atMost: Long, isDone: () -> Boolean) {
        pause()
        withTimeoutOrNull(atMost) { while (!isDone()) delay(100) }
    }

    /**
     * A phone starts with the last three months. How far back it goes can be changed right after, and holds
     * for every mailbox.
     */
    private fun keepRecentMailOnly() {
        if (app.accounts.isEmpty() && app.settings.syncWindowDays == null) app.updateSettings { it.copy(syncWindowDays = 90) }
    }

    /** The colour of the service, or another one when a mailbox has that already. */
    private fun color(kind: ProviderKind): String? {
        val taken = app.accounts.mapTo(HashSet()) { it.color.lowercase() }
        val own = preset(kind)?.accentColor
        return (listOfNotNull(own) + Colors).firstOrNull { it.lowercase() !in taken } ?: own
    }

    /** States that pass too quickly for a picture, or need a server to get to. */
    fun show(scene: String) {
        when (scene) {
            "add-form" -> address.input.words = "yuan"
            "add-search", "add-other" -> {
                pick(MailService.Other)
                address.input.words = "yuan@studio.example"
                if (scene == "add-search") search = ServerSearch.Running("studio.example") else searchServers()
                showsServers = scene == "add-other"
            }
            "add-signin" -> {
                pick(MailService.of(ProviderKind.Outlook))
                start({ ConnectionIssue.readWebSignIn(it, false) }) { WebSignIn.rehearse("https://example.com") }
            }
            "conn" -> {
                pick(MailService.of(ProviderKind.Gmail))
                step = Step.Folders
                page = Page.Connecting
            }
            "conn-done" -> {
                added = app.accounts.firstOrNull()
                page = Page.Connected
            }
        }
    }

    private companion object {
        val Colors = listOf("#2563EB", "#16A34A", "#E5484D", "#D97706", "#7C5CE0", "#0D9488", "#DB2777")

        val NoMicrosoft = ConnectionIssue(
            Phrase(R.string.this_mailbox_signs_in_with_microsoft), Phrase(R.string.microsoft_sign_in_isnt_enabled_in), remedy = Remedy.ChooseAnother,
        )

        fun alreadyAdded(account: Account): ConnectionIssue {
            val title = Phrase(R.string.this_mailbox_is_already_in_waft)
            if (!app.isLockedOut(account)) return ConnectionIssue(title, Phrase(R.string.no_need_to_add_it_again), remedy = Remedy.ShowMailbox(account.id))
            val isWeb = account.authMethod == AuthMethod.Oauth
            return ConnectionIssue(
                title, Phrase(if (isWeb) R.string.sign_in_again_to_keep_receiving else R.string.update_its_password_to_keep_receiving), remedy = Remedy.RenewLogin(account.id, isWeb),
            )
        }
    }
}
